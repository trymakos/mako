//! What a widget may be, each kind with its own options, its group in the gallery and the sizes it
//! comes in.

use serde::{Deserialize, Serialize};

use super::focus::Focus;
use super::habits::Habit;
use super::layout;
use super::units::Measure;
use crate::calendar::date::Date;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockFace {
    #[default]
    Digital,
    Hands,
}

/// A line of a to-do list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Todo {
    pub text: String,
    pub done: bool,
}

/// What a widget is, with its own options.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WidgetKind {
    Search,
    Favorites,
    /// A folder of Favorites, by its number.
    Folder {
        folder: u64,
    },
    Shortcut {
        url: String,
        #[serde(default)]
        name: String,
    },
    Frequent,
    Closed,
    Reading,
    /// The window's open tabs.
    Tabs,
    Downloads,
    /// What Sonari takes of the computer.
    Monitor,
    /// What Sonari kept from following the user.
    Privacy,
    Clock {
        #[serde(default)]
        face: ClockFace,
        #[serde(default)]
        seconds: bool,
    },
    /// The time in cities, by their names in English.
    World {
        #[serde(default)]
        cities: Vec<String>,
    },
    Date,
    Calendar,
    /// The days to one.
    Countdown {
        #[serde(default)]
        name: String,
        day: Date,
    },
    /// Of `seconds`; running, the moment it ends (in milliseconds since 1970), else what is left.
    Timer {
        seconds: u32,
        #[serde(default)]
        ends: Option<u64>,
        #[serde(default)]
        left: Option<u64>,
    },
    /// Running since a moment, with what it had gathered before, both in milliseconds.
    Stopwatch {
        #[serde(default)]
        since: Option<u64>,
        #[serde(default)]
        gathered: u64,
    },
    Note {
        #[serde(default)]
        text: String,
    },
    Todos {
        #[serde(default)]
        items: Vec<Todo>,
    },
    Photo {
        #[serde(default)]
        path: String,
    },
    /// The pictures of a folder, another each so many seconds.
    Slides {
        #[serde(default)]
        folder: String,
        every: u32,
    },
    /// The computer's processor and memory.
    Computer,
    /// What is playing.
    Media,
    /// The weather in a city; its place in tenths of a degree.
    Weather {
        #[serde(default)]
        city: String,
        #[serde(default)]
        latitude: i32,
        #[serde(default)]
        longitude: i32,
        #[serde(default)]
        fahrenheit: bool,
    },
    /// The pages last visited.
    History,
    /// How many pages were visited each day.
    Activity,
    /// The Tab Groups.
    Groups,
    /// The news of a site, by its feed's address.
    Feed {
        #[serde(default)]
        address: String,
    },
    /// When the sun rises and sets over a city; its place in tenths of a degree.
    Sun {
        #[serde(default)]
        city: String,
        #[serde(default)]
        latitude: i32,
        #[serde(default)]
        longitude: i32,
    },
    Moon,
    /// How much of the year is gone.
    Year,
    /// Work and rest by turns.
    Focus {
        #[serde(default)]
        focus: Focus,
    },
    Habits {
        #[serde(default)]
        habits: Vec<Habit>,
    },
    Calculator {
        #[serde(default)]
        asked: String,
    },
    /// An amount of a unit told in another, each by its sign.
    Convert {
        #[serde(default)]
        amount: String,
        #[serde(default)]
        from: String,
        #[serde(default)]
        to: String,
    },
    /// An amount of money told in another, each by its three letters.
    Currency {
        #[serde(default)]
        amount: String,
        #[serde(default)]
        from: String,
        #[serde(default)]
        to: String,
    },
    /// A text as a code for a phone to read.
    Qr {
        #[serde(default)]
        text: String,
    },
    Battery,
    /// The room on the computer's drives.
    Storage,
}

/// The kinds, without their options: what the gallery lists and a size is known for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Search,
    Favorites,
    Folder,
    Shortcut,
    Frequent,
    Closed,
    Reading,
    Tabs,
    Downloads,
    Monitor,
    Privacy,
    Clock,
    World,
    Date,
    Calendar,
    Countdown,
    Timer,
    Stopwatch,
    Note,
    Todos,
    Photo,
    Slides,
    Computer,
    Media,
    Weather,
    History,
    Activity,
    Groups,
    Feed,
    Sun,
    Moon,
    Year,
    Focus,
    Habits,
    Calculator,
    Convert,
    Currency,
    Qr,
    Battery,
    Storage,
}

