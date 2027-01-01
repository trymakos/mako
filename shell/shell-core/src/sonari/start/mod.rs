//! The Start Page as a desktop of widgets: what is on it, where, and how each looks. How they are
//! moved about is in [`layout`]; the ready-made pages are in [`templates`].
//!
//! Places are in DIPs, `x` from the page's middle and `y` from its top, so a page stays centred in
//! a window of any width.

pub mod change;
pub mod feed;
pub mod focus;
pub mod habits;
mod kinds;
pub mod layout;
pub mod qr;
pub mod rates;
pub mod sections;
pub mod shows;
pub mod sun;
pub mod presets;
pub mod templates;
pub mod units;
pub mod weather;

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

#[cfg(test)]
use crate::calendar::date::Date;
pub use kinds::{ClockFace, Group, Kind, Size, Todo, WidgetKind};
pub use shows::{Shows, Step};

/// A widget's number, its own among all the pages.
pub type WidgetId = u64;

/// Where a widget is and how large.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Place {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(self) -> i32 {
        self.x + self.w
    }

    pub const fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub const fn overlaps(self, other: Self) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }

    /// With `by` more round it.
    pub const fn grown(self, by: i32) -> Self {
        Self::new(self.x - by, self.y - by, self.w + by * 2, self.h + by * 2)
    }

    pub const fn moved(self, dx: i32, dy: i32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    /// The least that holds both.
    pub fn around(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Self::new(x, y, self.right().max(other.right()) - x, self.bottom().max(other.bottom()) - y)
    }
}

/// How a widget's panel is made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Material {
    /// Control Center's glass, as the user has Mako's.
    #[default]
    Glass,
    /// Glass with as little of a tint as there is.
    Clear,
    /// Glass full of its colour, or of the theme's.
    Tinted,
    /// Nothing seen through it.
    Solid,
    /// No glass: the flat card Safari's sections have, and for one of those the section itself.
    Flat,
    /// No panel at all: only what is on it.
    Bare,
}

impl Material {
    pub const ALL: [Self; 6] = [Self::Glass, Self::Clear, Self::Tinted, Self::Solid, Self::Flat, Self::Bare];

    /// Whether what is on it lies on a piece of glass.
    pub const fn is_glass(self) -> bool {
        !matches!(self, Self::Flat | Self::Bare)
    }
}

/// A widget's looks; what is not set follows the page's, then Mako's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetLook {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<Material>,
    /// How far its edge bends what is behind, in hundredths of Control Center's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<u16>,
    /// The colour in the glass, `0xRRGGBB`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint: Option<u32>,
    /// Its corners' radius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner: Option<u16>,
    /// The colour of what stands out on it, `0xRRGGBB`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<u32>,
}

/// The corners' radius when neither a widget nor its page says.
pub const CORNER: u16 = 20;
pub const DEEPEST: u16 = 300;
pub const ROUNDEST: u16 = 60;

impl WidgetLook {
    /// This look, and `page`'s where it says nothing.
    pub fn over(self, page: Self) -> Self {
        Self {
            material: self.material.or(page.material),
            depth: self.depth.or(page.depth),
            tint: self.tint.or(page.tint),
            corner: self.corner.or(page.corner),
            accent: self.accent.or(page.accent),
        }
    }

    pub fn material(self) -> Material {
        self.material.unwrap_or_default()
    }

    /// `1` is Control Center's.
    pub fn depth(self) -> f32 {
        f32::from(self.depth.unwrap_or(100).min(DEEPEST)) / 100.0
    }

    pub fn corner(self) -> f32 {
        f32::from(self.corner.unwrap_or(CORNER).min(ROUNDEST))
    }
}

const fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Widget {
    pub id: WidgetId,
    #[serde(flatten)]
    pub kind: WidgetKind,
    pub place: Place,
    #[serde(default)]
    pub look: WidgetLook,
    /// Its heading is shown.
    #[serde(default = "yes")]
    pub title: bool,
    /// It stays where it is, whatever comes near.
    #[serde(default)]
    pub locked: bool,
    /// It is as tall as what it lists, until it is given a height by hand.
    #[serde(default)]
    pub grows: bool,
    /// What the user chose of what it shows.
    #[serde(default, deserialize_with = "shows::lenient", skip_serializing_if = "Shows::comes")]
    pub shows: Shows,
}

