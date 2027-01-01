//! The Downloads popover, as Safari 27 has it: its title in the middle, Clear on a plate at its
//! right, and the files under them, each with its own icon, its name and a line on how far it is,
//! how fast and how long it still takes. A bar under the name shows its progress while it comes.
//! The buttons at the end of a file's line pause it, go on with it, cancel it, ask for it again or
//! show it in its folder, and say so on the line under the name while the pointer is on them. It is
//! drawn into the layer above the page, under the toolbar's Downloads button.

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens as Palette, Typography};
use shell_core::i18n::fill;
use shell_core::sonari::downloads::{Download, DownloadState, Stopped, format_size};
use shell_core::{IconBitmap, SonariStrings};

use super::menu_look::Pill;
use super::menu_marks::{Drawing, Shape};
use super::scene::Scene;
use super::start_signs::Sign;

/// Files it shows at most without being scrolled.
const MOST_ROWS: usize = 10;
const WIDTH: f32 = 320.0;
/// From its top to where the files begin, and to the middle of its title.
const HEADER_H: f32 = 35.0;
const TITLE_AT: f32 = 20.0;
/// A file's line, from one to the next, and what is over the first and under the last.
const ROW_H: f32 = 51.0;
const ROW_STEP: f32 = 53.0;
const ROWS_AT: f32 = 12.0;
const ROWS_END: f32 = 9.0;
/// A line's room, from the popover's sides, is lit; what is on it is this much further in, at each end.
const LIT_IN: f32 = 10.0;
const LIT_ROUND: f32 = 8.0;
const ICON_IN: f32 = 18.0;
const ICON: f32 = 32.0;
const APART: f32 = 8.0;
const END_IN: f32 = 26.0;
/// A button, and the room between two.
const ACTION: f32 = 17.0;
const ACTIONS_APART: f32 = 6.0;
/// Clear: how tall, how far from the popover's side, and what is beside its word.
const CLEAR_H: f32 = 24.0;
const CLEAR_IN: f32 = 8.0;
const CLEAR_BESIDE: f32 = 12.0;
/// The bar of a file that is coming, in the room it has under the name.
const BAR: f32 = 4.0;
const BAR_ROOM: f32 = 10.0;
/// The orange of what asks for a file again.
const AGAIN: u32 = 0xFF_FF8C1A;
const SHADOW: f32 = super::glass::SHADOW_PAD;

/// What can be done with a file: by a button of its line, or by its menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Part {
    /// The line itself: a file that is in opens.
    Body,
    Open,
    Pause,
    /// Goes on from where it is.
    Resume,
    Cancel,
    Show,
    /// Asks for it again from its start.
    Retry,
    Copy,
    Remove,
    /// Opens it once it is in, or no longer.
    OpenDone,
    Trash,
    /// Others get it from this PC no more.
    StopSharing,
}

impl Part {
    /// The button now where this one was, `parts` being the line's: under a pointer that did not
    /// move, Resume takes the place of Pause.
    pub(super) fn now_among(self, parts: impl Iterator<Item = Self> + Clone) -> Self {
        const GOES_ON: &[Part] = &[Part::Pause, Part::Resume, Part::Retry];
        const ENDS: &[Part] = &[Part::Cancel, Part::Remove, Part::Show];
        if parts.clone().any(|part| part == self) {
            return self;
        }
        let place = [GOES_ON, ENDS].into_iter().find(|place| place.contains(&self));
        place.and_then(|place| parts.clone().find(|part| place.contains(part))).unwrap_or(Part::Body)
    }
}

/// The buttons of a file's line, by how it is now.
pub(super) fn parts_of(d: &Download) -> Vec<Part> {
    match d.state {
        DownloadState::InProgress => vec![Part::Pause, Part::Cancel],
        DownloadState::Paused => vec![Part::Resume, Part::Cancel],
        DownloadState::Completed if d.is_shared() && !d.missing => vec![Part::StopSharing, Part::Show],
        DownloadState::Completed if !d.missing => vec![Part::Show],
        _ if d.can_go_on() => vec![Part::Resume, Part::Remove],
        _ if d.can_retry() => vec![Part::Retry, Part::Remove],
        _ => vec![Part::Remove],
    }
}

/// What Enter does with a file: opens it when it is in, else what goes on with it.
pub(super) fn main_part(d: &Download) -> Option<Part> {
    let first = parts_of(d).into_iter().next();
    first.map(|part| if matches!(part, Part::Show | Part::StopSharing) { Part::Open } else { part }).filter(|part| *part != Part::Remove)
}

/// The glyph of a button and its size, in DIPs.
pub(super) fn glyph(part: Part) -> (char, f32) {
    match part {
        Part::Pause => (cup::PAUSE_FILL, 12.0),
        Part::Resume => (cup::PLAY_FILL, 12.0),
        Part::Cancel | Part::Remove | Part::StopSharing => (cup::XMARK, 10.0),
        Part::Show => (cup::FOLDER, 14.0),
        Part::Retry => (cup::ARROW_CLOCKWISE, 14.0),
        Part::Copy => (cup::DOC_ON_DOC, 12.0),
        Part::Trash => (cup::TRASH, 12.0),
        Part::Body | Part::Open | Part::OpenDone => (cup::DOC, 12.0),
    }
}