/// The gallery's groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Browsing,
    Time,
    Writing,
    Pictures,
    Tools,
    Computer,
}

impl Group {
    pub const ALL: [Self; 6] = [Self::Browsing, Self::Time, Self::Writing, Self::Tools, Self::Pictures, Self::Computer];
}

/// A widget's ready-made sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    S,
    M,
    L,
    XL,
}

impl Size {
    pub const ALL: [Self; 4] = [Self::S, Self::M, Self::L, Self::XL];
}

/// A square of the ready-made sizes, and so many of them with the gaps between.
pub(super) const ONE: i32 = 164;
pub(super) const TWO: i32 = ONE * 2 + layout::GAP;
pub(super) const THREE: i32 = ONE * 3 + layout::GAP * 2;
pub(super) const FOUR: i32 = ONE * 4 + layout::GAP * 3;
/// As wide as a column of them.
pub(super) const COLUMN: i32 = 796;
/// What lists all it has can be as tall as that.
pub(super) const TALLEST: i32 = 6000;

impl Kind {
    pub const ALL: [Self; 40] = [
        Self::Search,
        Self::Favorites,
        Self::Folder,
        Self::Shortcut,
        Self::Frequent,
        Self::Closed,
        Self::Reading,
        Self::Tabs,
        Self::Downloads,
        Self::Privacy,
        Self::History,
        Self::Activity,
        Self::Groups,
        Self::Feed,
        Self::Clock,
        Self::World,
        Self::Date,
        Self::Calendar,
        Self::Countdown,
        Self::Timer,
        Self::Stopwatch,
        Self::Weather,
        Self::Sun,
        Self::Moon,
        Self::Year,
        Self::Focus,
        Self::Note,
        Self::Todos,
        Self::Habits,
        Self::Calculator,
        Self::Convert,
        Self::Currency,
        Self::Qr,
        Self::Photo,
        Self::Slides,
        Self::Monitor,
        Self::Computer,
        Self::Battery,
        Self::Storage,
        Self::Media,
    ];

    pub const fn group(self) -> Group {
        match self {
            Self::Search
            | Self::Favorites
            | Self::Folder
            | Self::Shortcut
            | Self::Frequent
            | Self::Closed
            | Self::Reading
            | Self::Tabs
            | Self::Downloads
            | Self::Privacy
            | Self::History
            | Self::Activity
            | Self::Groups
            | Self::Feed => Group::Browsing,
            Self::Clock
            | Self::World
            | Self::Date
            | Self::Calendar
            | Self::Countdown
            | Self::Timer
            | Self::Stopwatch
            | Self::Weather
            | Self::Sun
            | Self::Moon
            | Self::Year
            | Self::Focus => Group::Time,
            Self::Note | Self::Todos | Self::Habits => Group::Writing,
            Self::Calculator | Self::Convert | Self::Currency | Self::Qr => Group::Tools,
            Self::Photo | Self::Slides => Group::Pictures,
            Self::Monitor | Self::Computer | Self::Media | Self::Battery | Self::Storage => Group::Computer,
        }
    }

    /// Whether a page has at most one: two would say the same.
    pub const fn only_once(self) -> bool {
        matches!(
            self,
            Self::Search
                | Self::Favorites
                | Self::Frequent
                | Self::Closed
                | Self::Reading
                | Self::Tabs
                | Self::Downloads
                | Self::Monitor
                | Self::Privacy
                | Self::Computer
                | Self::Media
                | Self::History
                | Self::Activity
                | Self::Groups
                | Self::Moon
                | Self::Year
                | Self::Battery
                | Self::Storage
        )
    }

    /// Whether it lists as much as there is, and so may be as tall as that.
    pub const fn grows(self) -> bool {
        matches!(self, Self::Favorites | Self::Folder | Self::Frequent | Self::Closed | Self::Reading | Self::Tabs | Self::Downloads | Self::Privacy | Self::History | Self::Groups | Self::Feed)
    }

    /// Whether what it lists comes as icons with their names, and so can be lines too.
    pub const fn has_icons(self) -> bool {
        matches!(self, Self::Favorites | Self::Folder | Self::Frequent)
    }

    /// Whether it can be told to show only the first of what it lists.
    pub const fn has_most(self) -> bool {
        self.grows() && !matches!(self, Self::Privacy)
    }

    /// Whether the words of its heading can be the user's own.
    pub const fn has_name(self) -> bool {
        self.has_title() && !matches!(self, Self::Monitor | Self::Privacy | Self::Countdown | Self::Activity | Self::Storage | Self::Computer | Self::Media)
    }

