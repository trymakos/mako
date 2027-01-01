//! What the user chose of what a widget shows, besides its looks: what it is called, how much of what
//! it lists and how, and the little each kind alone has to choose. What is not said is as it comes.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// How large the icons of what is listed are, or the letters of a note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Small,
    #[default]
    Medium,
    Large,
}

impl Step {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// How many times as large as they come.
    pub const fn icons(self) -> f32 {
        match self {
            Self::Small => 0.75,
            Self::Medium => 1.0,
            Self::Large => 1.375,
        }
    }

    pub const fn letters(self) -> f32 {
        match self {
            Self::Small => 0.86,
            Self::Medium => 1.0,
            Self::Large => 1.43,
        }
    }

    fn comes(&self) -> bool {
        *self == Self::Medium
    }
}

/// How many of what it lists a widget may be told to show.
pub const MOST: [u16; 7] = [3, 4, 6, 8, 12, 16, 24];

fn no(said: &bool) -> bool {
    !*said
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shows {
    /// What its heading says, in the user's words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "Step::comes")]
    pub icons: Step,
    /// Icons without the names under them.
    #[serde(skip_serializing_if = "no")]
    pub nameless: bool,
    /// In lines, what comes as icons.
    #[serde(skip_serializing_if = "no")]
    pub lines: bool,
    /// The first so many, and no more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most: Option<u16>,
    /// A clock without the day.
    #[serde(skip_serializing_if = "no")]
    pub dayless: bool,
    /// A clock of 24 hours or of 12, whatever Windows has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h24: Option<bool>,
    /// Weeks that begin on a Monday.
    #[serde(skip_serializing_if = "no")]
    pub monday: bool,
    /// The letters of a note, and whether they go in its middle.
    #[serde(skip_serializing_if = "Step::comes")]
    pub letters: Step,
    #[serde(skip_serializing_if = "no")]
    pub middle: bool,
    /// Without what is done.
    #[serde(skip_serializing_if = "no")]
    pub undone: bool,
    /// A picture seen whole, and not as much of it as fills its widget.
    #[serde(skip_serializing_if = "no")]
    pub whole: bool,
    /// The pictures of a folder in no order.
    #[serde(skip_serializing_if = "no")]
    pub shuffled: bool,
}

impl Shows {
    pub fn comes(&self) -> bool {
        *self == Self::default()
    }

    /// Of `count`, how many it shows.
    pub fn of(&self, count: usize) -> usize {
        self.most.map_or(count, |most| count.min(usize::from(most.max(1))))
    }
}

/// What is written of it, each by itself: one thing gone wrong, or a later Sonari's, does not take the
/// widget with it, nor the rest.
pub(super) fn lenient<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Shows, D::Error> {
    let Value::Object(said) = Value::deserialize(deserializer)? else {
        return Ok(Shows::default());
    };
    let mut kept = serde_json::Map::new();
    for (key, value) in said {
        let one = serde_json::Map::from_iter([(key.clone(), value.clone())]);
        if serde_json::from_value::<Shows>(Value::Object(one)).is_ok() {
            kept.insert(key, value);
        }
    }
    Ok(serde_json::from_value(Value::Object(kept)).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::super::{Kind, Place, StartBoard, Widget, WidgetKind};
    use super::*;
    use crate::calendar::date::Date;

    fn todos() -> Widget {
        Widget::new(1, WidgetKind::new(Kind::Todos, Date::new(2027, 1, 1)), Place::new(0, 0, 164, 164))
    }

    #[test]
    fn a_widget_nothing_was_chosen_of_is_written_as_it_always_was() {
        let written = serde_json::to_string(&todos()).unwrap();
        assert!(!written.contains("shows"), "{written}");
        let back: Widget = serde_json::from_str(&written).unwrap();
        assert!(back.shows.comes() && back == todos());
    }

    #[test]
    fn what_was_chosen_comes_back_and_only_that_is_written() {
        let mut widget = todos();
        widget.shows = Shows { name: "Casa".into(), undone: true, most: Some(6), ..Shows::default() };
        let written = serde_json::to_value(&widget).unwrap();
        assert_eq!(written["shows"], serde_json::json!({ "name": "Casa", "most": 6, "undone": true }));
        assert_eq!(serde_json::from_value::<Widget>(written).unwrap(), widget);
    }

    #[test]
    fn one_thing_gone_wrong_leaves_the_widget_and_the_rest() {
        let mut written = serde_json::to_value(todos()).unwrap();
        written["shows"] = serde_json::json!({ "icons": "giant", "nameless": true, "most": -4, "later": [1] });
        let board: StartBoard = serde_json::from_value(serde_json::json!({ "widgets": [written] })).unwrap();
        assert!(board.strange.is_empty());
        assert_eq!(board.widgets[0].shows, Shows { nameless: true, ..Shows::default() });
        let mut written = serde_json::to_value(todos()).unwrap();
        written["shows"] = serde_json::json!("no");
        assert!(serde_json::from_value::<Widget>(written).unwrap().shows.comes());
    }

    #[test]
    fn it_shows_as_many_as_it_was_told_and_never_none() {
        let of = |most: Option<u16>, count: usize| Shows { most, ..Shows::default() }.of(count);
        assert_eq!([of(None, 40), of(Some(6), 40), of(Some(6), 2), of(Some(0), 9)], [40, 6, 2, 1]);
    }
}
