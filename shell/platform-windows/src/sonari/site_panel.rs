//! The site panel, opened from the lock in the Smart Search field: how the connection is, whether
//! its pages open in the Reader, ads are kept off them and their notices about cookies are closed,
//! what the site may use (each permission's choice for this site, the
//! ones the page asked for said so), its cookies and data, and a way to clear them.
//!
//! What goes together is on one card. A permission's symbol says at a glance how it stands: lit when
//! the site may, red when it may not, plain while Sonari asks. Its choices are in a menu, as the
//! page panel's zooms are. Under the camera and the microphone of a page that uses them is which one
//! it gets.
//!
//! A page that is a file of this PC has the same panel, with no connection, cookies nor ads to tell of.

use std::time::Instant;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::ThemeTokens;
use mako_ui::widgets::scrollbar::draw_overlay_scrollbar;
use mako_ui::widgets::switch::{SwitchLook, SwitchPhysics, TRACK_HEIGHT, TRACK_WIDTH, draw_switch};
use shell_core::i18n::{counted, fill};
use shell_core::sonari::settings::{Permission, PermissionKind, SonariSettings};
use shell_core::{GlassProfile, SonariStrings};
use shell_ui::WebIcon;

use super::menu_marks::PanelMarks;
use super::web::Closed;

/// The permissions always shown; the others when the page asked for them or on "show all".
const MAIN: [PermissionKind; 4] = [
    PermissionKind::Camera,
    PermissionKind::Microphone,
    PermissionKind::Location,
    PermissionKind::Notifications,
];
/// The three choices, in the order shown.
pub(super) const CHOICES: [Permission; 3] = [Permission::Ask, Permission::Allow, Permission::Deny];

const WIDTH: f32 = 340.0;
const PAD: f32 = 14.0;
const SHADOW: f32 = 44.0;
/// Between the panel's foot and the window's, when the window is the shorter one.
const MARGIN: f32 = 10.0;

const TITLE_FONT: f32 = 15.0;
const FONT: f32 = 13.0;
const SMALL: f32 = 11.0;
const BUTTON_FONT: f32 = 12.0;

/// The site's icon, its name and its connection.
const ICON: f32 = 38.0;
const CARD_RADIUS: f32 = 13.0;
/// A card's line, the one of the cookies and the one that shows all the permissions.
const ROW: f32 = 38.0;
const DATA_ROW: f32 = 48.0;
/// The line of the device a page gets, and how far under the permission's own words it stays.
const DEVICE_ROW: f32 = 30.0;
const DEVICE_UP: f32 = 4.0;
const MORE_ROW: f32 = 34.0;
/// From a card's sides to what is in it.
const INSIDE: f32 = 9.0;
/// The round tile of a line's symbol, and where its words start.
const TILE: f32 = 26.0;
const TEXT_X: f32 = INSIDE + TILE + 9.0;
/// What the choice has round its words: before them, after them with the chevrons in it.
const CHOICE_H: f32 = 24.0;
const BEFORE: f32 = 9.0;
const AFTER: f32 = 21.0;
const SWITCH: f32 = 0.78;
const BUTTON_H: f32 = 30.0;


/// What the panel was opened from: it hangs from that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Door {
    /// The page menu, whose button is at the start of the field.
    #[default]
    PageMenu,
    Lock,
    /// The mark of something the page asked for, by its place.
    Permit(usize),
    /// The toolbar's own button.
    Button,
}

impl Door {
    /// Where it is now: the button, or as much of `field` as what is in it takes, for the panel to
    /// come from under the field. None while it is not to be seen.
    pub(super) fn place(self, lock: Option<RectF>, permits: &[RectF], button: Option<RectF>, field: RectF) -> Option<RectF> {
        let within = |mark: RectF| RectF::new(mark.x, field.y, mark.width, field.height);
        match self {
            Self::PageMenu => Some(super::reader_ui::segment(field)),
            Self::Lock => lock.map(within),
            Self::Permit(n) => permits.get(n).copied().or(lock).map(within),
            Self::Button => button,
        }
    }
}

/// The panel while it is open.
pub(super) struct SitePanel {
    pub tab: u64,
    pub door: Door,
    /// Where that was last seen: a notice in the field takes the lock's place for a while.
    pub from: Option<RectF>,
    pub url: String,
    pub site: String,
    pub secure: bool,
    /// The page is a file of this PC: it is on no site.
    pub file: bool,
    /// What was chosen here is for the page once it loads again.
    pub stale: bool,
    /// The microphones and cameras there are; none until they were looked for.
    pub devices: Option<super::devices::Devices>,
    /// How many cookies the site has, once counted.
    pub cookies: Option<usize>,
    pub expanded: bool,
    pub hover: Option<Part>,
    /// Where the keyboard is.
    pub focus: Option<Part>,
    /// How far it is scrolled, in a window shorter than it.
    pub scroll: f32,
    /// A line said after an action ("Cleared").
    pub said: Option<&'static str>,
    /// Whether this site's pages open in the Reader by themselves; none in a private window, which
    /// leaves nothing said of a site.
    pub reads: Option<bool>,
    /// Whether ads and trackers are kept off it; none where they are kept off no site.
    pub blocks: Option<bool>,
    /// Whether its notices about cookies are closed; none in a private window, and where none are.
    pub notices: Option<bool>,
    /// What became of the notice of the page there is.
    pub closed: Option<Closed>,
    /// The switch on its way from one side to the other.
    pub flip: SwitchPhysics<Part>,
}

impl SitePanel {
    /// How the switch `part` is; none when it is not there.
    pub(super) fn switch(&self, part: Part) -> Option<bool> {
        match part {
            Part::Reader => self.reads,
            Part::Block => self.blocks,
            Part::Notices => self.notices,
            _ => None,
        }
    }

    pub(super) fn turn(&mut self, part: Part, on: bool) {
        let now = match part {
            Part::Reader => &mut self.reads,
            Part::Block => &mut self.blocks,
            Part::Notices => &mut self.notices,
            _ => return,
        };
        *now = Some(on);
    }

