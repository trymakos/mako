//! Finding an app by its name, and the same app at two sources.

use std::collections::HashMap;

use crate::model::{App, Source};
use crate::words::tidy_name;

/// A text's letters and digits, lower, without accents.
pub fn plain(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter_map(|ch| {
            Some(match ch {
                'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
                'é' | 'è' | 'ê' | 'ë' => 'e',
                'í' | 'ì' | 'î' | 'ï' => 'i',
                'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
                'ú' | 'ù' | 'û' | 'ü' => 'u',
                'ç' => 'c',
                'ñ' => 'n',
                ch if ch.is_alphanumeric() => ch,
                _ => return None,
            })
        })
        .collect()
}

/// The word that tells a maker from another.
fn maker_word(maker: &str) -> Option<String> {
    maker.split_whitespace().map(plain).find(|word| word.len() > 2 && word != "the")
}

/// Whether two makers' words are one's.
fn one_maker(one: Option<&str>, other: Option<&str>) -> bool {
    one.zip(other).is_some_and(|(one, other)| one.starts_with(other) || other.starts_with(one))
}

/// Whether two makers' names are one's: the first words of both are the same.
fn same_maker(one: &str, other: &str) -> bool {
    one_maker(maker_word(one).as_deref(), maker_word(other).as_deref())
}

/// Whether winget's name for `one` tells `other`'s maker and name: "PenLab.PEN" is PenLab's "PEN",
/// though winget calls it "PEN media player".
fn named_by_id(one: &App, other: &App) -> bool {
    one.id.source == Source::Winget
        && one.id.id.split_once('.').is_some_and(|(maker, name)| {
            same_maker(maker, &other.maker) && plain(name) == plain(tidy_name(&other.name))
        })
}

/// A name without its maker's, when it begins with that: "Mozilla Firefox" is "Firefox" too.
fn without_maker<'a>(name: &'a str, maker: &str) -> Option<&'a str> {
    let (first, rest) = name.split_once(' ')?;
    let maker = maker.split_whitespace().next().map(plain)?;
    (!maker.is_empty() && maker == plain(first)).then(|| rest.trim())
}

/// An app's name, and the same without its maker's.
pub(crate) fn names_of(app: &App) -> Vec<&str> {
    let whole = tidy_name(&app.name);
    std::iter::once(whole).chain(without_maker(whole, &app.maker)).collect()
}

/// An app's names and its maker's, ready to be compared with many others.
#[derive(Clone, Debug)]
pub(crate) struct Known {
    /// Its name, and the same without its maker's.
    names: Vec<String>,
    maker: Option<String>,
    /// Nobody says who its maker is.
    unsaid: bool,
    /// It is a package of the Store.
    packed: bool,
    /// Its maker and its name as winget's id has them: "PenLab.PEN" is PenLab's "PEN", though winget
    /// calls it "PEN media player".
    by_id: Option<(Option<String>, String)>,
}

impl Known {
    pub fn of(app: &App) -> Self {
        let by_id = app.id.id.split_once('.').filter(|_| app.id.source == Source::Winget);
        Self {
            names: names_of(app).into_iter().map(plain).collect(),
            maker: maker_word(&app.maker),
            unsaid: app.maker.is_empty(),
            packed: !app.families.is_empty(),
            by_id: by_id.map(|(maker, name)| (maker_word(maker), plain(name))),
        }
    }

    /// Whether what is `here` is this app: of one name and one maker. An app of that maker with a
    /// longer name is another ("Blender 4.5 LTS", "Firefox ESR"). Not every list says who the maker
    /// is; a package of the Store is taken for another's only when it does.
    pub fn is(&self, here: &Self) -> bool {
        let maker = self.maker.as_deref();
        let by_id = here.by_id.as_ref().is_some_and(|(whose, name)| {
            self.names.first() == Some(name) && one_maker(whose.as_deref(), maker)
        });
        let unsaid = !self.packed && (self.unsaid || here.unsaid);
        by_id
            || self.names.iter().any(|name| here.names.contains(name))
                && (unsaid || one_maker(maker, here.maker.as_deref()))
    }
}

