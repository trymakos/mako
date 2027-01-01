//! The Start Page as Sonari lays it out by itself, which is Safari's: its sections, in what order,
//! which of them are shown, and which show all they have.

use serde::{Deserialize, Deserializer, Serialize};

use super::shows::{self, Shows};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartSection {
    Favorites,
    /// The pages visited most.
    Suggestions,
    Privacy,
    Reading,
    Closed,
}

impl StartSection {
    /// All of them, in Safari's order.
    pub const ALL: [Self; 5] = [Self::Favorites, Self::Suggestions, Self::Privacy, Self::Reading, Self::Closed];

    /// Whether it is there before anything was chosen: Safari 27.2 comes with its Suggestions off.
    const fn comes(self) -> bool {
        !matches!(self, Self::Suggestions)
    }

    fn named(name: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(name.to_string())).ok()
    }
}

/// What was changed of the sections; nothing said is as Safari comes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartSections {
    #[serde(deserialize_with = "known", skip_serializing_if = "Vec::is_empty")]
    order: Vec<StartSection>,
    #[serde(deserialize_with = "known", skip_serializing_if = "Vec::is_empty")]
    hidden: Vec<StartSection>,
    /// Those that do not show until they are asked for, and were.
    #[serde(deserialize_with = "known", skip_serializing_if = "Vec::is_empty")]
    shown: Vec<StartSection>,
    /// Those that show all they have, and not only their first rows.
    #[serde(deserialize_with = "known", skip_serializing_if = "Vec::is_empty")]
    whole: Vec<StartSection>,
    /// How large the favorites' icons are, and whether their names are under them.
    #[serde(deserialize_with = "shows::lenient", skip_serializing_if = "Shows::comes")]
    pub favorites: Shows,
}

/// The sections written in a file, each once; one a later Sonari has is passed over.
fn known<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<StartSection>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    let names: Vec<String> = serde_json::from_value(value).unwrap_or_default();
    let mut found = Vec::new();
    for section in names.iter().filter_map(|name| StartSection::named(name)) {
        if !found.contains(&section) {
            found.push(section);
        }
    }
    Ok(found)
}

/// Puts `section` in `list`, or takes it out.
fn set(list: &mut Vec<StartSection>, section: StartSection, on: bool) {
    list.retain(|s| *s != section);
    if on {
        list.push(section);
    }
}

impl StartSections {
    /// All of them as they follow each other, shown or not; those the user did not move come where
    /// Safari has them, after the one before them there.
    pub fn order(&self) -> Vec<StartSection> {
        let mut order = self.order.clone();
        for (n, section) in StartSection::ALL.into_iter().enumerate() {
            if !order.contains(&section) {
                let before = n.checked_sub(1).and_then(|b| order.iter().position(|s| *s == StartSection::ALL[b]));
                order.insert(before.map_or(0, |b| b + 1), section);
            }
        }
        order
    }

    pub fn shows(&self, section: StartSection) -> bool {
        if section.comes() { !self.hidden.contains(&section) } else { self.shown.contains(&section) }
    }

    pub fn show(&mut self, section: StartSection, on: bool) {
        if section.comes() {
            set(&mut self.hidden, section, !on);
        } else {
            set(&mut self.shown, section, on);
        }
    }

    pub fn is_whole(&self, section: StartSection) -> bool {
        self.whole.contains(&section)
    }

    /// Shows all that `section` has, or its first rows again.
    pub fn turn_whole(&mut self, section: StartSection) {
        let on = !self.is_whole(section);
        set(&mut self.whole, section, on);
    }

    /// Puts `section` in the `at`th place among them all. Returns whether that moved it.
    pub fn put(&mut self, section: StartSection, at: usize) -> bool {
        let before = self.order();
        let mut order = before.clone();
        order.retain(|s| *s != section);
        order.insert(at.min(order.len()), section);
        let moved = order != before;
        if moved {
            self.order = if order == StartSection::ALL { Vec::new() } else { order };
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::StartSection::*;
    use super::*;

    #[test]
    fn it_comes_as_safaris_and_is_changed_one_by_one() {
        let mut set = StartSections::default();
        assert_eq!(set.order(), StartSection::ALL);
        assert!(StartSection::ALL.into_iter().all(|s| set.shows(s) == (s != Suggestions) && !set.is_whole(s)));
        set.show(Suggestions, true);
        set.show(Suggestions, true);
        set.show(Privacy, false);
        set.show(Privacy, false);
        set.turn_whole(Favorites);
        assert!(set.shows(Suggestions) && !set.shows(Privacy) && set.is_whole(Favorites) && !set.is_whole(Closed));
        assert!(set.put(Closed, 0) && !set.put(Closed, 0), "once");
        assert_eq!(set.order(), [Closed, Favorites, Suggestions, Privacy, Reading]);
        assert!(set.put(Favorites, 99));
        assert_eq!(set.order(), [Closed, Suggestions, Privacy, Reading, Favorites]);
        let back: StartSections = serde_json::from_str(&serde_json::to_string(&set).unwrap()).unwrap();
        assert_eq!(back, set);
        set.show(Privacy, true);
        set.show(Suggestions, false);
        set.turn_whole(Favorites);
        set.put(Closed, 4);
        set.put(Favorites, 0);
        assert_eq!(set, StartSections::default(), "put back, nothing is written");
    }

    #[test]
    fn a_file_with_what_is_not_known_keeps_the_rest() {
        let read = |raw: &str| serde_json::from_str::<StartSections>(raw).unwrap();
        let set = read(r#"{"order":["reading","weather","reading","favorites"],"hidden":7,"whole":["closed"]}"#);
        // Each of the others comes after the one it follows in Safari.
        assert_eq!(set.order(), [Reading, Closed, Favorites, Suggestions, Privacy]);
        assert!(set.shows(Favorites) && set.is_whole(Closed));
    }
}