    /// The switch that moves goes on, `now`. True when it is to be drawn again.
    pub(super) fn step(&mut self, now: Instant) -> bool {
        let on = self.flip.control.and_then(|part| self.switch(part));
        self.flip.step(now, on)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// Whether its pages open in the Reader by themselves.
    Reader,
    /// Whether ads and trackers are kept off it.
    Block,
    /// Whether its notices about cookies are closed.
    Notices,
    /// What the site may do of one kind: its choices are in a menu.
    Choice(PermissionKind),
    /// Which microphone or camera it gets, in a menu too.
    Device(PermissionKind),
    /// Loads the page again, with what was chosen.
    Reload,
    /// All the permissions there are, or only the main ones again.
    ShowAll,
    Clear,
    Reset,
    AllSettings,
}

/// Where the panel's parts are.
#[derive(Clone, Debug, Default)]
pub(super) struct Geom {
    /// The layer, in the window; the rest in the layer, before any scrolling.
    pub layer: RectF,
    pub panel: RectF,
    /// The site's own icon, drawn by whoever has the icons.
    pub icon: RectF,
    title: RectF,
    connection: RectF,
    cards: Vec<RectF>,
    section: RectF,
    data: RectF,
    reset: RectF,
    /// What answers, in the order the keyboard goes through it.
    parts: Vec<(Part, RectF)>,
    pub most_scroll: f32,
    /// How far from the panel's sides what the keyboard is on stays.
    margin: f32,
}

pub(super) fn kind_label(t: &SonariStrings, kind: PermissionKind) -> &'static str {
    match kind {
        PermissionKind::Camera => t.site_camera,
        PermissionKind::Microphone => t.site_microphone,
        PermissionKind::Location => t.site_location,
        PermissionKind::Notifications => t.site_notifications,
        PermissionKind::Sensors => t.site_sensors,
        PermissionKind::Downloads => t.site_downloads,
        PermissionKind::FileEditing => t.site_file_editing,
        PermissionKind::Clipboard => t.site_clipboard,
        PermissionKind::LocalFonts => t.site_fonts,
        PermissionKind::Midi => t.site_midi,
        PermissionKind::WindowManagement => t.site_window_management,
        PermissionKind::Screen => t.site_screen,
    }
}

fn kind_icon(kind: PermissionKind) -> WebIcon {
    match kind {
        PermissionKind::Camera => WebIcon::Camera,
        PermissionKind::Microphone => WebIcon::Microphone,
        PermissionKind::Location => WebIcon::Place,
        PermissionKind::Notifications => WebIcon::Bell,
        PermissionKind::Sensors => WebIcon::Sensors,
        PermissionKind::Downloads => WebIcon::Down,
        PermissionKind::FileEditing => WebIcon::Document,
        PermissionKind::Clipboard => WebIcon::Paste,
        PermissionKind::LocalFonts => WebIcon::Letters,
        PermissionKind::Midi => WebIcon::Keys,
        PermissionKind::WindowManagement => WebIcon::Windows,
        PermissionKind::Screen => WebIcon::PictureInPicture,
    }
}

pub(super) fn choice_label(t: &SonariStrings, choice: Permission) -> &'static str {
    match choice {
        Permission::Ask => t.ask,
        Permission::Allow => t.allow,
        Permission::Deny => t.deny,
    }
}

/// The permissions the panel lists: the main ones, those the page asked for, or all.
pub(super) fn shown_kinds(expanded: bool, asked: &[PermissionKind]) -> Vec<PermissionKind> {
    PermissionKind::ALL
        .into_iter()
        .filter(|k| expanded || MAIN.contains(k) || asked.contains(k))
        .collect()
}

/// Whether the page has something to do with a device there may be several of: it asked for one, or
/// may have it, and was not refused it.
fn has_device(panel: &SitePanel, settings: &SonariSettings, asked: &[PermissionKind], kind: PermissionKind) -> bool {
    settings.device(kind).is_some()
        && match settings.permission_for(&panel.url, kind) {
            Permission::Allow => true,
            Permission::Ask => asked.contains(&kind),
            Permission::Deny => false,
        }
}

/// Whether the site has anything Reset Permissions takes back.
fn can_reset(settings: &SonariSettings, url: &str) -> bool {
    settings.site(url).is_some_and(|site| !site.apps.is_empty() || PermissionKind::ALL.iter().any(|kind| site.permission(*kind).is_some()))
}

/// The switches there are, in the order shown.
const SWITCHES: [Part; 3] = [Part::Reader, Part::Block, Part::Notices];

/// What a switch is called.
fn switch_words(t: &SonariStrings, part: Part, set: &SonariSettings) -> &'static str {
    match part {
        Part::Reader => t.reader_auto,
        Part::Notices => t.close_notices,
        _ => match (set.block_trackers, set.block_ads) {
            (true, true) => t.block_both,
            (false, true) => t.block_ads,
            _ => t.prevent_tracking,
        },
    }
}

fn closed_words(t: &SonariStrings, closed: Closed) -> &'static str {
    match closed {
        Closed::Refused => t.notice_refused,
        Closed::Hidden => t.notice_hidden,
    }
}

/// What the line of the cookies says under its name.
fn data_words(t: &SonariStrings, panel: &SitePanel) -> String {
    match (panel.said, panel.cookies) {
        (Some(said), _) => said.to_string(),
        (None, Some(n)) => counted(n, t.site_cookie_count_one, t.site_cookie_count),
        (None, None) => t.site_counting.to_string(),
    }
}

fn more_words(t: &SonariStrings, expanded: bool) -> String {
    if expanded { t.privacy_show_less.to_string() } else { fill(t.site_all_count, &[&PermissionKind::ALL.len()]) }
}

impl Geom {
    /// The part under `(x, y)` of the window.
    pub(super) fn part_at(&self, x: f32, y: f32, scroll: f32) -> Option<Part> {
        let (x, y) = (x - self.layer.x, y - self.layer.y);
        if !self.panel.contains(x, y) {
            return None;
        }
        self.parts.iter().find(|(_, rect)| rect.contains(x, y + scroll)).map(|(part, _)| *part)
    }

    pub(super) fn contains(&self, x: f32, y: f32) -> bool {
        self.panel.contains(x - self.layer.x, y - self.layer.y)
    }

