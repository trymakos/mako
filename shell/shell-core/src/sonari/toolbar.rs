//! What the toolbar has and in what order, as Safari's Customize Toolbar leaves it: a list of items
//! with the Smart Search field among them, one for each kind of window ([`Kind`]).
//!
//! A kind that was never customized has the standard one, with the buttons the settings turn on.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::bar_buttons::BarButton;

/// One thing of the toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BarItem {
    /// The sidebar's button: always the first, as it goes onto the sidebar when that opens.
    Sidebar,
    /// The Tab Groups' and profiles' picker.
    Groups,
    BackForward,
    /// The Privacy Report's shield.
    Privacy,
    /// The buttons of the extensions that were never put anywhere: where they come.
    Extensions,
    /// The button of one of them, by the engine's id for it, as [`extension_id`] keeps it.
    Extension(&'static str),
    /// The Smart Search field; in Compact, the tabs.
    Field,
    Home,
    /// There by itself while the list has files; never kept in a toolbar.
    Downloads,
    /// The button the Favorites hang from.
    Favorites,
    Share,
    NewTab,
    Overview,
    Button(BarButton),
    FlexibleSpace,
    Space,
}

/// The names items are kept by. Those of [`BarButton`] are its own.
const NAMES: [(BarItem, &str); 14] = [
    (BarItem::Sidebar, "sidebar"),
    (BarItem::Groups, "groups"),
    (BarItem::BackForward, "back_forward"),
    (BarItem::Privacy, "privacy"),
    (BarItem::Extensions, "extensions"),
    (BarItem::Field, "field"),
    (BarItem::Home, "home"),
    (BarItem::Downloads, "downloads"),
    (BarItem::Favorites, "favorites"),
    (BarItem::Share, "share"),
    (BarItem::NewTab, "new_tab"),
    (BarItem::Overview, "overview"),
    (BarItem::FlexibleSpace, "flexible_space"),
    (BarItem::Space, "space"),
];

/// An extension's button is kept by this and its id.
const EXTENSION: &str = "extension:";

/// How many a kept toolbar may have: past this it is no longer a person's doing.
const MOST: usize = 128;

/// An extension's `id` for an item to hold, for as long as Sonari runs: there are no more of them than
/// there are extensions. None for what no engine calls one.
pub fn extension_id(id: &str) -> Option<&'static str> {
    static KNOWN: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(kept) = known.get(id) {
        return Some(kept);
    }
    let kept: &'static str = Box::leak(Box::from(id));
    known.insert(kept);
    Some(kept)
}

impl BarItem {
    /// What Customize Toolbar offers besides the extensions, in Safari's order; Copy Link and
    /// Favorites, which it has not, stand beside what they are like.
    pub const PALETTE: [Self; 22] = [
        Self::BackForward,
        Self::Share,
        Self::NewTab,
        Self::Sidebar,
        Self::Groups,
        Self::Overview,
        Self::Button(BarButton::StartPage),
        Self::Home,
        Self::Button(BarButton::History),
        Self::Button(BarButton::FavoritesBar),
        Self::Favorites,
        Self::Button(BarButton::AutoFill),
        Self::Button(BarButton::Zoom),
        Self::Button(BarButton::Mail),
        Self::Button(BarButton::CopyLink),
        Self::Button(BarButton::SiteSettings),
        Self::Button(BarButton::Reload),
        Self::Button(BarButton::Print),
        Self::Button(BarButton::Inspector),
        Self::Privacy,
        Self::FlexibleSpace,
        Self::Space,
    ];

    fn name(self) -> String {
        match self {
            Self::Button(button) => serde_json::to_value(button).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
            Self::Extension(id) => format!("{EXTENSION}{id}"),
            item => NAMES.iter().find(|(known, _)| *known == item).map_or_else(String::new, |(_, name)| name.to_string()),
        }
    }

