//! All that is known of the apps right now, whichever source told it, and what a click on an app's
//! button does.

use std::collections::{HashMap, HashSet};

use crate::found::{Known, named_alike, names_of, plain, words_of};
use crate::model::{App, AppId, Details, Here, Price, Source, Work};
use crate::shelves::ChartKey;
use crate::words::tidy_name;

/// What an app's button says.
#[derive(Clone, Debug, PartialEq)]
pub enum ButtonFace {
    Get,
    Costs(String),
    /// Its price is told elsewhere: a click goes there.
    SeePrice,
    Open,
    /// It is here and has no window to open.
    Kept,
    Update,
    /// A ring in place of the button.
    Busy(Work),
}

/// An app of this PC, as a source or Windows tells of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    pub app: App,
    pub here: Here,
    /// Whether `app.id` is one that its source can be asked about.
    pub known: bool,
}

/// This PC's apps as both sources tell of them, each once: a package is the Store's, and knows by
/// what name winget has it.
pub fn joined(winget: Vec<Local>, store: Vec<Local>) -> Vec<Local> {
    let mut all = store;
    for local in winget {
        let packed = |one: &&mut Local| one.app.families.iter().any(|family| local.app.families.contains(family));
        match all.iter_mut().find(packed) {
            Some(one) => one.app.also = Some(local.app.id),
            None => all.push(local),
        }
    }
    all
}

/// What Windows' list of apps has: a name, and what opens it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opens {
    pub name: String,
    pub target: String,
    /// The family name of its package, if it has one.
    pub family: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Shop {
    apps: HashMap<AppId, App>,
    details: HashMap<AppId, Details>,
    charts: HashMap<ChartKey, Vec<AppId>>,
    alike: HashMap<AppId, Vec<AppId>>,
    locals: Vec<Local>,
    /// The names of each of `locals`.
    known: Vec<Known>,
    opens: Vec<Opens>,
    /// The words of the name of each of `opens`.
    called: Vec<Vec<String>>,
    /// For each app known, its place in `locals`.
    here: HashMap<AppId, usize>,
    work: HashMap<AppId, Work>,
    /// Whether this PC was looked through already.
    looked: bool,
}

impl Shop {
    pub fn app(&self, id: &AppId) -> Option<&App> {
        self.apps.get(id)
    }

    pub fn details(&self, id: &AppId) -> Option<&Details> {
        self.details.get(id)
    }

    pub fn chart(&self, key: &ChartKey) -> Option<&[AppId]> {
        self.charts.get(key).map(Vec::as_slice)
    }

    pub fn alike(&self, id: &AppId) -> Option<&[AppId]> {
        self.alike.get(id).map(Vec::as_slice)
    }

    pub fn looked(&self) -> bool {
        self.looked
    }

    fn local(&self, id: &AppId) -> Option<&Local> {
        self.here.get(id).and_then(|&at| self.locals.get(at))
    }

    pub fn here(&self, id: &AppId) -> Option<&Here> {
        self.local(id).map(|local| &local.here)
    }

    /// By what name to ask winget to change or to take out an app of this PC, when it is one of
    /// winget's too.
    pub fn as_winget(&self, id: &AppId) -> Option<AppId> {
        let local = self.local(id).map(|local| &local.app);
        let also = |app: Option<&App>| app.and_then(|app| app.also.clone());
        [Some(id.clone()), local.map(|app| app.id.clone()), also(local), also(self.apps.get(id))]
            .into_iter()
            .flatten()
            .find(|id| id.source == Source::Winget)
    }

    /// What opens an app of this PC.
    pub fn opens(&self, id: &AppId) -> Option<&str> {
        let app = self.apps.get(id)?;
        let local = self.local(id).map(|local| &local.app);
        self.opening(app).or_else(|| self.opening(local?)).map(|found| found.target.as_str())
    }

    fn opening(&self, app: &App) -> Option<&Opens> {
        let packed = |one: &&Opens| one.family.as_ref().is_some_and(|family| app.families.contains(family));
        self.opens.iter().find(packed).or_else(|| {
            names_of(app).into_iter().find_map(|name| {
                let words = words_of(name);
                let near = self.opens.iter().zip(&self.called).filter(|(_, called)| named_alike(&words, called));
                let near = near.min_by_key(|(one, called)| (called.concat() != words.concat(), one.name.len()));
                near.map(|(one, _)| one)
            })
        })
    }