fn same_by_installer(app: &App, here: &App) -> bool {
    Known::of(app).is(&Known::of(here))
}

pub(crate) fn same(one: &App, other: &App) -> bool {
    let (a, b) = (plain(tidy_name(&one.name)), plain(tidy_name(&other.name)));
    if a.len() < 2 || b.len() < 2 {
        return false;
    }
    a == b
        || named_by_id(one, other)
        || named_by_id(other, one)
        || same_maker(&one.maker, &other.maker) && {
            let (short, long) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
            // "Mozilla Firefox" and "Firefox"; not "Office" and "Office Remote Tools for Work".
            short.len() >= 5 && long.contains(short.as_str()) && long.len() <= short.len() * 2
        }
}

/// A name's words, as `named_alike` compares them.
pub(crate) fn words_of(name: &str) -> Vec<String> {
    name.split_whitespace().map(plain).filter(|word| !word.is_empty()).collect()
}

/// Whether the name in Windows' list with the words `listed` is an app's whose name has the words
/// `name`: the same, or one of them begins with the whole words of the other ("Seven" and "Seven
/// File Manager").
pub(crate) fn named_alike(name: &[String], listed: &[String]) -> bool {
    let few = name.len().min(listed.len());
    few > 0 && name[..few] == listed[..few]
}

/// winget has some apps once for each language or kind of installer, all of one name: they are one,
/// by the shortest of their ids ("Mozilla.Firefox", not "Mozilla.Firefox.pt-BR"). `told` says the id
/// and the name of each; whose it is, its id begins with.
pub fn each_once<T>(all: impl IntoIterator<Item = T>, told: impl Fn(&T) -> (String, String)) -> Vec<T> {
    let mut once: Vec<(usize, T)> = Vec::new();
    let mut places: HashMap<(String, String), usize> = HashMap::new();
    for one in all {
        let (id, name) = told(&one);
        let maker = id.split('.').next().unwrap_or_default().to_lowercase();
        let name = tidy_name(&name);
        let name = plain(without_maker(name, &maker).unwrap_or(name));
        let place = *places.entry((maker, name)).or_insert(once.len());
        match once.get_mut(place) {
            Some(old) if id.len() < old.0 => *old = (id.len(), one),
            Some(_) => {}
            None => once.push((id.len(), one)),
        }
    }
    once.into_iter().map(|(_, one)| one).collect()
}

/// The answers of both sources as one list: an app that both have is there once, as the Store has
/// it (with pictures and marks), and knows of the other.
pub fn together(store: Vec<App>, winget: Vec<App>) -> Vec<App> {
    let mut store = store;
    let mut left = winget;
    // By the very name first: "Firefox" is not to be taken for "Firefox ESR".
    for alike in [same_by_installer, same] {
        left.retain(|app| match store.iter_mut().find(|one| one.also.is_none() && alike(one, app)) {
            Some(one) => {
                one.also = Some(app.id.clone());
                false
            }
            None => true,
        });
    }
    // One of the Store's and one of winget's by turns, so that neither source hides the other.
    let mut all = Vec::with_capacity(store.len() + left.len());
    let (mut store, mut left) = (store.into_iter(), left.into_iter());
    loop {
        let (one, other) = (store.next(), left.next());
        if one.is_none() && other.is_none() {
            return all;
        }
        all.extend(one);
        all.extend(other);
    }
}

/// How well `app` answers `words`; 0 when it does not.
fn answers(app: &App, words: &str) -> u32 {
    let (name, words) = (plain(&app.name), plain(words));
    if words.is_empty() {
        0
    } else if name == words || plain(tidy_name(&app.name)) == words {
        5
    } else if name.starts_with(&words) {
        4
    } else if app.name.split_whitespace().any(|word| plain(word).starts_with(&words)) {
        3
    } else if name.contains(&words) {
        2
    } else {
        u32::from(plain(&app.maker).starts_with(&words))
    }
}