    fn named(name: &str) -> Option<Self> {
        if let Some(id) = name.strip_prefix(EXTENSION) {
            return extension_id(id).map(Self::Extension);
        }
        NAMES
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(item, _)| *item)
            .or_else(|| serde_json::from_value(serde_json::Value::from(name)).ok().map(Self::Button))
    }

    /// There can be more than one of it.
    pub fn repeats(self) -> bool {
        matches!(self, Self::FlexibleSpace | Self::Space)
    }

    /// It can be taken out of the toolbar. Without the field there would be nowhere to type.
    pub fn leaves(self) -> bool {
        !matches!(self, Self::Field | Self::Downloads)
    }

    /// It can stand anywhere: the sidebar's button goes with the sidebar's edge, and what is beside
    /// the field moves instead of it.
    pub fn moves(self) -> bool {
        !matches!(self, Self::Sidebar | Self::Field | Self::Downloads)
    }

    /// How long it stays as the window gets narrower: Safari's own visibility priorities. Of two with
    /// the same, the last in the toolbar goes first.
    pub fn priority(self) -> u16 {
        match self {
            Self::Field => 2001,
            Self::BackForward | Self::NewTab | Self::Sidebar | Self::Groups | Self::Downloads => 1000,
            _ => 0,
        }
    }
}

impl Serialize for BarItem {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name())
    }
}

/// The kinds of window with a toolbar of their own, as in Safari: Compact's, a private window's, and
/// each profile's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kind {
    pub compact: bool,
    pub private: bool,
    /// The window's profile; empty is the first one.
    pub profile: String,
}

const COMPACT: &str = "compact";

impl Kind {
    fn key(&self) -> String {
        let look = if self.compact { COMPACT } else { "separate" };
        match (self.private, self.profile.as_str()) {
            (true, _) => format!("{look}.private"),
            (false, "") => look.to_string(),
            (false, profile) => format!("{look}/{profile}"),
        }
    }
}

/// The buttons the settings turn on, for a toolbar that was never customized.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked<'a> {
    pub home: bool,
    pub privacy: bool,
    pub favorites: bool,
    pub buttons: &'a [BarButton],
}

/// The items of one toolbar, from its start. It has the field, once, and all else but the spaces at
/// most once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Toolbar(Vec<BarItem>);

impl Toolbar {
    /// Safari's, with the shield and Home where Sonari has them: what is dragged in whole from
    /// Customize Toolbar.
    pub fn standard(kind: &Kind) -> Self {
        Self::with(kind, Asked { home: true, privacy: true, ..Asked::default() })
    }

    /// The standard one with what was `asked` for in the settings.
    pub fn with(kind: &Kind, asked: Asked<'_>) -> Self {
        use BarItem::{BackForward, Extensions, Favorites, Field, FlexibleSpace, Groups, Home, NewTab, Overview, Privacy, Share, Sidebar, Space};
        let mut items = vec![Sidebar];
        items.extend((!kind.private).then_some(Groups));
        items.push(BackForward);
        items.extend((kind.compact && asked.home).then_some(Home));
        items.extend((!kind.compact).then_some(FlexibleSpace));
        // In a capsule each, as they are with the picker or the arrows between them.
        items.extend((kind.compact && asked.home && asked.privacy).then_some(Space));
        items.extend(asked.privacy.then_some(Privacy));
        items.extend([Extensions, Field]);
        if !kind.compact {
            items.extend(asked.home.then_some(Home));
            items.push(FlexibleSpace);
        }
        items.extend(asked.buttons.iter().copied().map(BarItem::Button));
        items.extend(asked.favorites.then_some(Favorites));
        items.extend([Share, NewTab, Overview]);
        Self(items)
    }