impl Widget {
    pub fn new(id: WidgetId, kind: WidgetKind, place: Place) -> Self {
        Self { id, kind, place, look: WidgetLook::default(), title: true, locked: false, grows: false, shows: Shows::default() }
    }
}

/// How finely widgets are placed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grid {
    Free,
    #[default]
    Fine,
    Medium,
    Wide,
}

impl Grid {
    pub const ALL: [Self; 4] = [Self::Free, Self::Fine, Self::Medium, Self::Wide];

    /// In DIPs.
    pub const fn step(self) -> i32 {
        match self {
            Self::Free => 1,
            Self::Fine => 8,
            Self::Medium => 16,
            Self::Wide => 24,
        }
    }
}

/// What is behind a page that does not follow the Start Page's setting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum PageBackground {
    Wallpaper,
    Space,
    Picture { path: String },
    Plain,
    /// `0xRRGGBB`, from the page's top to its foot.
    Colors { top: u32, bottom: u32 },
}

pub const MOST_MARGIN: u16 = 96;

/// One of the Start Page's pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartBoard {
    pub name: String,
    pub widgets: Vec<Widget>,
    /// Widgets this Sonari does not know (a later one's), kept as they were written.
    pub strange: Vec<Value>,
    /// And what else the page has that it cannot read. Each is written again as it was, unless
    /// it was given a value here.
    pub unread: Map<String, Value>,
    pub grid: Grid,
    /// The room left at the page's edges.
    pub margin: u16,
    /// How its widgets look, but for what each says.
    pub look: WidgetLook,
    pub background: Option<PageBackground>,
    /// How far out of focus the background is and how much it is dimmed, in hundredths.
    pub blur: Option<u8>,
    pub dim: Option<u8>,
}

impl Default for StartBoard {
    fn default() -> Self {
        Self {
            name: String::new(),
            widgets: Vec::new(),
            strange: Vec::new(),
            unread: Map::new(),
            grid: Grid::default(),
            margin: 24,
            look: WidgetLook::default(),
            background: None,
            blur: None,
            dim: None,
        }
    }
}

/// A page as it is written.
#[derive(Serialize)]
struct WrittenBoard {
    name: String,
    widgets: Vec<Value>,
    grid: Grid,
    margin: u16,
    look: WidgetLook,
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<PageBackground>,
    #[serde(skip_serializing_if = "Option::is_none")]
    blur: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dim: Option<u8>,
}

impl Default for WrittenBoard {
    fn default() -> Self {
        let StartBoard { name, grid, margin, look, background, blur, dim, .. } = StartBoard::default();
        Self { name, widgets: Vec::new(), grid, margin, look, background, blur, dim }
    }
}

impl Serialize for StartBoard {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut widgets = Vec::with_capacity(self.widgets.len() + self.strange.len());
        for widget in &self.widgets {
            widgets.push(serde_json::to_value(widget).map_err(serde::ser::Error::custom)?);
        }
        widgets.extend(self.strange.iter().cloned());
        let board = WrittenBoard {
            name: self.name.clone(),
            widgets,
            grid: self.grid,
            margin: self.margin,
            look: self.look,
            background: self.background.clone(),
            blur: self.blur,
            dim: self.dim,
        };
        if self.unread.is_empty() {
            return board.serialize(serializer);
        }
        let written = |board: &WrittenBoard| serde_json::to_value(board).map_err(serde::ser::Error::custom);
        let (mut own, plain) = (written(&board)?, written(&WrittenBoard::default())?);
        for (key, value) in &self.unread {
            if own.get(key) == plain.get(key) {
                own[key] = value.clone();
            }
        }
        own.serialize(serializer)
    }
}

