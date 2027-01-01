//! What a page is printed with: the choices of the print sheet, which pages and sheets come of them,
//! and what is remembered for the next time.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// The most copies, and the least and the most a page is scaled to, in hundredths.
pub const MOST_COPIES: u16 = 999;
pub const SCALES: (u16, u16) = (10, 200);
/// How many pages may go on each side of a sheet.
pub const PER_SHEET: [u8; 6] = [1, 2, 4, 6, 9, 16];
/// What is left empty around the page, in inches: printers do not reach the edge of the paper.
pub const MARGIN: f64 = 0.4;

/// A size of paper, upright, in tenths of a millimetre, as Windows has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Paper {
    pub width: u16,
    pub height: u16,
}

impl Paper {
    pub const A4: Self = Self { width: 2100, height: 2970 };
    pub const LETTER: Self = Self { width: 2159, height: 2794 };
    pub const LEGAL: Self = Self { width: 2159, height: 3556 };
    pub const TABLOID: Self = Self { width: 2794, height: 4318 };

    /// One of the A series, from A3 to A6.
    pub const fn a(number: u8) -> Self {
        match number {
            3 => Self { width: 2970, height: 4200 },
            5 => Self { width: 1480, height: 2100 },
            6 => Self { width: 1050, height: 1480 },
            _ => Self::A4,
        }
    }

    /// Whether they are the same paper: drivers round its sides each in their way.
    pub fn is(self, other: Self) -> bool {
        self.width.abs_diff(other.width) <= 15 && self.height.abs_diff(other.height) <= 15
    }

    /// Its sides in inches, as the engine wants them.
    pub fn inches(self) -> (f64, f64) {
        (f64::from(self.width) / 254.0, f64::from(self.height) / 254.0)
    }

    /// Whether a page can be put on it at all.
    pub fn is_usable(self) -> bool {
        let (width, height) = self.inches();
        width > MARGIN * 2.0 + 0.5 && height > MARGIN * 2.0 + 0.5
    }
}

/// On which sides of the paper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sides {
    #[default]
    One,
    /// Both, turned as the pages of a book, or as those of a notepad.
    Book,
    Notepad,
}

impl Sides {
    pub const ALL: [Self; 3] = [Self::One, Self::Book, Self::Notepad];
}

/// Which of the sheets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    #[default]
    All,
    Odd,
    Even,
}

impl Which {
    pub const ALL: [Self; 3] = [Self::All, Self::Odd, Self::Even];
}

/// What is chosen about the paper and how the page goes on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    pub copies: u16,
    pub colour: bool,
    pub sides: Sides,
    /// None is what the printer comes with, or the paper of the country.
    pub paper: Option<Paper>,
    pub landscape: bool,
    /// In hundredths.
    pub scale: u16,
    pub per_sheet: u8,
    pub collate: bool,
    pub which: Which,
}

impl Default for Choices {
    fn default() -> Self {
        Self { copies: 1, colour: true, sides: Sides::One, paper: None, landscape: false, scale: 100, per_sheet: 1, collate: true, which: Which::All }
    }
}

impl Choices {
    /// What a file says, within what there is.
    pub fn sound(mut self) -> Self {
        self.copies = self.copies.clamp(1, MOST_COPIES);
        self.scale = self.scale.clamp(SCALES.0, SCALES.1);
        if !PER_SHEET.contains(&self.per_sheet) {
            self.per_sheet = 1;
        }
        self.paper = self.paper.filter(|paper| paper.is_usable());
        self
    }
}

/// What is remembered of it. As on a Mac, the printer and what of the page is printed are; the rest
/// starts as usual every time, and comes back with one choice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Printing {
    /// The printer used last; empty is Windows' own choice.
    pub printer: String,
    pub backgrounds: bool,
    pub headers: bool,
    /// The choices of the last time.
    pub last: Option<Choices>,
}

impl Default for Printing {
    fn default() -> Self {
        Self { printer: String::new(), backgrounds: false, headers: true, last: None }
    }
}

/// Which pages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Pages {
    #[default]
    All,
    /// From one to another, both counted from 1; None is a field with nothing in it.
    Range(Option<u32>, Option<u32>),
    /// Those marked in the preview.
    Marked(BTreeSet<u32>),
}

impl Pages {
    /// Whether page `n`, counted from 1, of `count` goes on paper.
    pub fn has(&self, n: u32, count: u32) -> bool {
        match self {
            Self::All => true,
            Self::Range(from, to) => {
                // Written the other way round it is the same pages.
                let (from, to) = (from.unwrap_or(1), to.unwrap_or(count));
                (from.min(to)..=from.max(to)).contains(&n)
            }
            Self::Marked(pages) => pages.contains(&n),
        }
    }

    /// All but one page, or that one again: a click on it in the preview.
    pub fn turn(&mut self, n: u32, count: u32) {
        let mut pages: BTreeSet<u32> = (1..=count).filter(|page| self.has(*page, count)).collect();
        if !pages.remove(&n) {
            pages.insert(n);
        }
        *self = Self::Marked(pages);
    }
}