    /// `items` as a toolbar may be: none twice but the spaces, the sidebar's button first, the field
    /// there.
    pub fn of(items: impl IntoIterator<Item = BarItem>) -> Self {
        let mut kept: Vec<BarItem> = Vec::new();
        for item in items.into_iter().take(MOST) {
            if item != BarItem::Downloads && (item.repeats() || !kept.contains(&item)) {
                kept.push(item);
            }
        }
        if let Some(n) = kept.iter().position(|item| *item == BarItem::Sidebar) {
            kept[..=n].rotate_right(1);
        }
        let mut bar = Self(kept);
        if !bar.has(BarItem::Field) {
            let at = bar.home_of(BarItem::Field, false);
            bar.0.insert(at, BarItem::Field);
        }
        bar
    }

    pub fn items(&self) -> &[BarItem] {
        &self.0
    }

    pub fn has(&self, item: BarItem) -> bool {
        self.place(item).is_some()
    }

    pub fn place(&self, item: BarItem) -> Option<usize> {
        self.0.iter().position(|here| *here == item)
    }

    /// The same, and for where the extensions' buttons come the first of those right before the field.
    fn stands(&self, item: BarItem) -> Option<usize> {
        let first = || {
            let field = self.place(BarItem::Field)?;
            let those = self.0[..field].iter().rev().take_while(|here| matches!(here, BarItem::Extension(_))).count();
            (those > 0).then_some(field - those)
        };
        self.place(item).or_else(|| (item == BarItem::Extensions).then(first)?)
    }