impl Sign for Part {
    /// A full circle, with what the button does cut out of it.
    fn drawing(self) -> Drawing {
        const HALF: f32 = 0.72;
        let mut d = Drawing::default();
        d.dot((12.0, 12.0), 7.95);
        let line = |a, b| Shape::Line(a, b);
        match self {
            Part::Show => {
                d.clear(Shape::Arc((11.2, 11.2), 2.75, 0.0, 1.0), HALF).clear(line((13.4, 13.4), (15.5, 15.5)), HALF + 0.08);
            }
            Part::Pause => {
                d.clear(line((10.3, 9.4), (10.3, 14.6)), HALF).clear(line((13.7, 9.4), (13.7, 14.6)), HALF);
            }
            Part::Resume => {
                d.clear(Shape::Body { corners: vec![(10.2, 8.9), (15.5, 12.0), (10.2, 15.1)], round: 0.4, inset: 0.0, from: 0.0 }, 0.0);
            }
            Part::Retry => {
                // Open at the top right, where its head is.
                d.clear(Shape::Arc((12.0, 12.2), 3.55, 0.14, 0.93), HALF);
                d.clear(line((15.3, 8.3), (15.3, 10.9)), HALF).clear(line((15.3, 10.9), (12.8, 10.9)), HALF);
            }
            _ => {
                d.clear(line((9.5, 9.5), (14.5, 14.5)), HALF).clear(line((9.5, 14.5), (14.5, 9.5)), HALF);
            }
        }
        d
    }
}

/// What a button of a file's line says that it does.
fn says(part: Part, t: &SonariStrings) -> &'static str {
    match part {
        Part::Pause => t.download_pause,
        Part::Resume => t.download_resume,
        Part::Cancel => t.download_cancel,
        Part::Retry => t.download_retry,
        Part::Remove => t.download_remove,
        Part::StopSharing => t.download_stop_sharing,
        _ => t.download_show,
    }
}