    /// Finds `id` among this PC's apps: by its name at its source, by its package, or by its own
    /// name and its maker's.
    fn settle(&mut self, id: &AppId) {
        let Some(app) = self.apps.get(id) else {
            return;
        };
        let found = self
            .locals
            .iter()
            .position(|local| local.known && (local.app.id == *id || app.also.as_ref() == Some(&local.app.id)))
            .or_else(|| {
                let packed = |local: &Local| local.app.families.iter().any(|family| app.families.contains(family));
                self.locals.iter().position(packed)
            })
            // A package that is not here may have come by its maker's installer instead; another
            // package of that name, or another maker's app, is another app.
            .or_else(|| {
                let other = |local: &Local| !app.families.is_empty() && !local.app.families.is_empty();
                let app = Known::of(app);
                self.locals.iter().zip(&self.known).position(|(local, known)| !other(local) && app.is(known))
            });
        match found {
            Some(at) => self.here.insert(id.clone(), at),
            None => self.here.remove(id),
        };
    }

    /// Learns of apps. What is known already and `apps` does not tell is kept.
    pub fn learn(&mut self, apps: impl IntoIterator<Item = App>) {
        for app in apps {
            let id = app.id.clone();
            match self.apps.get_mut(&id) {
                Some(old) => {
                    let kept = std::mem::replace(old, app);
                    let keep = |new: &mut String, old: String| {
                        if new.is_empty() {
                            *new = old;
                        }
                    };
                    keep(&mut old.maker, kept.maker);
                    keep(&mut old.kind, kept.kind);
                    old.logo = old.logo.take().or(kept.logo);
                    old.also = old.also.take().or(kept.also);
                    if old.families.is_empty() {
                        old.families = kept.families;
                    }
                }
                None => {
                    self.apps.insert(id.clone(), app);
                }
            }
            self.settle(&id);
        }
    }

    pub fn learn_details(&mut self, id: AppId, details: Details) {
        self.details.insert(id, details);
    }

    /// Learns what the source said of `asked`, which may be this PC's name for it alone.
    pub fn learn_page(&mut self, asked: &AppId, app: App, details: Details) {
        let id = app.id.clone();
        if id != *asked {
            let named = |local: &&mut Local| local.app.id == *asked;
            if let Some(local) = self.locals.iter_mut().find(named) {
                local.app.id = id.clone();
                self.apps.remove(asked);
                self.here.remove(asked);
            }
        }
        self.details.insert(id, details);
        self.learn([app]);
    }

    /// The package of an app of this PC, which the Store updates by that name.
    pub fn package(&self, id: &AppId) -> Option<&str> {
        self.local(id)?.app.families.first().map(String::as_str)
    }

    pub fn learn_chart(&mut self, key: ChartKey, apps: Vec<App>) {
        self.charts.insert(key, apps.iter().map(|app| app.id.clone()).collect());
        self.learn(apps);
    }

    pub fn learn_alike(&mut self, id: AppId, apps: Vec<App>) {
        self.alike.insert(id, apps.iter().map(|app| app.id.clone()).collect());
        self.learn(apps);
    }

    /// All that this PC has.
    pub fn learn_here(&mut self, locals: Vec<Local>, opens: Vec<Opens>) {
        self.known = locals.iter().map(|local| Known::of(&local.app)).collect();
        self.locals = locals;
        self.called = opens.iter().map(|one| words_of(&one.name)).collect();
        self.opens = opens;
        self.looked = true;
        self.here.clear();
        let known: Vec<App> = self
            .locals
            .iter()
            .filter(|local| local.known && !self.apps.contains_key(&local.app.id))
            .map(|local| local.app.clone())
            .collect();
        self.apps.extend(known.into_iter().map(|app| (app.id.clone(), app)));
        for id in self.apps.keys().cloned().collect::<Vec<_>>() {
            self.settle(&id);
        }
    }

    pub fn work(&self, id: &AppId) -> Option<Work> {
        self.work.get(id).copied()
    }

    pub fn set_work(&mut self, id: &AppId, work: Option<Work>) {
        match work {
            Some(work) => self.work.insert(id.clone(), work),
            None => self.work.remove(id),
        };
    }

    pub fn working(&self) -> impl Iterator<Item = (&AppId, Work)> {
        self.work.iter().map(|(id, work)| (id, *work))
    }

    pub fn button(&self, id: &AppId) -> ButtonFace {
        if let Some(work) = self.work(id) {
            return ButtonFace::Busy(work);
        }
        match (self.here(id), self.apps.get(id).map(|app| &app.price)) {
            (Some(Here { newer: Some(_), .. }), _) => ButtonFace::Update,
            (Some(_), _) if self.opens(id).is_some() => ButtonFace::Open,
            (Some(_), _) => ButtonFace::Kept,
            (None, Some(Price::Costs(said))) => ButtonFace::Costs(said.clone()),
            (None, Some(Price::Paid)) => ButtonFace::SeePrice,
            (None, _) => ButtonFace::Get,
        }
    }