/// The pages that go on each side of paper, in order.
pub fn sheets(pages: &Pages, count: u32, per_sheet: u8, which: Which) -> Vec<Vec<u32>> {
    let chosen: Vec<u32> = (1..=count).filter(|n| pages.has(*n, count)).collect();
    chosen
        .chunks(usize::from(per_sheet.max(1)))
        .enumerate()
        .filter(|(n, _)| match which {
            Which::All => true,
            Which::Odd => n % 2 == 0,
            Which::Even => n % 2 == 1,
        })
        .map(|(_, side)| side.to_vec())
        .collect()
}

/// `pages`, in order, as the engine is told of them ("1-3,5"). Empty when they are all of `count`.
pub fn ranges(pages: &[u32], count: u32) -> String {
    if pages.len() == count as usize {
        return String::new();
    }
    let mut out = String::new();
    let mut left = pages.iter().copied().peekable();
    while let Some(from) = left.next() {
        let mut to = from;
        while let Some(next) = left.next_if(|next| *next == to + 1) {
            to = next;
        }
        if !out.is_empty() {
            out.push(',');
        }
        out.push_str(&from.to_string());
        if to > from {
            out.push('-');
            out.push_str(&to.to_string());
        }
    }
    out
}

/// How the pages on one side of paper lie: how many across and down, and whether the paper is turned
/// for them, as the engine does it. `wide` is a page wider than tall.
pub const fn across(per_sheet: u8, wide: bool) -> (u8, u8, bool) {
    match (per_sheet, wide) {
        (2, false) => (2, 1, true),
        (2, true) => (1, 2, false),
        (4, _) => (2, 2, wide),
        (6, false) => (3, 2, true),
        (6, true) => (2, 3, false),
        (9, _) => (3, 3, wide),
        (16, _) => (4, 4, wide),
        _ => (1, 1, wide),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_told_as_the_engine_wants_them() {
        assert_eq!(ranges(&[1, 2, 3], 3), "");
        assert_eq!(ranges(&[1, 2, 3, 5], 9), "1-3,5");
        assert_eq!(ranges(&[2, 4, 6], 6), "2,4,6");
        assert_eq!(ranges(&[7], 9), "7");
        assert_eq!(ranges(&[1, 2], 9), "1-2");
    }

    #[test]
    fn a_range_may_be_half_written_or_turned_round() {
        let of = |pages: &Pages| (1..=5).filter(|n| pages.has(*n, 5)).collect::<Vec<_>>();
        assert_eq!(of(&Pages::Range(Some(2), None)), [2, 3, 4, 5]);
        assert_eq!(of(&Pages::Range(None, Some(2))), [1, 2]);
        assert_eq!(of(&Pages::Range(Some(4), Some(2))), [2, 3, 4]);
        assert_eq!(of(&Pages::Range(Some(9), Some(12))), [0u32; 0]);
    }

    #[test]
    fn a_click_takes_a_page_out_and_puts_it_back() {
        let mut pages = Pages::All;
        pages.turn(2, 3);
        assert_eq!(pages, Pages::Marked(BTreeSet::from([1, 3])));
        pages.turn(2, 3);
        assert_eq!(pages, Pages::Marked(BTreeSet::from([1, 2, 3])));
        let mut pages = Pages::Range(Some(1), Some(1));
        pages.turn(3, 3);
        assert_eq!(pages, Pages::Marked(BTreeSet::from([1, 3])));
    }

    #[test]
    fn odd_and_even_are_of_the_sheets_not_of_the_pages() {
        assert_eq!(sheets(&Pages::All, 5, 1, Which::Odd), [[1], [3], [5]]);
        assert_eq!(sheets(&Pages::All, 5, 2, Which::All), [vec![1, 2], vec![3, 4], vec![5]]);
        assert_eq!(sheets(&Pages::All, 5, 2, Which::Even), [vec![3, 4]]);
        assert_eq!(sheets(&Pages::Range(Some(4), Some(5)), 5, 1, Which::Even), [[5]]);
        assert!(sheets(&Pages::Marked(BTreeSet::new()), 5, 1, Which::All).is_empty());
    }

    #[test]
    fn what_a_file_says_is_kept_within_what_there_is() {
        let told: Choices = serde_json::from_str(r#"{"copies":0,"scale":5000,"per_sheet":3,"paper":{"width":1,"height":9}}"#).unwrap();
        assert_eq!(told.sound(), Choices { scale: 200, ..Choices::default() });
        let empty: Printing = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Printing::default());
    }

    #[test]
    fn a_paper_is_known_though_a_driver_rounds_it() {
        assert!(Paper::A4.is(Paper { width: 2099, height: 2971 }));
        assert!(!Paper::A4.is(Paper::LETTER));
        let (width, height) = Paper::LETTER.inches();
        assert!((width - 8.5).abs() < 0.01 && (height - 11.0).abs() < 0.01);
    }
}
