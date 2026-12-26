//! The window's own icons: thin lines, drawn by us, each made once for every size it is shown in.

use std::collections::HashMap;

use mako_ui::line_icons::Shape::{self, Circle, Dot, Path, Rect};
use mako_ui::line_icons::mask;

use super::layout::Tab;
use super::permissions::Kind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Sign {
    Info,
    Details,
    Open,
    People,
    Person,
    Lock,
    Unseen,
    Tick,
    Cross,
    Plus,
    More,
    Warning,
    /// What opens a list of choices.
    Choices,
    /// Between a folder and the one inside it.
    Inside,
}

impl Sign {
    pub(super) fn of_tab(tab: Tab) -> Self {
        match tab {
            Tab::General => Self::Info,
            Tab::Details => Self::Details,
            Tab::Programs => Self::Open,
            Tab::Access => Self::People,
        }
    }

    pub(super) fn of_person(kind: Kind) -> Self {
        match kind {
            Kind::Me | Kind::Person => Self::Person,
            Kind::Group | Kind::Everyone => Self::People,
        }
    }

    fn shapes(self) -> &'static [Shape] {
        match self {
            Self::Info => &[Circle(12.0, 12.0, 8.8), Path("M12 11.4V16.2"), Dot(12.0, 8.0, 1.05)],
            Self::Details => &[
                Path("M3.8 7H12.6M19.4 7H20.2M3.8 17H8.2M15 17H20.2M3.8 12H20.2"),
                Circle(16.0, 7.0, 2.2),
                Circle(11.6, 17.0, 2.2),
            ],
            Self::Open => &[Rect(3.8, 3.8, 16.4, 16.4, 5.0), Path("M9 15L15 9M10 9H15V14")],
            Self::People => &[
                Circle(9.4, 8.4, 3.4),
                Path("M3.2 19.2A6.4 6.4 0 0 1 15.6 19.2"),
                Path("M15.8 5.2A3.3 3.3 0 0 1 15.8 11.6"),
                Path("M17.8 14.3A6 6 0 0 1 20.8 19.2"),
            ],
            Self::Person => &[Circle(12.0, 8.3, 3.6), Path("M4.9 19.6A7.3 7.3 0 0 1 19.1 19.6")],
            Self::Lock => &[Rect(5.4, 10.6, 13.2, 9.2, 2.8), Path("M8.4 10.6V8A3.6 3.6 0 0 1 15.6 8V10.6")],
            Self::Unseen => &[
                Path("M3.4 12A10.6 10.6 0 0 1 20.6 12A10.6 10.6 0 0 1 3.4 12Z"),
                Circle(12.0, 12.0, 2.4),
                Path("M5 19.4L19 4.6"),
            ],
            Self::Tick => &[Path("M5 12.6L9.8 17.4L19.2 7")],
            Self::Cross => &[Path("M6.6 6.6L17.4 17.4M17.4 6.6L6.6 17.4")],
            Self::Plus => &[Path("M12 4.8V19.2M4.8 12H19.2")],
            Self::More => &[Dot(5.6, 12.0, 1.7), Dot(12.0, 12.0, 1.7), Dot(18.4, 12.0, 1.7)],
            Self::Warning => &[Path("M12 5V13.4"), Dot(12.0, 18.2, 1.3)],
            Self::Choices => &[Path("M7.4 9.4L12 4.8L16.6 9.4M7.4 14.6L12 19.2L16.6 14.6")],
            Self::Inside => &[Path("M9 5.4L15.6 12L9 18.6")],
        }
    }
}

#[derive(Default)]
pub(super) struct Signs(HashMap<(Sign, u32), Vec<u8>>);

impl Signs {
    /// The mask of `sign`, `side` pixels large.
    pub(super) fn get(&mut self, sign: Sign, side: u32) -> &[u8] {
        self.0.entry((sign, side)).or_insert_with(|| mask(sign.shapes(), side))
    }
}
