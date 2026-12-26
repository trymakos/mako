//! What the pages have, read from `data/shelves.json`: which apps, stories and lists, and in what
//! order. Texts are named there, never written: they are in Mako's languages.

use std::collections::HashMap;

use serde::Deserialize;

use crate::model::AppId;

/// The categories of the Store's apps, by the names it is asked with. A page's texts have a name
/// for each, in this order.
pub const APP_CATEGORIES: [&str; 24] = [
    "Books & reference", "Business", "Developer tools", "Education", "Entertainment", "Food & dining",
    "Health & fitness", "Kids & family", "Lifestyle", "Medical", "Multimedia design", "Music",
    "Navigation & maps", "News & weather", "Personal Finance", "Personalization", "Photo & video",
    "Productivity", "Security", "Shopping", "Social", "Sports", "Travel", "Utilities & tools",
];

/// And of its games. The first is of them all.
pub const GAME_GENRES: [&str; 10] = [
    "", "Action & adventure", "Racing & flying", "Card & board", "Puzzle & trivia", "Simulation", "Strategy",
    "Sports", "Role playing", "Platformer",
];

/// One of the Store's own lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Chart {
    TopFree,
    TopPaid,
    TopGrossing,
    /// This one and the next are of apps alone.
    NewAndTrending,
    MostPopular,
}

impl Chart {
    /// Its name when the Store is asked for it.
    pub const fn asked(self) -> &'static str {
        match self {
            Self::TopFree => "top-free",
            Self::TopPaid => "top-paid",
            Self::NewAndTrending => "new-and-trending",
            Self::MostPopular => "most-popular",
            Self::TopGrossing => "top-grossing",
        }
    }
}

/// A list of the Store's: of apps or of games, of all of them or of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChartKey {
    pub chart: Chart,
    pub games: bool,
    /// Its place in [`APP_CATEGORIES`] or [`GAME_GENRES`].
    pub of: Option<usize>,
}

impl ChartKey {
    /// The kind it is asked with, when it is not of all.
    pub fn kind(&self) -> Option<&'static str> {
        let names: &[&'static str] = if self.games { &GAME_GENRES } else { &APP_CATEGORIES };
        self.of.and_then(|at| names.get(at).copied()).filter(|name| !name.is_empty())
    }
}

/// Where the apps of a shelf come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum List {
    /// Chosen by Mako.
    Of(Vec<AppId>),
    Live(ChartKey),
}

/// The pages of the sidebar that have shelves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageKind {
    Discover,
    Free,
    Create,
    Work,
    Play,
    Develop,
    Categories,
}

/// A piece of a page. `title` is the name of a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// The picture that begins a page, from the window's top.
    Hero,
    /// The kinds of games, as pills.
    Genres,
    /// Stories as wide as the page.
    Banners(Vec<String>),
    /// Stories on cards with a round picture.
    Stories(Vec<String>),
    Features { title: Option<String>, of: Vec<String> },
    /// The first apps of a list, each with its own picture from its page.
    Shown { list: List },
    Shelf { title: String, list: List, rows: usize, ranked: bool },
    Categories,
}

/// An app with a picture of ours and three lines over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feature {
    pub app: AppId,
    /// The picture's file. Without one, a picture of the app's page.
    pub art: Option<String>,
}

/// A page of text about a few apps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Story {
    /// Each with the name of its title.
    pub sections: Vec<(String, Vec<AppId>)>,
}

#[derive(Clone, Debug)]
pub struct Shelves {
    pub pages: HashMap<PageKind, Vec<Block>>,
    pub features: HashMap<String, Feature>,
    pub stories: HashMap<String, Story>,
}

#[derive(Deserialize)]
struct File {
    apps: HashMap<String, AppId>,
    features: HashMap<String, RawFeature>,
    stories: HashMap<String, Vec<(String, Vec<String>)>>,
    pages: HashMap<PageKind, Vec<RawBlock>>,
}