/// A file as laid out: its number, its card or line, and its buttons.
pub(super) type Shown = (u64, RectF, Vec<(Part, RectF)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DownloadHit {
    Clear,
    /// A file, by its number, and which part of its line.
    Item(u64, Part),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PopoverGeom {
    pub panel: RectF,
    pub canvas: RectF,
    pub clear: RectF,
    /// Where the files show; they scroll inside it.
    pub list: RectF,
    pub rows: Vec<Shown>,
    /// How far they can scroll.
    pub most_scroll: f32,
}

/// What the popover keeps while it is open.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Listed {
    pub scroll: f32,
    /// The keyboard chose the line, which is lit; the pointer lights none, as in Safari.
    pub by_keys: bool,
}

impl PopoverGeom {
    pub(super) fn hit(&self, x: f32, y: f32) -> Option<DownloadHit> {
        if self.clear.contains(x, y) {
            return Some(DownloadHit::Clear);
        }
        if !self.list.contains(x, y) {
            return None;
        }
        let (id, _, parts) = self.rows.iter().find(|(_, row, _)| row.contains(x, y))?;
        let part = parts.iter().find(|(_, r)| r.contains(x, y)).map_or(Part::Body, |(part, _)| *part);
        Some(DownloadHit::Item(*id, part))
    }

    /// What `hit` is now that the files changed: `None` when its line is gone.
    pub(super) fn still(&self, hit: DownloadHit) -> Option<DownloadHit> {
        let DownloadHit::Item(id, part) = hit else {
            return Some(hit);
        };
        still_among(&self.rows, id, part).map(|part| DownloadHit::Item(id, part))
    }

    /// The line after `id`, or before it: the first or the last with none chosen.
    pub(super) fn next_line(&self, id: Option<u64>, down: bool) -> Option<DownloadHit> {
        let last = self.rows.len().checked_sub(1)?;
        let at = id.and_then(|id| self.rows.iter().position(|(n, ..)| *n == id));
        let next = match (at, down) {
            (Some(at), true) => (at + 1).min(last),
            (Some(at), false) => at.saturating_sub(1),
            (None, true) => 0,
            (None, false) => last,
        };
        Some(DownloadHit::Item(self.rows[next].0, Part::Body))
    }

    /// What Tab goes to after `from`, round and round.
    pub(super) fn next(&self, from: Option<DownloadHit>, forward: bool) -> Option<DownloadHit> {
        let mut stops = Vec::new();
        for (id, _, parts) in &self.rows {
            stops.push(DownloadHit::Item(*id, Part::Body));
            stops.extend(parts.iter().map(|(part, _)| DownloadHit::Item(*id, *part)));
        }
        stops.push(DownloadHit::Clear);
        let at = from.and_then(|from| stops.iter().position(|stop| *stop == from));
        let next = match (at, forward) {
            (Some(at), true) => (at + 1) % stops.len(),
            (Some(at), false) => (at + stops.len() - 1) % stops.len(),
            (None, true) => 0,
            (None, false) => stops.len() - 1,
        };
        stops.get(next).copied()
    }

    /// How far the files are to be scrolled, from `scroll`, for the whole line of `id` to be seen.
    pub(super) fn brought_in(&self, id: u64, scroll: f32) -> Option<f32> {
        let (_, row, _) = self.rows.iter().find(|(n, ..)| *n == id)?;
        let (above, below) = (self.list.y - row.y, row.bottom() - self.list.bottom());
        let to = if above > 0.0 { scroll - above } else { scroll + below.max(0.0) };
        (to != scroll).then(|| to.clamp(0.0, self.most_scroll))
    }
}

/// What `part` of the file `id` is now in `lines`: `None` when its line is gone.
pub(super) fn still_among(lines: &[Shown], id: u64, part: Part) -> Option<Part> {
    let (.., parts) = lines.iter().find(|(n, ..)| *n == id)?;
    Some(part.now_among(parts.iter().map(|(part, _)| *part)))
}

/// Hangs under the middle of `button`, inside a `window` so wide and so tall; the files past what it
/// has room for scroll. `clear` is how wide the word on that button is, in DIPs.
pub(super) fn geometry(button: RectF, window: (f32, f32), s: f32, items: &[Download], scroll: f32, clear: f32) -> PopoverGeom {
    let px = |dips: f32| (dips * s).round();
    let margin = px(8.0);
    let width = px(WIDTH).min(window.0 - margin * 2.0);
    let x = (button.center_x() - width * 0.5).clamp(margin, (window.0 - width - margin).max(margin)).round();
    let top = (button.bottom() + crate::mac_popover::TAIL * s).round();
    let content = |rows: usize| px(ROWS_AT) + px(ROW_STEP) * rows.max(1) as f32 + px(ROWS_END);
    let whole = content(items.len());
    let room = (window.1 - margin - top - px(HEADER_H)).max(content(1));
    let tall = whole.min(content(MOST_ROWS)).min(room).round();
    let most_scroll = whole - tall;
    let scroll = scroll.clamp(0.0, most_scroll).round();
    let panel = RectF::new(x, top, width, px(HEADER_H) + tall);
    let list = RectF::new(x, top + px(HEADER_H), width, tall);
    let side = px(ACTION);
    let rows: Vec<Shown> = items
        .iter()
        .enumerate()
        .map(|(n, d)| {
            let row = RectF::new(x + px(LIT_IN), list.y + px(ROWS_AT) + px(ROW_STEP) * n as f32 - scroll, width - px(LIT_IN) * 2.0, px(ROW_H));
            let parts = parts_of(d);
            let count = parts.len();
            let place = |k: usize| {
                let after = (count - 1 - k) as f32;
                let left = row.right() - px(END_IN) - side - (side + px(ACTIONS_APART)) * after;
                RectF::new(left, (row.center_y() - side * 0.5).round(), side, side)
            };
            (d.id, row, parts.into_iter().enumerate().map(|(k, part)| (part, place(k))).collect())
        })
        .collect();
    let clear_w = px(clear + CLEAR_BESIDE * 2.0);
    let clear = RectF::new(panel.right() - px(CLEAR_IN) - clear_w, top + px(TITLE_AT - CLEAR_H * 0.5), clear_w, px(CLEAR_H));
    let pad = (SHADOW * s).round();
    PopoverGeom {
        panel,
        canvas: RectF::new(panel.x - pad, panel.y - pad * 0.5, panel.width + pad * 2.0, panel.height + pad * 1.5),
        clear,
        list,
        rows,
        most_scroll,
    }
}

/// `name` in `room` pixels: cut in its middle, so that how it ends is always read.
fn cut_inside(text: &mut TextEngine, name: &str, face: FontFace, size: f32, room: f32) -> String {
    let xs = text.measure_char_offsets(name, face, size);
    let (count, whole) = (xs.len().saturating_sub(1), xs.last().copied().unwrap_or(0.0));
    if whole <= room {
        return name.to_string();
    }
    let left = room - text.measure_width("\u{2026}", face, size);
    let half = left * 0.5;
    let mut head = xs.iter().rposition(|x| *x <= half).unwrap_or(0);
    let tail = (0..=count).rev().take_while(|&n| whole - xs[n] <= left - xs[head]).last().unwrap_or(count);
    // What the end did not need goes to the start.
    while head < tail && xs[head + 1] + whole - xs[tail] <= left {
        head += 1;
    }
    let (start, end): (String, String) = (name.chars().take(head).collect(), name.chars().skip(tail).collect());
    format!("{}\u{2026}{}", start.trim_end(), end.trim_start())
}

/// How long is left, as a browser says it.
pub(super) fn duration(secs: u64, t: &SonariStrings) -> String {
    if secs < 60 {
        fill(t.download_seconds, &[&secs.max(1)])
    } else if secs < 3600 {
        fill(t.download_minutes, &[&secs.div_ceil(60)])
    } else {
        fill(t.download_hours, &[&(secs / 3600), &((secs % 3600) / 60)])
    }
}

/// The line under a file's name.
pub(super) fn status(d: &Download, t: &SonariStrings) -> String {
    let mark = t.decimal_mark.chars().next().unwrap_or('.');
    let got = format_size(d.received, mark);
    let total = d.total.map(|n| format_size(n, mark));
    let size = || total.as_ref().map_or(got.clone(), |total| fill(t.download_progress_open, &[&got, total]));
    let torrent = d.torrent.as_ref();
    match d.state {
        DownloadState::InProgress if torrent.is_some_and(|torrent| torrent.checking) => t.download_checking.to_string(),
        DownloadState::InProgress if torrent.is_some_and(|torrent| torrent.alone) => t.download_alone.to_string(),
        // Nothing of it yet: it was just asked for. A torrent's first piece may be on its way.
        DownloadState::InProgress if d.received == 0 && (torrent.is_none() || d.speed < 1.0) => t.download_starting.to_string(),
        DownloadState::InProgress => {
            let line = match (&total, d.remaining_secs()) {
                (Some(total), Some(left)) => fill(t.download_progress, &[&got, total, &duration(left, t)]),
                (Some(total), None) => fill(t.download_progress_open, &[&got, total]),
                (None, _) => fill(t.download_got, &[&got]),
            };
            if d.speed >= 1.0 {
                let speed = fill(t.download_speed, &[&format_size(d.speed as u64, mark)]);
                format!("{speed} \u{00B7} {line}")
            } else {
                line
            }
        }
        DownloadState::Paused => format!("{} \u{2014} {}", t.download_paused, size()),
        // What is there already matters while it can go on from there.
        DownloadState::Interrupted if d.can_go_on() => format!("{} \u{2014} {}", reason(d.why, t), size()),
        DownloadState::Interrupted => reason(d.why, t).to_string(),
        DownloadState::Completed if d.missing => t.download_missing.to_string(),
        DownloadState::Canceled => t.download_canceled.to_string(),
        DownloadState::Completed => {
            let size = format_size(d.total.unwrap_or(d.received), mark);
            if d.is_shared() { fill(t.download_shared, &[&size]) } else { size }
        }
    }
}

/// Whether something went wrong with a file. One that stopped as Sonari closed, and goes on from
/// there, only waits.
pub(super) fn is_failed(d: &Download) -> bool {
    d.state == DownloadState::Interrupted && !(d.why == Stopped::Closed && d.can_go_on())
}

const fn reason(why: Stopped, t: &SonariStrings) -> &'static str {
    match why {
        Stopped::Unknown => t.download_failed,
        Stopped::Connection => t.download_lost,
        Stopped::Space => t.download_no_space,
        Stopped::Permission => t.download_no_permission,
        Stopped::Refused => t.download_refused,
        Stopped::Blocked => t.download_blocked,
        Stopped::Closed => t.download_closed,
    }
}