    /// Whether its lines are the user's to put in order on it.
    pub const fn has_order(self) -> bool {
        matches!(self, Self::Todos | Self::Habits | Self::World | Self::Reading)
    }

    /// Whether there is a heading over it, to show or not.
    pub const fn has_title(self) -> bool {
        !matches!(
            self,
            Self::Search
                | Self::Shortcut
                | Self::Clock
                | Self::Date
                | Self::Calendar
                | Self::Photo
                | Self::Slides
                | Self::Sun
                | Self::Moon
                | Self::Year
                | Self::Focus
                | Self::Calculator
                | Self::Convert
                | Self::Currency
                | Self::Qr
                | Self::Battery
        )
    }

    pub const fn size(self, size: Size) -> (i32, i32) {
        match self {
            Self::Search => match size {
                Size::S => (TWO, 46),
                Size::M => (THREE, 46),
                Size::L => (600, 46),
                Size::XL => (COLUMN, 54),
            },
            Self::Monitor => match size {
                Size::S => (TWO, 80),
                Size::M => (THREE, 80),
                Size::L => (FOUR, 80),
                Size::XL => (COLUMN, 80),
            },
            Self::Shortcut => match size {
                Size::S => (98, 98),
                Size::M => (130, 130),
                Size::L => (ONE, ONE),
                Size::XL => (TWO, ONE),
            },
            Self::Favorites | Self::Folder | Self::Frequent => match size {
                Size::S => (TWO, ONE),
                Size::M => (THREE, ONE),
                Size::L => (FOUR, TWO),
                Size::XL => (COLUMN, TWO),
            },
            _ => match size {
                Size::S => (ONE, ONE),
                Size::M => (TWO, ONE),
                Size::L => (TWO, TWO),
                Size::XL => (FOUR, TWO),
            },
        }
    }

    /// The least it can be made.
    pub const fn least(self) -> (i32, i32) {
        match self {
            Self::Search => (220, 40),
            Self::Monitor => (300, 76),
            Self::Shortcut => (84, 84),
            Self::Favorites | Self::Frequent | Self::Folder => (128, 128),
            Self::Closed | Self::Reading | Self::Tabs | Self::Downloads | Self::History | Self::Groups | Self::Feed => (160, 100),
            Self::Calendar | Self::Sun | Self::Moon | Self::Focus | Self::Convert | Self::Currency | Self::Qr => (132, 132),
            Self::Activity => (148, 132),
            Self::Photo | Self::Slides => (80, 80),
            _ => (120, 90),
        }
    }

    /// The most it can be made.
    pub const fn most(self) -> (i32, i32) {
        match self {
            Self::Search => (1200, 72),
            Self::Monitor => (1200, 140),
            Self::Shortcut => (TWO, TWO),
            _ if self.grows() => (1600, TALLEST),
            _ => (1600, 1200),
        }
    }

    /// The size a new one has.
    pub const fn first_size(self) -> Size {
        match self {
            Self::Search | Self::Monitor | Self::Photo | Self::Slides => Size::L,
            Self::Favorites
            | Self::Folder
            | Self::Frequent
            | Self::Closed
            | Self::Reading
            | Self::Tabs
            | Self::Downloads
            | Self::Privacy
            | Self::World
            | Self::Todos
            | Self::Weather
            | Self::Media
            | Self::Computer
            | Self::History
            | Self::Activity
            | Self::Groups
            | Self::Feed
            | Self::Habits
            | Self::Convert
            | Self::Currency
            | Self::Storage => Size::M,
            Self::Calculator => Size::L,
            _ => Size::S,
        }
    }
}

/// Puts the `from`th of `list` in the `to`th place. Whether that moved it.
fn put<T>(list: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from >= list.len() || to >= list.len() || from == to {
        return false;
    }
    let one = list.remove(from);
    list.insert(to, one);
    true
}

impl WidgetKind {
    /// Puts the `from`th line that is its own in the `to`th place. Whether that moved it.
    pub fn put_line(&mut self, from: usize, to: usize) -> bool {
        match self {
            Self::Todos { items } => put(items, from, to),
            Self::Habits { habits } => put(habits, from, to),
            Self::World { cities } => put(cities, from, to),
            _ => false,
        }
    }