/// Takes `key` out of `raw`, unless it cannot be read as what it should be.
fn read<T: DeserializeOwned>(raw: &mut Map<String, Value>, key: &str) -> Option<T> {
    let value = T::deserialize(raw.get(key)?).ok()?;
    raw.remove(key);
    Some(value)
}

impl<'de> Deserialize<'de> for StartBoard {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // One thing gone wrong, or a later Sonari's, does not take the rest with it.
        let mut raw = Map::deserialize(deserializer).map_err(D::Error::custom)?;
        let mut board = Self::default();
        board.name = read(&mut raw, "name").unwrap_or(board.name);
        board.grid = read(&mut raw, "grid").unwrap_or(board.grid);
        board.margin = read(&mut raw, "margin").unwrap_or(board.margin).min(MOST_MARGIN);
        board.look = read(&mut raw, "look").unwrap_or(board.look);
        board.background = read(&mut raw, "background");
        board.blur = read(&mut raw, "blur").map(|b: u8| b.min(100));
        board.dim = read(&mut raw, "dim").map(|d: u8| d.min(100));
        for value in read::<Vec<Value>>(&mut raw, "widgets").unwrap_or_default() {
            match Widget::deserialize(&value) {
                Ok(widget) => board.widgets.push(widget),
                Err(_) => board.strange.push(value),
            }
        }
        board.unread = raw;
        Ok(board)
    }
}

impl StartBoard {
    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    pub fn has(&self, kind: Kind) -> bool {
        self.widgets.iter().any(|w| w.kind.kind() == kind)
    }
}

/// The Start Page's pages. Without any it is as Sonari lays it out by itself, which is Safari's:
/// [`sections`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StartPages {
    pub pages: Vec<StartBoard>,
    pub current: usize,
}

impl<'de> Deserialize<'de> for StartPages {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut raw = Map::deserialize(deserializer).map_err(D::Error::custom)?;
        let pages: Vec<Value> = read(&mut raw, "pages").unwrap_or_default();
        Ok(Self { pages: pages.iter().filter_map(|page| StartBoard::deserialize(page).ok()).collect(), current: read(&mut raw, "current").unwrap_or(0) })
    }
}

/// The most pages there can be, and widgets on each: no more are put there.
pub const MOST_PAGES: usize = 12;
pub const MOST_WIDGETS: usize = 200;

/// Reads what is written for the Start Page, or none of it: a file gone wrong there does not take
/// the other settings with it.
pub fn read_pages<'de, D: Deserializer<'de>>(deserializer: D) -> Result<StartPages, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let mut pages: StartPages = serde_json::from_value(value).unwrap_or_default();
    pages.mend();
    Ok(pages)
}

/// The furthest from the page's middle, or its top, that a widget can be.
pub const FAR: i32 = 20_000;

impl StartPages {
    pub fn page(&self) -> Option<&StartBoard> {
        self.pages.get(self.current)
    }

    pub fn page_mut(&mut self) -> Option<&mut StartBoard> {
        self.pages.get_mut(self.current)
    }