/// From where to where a file's bar is full. One of unknown size has a short piece that goes along it
/// as its bytes come in: it moves only when something arrives, so it never asks for a frame of its own.
fn full(d: &Download) -> [(f32, f32); 2] {
    match d.fraction() {
        Some(done) => [(0.0, done.clamp(0.0, 1.0)), (0.0, 0.0)],
        None => {
            let from = (d.received / (512 * 1024)) as f32 * 0.07 % 1.0;
            [(from, (from + 0.28).min(1.0)), (0.0, (from + 0.28 - 1.0).max(0.0))]
        }
    }
}

/// Whether it is a folder, or will be: a torrent of several files.
pub(super) fn is_folder(d: &Download) -> bool {
    d.torrent.as_ref().is_some_and(|torrent| torrent.folder)
}

/// The extension a file's icon is looked up by.
pub(super) fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, ext)| ext)
}

impl Scene {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_downloads(
        &mut self,
        pixels: &mut [u32],
        geom: &PopoverGeom,
        items: &[Download],
        icons: &[Option<IconBitmap>],
        hovered: Option<DownloadHit>,
        pill: &Pill,
        strings: &SonariStrings,
        palette: &Palette,
        dark: bool,
        s: f32,
    ) {
        let (w, h) = (geom.canvas.width as usize, geom.canvas.height as usize);
        pixels.fill(0);
        let mut canvas = Canvas::new(pixels, w, h);
        let shift = |r: RectF| RectF::new(r.x - geom.canvas.x, r.y - geom.canvas.y, r.width, r.height);
        let panel = shift(geom.panel);
        let body = (Typography::BODY * s).round();
        let small = (Typography::FOOTNOTE * s).round();
        let title = RectF::new(panel.x, panel.y + ((TITLE_AT - 12.0) * s).round(), panel.width, (24.0 * s).round());
        self.text.draw_text_centered(&mut canvas, strings.downloads_title, title, FontFace::Semibold, body, palette.primary);
        let clear = shift(geom.clear);
        let can_clear = items.iter().any(|d| !d.is_active());
        // Safari's plate is that much over the glass.
        let plate = if dark { 0.125 } else { 0.08 };
        let on = hovered == Some(DownloadHit::Clear) && can_clear;
        canvas.fill_rounded_rect(clear, 6.0 * s, with_alpha(palette.primary, if on { plate * 1.7 } else { plate }));
        let word = if can_clear { palette.primary } else { with_alpha(palette.secondary, 0.5) };
        self.text.draw_text_centered(&mut canvas, strings.downloads_clear, clear, FontFace::Regular, body, word);
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(shift(geom.list)));
        pill.draw(&mut canvas, LIT_ROUND * s, palette.blue);
        for (n, (item, (id, row, parts))) in items.iter().zip(&geom.rows).enumerate() {
            let row = shift(*row);
            if !canvas.is_visible(row) {
                continue;
            }
            let side = (ICON * s).round();
            let icon = RectF::new(row.x + (ICON_IN * s).round(), (row.center_y() - side * 0.5).round(), side, side);
            match icons.get(n).and_then(Option::as_ref) {
                Some(picture) => canvas.blit_bitmap(picture, icon, if item.state == DownloadState::Completed && !item.missing { 1.0 } else { 0.7 }),
                None => {
                    // A sheet for the file, as Finder shows a document.
                    let sheet = RectF::new(icon.x + 3.0 * s, icon.y, icon.width - 6.0 * s, icon.height);
                    canvas.fill_rounded_rect(sheet, (4.0 * s).round(), if dark { 0xFF_48484C } else { 0xFF_FFFFFF });
                    canvas.stroke_rounded_rect_specular(sheet, (4.0 * s).round(), palette.card_rim, palette.card_rim_low);
                    let mask = self.glyphs.mask(cup::DOC, (14.0 * s).round() as u32);
                    canvas.blit_centered_mask(mask, sheet.center_x(), sheet.center_y(), with_alpha(palette.blue, 0.85));
                }
            }
            let x = icon.right() + APART * s;
            let room = (parts.first().map_or(row.right(), |(_, r)| shift(*r).x) - x - APART * s).max(4.0);
            let coming = item.state == DownloadState::InProgress;
            let bar_room = if coming { BAR_ROOM } else { 0.0 };
            // The name, a point, the bar, and the line under them, all in the middle of the row.
            let top = (row.center_y() - (31.0 + bar_room) * 0.5 * s).round();
            let name = RectF::new(x, top, room, (16.0 * s).round());
            let words = cut_inside(&mut self.text, &item.name, FontFace::Regular, body, room);
            self.text.draw_text_in_rect(&mut canvas, &words, name, FontFace::Regular, body, pill.ink(row, palette.primary));
            if coming {
                let thick = (BAR * s).round();
                let bar = RectF::new(x, (name.bottom() + (1.0 + (BAR_ROOM - BAR) * 0.5) * s).round(), room, thick);
                let on_pill = pill.is_on(row);
                canvas.fill_rounded_rect(bar, thick * 0.5, with_alpha(if on_pill { 0xFF_FFFFFF } else { palette.primary }, if on_pill { 0.28 } else { 0.12 }));
                for (from, to) in full(item).into_iter().filter(|(from, to)| to > from) {
                    let wide = ((to - from) * bar.width).max(thick);
                    let part = RectF::new((bar.x + from * bar.width).min(bar.right() - wide), bar.y, wide, bar.height);
                    canvas.fill_rounded_rect(part, thick * 0.5, if on_pill { 0xFF_FFFFFF } else { palette.blue });
                }
            }
            // The button the pointer is on says there what it does.
            let over = parts.iter().map(|(part, _)| *part).find(|part| hovered == Some(DownloadHit::Item(*id, *part)));
            let line = RectF::new(x, name.bottom() + ((1.0 + bar_room) * s).round(), room, (14.0 * s).round());
            let told = over.map_or_else(|| status(item, strings), |part| says(part, strings).to_string());
            self.text.draw_text_in_rect(&mut canvas, &told, line, FontFace::Regular, small, pill.ink(row, palette.secondary));
            for &(part, place) in parts {
                let place = shift(place);
                let faint = if over == Some(part) { 0.55 } else { 0.31 };
                let tone = if part == Part::Retry { AGAIN } else { with_alpha(palette.primary, faint) };
                self.download_signs.draw(&mut canvas, part, (place.center_x(), place.center_y()), pill.ink(row, tone), s);
            }
        }
        if geom.most_scroll > 0.0 {
            // How much there is, and where in it this is.
            let track = shift(geom.list);
            let gone = geom.list.y + (ROWS_AT * s).round() - geom.rows.first().map_or(geom.list.y, |(_, row, _)| row.y);
            let tall = (track.height * track.height / (track.height + geom.most_scroll)).max(24.0 * s);
            let at = track.y + (track.height - tall - 8.0 * s) * (gone / geom.most_scroll).clamp(0.0, 1.0);
            let wide = (3.0 * s).round().max(2.0);
            canvas.fill_rounded_rect(RectF::new(track.right() - wide - 3.0 * s, at, wide, tall), wide * 0.5, with_alpha(palette.primary, 0.28));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::Language;
    use shell_core::i18n::sonari_strings_in;
    use shell_core::sonari::downloads::Downloads;
    use shell_core::sonari::settings::DownloadsKept;

    #[test]
    fn a_line_says_how_far_and_how_long_in_the_language() {
        let t = sonari_strings_in(Language::PtBr);
        let mut list = Downloads::default();
        let id = list.start("u", r"C:\D\mix.wav", Some(124_000_000), 0);
        let d = list.get_mut(id).unwrap();
        d.sample(10_000_000, 0.0);
        d.sample(20_600_000, 1.0);
        let speed = fill(t.download_speed, &[&format_size(d.speed as u64, ',')]);
        assert_eq!(status(d, t), format!("{speed} \u{00B7} 20,6 MB de 124 MB \u{2014} 10 s restantes"), "how fast, then how far");
        d.state = DownloadState::Interrupted;
        d.why = Stopped::Connection;
        assert_eq!(status(d, t), "Conexão perdida \u{2014} 20,6 MB de 124 MB");
        assert!(is_failed(d));
        d.live = false;
        assert_eq!(status(d, t), "Conexão perdida");
        assert_eq!(parts_of(d), [Part::Remove], "no address to ask again");
        // In parts, it goes on another day, and nothing went wrong when Sonari only closed.
        (d.kept, d.why) = (true, Stopped::Closed);
        assert_eq!(status(d, t), "Parou quando o Sonari fechou \u{2014} 20,6 MB de 124 MB");
        assert_eq!((parts_of(d), is_failed(d)), (vec![Part::Resume, Part::Remove], false));
        d.kept = false;
        assert!(is_failed(d));
        d.state = DownloadState::Paused;
        assert_eq!(status(d, t), "Pausado \u{2014} 20,6 MB de 124 MB");
        d.state = DownloadState::Completed;
        assert_eq!(status(d, t), "124 MB");
        assert_eq!(duration(3_700, t), "1 h 1 min");
        assert_eq!(duration(61, t), "2 min");
    }

    /// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows sonari_downloads_snapshot -- --ignored`
    #[test]
    #[ignore]
    fn sonari_downloads_snapshot() {
        use crate::finder_fonts::Win32FontSource;
        use shell_ports::FontSourcePort;
        let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let t = sonari_strings_in(Language::PtBr);
        let mut list = Downloads::default();
        let done = list.start("u", r"C:\D\relatorio-final.pdf", Some(2_400_000), 0);
        list.finish(done, DownloadState::Completed, 1, DownloadsKept::Manually);
        let failed = list.start("https://a.com/i", r"C:\D\instalador.exe", Some(80_000_000), 0);
        list.get_mut(failed).unwrap().sample(31_000_000, 0.0);
        list.interrupt(failed, Stopped::Connection, true, 1);
        let canceled = list.start("https://a.com/p", r"C:\D\Phi_2.22.1_1127.dmg", Some(396_021_168), 0);
        list.finish(canceled, DownloadState::Canceled, 1, DownloadsKept::Manually);
        let paused = list.start("https://a.com/v", r"C:\D\ferias.mp4", Some(900_000_000), 0);
        list.get_mut(paused).unwrap().sample(410_000_000, 0.0);
        list.pause(paused);
        let id = list.start("u", r"C:\D\00_MIX_COMPLETO_TODAS_FALAS-enhanced-v2.wav", Some(124_000_000), 0);
        let d = list.get_mut(id).unwrap();
        d.sample(10_300_000, 0.0);
        d.sample(20_600_000, 1.0);
        for (dark, scale) in [(false, 1.0), (true, 1.0), (true, 2.0)] {
            let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
            let button = RectF::new(560.0 * scale, 11.0 * scale, 30.0 * scale, 30.0 * scale);
            let g = geometry(button, (640.0 * scale, 700.0 * scale), scale, &list.items, 0.0, 44.0);
            let (w, h) = (g.canvas.width as usize, g.canvas.height as usize);
            let mut px = vec![0u32; w * h];
            let palette = super::super::glass_layer::inks(super::super::material::dress(Palette::from_appearance(&shell_core::Appearance::default(), dark)));
            let mut pill = Pill::default();
            let row = g.rows[2].1;
            pill.aim(Some(RectF::new(row.x - g.canvas.x, row.y - g.canvas.y, row.width, row.height)));
            scene.draw_downloads(&mut px, &g, &list.items, &[], Some(DownloadHit::Item(g.rows[2].0, Part::Retry)), &pill, t, &palette, dark, scale);
            let glass = super::super::glass::panel_glass(g.panel, g.canvas, crate::mac_popover::RADIUS * scale);
            let rgb = super::super::glass_layer::picture(&px, (w, h), glass, dark, scale);
            let name = format!("sonari-downloads-{}-{}x.png", if dark { "dark" } else { "light" }, scale);
            std::fs::write(dir.join(name), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }

    #[test]
    fn it_has_safaris_sizes() {
        let mut list = Downloads::default();
        let id = list.start("https://a.com/", "C:/dl/a.svg", None, 1);
        list.finish(id, DownloadState::Completed, 2, DownloadsKept::Manually);
        let g = geometry(RectF::new(500.0, 11.0, 30.0, 30.0), (900.0, 700.0), 1.0, &list.items, 0.0, 32.0);
        let (panel, (_, row, parts)) = (g.panel, &g.rows[0]);
        assert_eq!((panel.width, panel.height), (320.0, 109.0));
        assert_eq!((g.clear.x - panel.x, g.clear.width, g.clear.y - panel.y, g.clear.height), (256.0, 56.0, 8.0, 24.0));
        assert_eq!((row.center_y() - panel.y, parts[0].1.x - panel.x, parts[0].1.width), (72.5, 267.0, 17.0));
        assert_eq!((g.most_scroll, g.list.bottom()), (0.0, panel.bottom()));
    }

    #[test]
    fn the_popover_hangs_under_its_button_inside_the_window_and_scrolls() {
        let button = RectF::new(1100.0, 11.0, 30.0, 30.0);
        let mut list = Downloads::default();
        for n in 0..14 {
            list.start("https://a.com/", &format!("C:/dl/{n}"), None, n);
        }
        let g = geometry(button, (1200.0, 900.0), 1.0, &list.items, 0.0, 44.0);
        assert_eq!((g.rows.len(), g.most_scroll), (14, ROW_STEP * 4.0));
        assert!(g.panel.right() <= 1200.0 && g.panel.y > button.bottom());
        let (id, row, parts) = &g.rows[2];
        assert_eq!(parts.iter().map(|(p, _)| *p).collect::<Vec<_>>(), [Part::Pause, Part::Cancel]);
        assert!(parts[0].1.right() < parts[1].1.x && parts[1].1.right() < row.right());
        for (part, r) in parts {
            assert_eq!(g.hit(r.center_x(), r.center_y()), Some(DownloadHit::Item(*id, *part)));
        }
        assert_eq!(g.hit(row.x + 40.0, row.center_y()), Some(DownloadHit::Item(*id, Part::Body)));
        assert_eq!(g.hit(g.clear.center_x(), g.clear.center_y()), Some(DownloadHit::Clear));
        // The last is out of sight, and comes in whole.
        let last = g.rows[13].0;
        assert_eq!(g.hit(row.x + 40.0, g.rows[13].1.center_y()), None);
        let to = g.brought_in(last, 0.0).unwrap();
        let end = geometry(button, (1200.0, 900.0), 1.0, &list.items, to, 44.0);
        assert!(end.rows[13].1.bottom() <= end.list.bottom() && end.brought_in(last, to).is_none());
        // A line half under the header is not pressed through it.
        assert_eq!(end.hit(row.x + 40.0, end.list.y - 2.0), None);
        // A low window has less room, and all of the popover.
        let low = geometry(button, (1200.0, 300.0), 1.0, &list.items, 0.0, 44.0);
        assert!(low.panel.bottom() <= 300.0 - 8.0 && low.most_scroll > g.most_scroll);
    }

    #[test]
    fn a_long_name_is_cut_in_its_middle() {
        let mut text = TextEngine::from_system_fonts(&shell_ports::FontSourcePort::load_ui_fonts(&crate::finder_fonts::Win32FontSource));
        let name = "00_MIX_COMPLETO_TODAS_FALAS-enhanced-v2.wav";
        let whole = text.measure_width(name, FontFace::Regular, 13.0);
        assert_eq!(cut_inside(&mut text, name, FontFace::Regular, 13.0, whole + 1.0), name);
        let cut = cut_inside(&mut text, name, FontFace::Regular, 13.0, 180.0);
        assert!(cut.starts_with("00_MIX") && cut.ends_with("v2.wav") && cut.contains('\u{2026}'), "{cut}");
        let wide = text.measure_width(&cut, FontFace::Regular, 13.0);
        assert!((160.0..=180.0).contains(&wide), "{cut} is {wide}");
        // Room for next to nothing.
        assert!(cut_inside(&mut text, name, FontFace::Regular, 13.0, 4.0).chars().count() <= 2);
    }

    #[test]
    fn a_bar_of_unknown_size_moves_as_bytes_come() {
        let mut list = Downloads::default();
        let id = list.start("u", r"C:\D\a", None, 0);
        let at = |list: &mut Downloads, bytes| {
            list.get_mut(id).unwrap().received = bytes;
            full(list.get(id).unwrap())
        };
        let (first, later) = (at(&mut list, 0), at(&mut list, 13 * 512 * 1024));
        assert_eq!(first, [(0.0, 0.28), (0.0, 0.0)]);
        // Past the end it goes on from the start.
        assert!(later[0].1 == 1.0 && later[1].1 > 0.1, "{later:?}");
    }

    #[test]
    fn a_file_offers_what_can_be_done_with_it_now() {
        let mut list = Downloads::default();
        let id = list.start("https://a.com/a.dmg", "C:/dl/a.dmg", Some(100), 1);
        let at = |list: &Downloads| (parts_of(list.get(id).unwrap()), main_part(list.get(id).unwrap()));
        assert_eq!(at(&list), (vec![Part::Pause, Part::Cancel], Some(Part::Pause)));
        list.pause(id);
        assert_eq!(at(&list), (vec![Part::Resume, Part::Cancel], Some(Part::Resume)));
        list.interrupt(id, Stopped::Connection, true, 2);
        assert_eq!(at(&list).0, [Part::Resume, Part::Remove]);
        list.interrupt(id, Stopped::Refused, false, 2);
        assert_eq!(at(&list).0, [Part::Retry, Part::Remove]);
        // Canceled there is no file: its folder is not offered.
        list.finish(id, DownloadState::Canceled, 3, shell_core::sonari::settings::DownloadsKept::Manually);
        assert_eq!(at(&list), (vec![Part::Retry, Part::Remove], Some(Part::Retry)));
        list.finish(id, DownloadState::Completed, 3, shell_core::sonari::settings::DownloadsKept::Manually);
        assert_eq!(at(&list), (vec![Part::Show], Some(Part::Open)));
        list.look_for_files(|_| false);
        assert_eq!(at(&list).0, [Part::Retry, Part::Remove], "moved or deleted");
        list.get_mut(id).unwrap().url = "blob:https://a.com/1".into();
        assert_eq!(at(&list), (vec![Part::Remove], None), "what a page made cannot be asked for again");
    }

    #[test]
    fn the_button_under_the_pointer_stays_lit_when_it_changes() {
        let mut list = Downloads::default();
        let id = list.start("https://a.com/a.dmg", "C:/dl/a.dmg", Some(100), 1);
        let shown = |list: &Downloads| geometry(RectF::new(500.0, 11.0, 30.0, 30.0), (600.0, 700.0), 1.0, &list.items, 0.0, 44.0);
        let item = |part| DownloadHit::Item(id, part);
        list.pause(id);
        assert_eq!(shown(&list).still(item(Part::Pause)), Some(item(Part::Resume)));
        assert_eq!(shown(&list).still(item(Part::Cancel)), Some(item(Part::Cancel)));
        list.finish(id, DownloadState::Canceled, 3, shell_core::sonari::settings::DownloadsKept::Manually);
        assert_eq!(shown(&list).still(item(Part::Resume)), Some(item(Part::Retry)));
        assert_eq!(shown(&list).still(item(Part::Cancel)), Some(item(Part::Remove)));
        list.finish(id, DownloadState::Completed, 3, shell_core::sonari::settings::DownloadsKept::Manually);
        assert_eq!(shown(&list).still(item(Part::Pause)), Some(item(Part::Body)), "nothing there now");
        assert_eq!(shown(&list).still(DownloadHit::Clear), Some(DownloadHit::Clear));
        assert_eq!(shown(&list).still(DownloadHit::Item(id + 1, Part::Body)), None);
    }

    #[test]
    fn the_keyboard_goes_through_the_popover() {
        let mut list = Downloads::default();
        let old = list.start("https://a.com/", "C:/dl/a", None, 1);
        let new = list.start("https://a.com/", "C:/dl/b", None, 2);
        list.finish(old, DownloadState::Completed, 3, shell_core::sonari::settings::DownloadsKept::Manually);
        let g = geometry(RectF::new(500.0, 11.0, 30.0, 30.0), (600.0, 700.0), 1.0, &list.items, 0.0, 44.0);
        let line = |id| Some(DownloadHit::Item(id, Part::Body));
        assert_eq!((g.next_line(None, true), g.next_line(Some(new), true), g.next_line(Some(old), true)), (line(new), line(old), line(old)));
        assert_eq!((g.next_line(None, false), g.next_line(Some(old), false)), (line(old), line(new)));
        let mut seen = vec![g.next(None, true).unwrap()];
        while let Some(next) = g.next(seen.last().copied(), true).filter(|next| *next != seen[0]) {
            assert_eq!(g.next(Some(next), false), seen.last().copied());
            seen.push(next);
        }
        let item = |id, part| DownloadHit::Item(id, part);
        assert_eq!(
            seen,
            [item(new, Part::Body), item(new, Part::Pause), item(new, Part::Cancel), item(old, Part::Body), item(old, Part::Show), DownloadHit::Clear]
        );
    }
}