#[derive(Deserialize)]
struct RawFeature {
    app: String,
    art: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawBlock {
    Hero,
    Genres,
    Categories,
    Banners(Vec<String>),
    Stories(Vec<String>),
    Features { title: Option<String>, of: Vec<String> },
    Shown(RawList),
    Shelf { title: String, rows: usize, #[serde(default)] ranked: bool, list: RawList },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawList {
    Of(Vec<String>),
    Live { chart: Chart, #[serde(default)] games: bool, of: Option<String> },
}

impl Shelves {
    /// Those that Mako comes with.
    pub fn read() -> Self {
        Self::from(include_str!("../data/shelves.json")).unwrap_or_else(|why| {
            debug_assert!(false, "{why}");
            Self { pages: HashMap::new(), features: HashMap::new(), stories: HashMap::new() }
        })
    }

    fn from(text: &str) -> Result<Self, String> {
        let file: File = serde_json::from_str(text).map_err(|why| why.to_string())?;
        let app = |name: &String| file.apps.get(name).cloned().ok_or_else(|| format!("{name}: no such app"));
        let apps = |names: &[String]| names.iter().map(app).collect::<Result<Vec<_>, _>>();
        let list = |raw: &RawList| {
            Ok::<_, String>(match raw {
                RawList::Of(names) => List::Of(apps(names)?),
                RawList::Live { chart, games, of } => {
                    let names: &[&str] = if *games { &GAME_GENRES } else { &APP_CATEGORIES };
                    let of = of
                        .as_ref()
                        .map(|of| names.iter().position(|name| name == of).ok_or_else(|| format!("{of}: no such kind")))
                        .transpose()?;
                    List::Live(ChartKey { chart: *chart, games: *games, of })
                }
            })
        };
        let features = file
            .features
            .iter()
            .map(|(name, raw)| Ok((name.clone(), Feature { app: app(&raw.app)?, art: raw.art.clone() })))
            .collect::<Result<HashMap<_, _>, String>>()?;
        let stories = file
            .stories
            .iter()
            .map(|(name, raw)| {
                let sections = raw.iter().map(|(title, names)| Ok((title.clone(), apps(names)?)));
                Ok((name.clone(), Story { sections: sections.collect::<Result<_, String>>()? }))
            })
            .collect::<Result<HashMap<_, _>, String>>()?;
        let known = |names: &[String], there: &dyn Fn(&String) -> bool| match names.iter().find(|name| !there(name)) {
            Some(name) => Err(format!("{name}: nothing by that name")),
            None => Ok(names.to_vec()),
        };
        let mut pages = HashMap::new();
        for (kind, raw) in &file.pages {
            let mut blocks = Vec::with_capacity(raw.len());
            for block in raw {
                blocks.push(match block {
                    RawBlock::Hero => Block::Hero,
                    RawBlock::Genres => Block::Genres,
                    RawBlock::Categories => Block::Categories,
                    RawBlock::Banners(of) => Block::Banners(known(of, &|name| stories.contains_key(name))?),
                    RawBlock::Stories(of) => Block::Stories(known(of, &|name| stories.contains_key(name))?),
                    RawBlock::Features { title, of } => {
                        Block::Features { title: title.clone(), of: known(of, &|name| features.contains_key(name))? }
                    }
                    RawBlock::Shown(raw) => Block::Shown { list: list(raw)? },
                    RawBlock::Shelf { title, rows, ranked, list: raw } => {
                        Block::Shelf { title: title.clone(), list: list(raw)?, rows: *rows, ranked: *ranked }
                    }
                });
            }
            pages.insert(*kind, blocks);
        }
        Ok(Self { pages, features, stories })
    }

    /// Every app that a page or a story names, each once.
    pub fn apps(&self) -> Vec<AppId> {
        let listed = self.pages.values().flatten().filter_map(|block| match block {
            Block::Shelf { list: List::Of(apps), .. } | Block::Shown { list: List::Of(apps) } => Some(apps.as_slice()),
            _ => None,
        });
        let told = self.stories.values().flat_map(|story| story.sections.iter().map(|(_, apps)| apps.as_slice()));
        let mut all: Vec<AppId> = listed.chain(told).flatten().cloned().collect();
        all.extend(self.features.values().map(|feature| feature.app.clone()));
        all.sort();
        all.dedup();
        all
    }

    /// The names of all the texts it wants, for the test that they are there.
    pub fn texts(&self) -> Vec<String> {
        let mut all = Vec::new();
        for block in self.pages.values().flatten() {
            match block {
                Block::Shelf { title, .. } | Block::Features { title: Some(title), .. } => all.push(title.clone()),
                _ => {}
            }
        }
        all.extend(self.features.keys().map(|name| format!("feature_{name}")));
        for (name, story) in &self.stories {
            all.push(format!("story_{name}"));
            all.extend(story.sections.iter().map(|(title, _)| title.clone()));
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_mako_comes_with_can_be_read() {
        let shelves = Shelves::from(include_str!("../data/shelves.json")).expect("shelves");
        for kind in [PageKind::Discover, PageKind::Free, PageKind::Create, PageKind::Work, PageKind::Play, PageKind::Develop, PageKind::Categories] {
            assert!(!shelves.pages[&kind].is_empty(), "{kind:?}");
        }
        assert!(shelves.apps().len() > 50);
    }

    #[test]
    fn a_name_that_leads_nowhere_is_told() {
        let file = |apps: &str, page: &str| {
            Shelves::from(&format!(r#"{{"apps":{apps},"features":{{}},"stories":{{}},"pages":{{"work":[{page}]}}}}"#))
        };
        let shelf = |list: &str| format!(r#"{{"shelf":{{"title":"t","rows":2,"list":{list}}}}}"#);
        assert!(file(r#"{"a":"store:1"}"#, &shelf(r#"["a"]"#)).is_ok());
        assert!(file("{}", &shelf(r#"["a"]"#)).is_err());
        assert!(file(r#"{"a":"elsewhere:1"}"#, &shelf(r#"["a"]"#)).is_err());
        assert!(file("{}", &shelf(r#"{"chart":"top-free","of":"Music"}"#)).is_ok());
        assert!(file("{}", &shelf(r#"{"chart":"top-free","of":"Muzak"}"#)).is_err());
        assert!(file("{}", r#"{"banners":["nothing"]}"#).is_err());
    }
}