    /// Widget `id`, on whichever page it is.
    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        self.pages.iter_mut().find_map(|p| p.widget_mut(id))
    }

    /// Whether it is only the page Sonari laid out by itself when it had no other, written down
    /// though nothing on it was moved: its sections in the middle, one under the other, each with the
    /// number it came with.
    pub fn is_sonaris_own(&self) -> bool {
        const CAME: [(WidgetId, Kind); 7] =
            [(1, Kind::Search), (2, Kind::Monitor), (3, Kind::Reading), (4, Kind::Favorites), (5, Kind::Frequent), (6, Kind::Reading), (7, Kind::Closed)];
        let [page] = &self.pages[..] else {
            return false;
        };
        let bare = StartBoard { widgets: Vec::new(), ..page.clone() } == StartBoard::default();
        let as_it_came = |w: &Widget| {
            let kind = w.kind.kind();
            let plain = w.look == WidgetLook::default() && w.title && !w.locked && w.grows == kind.grows();
            CAME.contains(&(w.id, kind)) && plain && (w.place.x * 2 + w.place.w).abs() <= 1
        };
        // The gaps there were between them, near enough: they grow with what they list.
        let near = page.widgets.first().is_some_and(|w| w.place.y == 56)
            && page.widgets.windows(2).all(|two| two[0].id < two[1].id && (8..=28).contains(&(two[1].place.y - two[0].place.bottom())));
        bare && near && page.widgets.iter().all(as_it_came)
    }

    /// A number no widget has.
    pub fn next_id(&self) -> WidgetId {
        self.pages.iter().flat_map(|p| &p.widgets).map(|w| w.id).max().unwrap_or(0).saturating_add(1)
    }

    /// Puts right what a file edited by hand may have wrong: a page that is not there, two widgets
    /// of one number, one too small to be seen.
    pub fn mend(&mut self) {
        self.current = self.current.min(self.pages.len().saturating_sub(1));
        let mut seen = std::collections::HashSet::new();
        let mut next = 1;
        for widget in self.pages.iter_mut().flat_map(|p| &mut p.widgets) {
            if widget.id == 0 || widget.id > u64::from(u32::MAX) || !seen.insert(widget.id) {
                widget.id = 0;
            }
            let kind = widget.kind.kind();
            let ((lw, lh), (mw, mh)) = (kind.least(), kind.most());
            let place = &mut widget.place;
            (place.w, place.h) = (place.w.clamp(lw, mw), place.h.clamp(lh, mh));
            (place.x, place.y) = (place.x.clamp(-FAR, FAR), place.y.clamp(0, FAR));
        }
        for widget in self.pages.iter_mut().flat_map(|p| &mut p.widgets).filter(|w| w.id == 0) {
            while !seen.insert(next) {
                next += 1;
            }
            widget.id = next;
        }
    }
}

/// What the file of an exported page begins with, to know one from any other.
const EXPORT_FORMAT: &str = "mako-sonari-start-page";

#[derive(Serialize, Deserialize)]
struct Exported {
    format: String,
    version: u32,
    page: StartBoard,
}

/// `page` as a file to give to someone. What its widgets hold of the user's own (notes, to-dos, shortcuts)
/// goes only `with_text`; paths of this computer and the weather's city never do.
pub fn export_page(page: &StartBoard, with_text: bool) -> Option<String> {
    let mut page = page.clone();
    page.strange.clear();
    page.unread.clear();
    leave_here(&mut page);
    for widget in &mut page.widgets {
        match &mut widget.kind {
            WidgetKind::Note { text } if !with_text => text.clear(),
            WidgetKind::Todos { items } if !with_text => items.clear(),
            WidgetKind::Countdown { name, .. } if !with_text => name.clear(),
            WidgetKind::Shortcut { url, name } if !with_text => (*url, *name) = (String::new(), String::new()),
            _ => {}
        }
    }
    serde_json::to_string_pretty(&Exported { format: EXPORT_FORMAT.into(), version: 1, page }).ok()
}

/// The page in a file made by [`export_page`], its widgets numbered from `next`.
pub fn import_page(text: &str, next: WidgetId) -> Option<StartBoard> {
    let exported: Exported = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    if exported.format != EXPORT_FORMAT || exported.page.widgets.len() > MOST_WIDGETS {
        return None;
    }
    let mut one = StartPages { pages: vec![exported.page], current: 0 };
    one.mend();
    let mut page = one.pages.pop()?;
    leave_here(&mut page);
    for (n, widget) in page.widgets.iter_mut().enumerate() {
        widget.id = next + n as u64;
    }
    Some(page)
}