/// Puts first the apps whose names answer `words` best; those that do so alike keep their order, and
/// those that a source found by something else come last.
pub fn best_first(apps: &mut [App], words: &str) {
    apps.sort_by_cached_key(|app| std::cmp::Reverse(answers(app, words)));
}

/// The apps that answer `words`, best first; those that do so alike keep their order.
pub fn found_in<'a>(apps: impl Iterator<Item = &'a App>, words: &str) -> Vec<&'a App> {
    let mut found: Vec<(u32, &App)> =
        apps.map(|app| (answers(app, words), app)).filter(|&(how, _)| how > 0).collect();
    found.sort_by_key(|&(how, app)| (std::cmp::Reverse(how), app.id.source != Source::Store));
    found.into_iter().map(|(_, app)| app).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AppId;

    fn app(id: AppId, name: &str, maker: &str) -> App {
        App { maker: maker.into(), ..App::named(id, name) }
    }

    #[test]
    fn an_app_at_both_sources_is_there_once() {
        let store = vec![
            app(AppId::store("1"), "Mozilla Firefox", "Mozilla"),
            app(AppId::store("2"), "Fox Game", "Someone"),
        ];
        let winget = vec![
            app(AppId::winget("Mozilla.Firefox"), "Firefox", "Mozilla Corporation"),
            app(AppId::winget("Fox.Tool"), "Fox Tool", "Fox"),
        ];
        let all = together(store, winget);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].also, Some(AppId::winget("Mozilla.Firefox")));
        assert_eq!(all[1].name, "Fox Tool");
        assert_eq!(all[2].also, None);
    }

    #[test]
    fn an_app_that_winget_has_in_each_language_is_there_once() {
        let winget = [
            ("Red.Fox.pt-BR", "Red Fox (pt-BR)"),
            ("Red.Fox.ESR", "Red Fox ESR"),
            ("Red.Fox", "Red Fox"),
            ("Red.Fox.de", "Fox (de)"),
            ("Blue.Fox", "Red Fox"),
        ];
        let once = each_once(winget, |(id, name)| (id.to_string(), name.to_string()));
        assert_eq!(once.iter().map(|(id, _)| *id).collect::<Vec<_>>(), ["Red.Fox", "Red.Fox.ESR", "Blue.Fox"]);
    }

    #[test]
    fn an_app_is_joined_to_the_one_of_its_very_name() {
        let winget = ["Red Fox ESR", "Red Fox"].map(|name| app(AppId::winget(name), name, "Red"));
        let all = together(vec![app(AppId::store("1"), "Red Fox", "Red")], winget.to_vec());
        assert_eq!(all[0].also, Some(AppId::winget("Red Fox")));
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn names_alike_of_other_makers_are_other_apps() {
        let store = vec![app(AppId::store("1"), "Painter Essentials", "Corel")];
        let all = together(store, vec![app(AppId::winget("x.Painter"), "Painter", "Other")]);
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn the_best_answer_comes_first() {
        let apps = [
            app(AppId::winget("a"), "Visual Notes", "A"),
            app(AppId::store("b"), "Notes", "B"),
            app(AppId::store("c"), "Notes for Work", "C"),
            app(AppId::store("d"), "Ábaco", "D"),
        ];
        let names = |words| found_in(apps.iter(), words).iter().map(|app| app.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names("notes"), ["Notes", "Notes for Work", "Visual Notes"]);
        assert_eq!(names("aba"), ["Ábaco"]);
        assert!(names("  ").is_empty());
        let mut all = apps.to_vec();
        best_first(&mut all, "notes");
        assert_eq!(all.iter().map(|app| app.id.id.as_str()).collect::<Vec<_>>(), ["B", "C", "a", "D"]);
    }
}