    pub const fn kind(&self) -> Kind {
        match self {
            Self::Search => Kind::Search,
            Self::Favorites => Kind::Favorites,
            Self::Folder { .. } => Kind::Folder,
            Self::Shortcut { .. } => Kind::Shortcut,
            Self::Frequent => Kind::Frequent,
            Self::Closed => Kind::Closed,
            Self::Reading => Kind::Reading,
            Self::Tabs => Kind::Tabs,
            Self::Downloads => Kind::Downloads,
            Self::Monitor => Kind::Monitor,
            Self::Privacy => Kind::Privacy,
            Self::Clock { .. } => Kind::Clock,
            Self::World { .. } => Kind::World,
            Self::Date => Kind::Date,
            Self::Calendar => Kind::Calendar,
            Self::Countdown { .. } => Kind::Countdown,
            Self::Timer { .. } => Kind::Timer,
            Self::Stopwatch { .. } => Kind::Stopwatch,
            Self::Note { .. } => Kind::Note,
            Self::Todos { .. } => Kind::Todos,
            Self::Photo { .. } => Kind::Photo,
            Self::Slides { .. } => Kind::Slides,
            Self::Computer => Kind::Computer,
            Self::Media => Kind::Media,
            Self::Weather { .. } => Kind::Weather,
            Self::History => Kind::History,
            Self::Activity => Kind::Activity,
            Self::Groups => Kind::Groups,
            Self::Feed { .. } => Kind::Feed,
            Self::Sun { .. } => Kind::Sun,
            Self::Moon => Kind::Moon,
            Self::Year => Kind::Year,
            Self::Focus { .. } => Kind::Focus,
            Self::Habits { .. } => Kind::Habits,
            Self::Calculator { .. } => Kind::Calculator,
            Self::Convert { .. } => Kind::Convert,
            Self::Currency { .. } => Kind::Currency,
            Self::Qr { .. } => Kind::Qr,
            Self::Battery => Kind::Battery,
            Self::Storage => Kind::Storage,
        }
    }

    /// A new one of `kind`; a countdown is to the next New Year's Day after `today`.
    pub fn new(kind: Kind, today: Date) -> Self {
        match kind {
            Kind::Search => Self::Search,
            Kind::Favorites => Self::Favorites,
            Kind::Folder => Self::Folder { folder: 0 },
            Kind::Shortcut => Self::Shortcut { url: String::new(), name: String::new() },
            Kind::Frequent => Self::Frequent,
            Kind::Closed => Self::Closed,
            Kind::Reading => Self::Reading,
            Kind::Tabs => Self::Tabs,
            Kind::Downloads => Self::Downloads,
            Kind::Monitor => Self::Monitor,
            Kind::Privacy => Self::Privacy,
            Kind::Clock => Self::Clock { face: ClockFace::Digital, seconds: false },
            Kind::World => Self::World { cities: Vec::new() },
            Kind::Date => Self::Date,
            Kind::Calendar => Self::Calendar,
            Kind::Countdown => Self::Countdown { name: String::new(), day: Date::new(today.year + 1, 1, 1) },
            Kind::Timer => Self::Timer { seconds: 300, ends: None, left: None },
            Kind::Stopwatch => Self::Stopwatch { since: None, gathered: 0 },
            Kind::Note => Self::Note { text: String::new() },
            Kind::Todos => Self::Todos { items: Vec::new() },
            Kind::Photo => Self::Photo { path: String::new() },
            Kind::Slides => Self::Slides { folder: String::new(), every: 60 },
            Kind::Computer => Self::Computer,
            Kind::Media => Self::Media,
            Kind::Weather => Self::Weather { city: String::new(), latitude: 0, longitude: 0, fahrenheit: false },
            Kind::History => Self::History,
            Kind::Activity => Self::Activity,
            Kind::Groups => Self::Groups,
            Kind::Feed => Self::Feed { address: String::new() },
            Kind::Sun => Self::Sun { city: String::new(), latitude: 0, longitude: 0 },
            Kind::Moon => Self::Moon,
            Kind::Year => Self::Year,
            Kind::Focus => Self::Focus { focus: Focus::default() },
            Kind::Habits => Self::Habits { habits: Vec::new() },
            Kind::Calculator => Self::Calculator { asked: String::new() },
            Kind::Convert => {
                let (from, to) = Measure::default().first();
                Self::Convert { amount: "1".into(), from: from.into(), to: to.into() }
            }
            Kind::Currency => Self::Currency { amount: "1".into(), from: "USD".into(), to: "EUR".into() },
            Kind::Qr => Self::Qr { text: String::new() },
            Kind::Battery => Self::Battery,
            Kind::Storage => Self::Storage,
        }
    }
}