    /// This PC's apps that `wanted` says, each once and as the Store has it if it does, by name.
    fn ours(&self, wanted: impl Fn(&AppId, &Local) -> bool) -> Vec<AppId> {
        let mut known: Vec<&AppId> = self.locals.iter().filter(|local| local.known).map(|local| &local.app.id).collect();
        known.sort_by_key(|id| id.source);
        let mut there: HashSet<usize> = HashSet::new();
        let mut names: HashSet<String> = HashSet::new();
        let mut all: Vec<&AppId> = known
            .into_iter()
            .filter(|id| {
                let Some((&at, local)) = self.here.get(*id).and_then(|at| Some((at, self.locals.get(*at)?))) else {
                    return false;
                };
                wanted(id, local) && names.insert(plain(tidy_name(&self.apps[*id].name))) && there.insert(at)
            })
            .collect();
        all.sort_by_cached_key(|id| (self.apps[*id].name.to_lowercase(), (*id).clone()));
        all.into_iter().cloned().collect()
    }

    /// The apps that have a newer version, by name.
    pub fn updates(&self) -> Vec<AppId> {
        self.ours(|id, local| local.here.newer.is_some() || self.work.contains_key(id))
    }

    /// The apps of this PC that a click can open, by name.
    pub fn mine(&self) -> Vec<AppId> {
        self.ours(|id, _| self.opens(id).is_some())
    }