    /// The toolbar with the button of each of `ids` in it, as an item like the others. One that was
    /// never put anywhere comes right before the field, as Safari's, and one that is not among them
    /// has none.
    pub fn with_extensions(&self, ids: &[&'static str]) -> Self {
        let mut bar = self.clone();
        bar.0.retain(|item| !matches!(item, BarItem::Extension(id) if !ids.contains(id)));
        if !bar.has(BarItem::Extensions) {
            let at = bar.home_of(BarItem::Extensions, false);
            bar.0.insert(at, BarItem::Extensions);
        }
        bar.spread(ids)
    }

    /// The same where [`BarItem::Extensions`] says where they come, and nothing else of it changed.
    pub fn spread(&self, ids: &[&'static str]) -> Self {
        let mut items = Vec::with_capacity(self.0.len() + ids.len());
        for &item in &self.0 {
            if item == BarItem::Extensions {
                items.extend(ids.iter().map(|id| BarItem::Extension(id)).filter(|one| !self.has(*one)));
            } else {
                items.push(item);
            }
        }
        Self(items)
    }

    /// What is kept once this one was changed to `now` while it showed the buttons of `ids`: the
    /// others, whose extensions are off, have the places they had for when they are back.
    pub fn changed_to(&self, now: &Self, ids: &[&'static str]) -> Self {
        let mut bar = now.clone();
        for (n, &item) in self.0.iter().enumerate() {
            if !matches!(item, BarItem::Extension(id) if !ids.contains(&id)) || bar.has(item) {
                continue;
            }
            let near = self.0[..n].iter().rev().filter(|other| !other.repeats()).find_map(|other| bar.place(*other));
            bar.insert(item, near.map_or(0, |at| at + 1));
        }
        bar
    }

    /// Where `item` goes when it is only asked for: beside what it stands by in the fullest standard
    /// one, or as near to that as can be.
    fn home_of(&self, item: BarItem, compact: bool) -> usize {
        let kind = Kind { compact, ..Kind::default() };
        let all = Self::with(&kind, Asked { home: true, privacy: true, favorites: true, buttons: &BarButton::ALL }).0;
        let item = if matches!(item, BarItem::Extension(_)) { BarItem::Extensions } else { item };
        let Some(place) = all.iter().position(|here| *here == item) else {
            return self.0.len();
        };
        let (before, after) = (&all[..place], &all[place + 1..]);
        let here = |other: &&BarItem| !other.repeats() && self.stands(**other).is_some();
        let near = |other: &&BarItem| !other.repeats();
        let next = after.iter().take_while(near).find(here);
        let last = before.iter().rev().take_while(near).find(here);
        if let Some(n) = next.and_then(|other| self.stands(*other)) {
            return n;
        }
        if let Some(n) = last.or_else(|| before.iter().rev().find(here)).and_then(|other| self.stands(*other)) {
            return n + 1;
        }
        after.iter().find(here).and_then(|other| self.stands(*other)).unwrap_or(self.0.len())
    }

    /// The nearest place to `at` that `item` may have.
    pub fn may_go(&self, item: BarItem, at: usize) -> usize {
        if item == BarItem::Sidebar {
            return 0;
        }
        at.clamp(usize::from(self.has(BarItem::Sidebar)), self.0.len())
    }

    /// Puts `item` before the one at `at`; one that is there already moves. Where it is now.
    pub fn insert(&mut self, item: BarItem, at: usize) -> usize {
        let mut at = at.min(self.0.len());
        if let Some(from) = self.place(item).filter(|_| !item.repeats()) {
            self.0.remove(from);
            at -= usize::from(from < at);
        }
        let at = self.may_go(item, at);
        self.0.insert(at, item);
        at
    }

    /// Moves the one at `from` before the one that is at `to`. Where it is now.
    pub fn move_to(&mut self, from: usize, to: usize) -> usize {
        if from >= self.0.len() || !self.0[from].moves() {
            return from;
        }
        let item = self.0.remove(from);
        let at = self.may_go(item, to.min(self.0.len() + 1) - usize::from(from < to));
        self.0.insert(at, item);
        at
    }

    /// Takes the one at `at` out. Whether it went.
    pub fn remove(&mut self, at: usize) -> bool {
        let goes = self.0.get(at).is_some_and(|item| item.leaves());
        if goes {
            self.0.remove(at);
        }
        goes
    }

    /// Has `item`, in its usual place, or no longer.
    pub fn set(&mut self, item: BarItem, on: bool, compact: bool) {
        match self.place(item) {
            Some(at) if !on => {
                self.remove(at);
            }
            None if on => {
                let at = self.home_of(item, compact);
                self.insert(item, at);
            }
            _ => {}
        }
    }

    /// Where Downloads comes while there are files: Safari's place, the first of the buttons at the
    /// end, or the very end after a space that stretches.
    pub fn downloads_place(&self) -> usize {
        let ends = |item: &BarItem| matches!(item, BarItem::FlexibleSpace | BarItem::Field);
        self.0.iter().rposition(ends).map_or(self.0.len(), |n| n + 1)
    }
}

impl<'de> Deserialize<'de> for Toolbar {
    /// An item that a later Sonari has is passed over.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let names = match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Array(names) => names,
            _ => return Err(serde::de::Error::custom("not a list")),
        };
        Ok(Self::of(names.iter().filter_map(|name| BarItem::named(name.as_str()?))))
    }
}

/// The toolbars that were customized, by the kind of window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Toolbars(BTreeMap<String, Toolbar>);

impl Toolbars {
    pub fn get(&self, kind: &Kind) -> Option<&Toolbar> {
        self.0.get(&kind.key())
    }

    pub fn keep(&mut self, kind: &Kind, bar: Toolbar) {
        self.0.insert(kind.key(), bar);
    }

    /// All of them have `item`, or none does.
    pub fn set(&mut self, item: BarItem, on: bool) {
        for (key, bar) in &mut self.0 {
            bar.set(item, on, key.starts_with(COMPACT));
        }
    }

    /// An extension is gone, and its button's place in all of them.
    pub fn forget_extension(&mut self, id: &str) {
        for bar in self.0.values_mut() {
            bar.0.retain(|item| !matches!(item, BarItem::Extension(here) if *here == id));
        }
    }