    fn place(&self, part: Part) -> Option<RectF> {
        self.parts.iter().find(|(p, _)| *p == part).map(|(_, rect)| *rect)
    }

    /// Where the menu of the line `part` opens, in the window: its right corner.
    pub(super) fn choices_at(&self, part: Part, scroll: f32, s: f32) -> Option<(f32, f32)> {
        let line = self.place(part)?;
        let up = if matches!(part, Part::Device(_)) { DEVICE_UP } else { 0.0 };
        Some((self.layer.x + line.right() - INSIDE * s, self.layer.y + line.center_y() + (CHOICE_H * 0.5 + 3.0 - up) * s - scroll))
    }

    /// The part `step` places from `from`, round and round; the first (or last) from none.
    pub(super) fn beside(&self, from: Option<Part>, step: i32) -> Option<Part> {
        let count = self.parts.len() as i32;
        let now = from.and_then(|from| self.parts.iter().position(|(part, _)| *part == from));
        let next = now.map_or(if step > 0 { 0 } else { count - 1 }, |now| (now as i32 + step).rem_euclid(count.max(1)));
        self.parts.get(next as usize).map(|(part, _)| *part)
    }

    /// How far to scroll for `part` to be in sight.
    pub(super) fn reveal(&self, part: Part, scroll: f32) -> f32 {
        let Some(rect) = self.place(part) else {
            return scroll;
        };
        let least = rect.bottom() + self.margin - self.panel.bottom();
        scroll.max(least).min(rect.y - self.margin - self.panel.y).clamp(0.0, self.most_scroll)
    }
}

/// Lays the panel out under `from`, what it was opened from, in a window of `room`.
#[allow(clippy::too_many_arguments)]
pub(super) fn geometry(
    text: &mut TextEngine,
    t: &SonariStrings,
    panel: &SitePanel,
    settings: &SonariSettings,
    asked: &[PermissionKind],
    from: RectF,
    room: (f32, f32),
    s: f32,
) -> Geom {
    let r = |v: f32| (v * s).round();
    let pad = r(PAD);
    let mut wide = |words: &str, face: FontFace, size: f32| text.measure_width(words, face, size * s).ceil();
    // Wide enough for all it may come to say, for it to stay as it is while it is open.
    let choice = CHOICES.map(|c| wide(choice_label(t, c), FontFace::Regular, FONT)).into_iter().fold(0.0f32, f32::max) + (BEFORE + AFTER) * s;
    let names = PermissionKind::ALL.map(|kind| wide(kind_label(t, kind), FontFace::Regular, FONT)).into_iter().fold(0.0f32, f32::max);
    let name = names.max(wide(t.site_asked, FontFace::Regular, SMALL));
    let names_of = SWITCHES.map(|part| wide(switch_words(t, part, settings), FontFace::Regular, FONT)).into_iter().fold(0.0f32, f32::max);
    let told_of = [Closed::Refused, Closed::Hidden].map(|closed| wide(closed_words(t, closed), FontFace::Regular, SMALL)).into_iter().fold(0.0f32, f32::max);
    let switch = names_of.max(told_of) + (TRACK_WIDTH * SWITCH + 7.0) * s;
    let clear_w = wide(t.site_clear, FontFace::Regular, BUTTON_FONT) + 24.0 * s;
    let told = [t.site_cleared.to_string(), t.site_counting.to_string(), data_words(t, panel)].map(|words| wide(&words, FontFace::Regular, SMALL));
    let data = told.into_iter().fold(wide(t.site_data, FontFace::Regular, FONT), f32::max) + clear_w;
    let buttons = [t.site_reset, t.site_all_settings].map(|words| wide(words, FontFace::Regular, BUTTON_FONT) + 24.0 * s);
    let between = r(8.0);
    let lines = (name + choice).max(switch).max(data) + (TEXT_X + 10.0 + INSIDE) * s;
    let w = (WIDTH * s).max(lines + pad * 2.0).max(buttons[0] + buttons[1] + between + pad * 2.0).ceil();

    let (left, top) = (r(SHADOW), (r(SHADOW) * 0.5).round());
    let inner = w - pad * 2.0;
    let at = |x: f32, y: f32, w: f32, h: f32| RectF::new(left + x, top + y, w, h);
    let mut geom = Geom { margin: pad, ..Default::default() };
    let mut y = r(16.0);
    let icon = r(ICON);
    geom.icon = at(pad, y, icon, icon);
    let words_x = pad + icon + r(11.0);
    geom.title = at(words_x, y + r(0.0), w - pad - words_x, r(21.0));
    geom.connection = at(words_x, y + r(20.0), w - pad - words_x, r(17.0));
    y += icon + r(14.0);
    let switches: Vec<Part> = SWITCHES.into_iter().filter(|part| panel.switch(*part).is_some()).collect();
    if !switches.is_empty() {
        geom.cards.push(at(pad, y, inner, r(ROW) * switches.len() as f32));
        for part in switches {
            geom.parts.push((part, at(pad, y, inner, r(ROW))));
            y += r(ROW);
        }
        y += r(12.0);
    }
    geom.section = at(pad + r(INSIDE), y, inner - r(INSIDE), r(16.0));
    y += r(16.0) + r(5.0);
    let first = y;
    for kind in shown_kinds(panel.expanded, asked) {
        geom.parts.push((Part::Choice(kind), at(pad, y, inner, r(ROW))));
        y += r(ROW);
        if has_device(panel, settings, asked, kind) {
            geom.parts.push((Part::Device(kind), at(pad, y, inner, r(DEVICE_ROW))));
            y += r(DEVICE_ROW);
        }
    }
    // Nothing more to show when the page asked for all of them.
    if panel.expanded || shown_kinds(false, asked).len() < PermissionKind::ALL.len() {
        geom.parts.push((Part::ShowAll, at(pad, y, inner, r(MORE_ROW))));
        y += r(MORE_ROW);
    }
    geom.cards.push(at(pad, first, inner, y - first));
    y += r(12.0);
    // Last, for nothing over it to move from under the mouse as it comes.
    if panel.stale {
        geom.parts.push((Part::Reload, at(pad, y, inner, r(BUTTON_H))));
        y += r(BUTTON_H) + r(12.0);
    }
    // A file keeps no cookies.
    if !panel.file {
        geom.data = at(pad, y, inner, r(DATA_ROW));
        geom.cards.push(geom.data);
        let clear_h = r(26.0);
        geom.parts.push((Part::Clear, at(pad + inner - r(INSIDE + 1.0) - clear_w, y + ((geom.data.height - clear_h) * 0.5).round(), clear_w, clear_h)));
        y += geom.data.height + r(12.0);
    }
    // The two buttons share what is left over.
    let spare = ((inner - between - buttons[0] - buttons[1]) * 0.5).floor();
    geom.reset = at(pad, y, buttons[0] + spare, r(BUTTON_H));
    let all = at(pad + geom.reset.width + between, y, inner - geom.reset.width - between, r(BUTTON_H));
    if can_reset(settings, &panel.url) {
        geom.parts.push((Part::Reset, geom.reset));
    }
    geom.parts.push((Part::AllSettings, all));
    let tall = y + r(BUTTON_H) + pad;

    // As a popover of what was clicked, within the window.
    let under = from.bottom() + r(crate::mac_popover::TAIL);
    let h = tall.min((room.1 - under - r(MARGIN)).max(r(ROW) * 3.0));
    geom.most_scroll = tall - h;
    geom.panel = at(0.0, 0.0, w, h);
    let x = (from.center_x() - w * 0.5).min(room.0 - w - r(MARGIN)).max(r(MARGIN)).round() - left;
    geom.layer = RectF::new(x, under - top, w + left * 2.0, h + top * 3.0);
    geom
}

