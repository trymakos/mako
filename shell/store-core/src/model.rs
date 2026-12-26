//! An app, as every source tells of it.

use serde::{Deserialize, Serialize};

/// Where an app is got from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Store,
    Winget,
}

/// An app, by its source and its name there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AppId {
    pub source: Source,
    pub id: String,
}

impl AppId {
    pub fn store(id: &str) -> Self {
        Self { source: Source::Store, id: id.to_uppercase() }
    }

    pub fn winget(id: &str) -> Self {
        Self { source: Source::Winget, id: id.to_string() }
    }
}

impl From<AppId> for String {
    fn from(app: AppId) -> Self {
        let source = match app.source {
            Source::Store => "store",
            Source::Winget => "winget",
        };
        format!("{source}:{}", app.id)
    }
}

impl TryFrom<String> for AppId {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        match text.split_once(':') {
            Some(("store", id)) if !id.is_empty() => Ok(Self::store(id)),
            Some(("winget", id)) if !id.is_empty() => Ok(Self::winget(id)),
            _ => Err(format!("{text}: not an app")),
        }
    }
}

/// What an app costs. The words of a price are its source's own, in the user's money.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Price {
    #[default]
    Free,
    Costs(String),
    /// It has a price, which only its maker tells.
    Paid,
}

/// An app as a list has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct App {
    pub id: AppId,
    pub name: String,
    pub maker: String,
    /// What it is for, in the user's language (the Store's category).
    pub kind: String,
    /// Where its icon is, on the internet.
    pub logo: Option<String>,
    pub price: Price,
    /// Its packages' family names, which tell it among the apps of this PC.
    pub families: Vec<String>,
    /// The same app at the other source.
    pub also: Option<AppId>,
}

impl App {
    pub fn named(id: AppId, name: &str) -> Self {
        Self {
            id,
            name: name.to_string(),
            maker: String::new(),
            kind: String::new(),
            logo: None,
            price: Price::Free,
            families: Vec::new(),
            also: None,
        }
    }
}

/// The marks people gave an app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stars {
    /// From 1 to 5; 0 when there are none.
    pub average: f32,
    /// How many gave five, four, three, two and one.
    pub each: [u32; 5],
}

impl Stars {
    pub fn count(&self) -> u32 {
        self.each.iter().sum()
    }

    /// How much of all those marks each of the five is, from 0 to 1.
    pub fn shares(&self) -> [f32; 5] {
        let all = self.count().max(1) as f32;
        self.each.map(|one| one as f32 / all)
    }
}

/// What an app's page has besides the app itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Details {
    pub text: String,
    /// What its last version changed.
    pub notes: String,
    pub version: String,
    /// How old one has to be; 0 when it does not say.
    pub age: u32,
    /// Those words as the source has them ("Livre").
    pub age_said: String,
    pub shots: Vec<String>,
    pub stars: Stars,
    pub site: String,
    pub support: String,
    pub licence: String,
    pub trial: bool,
}

/// An app on this PC.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Here {
    pub version: String,
    /// The version there is to get, when it is not this one. Empty when only that is known.
    pub newer: Option<String>,
}

/// What is being done to an app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Work {
    /// Asked for, and nothing has come yet.
    Waiting,
    /// From 0 to 1.
    Coming(f32),
    /// All of it came, and it is being put in place.
    Placing,
    Leaving,
}