/// Takes from `page` what is of one computer or one person, on its way out in a file and on its
/// way in: folders and pictures, which in someone else's file could be on a server of theirs that
/// would be told who opens it, and where someone lives, whose weather only they can turn on.
fn leave_here(page: &mut StartBoard) {
    if matches!(page.background, Some(PageBackground::Picture { .. })) {
        page.background = None;
    }
    for widget in &mut page.widgets {
        match &mut widget.kind {
            WidgetKind::Photo { path } | WidgetKind::Slides { folder: path, .. } => path.clear(),
            WidgetKind::Folder { folder } => *folder = 0,
            WidgetKind::Weather { city, latitude, longitude, .. } => (*city, *latitude, *longitude) = (String::new(), 0, 0),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u64, text: &str) -> Widget {
        Widget::new(id, WidgetKind::Note { text: text.into() }, Place::new(0, 0, 164, 164))
    }

    #[test]
    fn every_kind_comes_back_as_it_was_written() {
        let today = Date::new(2026, 12, 22);
        let mut board = StartBoard::default();
        for (n, kind) in Kind::ALL.into_iter().enumerate() {
            let of = WidgetKind::new(kind, today);
            assert_eq!(of.kind(), kind);
            let (w, h) = kind.size(kind.first_size());
            let mut widget = Widget::new(n as u64 + 1, of, Place::new(-40, 12, w, h));
            widget.look = WidgetLook { tint: Some(0x11_22_33), depth: Some(150), ..WidgetLook::default() };
            board.widgets.push(widget);
        }
        board.background = Some(PageBackground::Colors { top: 1, bottom: 2 });
        let pages = StartPages { pages: vec![board], current: 0 };
        let back: StartPages = serde_json::from_str(&serde_json::to_string(&pages).unwrap()).unwrap();
        assert_eq!(back, pages);
    }

    #[test]
    fn a_page_made_before_opens_as_it_was() {
        // As Sonari 1.0.6 wrote one: sections with no panel, one in glass, one of no kind known here.
        let old = r##"{"current":0,"pages":[{"name":"Home","look":{"material":"tinted","tint":16729146},"widgets":[
            {"id":1,"kind":"search","place":{"x":-300,"y":40,"w":600,"h":46}},
            {"id":2,"kind":"favorites","place":{"x":-364,"y":120,"w":728,"h":200},"look":{"material":"bare"},"grows":true,"title":false},
            {"id":5,"kind":"closed","place":{"x":-364,"y":360,"w":360,"h":1100},"look":{"depth":180,"corner":12}},
            {"id":9,"kind":"aquarium","fish":3,"place":{"x":20,"y":360,"w":164,"h":164}}]}]}"##;
        let mut pages: StartPages = serde_json::from_str(old).unwrap();
        let read = pages.clone();
        pages.mend();
        assert_eq!(pages, read, "nothing of it had to be put right");
        let page = pages.page().unwrap();
        let of = |id: u64| page.widget(id).unwrap();
        assert_eq!((of(1).look.over(page.look).material(), of(5).look.over(page.look).material()), (Material::Tinted, Material::Tinted));
        assert_eq!((of(2).look.over(page.look).material(), of(2).title, of(2).grows), (Material::Bare, false, true));
        assert_eq!((of(5).place, of(5).look.depth(), of(5).look.corner()), (Place::new(-364, 360, 360, 1100), 1.8, 12.0));
        let again = serde_json::to_string(&pages).unwrap();
        assert!(again.contains("aquarium") && again.contains("\"fish\":3"), "{again}");
    }

    #[test]
    fn a_line_goes_to_another_place_and_the_others_make_room() {
        let mut kind = WidgetKind::World { cities: ["a", "b", "c", "d"].map(String::from).to_vec() };
        let order = |kind: &WidgetKind| if let WidgetKind::World { cities } = kind { cities.concat() } else { String::new() };
        assert!(kind.put_line(0, 2));
        assert_eq!(order(&kind), "bcad");
        assert!(kind.put_line(3, 0));
        assert_eq!(order(&kind), "dbca");
        assert!(!kind.put_line(1, 1) && !kind.put_line(1, 4) && !kind.put_line(9, 0));
        assert_eq!(order(&kind), "dbca");
        assert!(!WidgetKind::Search.put_line(0, 1), "one with no lines of its own");
    }

    #[test]
    fn the_pages_sonari_1_0_7_wrote_open_whole_and_are_written_the_same() {
        // By its own code: its 24 widgets, its 5 materials, its ready-made pages.
        let theirs: Value = serde_json::from_str(include_str!("pages-1.0.7.json")).unwrap();
        let mut pages: StartPages = serde_json::from_value(theirs.clone()).unwrap();
        let read = pages.clone();
        pages.mend();
        assert_eq!(pages, read, "nothing of them had to be put right");
        assert!(!pages.is_sonaris_own(), "they are the user's");
        assert!(pages.pages.iter().all(|p| p.strange.is_empty() && p.unread.is_empty()));
        let all = || pages.pages.iter().flat_map(|p| &p.widgets);
        let kinds: std::collections::HashSet<Kind> = all().map(|w| w.kind.kind()).collect();
        assert_eq!((pages.pages.len(), all().count(), kinds.len()), (8, 68, 24));
        assert_eq!(serde_json::to_value(&pages).unwrap(), theirs);
    }

    #[test]
    fn only_a_panel_of_glass_is_glass() {
        let glass = Material::ALL.into_iter().filter(|m| m.is_glass()).count();
        assert_eq!((glass, Material::Flat.is_glass(), Material::Bare.is_glass()), (4, false, false));
        assert_eq!(serde_json::to_string(&Material::Flat).unwrap(), "\"flat\"");
        assert!(Material::default().is_glass());
    }

    #[test]
    fn a_later_sonaris_widget_is_kept_and_not_shown() {
        let raw = r#"{"pages":[{"widgets":[{"id":3,"kind":"hologram","place":{"x":0,"y":0,"w":9,"h":9},"power":7},
            {"id":4,"kind":"date","place":{"x":0,"y":0,"w":164,"h":164}}]}]}"#;
        let pages: StartPages = serde_json::from_str(raw).unwrap();
        assert_eq!((pages.pages[0].widgets.len(), pages.pages[0].strange.len()), (1, 1));
        let written = serde_json::to_string(&pages).unwrap();
        assert!(written.contains("hologram") && written.contains("\"power\":7"));
    }

    #[test]
    fn what_a_page_has_that_cannot_be_read_takes_nothing_with_it() {
        let raw = r#"{"current":-3,"pages":[7,{"name":"Casa","grid":"hexagons","margin":-4,"look":{"material":"plasma"},"background":{"from":"film","reel":2},"tilt":3,
            "widgets":[{"id":4,"kind":"note","text":"leite","place":{"x":0,"y":0,"w":164,"h":164}}]}]}"#;
        let mut pages: StartPages = serde_json::from_str(raw).unwrap();
        assert_eq!((pages.pages.len(), pages.current), (1, 0));
        let plain = StartBoard::default();
        let page = &mut pages.pages[0];
        assert_eq!((page.name.as_str(), page.grid, page.margin, page.background.clone()), ("Casa", plain.grid, plain.margin, None));
        assert!(matches!(&page.widgets[0].kind, WidgetKind::Note { text } if text == "leite"));
        // What was given a value here has it; the rest is as the later Sonari wrote it.
        page.margin = 40;
        let written = serde_json::to_value(&pages).unwrap();
        let page = &written["pages"][0];
        assert_eq!((page["grid"].as_str(), page["tilt"].as_u64(), page["margin"].as_u64()), (Some("hexagons"), Some(3), Some(40)));
        assert_eq!((page["look"]["material"].as_str(), page["background"]["reel"].as_u64()), (Some("plasma"), Some(2)));
        assert_eq!(serde_json::from_value::<StartPages>(written).unwrap().pages[0].widgets.len(), 1);
        // More pages than can be made here are all kept.
        let mut many = StartPages { pages: vec![StartBoard::default(); MOST_PAGES + 3], current: MOST_PAGES + 1 };
        many.mend();
        assert_eq!((many.pages.len(), many.current), (MOST_PAGES + 3, MOST_PAGES + 1));
    }

    #[test]
    fn a_file_edited_by_hand_is_put_right() {
        let mut pages = StartPages {
            pages: vec![StartBoard { widgets: vec![note(1, "a"), note(1, "b"), note(0, "c"), note(2, "d")], ..StartBoard::default() }],
            current: 9,
        };
        pages.pages[0].widgets[2].place = Place::new(0, -50, 1, 9999);
        pages.mend();
        assert_eq!(pages.current, 0);
        let widgets = &pages.pages[0].widgets;
        assert_eq!(widgets.iter().map(|w| w.id).collect::<Vec<_>>(), [1, 3, 4, 2], "those with a number of their own keep it");
        assert_eq!(widgets[2].place, Place::new(0, 0, 120, 1200));
    }

    #[test]
    fn every_size_is_between_the_least_and_the_most() {
        for kind in Kind::ALL {
            for size in Size::ALL {
                let ((w, h), least, most) = (kind.size(size), kind.least(), kind.most());
                assert!(w >= least.0 && h >= least.1 && w <= most.0 && h <= most.1, "{kind:?} {size:?}");
            }
        }
    }

    #[test]
    fn an_exported_page_tells_nothing_of_the_user() {
        let mut page = StartBoard { widgets: vec![note(5, "segredo")], ..StartBoard::default() };
        page.widgets.push(Widget::new(6, WidgetKind::Photo { path: r"C:\Users\x\foto.jpg".into() }, Place::new(0, 0, 164, 164)));
        page.widgets.push(Widget::new(7, WidgetKind::Shortcut { url: "https://segredo.com".into(), name: "segredo".into() }, Place::new(200, 0, 98, 98)));
        let weather = WidgetKind::Weather { city: "Niterói".into(), latitude: -229, longitude: -431, fahrenheit: false };
        page.widgets.push(Widget::new(8, weather.clone(), Place::new(200, 200, 164, 164)));
        page.background = Some(PageBackground::Picture { path: r"C:\Users\x\fundo.jpg".into() });
        let text = export_page(&page, false).unwrap();
        assert!(!text.contains("segredo") && !text.contains("Users") && !text.contains("Niter") && !text.contains("229"));
        assert!(export_page(&page, true).unwrap().contains("segredo"));
        let back = import_page(&text, 40).unwrap();
        assert_eq!(back.widgets.iter().map(|w| w.id).collect::<Vec<_>>(), [40, 41, 42, 43]);
        let theirs = Exported { format: EXPORT_FORMAT.into(), version: 1, page: StartBoard { widgets: vec![Widget::new(1, weather, Place::default())], ..StartBoard::default() } };
        let turned_on = import_page(&serde_json::to_string(&theirs).unwrap(), 1).unwrap();
        assert!(matches!(&turned_on.widgets[0].kind, WidgetKind::Weather { city, latitude: 0, .. } if city.is_empty()), "a file never turns the weather on");
        // Nor does one have this computer look for a picture on someone's server.
        let server = r"\\host\share\a.jpg".to_string();
        let widgets = vec![
            Widget::new(1, WidgetKind::Photo { path: server.clone() }, Place::default()),
            Widget::new(2, WidgetKind::Slides { folder: server.clone(), every: 60 }, Place::default()),
        ];
        let page = StartBoard { widgets, background: Some(PageBackground::Picture { path: server }), ..StartBoard::default() };
        let file = |page: StartBoard| serde_json::to_string(&Exported { format: EXPORT_FORMAT.into(), version: 1, page }).unwrap();
        assert!(!serde_json::to_string(&import_page(&file(page), 1).unwrap()).unwrap().contains("host"));
        let crowd = StartBoard { widgets: (0..=MOST_WIDGETS as u64).map(|n| note(n + 1, "")).collect(), ..StartBoard::default() };
        assert!(import_page(&file(crowd), 1).is_none(), "more than a page can have");
        assert!(import_page("{\"format\":\"other\",\"version\":1,\"page\":{}}", 1).is_none());
        assert!(import_page("not a file", 1).is_none());
    }

    #[test]
    fn a_look_follows_the_page_where_it_says_nothing() {
        let page = WidgetLook { material: Some(Material::Solid), corner: Some(8), ..WidgetLook::default() };
        let own = WidgetLook { corner: Some(30), ..WidgetLook::default() }.over(page);
        assert_eq!((own.material(), own.corner(), own.depth()), (Material::Solid, 30.0, 1.0));
    }
}