/// What it is drawn with.
pub(super) struct Pens<'a> {
    pub text: &'a mut TextEngine,
    pub symbols: &'a mut PanelMarks,
    pub palette: &'a ThemeTokens,
    pub glass: GlassProfile,
}

/// The inside of the panel, where all it says is kept while it scrolls.
pub(super) fn inside(geom: &Geom, s: f32) -> ClipRect {
    let edge = s.round().max(1.0);
    ClipRect::from_rect_f(RectF::new(geom.panel.x, geom.panel.y + edge, geom.panel.width, geom.panel.height - edge * 2.0))
}

/// How a line's symbol stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lit {
    Plain,
    On,
    Off,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    pens: &mut Pens<'_>,
    t: &SonariStrings,
    panel: &SitePanel,
    geom: &Geom,
    settings: &SonariSettings,
    asked: &[PermissionKind],
    s: f32,
) {
    let Pens { text, symbols, palette, glass } = pens;
    let dark = palette.dark;
    let mut list = canvas.with_clip(inside(geom, s));
    let r = |v: f32| (v * s).round();
    let up = |rect: RectF| RectF::new(rect.x, rect.y - panel.scroll, rect.width, rect.height);
    // No words in a colour: on glass those are lost over another one.
    let (ink, quiet) = (palette.primary, palette.secondary);
    let ring = with_alpha(palette.blue, 0.75);
    let rule = s.round().max(1.0);

    text.draw_text_in_rect(&mut list, &panel.site, up(geom.title), FontFace::Semibold, TITLE_FONT * s, ink);
    let line = up(geom.connection);
    // A file has no connection, and says what it is with no sign before it.
    let (sign, words, color) = match (panel.file, panel.secure) {
        (true, _) => (None, t.site_file, quiet),
        (false, true) => (Some(WebIcon::Lock), t.site_secure, quiet),
        (false, false) => (Some(WebIcon::Unlock), t.site_not_secure, ink),
    };
    let from = if let Some(sign) = sign {
        symbols.draw(&mut list, sign, (line.x + 3.8 * s, line.center_y() - 1.2 * s), color, s);
        r(13.0)
    } else {
        0.0
    };
    let words_at = RectF::new(line.x + from, line.y, line.width - from, line.height);
    text.draw_text_in_rect(&mut list, words, words_at, FontFace::Regular, 12.0 * s, color);

    let plate = with_alpha(palette.primary, if dark { 0.07 } else { 0.045 });
    for card in &geom.cards {
        list.fill_rounded_rect(up(*card), r(CARD_RADIUS), plate);
    }
    text.draw_text_in_rect(&mut list, t.site_permissions, up(geom.section), FontFace::Semibold, SMALL * s, quiet);

    let tile = |list: &mut Canvas<'_>, symbols: &mut PanelMarks, line: RectF, icon: WebIcon, lit: Lit| {
        let (x, y) = ((line.x + (INSIDE + TILE * 0.5) * s).round(), line.center_y().round());
        let (under, over) = match lit {
            Lit::Plain => (with_alpha(palette.primary, if dark { 0.10 } else { 0.07 }), with_alpha(palette.primary, 0.75)),
            Lit::On => (palette.blue, 0xFF_FFFFFF),
            Lit::Off => (palette.destructive, 0xFF_FFFFFF),
        };
        list.fill_circle(x, y, (TILE * 0.5 * s).round(), under);
        symbols.draw(list, icon, (x, y), over, s);
    };
    // A line's name, and a smaller line under it.
    let name = |list: &mut Canvas<'_>, text: &mut TextEngine, line: RectF, end: f32, words: &str, under: Option<(&str, u32)>| {
        let x = line.x + r(TEXT_X);
        let wide = end - x;
        let Some((below, color)) = under else {
            return text.draw_text_in_rect(list, words, RectF::new(x, line.y, wide, line.height), FontFace::Regular, FONT * s, ink);
        };
        let middle = line.center_y().round();
        text.draw_text_in_rect(list, words, RectF::new(x, middle - r(16.0), wide, r(17.0)), FontFace::Regular, FONT * s, ink);
        text.draw_text_in_rect(list, below, RectF::new(x, middle, wide, r(15.0)), FontFace::Regular, SMALL * s, color);
    };

    let last = geom.parts.iter().rposition(|(part, _)| matches!(part, Part::Choice(_) | Part::Device(_) | Part::ShowAll));
    let last_switch = geom.parts.iter().rposition(|(part, _)| SWITCHES.contains(part));
    for (n, &(part, rect)) in geom.parts.iter().enumerate() {
        let rect = up(rect);
        let (over, focused) = (panel.hover == Some(part), panel.focus == Some(part));
        match part {
            Part::Reader | Part::Block | Part::Notices => {
                let on = panel.switch(part) == Some(true);
                let icon = match part {
                    Part::Reader => WebIcon::Reader,
                    Part::Block => WebIcon::Shield,
                    _ => WebIcon::Cookie,
                };
                tile(&mut list, symbols, rect, icon, if on { Lit::On } else { Lit::Plain });
                let z = SWITCH * s;
                let (wide, tall) = ((TRACK_WIDTH * z).round(), (TRACK_HEIGHT * z).round());
                let track = RectF::new(rect.right() - r(INSIDE + 1.0) - wide, (rect.center_y() - tall * 0.5).round(), wide, tall);
                let closed = panel.closed.filter(|_| part == Part::Notices && on).map(|closed| (closed_words(t, closed), quiet));
                name(&mut list, text, rect, track.x - 6.0 * s, switch_words(t, part, settings), closed);
                let still = SwitchLook { position: if on { 1.0 } else { 0.0 }, hovered: over, ..Default::default() };
                let look = panel.flip.motion().filter(|_| panel.flip.control == Some(part)).map_or(still, |m| SwitchLook { position: m.position, morph: m.morph, stretch: m.stretch, ..still });
                draw_switch(&mut list, track, look, *glass, palette, z);
                if focused {
                    list.focus_ring(track, track.height * 0.5, ring, s);
                }
            }
            Part::Choice(kind) => {
                let now = settings.permission_for(&panel.url, kind);
                tile(&mut list, symbols, rect, kind_icon(kind), match now {
                    Permission::Ask => Lit::Plain,
                    Permission::Allow => Lit::On,
                    Permission::Deny => Lit::Off,
                });
                let words = choice_label(t, now);
                let wide = text.measure_width(words, FontFace::Regular, FONT * s).ceil() + (BEFORE + AFTER) * s;
                let end = rect.right() - r(INSIDE) + r(2.0);
                let pill = RectF::new((end - wide).round(), (rect.center_y() - CHOICE_H * 0.5 * s).round(), end - (end - wide).round(), r(CHOICE_H));
                name(&mut list, text, rect, pill.x, kind_label(t, kind), asked.contains(&kind).then_some((t.site_asked, quiet)));
                if over || focused {
                    list.fill_rounded_rect(pill, r(8.0), with_alpha(palette.primary, 0.08));
                }
                if focused {
                    list.focus_ring(pill, r(8.0), ring, s);
                }
                let at = RectF::new(pill.x + BEFORE * s, pill.y, pill.width - (AFTER + BEFORE) * s + 4.0 * s, pill.height);
                text.draw_text_in_rect(&mut list, words, at, FontFace::Regular, FONT * s, if now == Permission::Ask { quiet } else { ink });
                symbols.draw(&mut list, WebIcon::Choose, (pill.right() - 10.0 * s, pill.center_y() - s), quiet, s);
            }
            Part::Device(kind) => {
                // Its words are under the permission's, and its chevrons under those of its choice.
                let end = rect.right() - r(INSIDE) + r(2.0);
                let x = rect.x + r(TEXT_X) - r(BEFORE);
                let pill = RectF::new(x, (rect.center_y() - (CHOICE_H * 0.5 + DEVICE_UP) * s).round(), end - x, r(CHOICE_H));
                if over || focused {
                    list.fill_rounded_rect(pill, r(8.0), with_alpha(palette.primary, 0.08));
                }
                if focused {
                    list.focus_ring(pill, r(8.0), ring, s);
                }
                let at = RectF::new(rect.x + r(TEXT_X), pill.y, pill.right() - AFTER * s - rect.x - r(TEXT_X), pill.height);
                let had = super::devices::shown(kind, panel.devices.as_ref(), settings, t, &mut |words| text.measure_width(words, FontFace::Regular, 12.0 * s) <= at.width);
                text.draw_text_in_rect(&mut list, &had, at, FontFace::Regular, 12.0 * s, quiet);
                symbols.draw(&mut list, WebIcon::Choose, (pill.right() - 10.0 * s, pill.center_y() - s), quiet, s);
            }
            Part::Reload => {
                list.fill_rounded_rect(rect, rect.height * 0.5, with_alpha(palette.blue, if over { 1.0 } else { 0.9 }));
                text.draw_text_centered(&mut list, t.site_reload, rect, FontFace::Semibold, BUTTON_FONT * s, 0xFF_FFFFFF);
                if focused {
                    list.focus_ring(rect, rect.height * 0.5, ring, s);
                }
            }
            Part::ShowAll => {
                let (inset, corner) = (r(4.0), r(CARD_RADIUS - 4.0));
                let own = RectF::new(rect.x + inset, rect.y + inset, rect.width - inset * 2.0, rect.height - inset * 2.0);
                if over || focused {
                    list.fill_rounded_rect(own, corner, with_alpha(palette.primary, 0.06));
                }
                if focused {
                    list.focus_ring(own, corner, ring, s);
                }
                let at = RectF::new(rect.x + r(TEXT_X), rect.y, rect.width - r(TEXT_X + INSIDE), rect.height);
                text.draw_text_in_rect(&mut list, &more_words(t, panel.expanded), at, FontFace::Regular, FONT * s, ink);
            }
            Part::Clear => {
                list.fill_rounded_rect(rect, rect.height * 0.5, with_alpha(palette.destructive, if over { 0.95 } else { 0.78 }));
                text.draw_text_centered(&mut list, t.site_clear, rect, FontFace::Regular, BUTTON_FONT * s, 0xFF_FFFFFF);
                if focused {
                    list.focus_ring(rect, rect.height * 0.5, ring, s);
                }
            }
            Part::Reset | Part::AllSettings => {}
        }
        // None between a permission and its device.
        let parted = !matches!(geom.parts.get(n + 1), Some((Part::Device(_), _)));
        let line_under = matches!(part, Part::Choice(_) | Part::Device(_)) && last != Some(n) && parted || SWITCHES.contains(&part) && last_switch != Some(n);
        if line_under {
            let x = rect.x + r(TEXT_X);
            list.fill_rect(RectF::new(x, rect.bottom() - rule, rect.right() - x - r(INSIDE), rule), with_alpha(palette.primary, 0.08));
        }
    }

    if let Some(clear) = geom.place(Part::Clear) {
        let line = up(geom.data);
        tile(&mut list, symbols, line, WebIcon::Cookie, Lit::Plain);
        name(&mut list, text, line, clear.x - 6.0 * s, t.site_data, Some((&data_words(t, panel), quiet)));
    }

    let all = geom.place(Part::AllSettings).unwrap_or_default();
    for (rect, words, part) in [(geom.reset, t.site_reset, Part::Reset), (all, t.site_all_settings, Part::AllSettings)] {
        let rect = up(rect);
        let (over, there) = (panel.hover == Some(part), geom.place(part).is_some());
        list.fill_rounded_rect(rect, rect.height * 0.5, with_alpha(palette.primary, if over { 0.12 } else { 0.065 }));
        text.draw_text_centered(&mut list, words, rect, FontFace::Regular, BUTTON_FONT * s, if there { ink } else { with_alpha(ink, 0.30) });
        if panel.focus == Some(part) {
            list.focus_ring(rect, rect.height * 0.5, ring, s);
        }
    }
    draw_overlay_scrollbar(&mut list, geom.panel, panel.scroll, geom.most_scroll, 1.0, false, palette, s);
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::Language;
    use shell_core::i18n::sonari_strings_in;

    const FIELD: RectF = RectF { x: 300.0, y: 10.0, width: 600.0, height: 36.0 };
    const ROOM: (f32, f32) = (1400.0, 1000.0);

    fn engine() -> TextEngine {
        TextEngine::from_system_fonts(&shell_ports::FontSourcePort::load_ui_fonts(&crate::finder_fonts::Win32FontSource))
    }

    fn sample(expanded: bool) -> SitePanel {
        SitePanel {
            tab: 1,
            door: Door::Lock,
            from: None,
            url: "https://a.com/".into(),
            site: "a.com".into(),
            secure: true,
            file: false,
            stale: false,
            devices: None,
            cookies: None,
            expanded,
            hover: None,
            focus: None,
            scroll: 0.0,
            said: None,
            reads: Some(false),
            blocks: Some(true),
            notices: Some(true),
            closed: None,
            flip: Default::default(),
        }
    }

    fn lay(panel: &SitePanel, settings: &SonariSettings, asked: &[PermissionKind], room: (f32, f32), s: f32) -> Geom {
        let field = RectF::new(FIELD.x * s, FIELD.y * s, FIELD.width * s, FIELD.height * s);
        geometry(&mut engine(), sonari_strings_in(Language::EnUs), panel, settings, asked, field, room, s)
    }

    /// Opened from the lock, in the middle of the field, the panel hung from the button at the field's
    /// start (2026-12-31).
    #[test]
    fn the_panel_hangs_from_what_was_clicked() {
        let field = RectF::new(300.0, 10.0, 600.0, 34.0);
        let (lock, camera) = (RectF::new(560.0, 17.0, 20.0, 20.0), RectF::new(830.0, 17.0, 20.0, 20.0));
        let button = RectF::new(1100.0, 10.0, 36.0, 34.0);
        let place = |door: Door| door.place(Some(lock), &[camera], Some(button), field).unwrap();
        for (door, middle) in [(Door::Lock, 570.0), (Door::Permit(0), 840.0), (Door::Button, 1118.0), (Door::PageMenu, 300.0 + 14.5)] {
            let from = place(door);
            assert_eq!((from.center_x(), from.bottom()), (middle, 44.0), "{door:?}");
            let g = geometry(&mut engine(), sonari_strings_in(Language::EnUs), &sample(false), &Default::default(), &[], from, (1600.0, 1000.0), 1.0);
            assert!((g.layer.x + g.panel.center_x() - middle).abs() <= 1.0, "{door:?}: {:?}", g.panel);
        }
        // A mark that is gone leaves the panel on the lock, and with no lock it stays where it was.
        assert_eq!(Door::Permit(3).place(Some(lock), &[camera], None, field), Door::Lock.place(Some(lock), &[], None, field));
        assert_eq!(Door::Lock.place(None, &[], None, field), None);
    }

    #[test]
    fn the_main_permissions_show_and_asked_ones_join_them() {
        assert_eq!(shown_kinds(false, &[]), MAIN.to_vec());
        let with = shown_kinds(false, &[PermissionKind::Clipboard]);
        assert!(with.contains(&PermissionKind::Clipboard) && with.len() == 5);
        assert_eq!(shown_kinds(true, &[]).len(), PermissionKind::ALL.len());
    }

    #[test]
    fn a_line_answers_all_along_and_only_where_it_is_seen() {
        let g = lay(&sample(false), &Default::default(), &[], ROOM, 1.0);
        let at = |rect: RectF, x: f32| (g.layer.x + rect.x + x, g.layer.y + rect.center_y());
        for &(part, rect) in &g.parts {
            for x in [1.0, rect.width * 0.5, rect.width - 1.0] {
                let (x, y) = at(rect, x);
                assert_eq!(g.part_at(x, y, 0.0), Some(part));
                assert!(g.contains(x, y));
            }
        }
        assert!(g.layer.right() <= ROOM.0);
        // The shadow of the panel is not the panel.
        assert_eq!(g.part_at(g.layer.x + 2.0, g.layer.y + g.panel.center_y(), 0.0), None);
        // In a private window nothing is said of a site.
        let private = lay(&SitePanel { reads: None, notices: None, ..sample(false) }, &Default::default(), &[], ROOM, 1.0);
        assert!(g.place(Part::Reader).is_some() && private.place(Part::Reader).is_none());
        assert!(g.place(Part::Notices).is_some() && private.place(Part::Notices).is_none() && private.place(Part::Block).is_some());
        let none = lay(&SitePanel { reads: None, blocks: None, notices: None, ..sample(false) }, &Default::default(), &[], ROOM, 1.0);
        assert_eq!(none.cards.len(), g.cards.len() - 1, "a card with no switches is not there");
        assert!(private.panel.height < g.panel.height);
    }

    #[test]
    fn nothing_overlaps_and_everything_is_inside_at_every_scale() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            for expanded in [false, true] {
                let g = lay(&SitePanel { stale: expanded, ..sample(expanded) }, &Default::default(), &[PermissionKind::Midi, PermissionKind::Camera, PermissionKind::Microphone], (1400.0 * s, 1010.0 * s), s);
                assert_eq!(g.most_scroll, 0.0);
                for (n, (part, rect)) in g.parts.iter().enumerate() {
                    assert!(g.panel.x <= rect.x && rect.right() <= g.panel.right() && rect.bottom() <= g.panel.bottom(), "{part:?} at {s}");
                    let apart = |other: &RectF| other.y >= rect.bottom() || rect.y >= other.bottom() || other.x >= rect.right() || rect.x >= other.right();
                    assert!(g.parts[n + 1..].iter().all(|(_, other)| apart(other)), "{part:?} at {s}");
                }
            }
        }
    }

    #[test]
    fn the_same_panel_stays_as_wide_whatever_it_says() {
        let widths = [
            sample(false),
            sample(true),
            SitePanel { said: Some(sonari_strings_in(Language::EnUs).site_cleared), cookies: Some(0), ..sample(false) },
            SitePanel { cookies: Some(31), ..sample(false) },
            SitePanel { closed: Some(Closed::Hidden), ..sample(false) },
        ]
        .map(|panel| lay(&panel, &Default::default(), &[PermissionKind::Camera], ROOM, 1.0).panel.width);
        assert!(widths.iter().all(|w| *w == widths[0]), "{widths:?}");
    }

    #[test]
    fn all_the_permissions_show_and_go_away_again() {
        let closed = lay(&sample(false), &Default::default(), &[], ROOM, 1.0);
        let open = lay(&sample(true), &Default::default(), &[], ROOM, 1.0);
        assert!(closed.place(Part::ShowAll).is_some() && open.place(Part::ShowAll).is_some());
        let kinds = |g: &Geom| g.parts.iter().filter(|(p, _)| matches!(p, Part::Choice(_))).count();
        assert_eq!((kinds(&closed), kinds(&open)), (MAIN.len(), PermissionKind::ALL.len()));
        // With all of them asked for there is nothing more to show.
        let asked = lay(&sample(false), &Default::default(), &PermissionKind::ALL, ROOM, 1.0);
        assert!(asked.place(Part::ShowAll).is_none());
    }

    #[test]
    fn one_switch_moves_at_a_time_and_comes_to_rest() {
        let mut panel = sample(false);
        panel.flip.begin(Part::Block, true);
        panel.turn(Part::Block, false);
        assert_eq!((panel.switch(Part::Block), panel.switch(Part::Notices)), (Some(false), Some(true)));
        let start = Instant::now();
        let mut steps = 0;
        while panel.flip.is_moving() && steps < 400 {
            steps += 1;
            panel.step(start + std::time::Duration::from_millis(steps * 8));
        }
        assert!(steps > 2 && steps < 400, "it moved for {steps} frames");
        assert_eq!(panel.switch(Part::Clear), None);
    }

    #[test]
    fn the_device_is_chosen_under_a_permission_the_page_uses() {
        use PermissionKind::{Camera, Location, Microphone};
        let mut set = SonariSettings::default();
        let there = |set: &SonariSettings, asked: &[PermissionKind]| -> Vec<Part> {
            lay(&sample(false), set, asked, ROOM, 1.0).parts.iter().map(|(part, _)| *part).filter(|part| matches!(part, Part::Device(_))).collect()
        };
        assert_eq!(there(&set, &[Location]), []);
        assert_eq!(there(&set, &[Microphone]), [Part::Device(Microphone)]);
        set.edit_site("https://a.com/", |site| site.set_permission(Camera, Some(Permission::Allow)));
        assert_eq!(there(&set, &[Microphone]), [Part::Device(Camera), Part::Device(Microphone)]);
        set.edit_site("https://a.com/", |site| site.set_permission(Microphone, Some(Permission::Deny)));
        assert_eq!(there(&set, &[Microphone]), [Part::Device(Camera)], "one it is refused is not to be chosen");
        let geom = lay(&sample(false), &set, &[], ROOM, 1.0);
        let (own, device) = (geom.place(Part::Choice(Camera)).unwrap(), geom.place(Part::Device(Camera)).unwrap());
        assert_eq!(device.y, own.bottom());
        assert!(geom.choices_at(Part::Device(Camera), 0.0, 1.0).unwrap().1 > geom.choices_at(Part::Choice(Camera), 0.0, 1.0).unwrap().1);
        assert_eq!(geom.choices_at(Part::Device(Microphone), 0.0, 1.0), None);
    }

    #[test]
    fn a_file_has_its_permissions_and_no_cookies() {
        let page = SitePanel { url: "file:///C:/a/Meu%20gravador.html".into(), site: "Meu gravador.html".into(), file: true, blocks: None, notices: None, ..sample(false) };
        let mut set = SonariSettings::default();
        let geom = lay(&page, &set, &[], ROOM, 1.0);
        assert!(geom.place(Part::Clear).is_none() && geom.place(Part::Reload).is_none() && geom.place(Part::Choice(PermissionKind::Camera)).is_some());
        assert!(geom.panel.height < lay(&sample(false), &set, &[], ROOM, 1.0).panel.height);
        set.edit_site(&page.url, |site| site.set_permission(PermissionKind::Camera, Some(Permission::Deny)));
        assert!(lay(&page, &set, &[], ROOM, 1.0).place(Part::Reset).is_some());
        // What waits for the page to load again says so under all that can be chosen.
        let stale = lay(&SitePanel { stale: true, ..page }, &set, &[], ROOM, 1.0);
        let last = stale.place(Part::ShowAll).unwrap();
        assert!(stale.place(Part::Reload).unwrap().y > last.bottom() && last.y == geom.place(Part::ShowAll).unwrap().y);
    }

    #[test]
    fn there_is_something_to_reset_only_once_the_site_has_a_choice_of_its_own() {
        let mut set = SonariSettings::default();
        let resets = |set: &SonariSettings| lay(&sample(false), set, &[], ROOM, 1.0).place(Part::Reset).is_some();
        assert!(!resets(&set));
        set.edit_site("https://a.com/", |site| site.set_permission(PermissionKind::Camera, Some(Permission::Deny)));
        assert!(resets(&set));
        set.edit_site("https://a.com/", |site| {
            site.set_permission(PermissionKind::Camera, None);
            site.apps.push("roblox-player".into());
        });
        assert!(resets(&set));
    }

    #[test]
    fn the_keyboard_goes_through_it_all_and_back_and_scrolls_a_short_window() {
        let g = lay(&sample(true), &Default::default(), &[], (1400.0, 420.0), 1.0);
        assert!(g.most_scroll > 0.0 && g.layer.y + g.panel.bottom() <= 420.0);
        let (mut at, mut scroll) = (None, 0.0);
        let mut met = Vec::new();
        for _ in 0..g.parts.len() {
            at = g.beside(at, 1);
            let part = at.expect("a part");
            scroll = g.reveal(part, scroll);
            let rect = g.place(part).expect("its place");
            assert!(rect.y - scroll >= g.panel.y && rect.bottom() - scroll <= g.panel.bottom(), "{part:?}");
            // And it answers where it is seen.
            assert_eq!(g.part_at(g.layer.x + rect.center_x(), g.layer.y + rect.center_y() - scroll, scroll), Some(part));
            met.push(part);
        }
        assert_eq!(met.len(), g.parts.len());
        assert_eq!(g.beside(at, 1), Some(met[0]));
        assert_eq!(g.beside(Some(met[0]), -1), at);
        assert_eq!(g.beside(None, -1), at);
    }

    /// Pictures of it, for the eye. Run by hand with `MAKO_SETTINGS_SNAPSHOT_DIR` set.
    #[test]
    #[ignore = "writes pictures"]
    fn site_panel_snapshot() {
        let Some(dir) = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(std::path::PathBuf::from) else {
            return;
        };
        std::fs::create_dir_all(&dir).unwrap();
        let t = sonari_strings_in(Language::PtBr);
        let mut set = SonariSettings::default();
        set.edit_site("https://roblox.com/", |site| {
            site.set_permission(PermissionKind::Microphone, Some(Permission::Allow));
            site.set_permission(PermissionKind::Notifications, Some(Permission::Deny));
            site.set_permission(PermissionKind::Clipboard, Some(Permission::Allow));
        });
        let fonts = shell_ports::FontSourcePort::load_ui_fonts(&crate::finder_fonts::Win32FontSource);
        let mut scene = super::super::scene::Scene::new(&fonts);
        let camera = [PermissionKind::Camera];
        let uses = [PermissionKind::Camera, PermissionKind::Microphone];
        let mut devices = SonariSettings::default();
        devices.set_device(PermissionKind::Microphone, "Microfone de mesa com um nome bem comprido (USB Audio Device)".into());
        devices.edit_site("file:///C:/a/Meu%20gravador.html", |site| site.set_permission(PermissionKind::Microphone, Some(Permission::Allow)));
        for (dark, s) in [(false, 1.0), (true, 1.0), (false, 2.0), (true, 2.0), (false, 1.5)] {
            let palette = super::super::glass_layer::inks(super::super::tokens(&shell_core::Appearance::default(), dark));
            let here = |expanded| SitePanel { url: "https://roblox.com/".into(), site: "roblox.com".into(), ..sample(expanded) };
            let own = SitePanel { cookies: Some(31), reads: Some(true), closed: Some(Closed::Refused), hover: Some(Part::Choice(PermissionKind::Location)), ..here(false) };
            let all = SitePanel { secure: false, cookies: Some(1), focus: Some(Part::Choice(PermissionKind::Microphone)), ..here(true) };
            let file = SitePanel { url: "file:///C:/a/Meu%20gravador.html".into(), site: "Meu gravador.html".into(), file: true, stale: true, devices: Some(Default::default()), blocks: None, notices: None, ..sample(false) };
            for (name, panel, set, asked, tall) in [
                ("plain", &SitePanel { cookies: Some(31), ..here(false) }, &SonariSettings::default(), &[][..], 760.0),
                ("own", &own, &set, &camera[..], 760.0),
                ("all", &all, &set, &camera[..], 760.0),
                ("file", &file, &devices, &uses[..], 760.0),
                ("short", &SitePanel { scroll: 90.0, ..here(true) }, &set, &[][..], 420.0),
            ] {
                let room = (480.0 * s, tall * s);
                let g = geometry(&mut scene.text, t, panel, set, asked, RectF::new(24.0 * s, 0.0, 300.0 * s, 30.0 * s), room, s);
                let (lw, lh) = (g.layer.width as usize, g.layer.height as usize);
                let mut layer = vec![0u32; lw * lh];
                let mut canvas = Canvas::new(&mut layer, lw, lh);
                super::super::glass::panel_body(&mut canvas, g.panel, super::super::menu_look::popover_radii(s).0, dark, s);
                let mut pens = Pens { text: &mut scene.text, symbols: &mut scene.symbols, palette: &palette, glass: Default::default() };
                draw(&mut canvas, &mut pens, t, panel, &g, set, asked, s);
                let icon = RectF::new(g.icon.x, g.icon.y - panel.scroll, g.icon.width, g.icon.height);
                scene.draw_site_icon(&mut canvas.with_clip(inside(&g, s)), icon, &panel.url, &panel.site, &Default::default(), &palette);
                let behind = if dark { super::super::material::GROUND } else { 0xFF_DCE6E4 };
                let rgb: Vec<u8> = layer
                    .iter()
                    .map(|p| mako_ui::color::blend_premul_over(behind, *p))
                    .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
                    .collect();
                let file = format!("site-{name}-{}-{}.png", if dark { "dark" } else { "light" }, (s * 100.0) as i32);
                std::fs::write(dir.join(file), crate::test_png::encode_png(lw as u32, lh as u32, &rgb)).unwrap();
            }
        }
    }
}
