//! What Mako's store knows, with no window and no system call: apps and where they come from, what
//! the sources say about them (read from their answers), what its pages have, and in what state each
//! app is on this PC.

#![forbid(unsafe_code)]

mod found;
mod model;
mod msstore;
mod shelves;
mod shop;
mod words;

pub use found::{best_first, each_once, found_in, plain as fold, together};
pub use model::{App, AppId, Details, Here, Price, Source, Stars, Work};
pub use msstore::{installed_here, items, one, tidy_text};
pub use shelves::{
    APP_CATEGORIES, Block, Chart, ChartKey, Feature, GAME_GENRES, List, PageKind, Shelves, Story,
};
pub use shop::{ButtonFace, Local, Opens, Shop, joined};
pub use words::{counted_short, first_line, plain_notes, stars_of, tidy_name};