    pub fn apps(&self) -> impl Iterator<Item = &App> {
        self.apps.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink() -> AppId {
        AppId::store("9AAA")
    }

    fn local(id: AppId, name: &str, newer: Option<&str>) -> Local {
        let here = Here { version: "1".into(), newer: newer.map(str::to_string) };
        Local { app: App { maker: "Ink Ltd".into(), ..App::named(id, name) }, here, known: true }
    }

    fn opens(name: &str) -> Opens {
        Opens { name: name.into(), target: format!("open {name}"), family: None }
    }

    #[test]
    fn a_button_says_what_a_click_does() {
        let mut shop = Shop::default();
        assert_eq!(shop.button(&ink()), ButtonFace::Get);
        shop.learn([App { price: Price::Costs("$ 5".into()), ..App::named(ink(), "Ink") }]);
        assert_eq!(shop.button(&ink()), ButtonFace::Costs("$ 5".into()));
        shop.set_work(&ink(), Some(Work::Coming(0.5)));
        assert_eq!(shop.button(&ink()), ButtonFace::Busy(Work::Coming(0.5)));
        shop.set_work(&ink(), None);
        shop.learn_here(vec![local(ink(), "Ink", None)], vec![opens("Ink")]);
        assert_eq!(shop.button(&ink()), ButtonFace::Open);
        assert_eq!(shop.opens(&ink()), Some("open Ink"));
        shop.learn_here(vec![local(ink(), "Ink", None)], vec![]);
        assert_eq!(shop.button(&ink()), ButtonFace::Kept);
        shop.learn_here(vec![local(ink(), "Ink", Some("2"))], vec![]);
        assert_eq!(shop.button(&ink()), ButtonFace::Update);
        assert_eq!(shop.updates(), [ink()]);
    }

    #[test]
    fn an_app_got_from_the_other_source_is_here_too() {
        let mut shop = Shop::default();
        let other = AppId::winget("Ink.Ink");
        shop.learn_here(vec![local(other.clone(), "Ink", None)], vec![opens("Ink Studio")]);
        shop.learn([App { maker: "Ink".into(), ..App::named(ink(), "Ink - Draw") }]);
        assert_eq!(shop.button(&ink()), ButtonFace::Open);
        assert_eq!(shop.as_winget(&ink()), Some(other.clone()));
        assert_eq!(shop.mine(), [other]);
    }

    #[test]
    fn a_package_is_told_by_its_family_and_by_nothing_else() {
        let mut shop = Shop::default();
        let family = |name: &str| vec![name.to_string()];
        let mut there = local(AppId::winget("MSIX\\Ink_1"), "Ink", None);
        there.app.families = family("Ink_1");
        there.known = false;
        shop.learn_here(vec![there], vec![Opens { family: Some("Ink_1".into()), ..opens("Tinta") }]);
        shop.learn([
            App { families: family("Ink_1"), ..App::named(ink(), "Ink") },
            App { families: family("Ink_2"), ..App::named(AppId::store("9BBB"), "Ink") },
        ]);
        assert_eq!(shop.button(&ink()), ButtonFace::Open);
        assert_eq!(shop.opens(&ink()), Some("open Tinta"));
        assert_eq!(shop.button(&AppId::store("9BBB")), ButtonFace::Get);
        assert!(shop.mine().is_empty(), "no source knows the one that is here");
    }

    #[test]
    fn what_an_installer_put_here_is_the_stores_app_too() {
        let mut shop = Shop::default();
        let by = |id: &str, name: &str, maker: &str, known| {
            let mut local = local(AppId::winget(id), name, None);
            local.app.maker = maker.into();
            Local { known, ..local }
        };
        let packed = |id: &str, name: &str, maker: &str| App {
            maker: maker.into(),
            families: vec![format!("{name}_1")],
            ..App::named(AppId::store(id), name)
        };
        shop.learn_here(
            vec![
                by("Ink.Ink", "Ink", "Ink AB", true),
                by("PenLab.PEN", "PEN media player", "PenLab", true),
                by("ARP\\Fox", "Red Fox (x64 pt-BR)", "Red", false),
                by("Some.Notes", "Notes", "Someone", true),
            ],
            vec![opens("Ink"), opens("PEN media player"), opens("Fox"), opens("Notes")],
        );
        shop.learn([
            packed("1", "Ink", "Ink AB"),
            packed("2", "PEN", "PenLab"),
            packed("3", "Red Fox", "Red"),
            packed("4", "Notes", "Another"),
            packed("5", "Ink 4 LTS", "Ink AB"),
        ]);
        for id in ["1", "2", "3"] {
            assert_eq!(shop.button(&AppId::store(id)), ButtonFace::Open, "{id}");
        }
        assert_eq!(shop.as_winget(&AppId::store("2")), Some(AppId::winget("PenLab.PEN")));
        assert_eq!(shop.package(&AppId::store("2")), None, "winget updates what it put here");
        assert_eq!(shop.button(&AppId::store("4")), ButtonFace::Get, "of another maker");
        assert_eq!(shop.button(&AppId::store("5")), ButtonFace::Get, "another app of the same maker");
        assert_eq!(shop.opens(&AppId::store("3")), Some("open Fox"));
        let winget = |id: &str, name: &str| App { maker: "Red".into(), ..App::named(AppId::winget(id), name) };
        shop.learn([winget("Red.Fox", "Red Fox"), winget("Red.Fox.ESR", "Red Fox ESR")]);
        assert_eq!(shop.button(&AppId::winget("Red.Fox")), ButtonFace::Open);
        assert_eq!(shop.button(&AppId::winget("Red.Fox.ESR")), ButtonFace::Get);
    }

    #[test]
    fn a_package_that_both_know_is_one_app_and_gets_its_name_at_the_store() {
        let package = |id: AppId, known| {
            let mut local = local(id, "Ink", None);
            local.app.families = vec!["Ink_1".into()];
            Local { known, ..local }
        };
        let asked = AppId { source: Source::Store, id: "Ink_1".into() };
        let msix = AppId::winget("MSIX\\Ink_1");
        let all = joined(vec![package(msix.clone(), false), local(AppId::winget("Pen"), "Pen", None)], vec![package(asked.clone(), true)]);
        assert_eq!(all.len(), 2);
        let mut shop = Shop::default();
        shop.learn_here(all, vec![Opens { family: Some("Ink_1".into()), ..opens("Ink") }]);
        assert_eq!(shop.mine(), std::slice::from_ref(&asked));
        shop.learn_page(&asked, App { families: vec!["Ink_1".into()], ..App::named(ink(), "Ink - Draw") }, Details::default());
        assert_eq!(shop.mine(), [ink()]);
        assert_eq!(shop.app(&asked), None);
        assert_eq!((shop.as_winget(&ink()), shop.package(&ink())), (Some(msix), Some("Ink_1")));
        assert_eq!(shop.button(&ink()), ButtonFace::Open);
    }

    #[test]
    fn what_a_list_leaves_out_is_not_forgotten() {
        let mut shop = Shop::default();
        shop.learn([App { maker: "The Ink Team".into(), logo: Some("https://a".into()), ..App::named(ink(), "Ink") }]);
        shop.learn([App::named(ink(), "Ink 2")]);
        let app = shop.app(&ink()).unwrap();
        assert_eq!((app.name.as_str(), app.maker.as_str(), app.logo.as_deref()), ("Ink 2", "The Ink Team", Some("https://a")));
    }

    #[test]
    fn mine_are_those_that_open_each_once_and_by_name() {
        let mut shop = Shop::default();
        let (z, a) = (AppId::winget("z"), AppId::winget("a"));
        shop.learn_here(
            vec![local(z.clone(), "alpha", None), local(a.clone(), "Beta", None), local(ink(), "Beta", None), local(AppId::winget("r"), "A Runtime", None)],
            vec![opens("Alpha"), opens("Beta")],
        );
        assert_eq!(shop.mine(), [z, ink()]);
    }
}