    /// Those of a profile that is gone go with it.
    pub fn forget_profile(&mut self, profile: &str) {
        for compact in [false, true] {
            self.0.remove(&Kind { compact, private: false, profile: profile.to_string() }.key());
        }
    }
}

impl<'de> Deserialize<'de> for Toolbars {
    /// One that cannot be read is as if it was never customized.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let all = match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Object(all) => all,
            _ => return Ok(Self::default()),
        };
        Ok(Self(all.into_iter().filter_map(|(key, bar)| Some((key, serde_json::from_value(bar).ok()?))).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::BarItem::*;
    use super::*;

    fn separate() -> Kind {
        Kind::default()
    }

    fn compact() -> Kind {
        Kind { compact: true, ..Kind::default() }
    }

    #[test]
    fn the_standard_one_is_safaris_with_the_shield_and_home() {
        let bar = Toolbar::standard(&separate());
        assert_eq!(bar.items(), [Sidebar, Groups, BackForward, FlexibleSpace, Privacy, Extensions, Field, Home, FlexibleSpace, Share, NewTab, Overview]);
        let bar = Toolbar::standard(&compact());
        assert_eq!(bar.items(), [Sidebar, Groups, BackForward, Home, Space, Privacy, Extensions, Field, Share, NewTab, Overview]);
        let private = Kind { private: true, ..separate() };
        assert!(!Toolbar::standard(&private).has(Groups), "a private window has no groups");
    }

    #[test]
    fn what_the_settings_turn_on_is_there_and_nothing_more() {
        let none = Toolbar::with(&separate(), Asked::default());
        assert!(![Home, Privacy, Favorites].iter().any(|item| none.has(*item)));
        assert!(!none.items().iter().any(|item| matches!(item, Button(_))), "no button of Safari's comes by itself");
        let bar = Toolbar::with(&separate(), Asked { favorites: true, buttons: &[BarButton::History, BarButton::Print], ..Asked::default() });
        let end = bar.items().iter().rposition(|item| *item == FlexibleSpace).unwrap();
        assert_eq!(bar.items()[end + 1..], [Button(BarButton::History), Button(BarButton::Print), Favorites, Share, NewTab, Overview]);
    }

    #[test]
    fn the_palette_has_everything_once_and_every_item_a_name() {
        let mut seen = std::collections::HashSet::new();
        for item in BarItem::PALETTE {
            assert!(seen.insert(item), "{item:?} twice");
        }
        for button in BarButton::ALL {
            assert!(seen.contains(&Button(button)), "{button:?}");
        }
        let mut names = std::collections::HashSet::new();
        for item in BarItem::PALETTE.into_iter().chain([Field, Downloads, Extensions, Extension("abcd")]) {
            assert!(names.insert(item.name()) && !item.name().is_empty(), "{item:?}");
            assert_eq!(BarItem::named(&item.name()), Some(item));
        }
    }

    #[test]
    fn an_item_goes_where_it_is_let_go_and_none_is_there_twice() {
        let mut bar = Toolbar::standard(&separate());
        let field = bar.place(Field).unwrap();
        let at = bar.insert(Button(BarButton::Print), field);
        assert_eq!((at, bar.items()[at]), (field, Button(BarButton::Print)));
        // From before the field to the very end: it moves, and is there once.
        let end = bar.items().len();
        let at = bar.insert(Button(BarButton::Print), end);
        assert_eq!(at, bar.items().len() - 1);
        assert_eq!(bar.items().iter().filter(|item| **item == Button(BarButton::Print)).count(), 1);
        let spaces = |bar: &Toolbar| bar.items().iter().filter(|item| **item == Space).count();
        bar.insert(Space, 4);
        bar.insert(Space, 8);
        assert_eq!(spaces(&bar), 2, "of the spaces there may be many");
    }

    #[test]
    fn the_sidebars_button_stays_first_and_the_field_never_leaves() {
        let mut bar = Toolbar::standard(&separate());
        assert_eq!(bar.insert(NewTab, 0), 1, "nothing goes before the sidebar's button");
        assert_eq!(bar.items()[0], Sidebar);
        assert_eq!(bar.move_to(0, 5), 0, "nor does it go elsewhere");
        let field = bar.place(Field).unwrap();
        assert!(!bar.remove(field) && bar.has(Field));
        assert!(bar.remove(0) && !bar.has(Sidebar));
        assert_eq!(bar.insert(Sidebar, 7), 0, "back in, it is the first again");
        assert!(!bar.remove(99));
    }

    #[test]
    fn moving_counts_from_where_the_others_are_seen() {
        let mut bar = Toolbar::of([Sidebar, BackForward, Field, Share, NewTab, Overview]);
        assert_eq!(bar.move_to(5, 1), 1);
        assert_eq!(bar.items(), [Sidebar, Overview, BackForward, Field, Share, NewTab]);
        assert_eq!(bar.move_to(1, 6), 5);
        assert_eq!(bar.items(), [Sidebar, BackForward, Field, Share, NewTab, Overview]);
        for same in [3, 4] {
            assert_eq!(bar.move_to(3, same), 3, "before itself or right after it is where it is");
        }
        assert_eq!(bar.items(), [Sidebar, BackForward, Field, Share, NewTab, Overview]);
    }

    #[test]
    fn what_is_turned_on_comes_in_its_usual_place() {
        for kind in [separate(), compact()] {
            let full = Toolbar::with(&kind, Asked { home: true, privacy: true, favorites: true, buttons: &BarButton::ALL });
            for item in BarItem::PALETTE.into_iter().filter(|item| !item.repeats()) {
                let mut bar = full.clone();
                bar.set(item, false, kind.compact);
                assert!(!bar.has(item), "{item:?}");
                bar.set(item, true, kind.compact);
                assert_eq!(bar, full, "{item:?} is back where it was");
                bar.set(item, true, kind.compact);
                assert_eq!(bar, full, "and once is enough");
            }
        }
        let mut bare = Toolbar::of([Field]);
        for item in [Share, BackForward, Home, Privacy, Sidebar, Button(BarButton::Print)] {
            bare.set(item, true, false);
        }
        assert_eq!(bare.items(), [Sidebar, BackForward, Privacy, Field, Home, Button(BarButton::Print), Share]);
    }

    #[test]
    fn each_extension_is_an_item_of_its_own_and_a_new_one_comes_before_the_field() {
        let bar = Toolbar::standard(&separate()).with_extensions(&["a", "b"]);
        assert_eq!(bar.items()[3..8], [FlexibleSpace, Privacy, Extension("a"), Extension("b"), Field]);
        assert_eq!(bar.with_extensions(&["b", "a"]), bar, "where they are is where they stay");
        assert!(!Toolbar::standard(&separate()).with_extensions(&[]).has(Extensions));
        // One goes to the end, and is there whatever comes and goes.
        let mut moved = bar.clone();
        moved.insert(Extension("a"), bar.items().len());
        let more = moved.with_extensions(&["a", "b", "c"]);
        assert_eq!(more.items().last(), Some(&Extension("a")));
        assert_eq!(more.items()[4..8], [Privacy, Extension("b"), Extension("c"), Field]);
        assert_eq!(more.with_extensions(&["a"]).items(), [Sidebar, Groups, BackForward, FlexibleSpace, Privacy, Field, Home, FlexibleSpace, Share, NewTab, Overview, Extension("a")]);
        // Only asked for, it comes there too, and what goes before them still does.
        let mut asked = more.with_extensions(&["b"]);
        asked.set(Extension("d"), true, false);
        assert_eq!(asked.items()[4..8], [Privacy, Extension("b"), Extension("d"), Field]);
        asked.set(Privacy, false, false);
        asked.set(Privacy, true, false);
        assert_eq!(asked.items()[4..8], [Privacy, Extension("b"), Extension("d"), Field]);
    }

    #[test]
    fn an_extension_that_is_off_has_its_place_when_it_is_back() {
        let mut kept = Toolbar::standard(&separate()).with_extensions(&["a", "b"]);
        kept.insert(Extension("b"), kept.place(NewTab).unwrap());
        // "b" is turned off, and then the toolbar is changed.
        let shown = kept.with_extensions(&["a"]);
        let mut now = shown.clone();
        now.remove(now.place(Home).unwrap());
        let kept = kept.changed_to(&now, &["a"]);
        assert_eq!(kept.with_extensions(&["a"]), now);
        let back = kept.with_extensions(&["a", "b"]);
        assert_eq!(back.place(Extension("b")), Some(back.place(Share).unwrap() + 1));
        // One that was there and was taken out does not come back by itself.
        let mut without = now.clone();
        without.remove(without.place(Extension("a")).unwrap());
        assert!(!kept.changed_to(&without, &["a"]).has(Extension("a")));
        let mut bars = Toolbars::default();
        bars.keep(&separate(), kept);
        bars.forget_extension("b");
        assert!(!bars.get(&separate()).unwrap().has(Extension("b")) && bars.get(&separate()).unwrap().has(Extension("a")));
    }

    #[test]
    fn an_id_is_kept_once_and_no_other_words_are_one() {
        let (one, again) = (extension_id("abcdefgh").unwrap(), extension_id(&["abcd", "efgh"].concat()).unwrap());
        assert!(std::ptr::eq(one, again));
        for odd in ["", "a b", "../x", "é", &"a".repeat(65)] {
            assert_eq!(extension_id(odd), None, "{odd}");
        }
        let back: Toolbar = serde_json::from_str(r#"["field","extension:abcdefgh","extension:","extension:a/b"]"#).unwrap();
        assert_eq!(back.items(), [Field, Extension("abcdefgh")]);
    }

    #[test]
    fn downloads_come_first_among_the_buttons_at_the_end() {
        let bar = Toolbar::standard(&separate());
        assert_eq!(bar.items()[bar.downloads_place()], Share);
        let bar = Toolbar::standard(&compact());
        assert_eq!(bar.items()[bar.downloads_place()], Share);
        let ends = Toolbar::of([Sidebar, Field, Share, FlexibleSpace]);
        assert_eq!(ends.downloads_place(), ends.items().len());
    }

    #[test]
    fn a_kept_toolbar_reads_back_and_what_is_not_known_is_passed_over() {
        let mut bars = Toolbars::default();
        let mut bar = Toolbar::standard(&separate());
        bar.insert(Button(BarButton::Reload), 3);
        bar.insert(Space, 4);
        let work = Kind { profile: "work".into(), ..separate() };
        bars.keep(&separate(), bar.clone());
        bars.keep(&work, Toolbar::of([Field, Share]));
        let back: Toolbars = serde_json::from_str(&serde_json::to_string(&bars).unwrap()).unwrap();
        assert_eq!(back, bars);
        assert_eq!(back.get(&separate()), Some(&bar));
        assert_eq!(back.get(&compact()), None, "each kind has its own");
        assert_eq!(back.get(&Kind { private: true, ..work.clone() }), None);
        let read = |raw: &str| serde_json::from_str::<Toolbars>(raw).unwrap();
        let odd = read(r#"{"separate":["share","teapot",4,"share","sidebar","downloads"],"compact":"no"}"#);
        assert_eq!(odd.get(&separate()).unwrap().items(), [Sidebar, Field, Share], "whole again: its button first, its field there");
        assert_eq!(odd.get(&compact()), None);
        assert_eq!(read("7"), Toolbars::default());
        bars.forget_profile("work");
        assert!(bars.get(&work).is_none() && bars.get(&separate()).is_some());
    }

    #[test]
    fn a_switch_of_the_settings_goes_for_every_one_of_them() {
        let mut bars = Toolbars::default();
        bars.keep(&separate(), Toolbar::standard(&separate()));
        bars.keep(&compact(), Toolbar::standard(&compact()));
        bars.set(Home, false);
        assert!([separate(), compact()].iter().all(|kind| !bars.get(kind).unwrap().has(Home)));
        bars.set(Button(BarButton::Print), true);
        assert!([separate(), compact()].iter().all(|kind| bars.get(kind).unwrap().has(Button(BarButton::Print))));
    }
}
