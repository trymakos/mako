//! The sheet that asks before a torrent comes: what it is, how big, where it goes and, folded away,
//! which of its files. The question itself is one of `dialog.rs`; what its buttons do is in
//! `torrent_work.rs`.

use std::rc::Rc;
use std::time::Instant;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens as Palette, Typography};
use mako_ui::widgets::scrollbar::draw_overlay_scrollbar;
use shell_core::i18n::fill;
use shell_core::sonari::downloads::format_size;
use shell_core::sonari::torrents::{Found, Magnet, Refused, Source};
use shell_core::stack::natural_cmp_ascii_ci;
use shell_core::{IconBitmap, SonariStrings};

use super::dialog::{Geom, Part, Sheet, Words, draw_tick, wrap};
use super::prefs_list::button_ink;
use super::scene::Scene;
use super::web::Look;

/// The sheet, what is around what is on it, its icon and its controls, in DIPs.
const WIDTH: f32 = 440.0;
const PAD: f32 = 22.0;
pub(super) const ICON: f32 = 64.0;
const CONTROL_H: f32 = 24.0;
const ROW: f32 = 34.0;
const BUTTON_LEAST: f32 = 84.0;
const SMALL: f32 = 11.0;
const AXIS: f32 = 8.0;
/// A row of the list of files, its box, how far in each folder puts what it has, and how many rows
/// are seen at once: a part of the last one tells there are more.
const LINE: f32 = 24.0;
const BOX: f32 = 14.0;
const STEP: f32 = 18.0;
const MOST_LINES: f32 = 8.5;
const LEAST_LINES: f32 = 3.0;
/// Folders deeper than these are no further in, so that names keep their room.
const DEEPEST: usize = 6;
/// The spokes of what turns while the torrent is looked for, and how many of them go by in a second.
const SPOKES: u8 = 8;
const SPOKES_A_SECOND: f32 = 10.0;

/// How far the question has got.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Stage {
    /// Nothing was asked of anybody yet: the person has to say so first.
    Waits,
    /// Who has it is looked for; `slow` once nobody answered for a while.
    Looking { slow: bool },
    Ready(Contents),
    Failed(Refused),
}

/// A torrent about to come, as it is on the sheet so far.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct NewTorrent {
    pub source: Source,
    /// What it is asked by, while it is, and for as long as its details are wanted.
    pub look: Option<Rc<Look>>,
    pub stage: Stage,
    /// The site that opened it, when it was not the person.
    pub site: Option<String>,
    /// What its link calls it.
    pub name: Option<String>,
    /// How torrents work is still to be told, and whether an extension hides the address elsewhere.
    pub tells: bool,
    pub proxied: bool,
    /// Where it goes, where files go as a rule, and the room there.
    pub folder: String,
    pub usual: String,
    pub room: Option<u64>,
    /// The files are shown, and how far down their list is.
    pub open: bool,
    pub scroll: f32,
    pub icon: Option<Rc<IconBitmap>>,
    /// Since when it is looked for, and which spoke is lit.
    pub since: Instant,
    pub spoke: Option<u8>,
}

/// Whether what a row of the list stands for comes: none of it, some or all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ticked {
    No,
    Some,
    All,
}

/// What is in a torrent, in rows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Contents {
    pub found: Found,
    /// Its files by number, as they are listed, and whether each of these comes.
    order: Vec<usize>,
    chosen: Vec<bool>,
    rows: Vec<Row>,
}

/// A folder or a file of the list.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    name: String,
    deep: usize,
    /// Which of [`Contents::order`] it stands for.
    from: usize,
    to: usize,
}

impl Contents {
    pub(super) fn new(found: Found) -> Self {
        let mut files: Vec<(usize, Vec<&str>)> = found.shown().map(|(n, path, _)| (n, path.split('\\').collect())).collect();
        files.sort_by(|(_, a), (_, b)| {
            let apart = a.iter().zip(b).map(|(a, b)| natural_cmp_ascii_ci(a, b).then_with(|| a.cmp(b))).find(|order| order.is_ne());
            apart.unwrap_or_else(|| a.len().cmp(&b.len()))
        });
        let mut rows = Vec::new();
        if !found.layout.single {
            rows.push(Row { name: found.layout.top.clone(), deep: 0, from: 0, to: files.len() });
        }
        let base = rows.len();
        // The rows of the folders the file before was in.
        let mut open: Vec<(usize, &str)> = Vec::new();
        for (at, (_, path)) in files.iter().enumerate() {
            let Some((own, inside)) = path.split_last() else {
                continue;
            };
            let same = open.iter().zip(inside).take_while(|((_, a), b)| a == *b).count();
            open.truncate(same);
            for folder in &inside[same..] {
                open.push((rows.len(), folder));
                rows.push(Row { name: folder.to_string(), deep: base + open.len() - 1, from: at, to: at });
            }
            for (row, _) in &open {
                rows[*row].to = at + 1;
            }
            rows.push(Row { name: own.to_string(), deep: base + open.len(), from: at, to: at + 1 });
        }
        let order: Vec<usize> = files.iter().map(|(n, _)| *n).collect();
        Self { chosen: vec![true; order.len()], order, rows, found }
    }

    pub(super) fn rows(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn files(&self) -> usize {
        self.order.len()
    }

    fn coming(&self) -> usize {
        self.chosen.iter().filter(|on| **on).count()
    }

    fn weight(&self, from: usize, to: usize, all: bool) -> u64 {
        (from..to).filter(|&n| all || self.chosen[n]).map(|n| self.found.sizes.get(self.order[n]).copied().unwrap_or(0)).sum()
    }

    /// How big what comes is.
    pub(super) fn size(&self) -> u64 {
        self.weight(0, self.order.len(), false)
    }

    pub(super) fn ticked(&self, row: usize) -> Ticked {
        let Some(row) = self.rows.get(row) else {
            return Ticked::No;
        };
        let on = self.chosen[row.from..row.to].iter().filter(|on| **on).count();
        match on {
            0 => Ticked::No,
            on if on == row.to - row.from => Ticked::All,
            _ => Ticked::Some,
        }
    }

    /// All of what `row` stands for comes, or none of it when all did.
    pub(super) fn toggle(&mut self, row: usize) {
        let on = self.ticked(row) != Ticked::All;
        if let Some(row) = self.rows.get(row) {
            self.chosen[row.from..row.to].fill(on);
        }
    }

    /// The files that come, by number: `None` for every one.
    pub(super) fn numbers(&self) -> Option<Vec<usize>> {
        if self.chosen.iter().all(|on| *on) {
            return None;
        }
        let mut numbers: Vec<usize> = self.order.iter().zip(&self.chosen).filter(|(_, on)| **on).map(|(n, _)| *n).collect();
        numbers.sort_unstable();
        Some(numbers)
    }
}

impl NewTorrent {
    pub(super) fn new(source: Source, site: Option<String>, tells: bool, proxied: bool, folder: String) -> Self {
        let name = match &source {
            Source::Magnet(link) => Magnet::parse(link).ok().and_then(|magnet| magnet.title()),
            Source::File(_) | Source::Known { .. } => None,
        };
        Self {
            source,
            look: None,
            stage: Stage::Waits,
            site,
            name,
            tells,
            proxied,
            usual: folder.clone(),
            folder,
            room: None,
            open: false,
            scroll: 0.0,
            icon: None,
            since: Instant::now(),
            spoke: None,
        }
    }

    pub(super) fn contents(&self) -> Option<&Contents> {
        match &self.stage {
            Stage::Ready(contents) => Some(contents),
            _ => None,
        }
    }

    fn several(&self) -> Option<&Contents> {
        self.contents().filter(|contents| contents.files() > 1)
    }

    /// How much more room what comes needs than there is.
    fn lacks(&self) -> Option<u64> {
        let size = self.contents()?.size();
        self.room.and_then(|room| size.checked_sub(room)).filter(|more| *more > 0)
    }

    /// Whether its main button waits: for what is in it, for something to be chosen, or for room.
    pub(super) fn is_off(&self) -> bool {
        match &self.stage {
            Stage::Waits | Stage::Failed(_) => false,
            Stage::Looking { .. } => true,
            Stage::Ready(contents) => contents.coming() == 0 || self.lacks().is_some(),
        }
    }

    /// What Tab goes through before the buttons, the list being one stop, at its row `at`.
    pub(super) fn stops(&self, at: Option<Part>) -> Vec<Part> {
        let mut stops = Vec::new();
        if matches!(self.stage, Stage::Looking { .. } | Stage::Ready(_)) {
            stops.push(Part::Folder);
        }
        if self.several().is_some() {
            stops.push(Part::Files);
            if self.open {
                stops.push(at.filter(|part| matches!(part, Part::File(_))).unwrap_or(Part::File(0)));
            }
        }
        stops
    }

    /// Which spoke is lit at `now`, while it is looked for and somebody may still answer at any time.
    pub(super) fn turns(&self, now: Instant) -> Option<u8> {
        let looks = matches!(self.stage, Stage::Looking { slow: false });
        looks.then(|| (now.duration_since(self.since).as_secs_f32() * SPOKES_A_SECOND) as u32 as u8 % SPOKES)
    }

    /// Its title, what is under it, and its main button.
    pub(super) fn words(&self, t: &SonariStrings) -> (String, String, &'static str) {
        let mark = t.decimal_mark.chars().next().unwrap_or('.');
        let own = || self.name.clone().unwrap_or_else(|| t.torrent_unnamed.to_string());
        match &self.stage {
            Stage::Waits => {
                let title = self.site.as_ref().map_or_else(|| t.torrent_waits.to_string(), |site| fill(t.torrent_waits_from, &[site]));
                (title, self.name.clone().unwrap_or_default(), t.torrent_continue)
            }
            Stage::Looking { slow } => (own(), if *slow { t.torrent_still_looking } else { t.torrent_looking }.to_string(), t.torrent_download),
            Stage::Ready(contents) => {
                let (all, some) = (contents.files(), contents.coming());
                let files = match (all, some) {
                    (1, _) => t.torrent_one_file.to_string(),
                    (all, some) if all == some => fill(t.torrent_many_files, &[&all]),
                    (all, some) => fill(t.torrent_some_files, &[&some, &all]),
                };
                let size = format!("{} · {files}", format_size(contents.size(), mark));
                let site = self.site.as_ref().map(|site| format!("\n{site}")).unwrap_or_default();
                (contents.found.layout.top.clone(), size + &site, t.torrent_download)
            }
            Stage::Failed(why) => {
                let why = match why {
                    Refused::Broken => t.torrent_broken,
                    Refused::OnlyNew => t.torrent_only_new,
                    Refused::TooBig => t.torrent_too_big,
                    Refused::Engine => t.torrent_engine,
                };
                (t.torrent_failed.to_string(), why.to_string(), t.ask_ok)
            }
        }
    }

    /// What is said over the buttons, and whether it is what keeps the main one off.
    fn notes(&self, t: &SonariStrings) -> Vec<(String, bool)> {
        let mark = t.decimal_mark.chars().next().unwrap_or('.');
        let mut notes = Vec::new();
        if let Some(more) = self.lacks() {
            notes.push((fill(t.torrent_no_room, &[&format_size(more, mark)]), true));
        }
        if self.tells && matches!(self.stage, Stage::Waits | Stage::Ready(_)) {
            notes.push((t.torrent_told.to_string(), false));
            if self.proxied {
                notes.push((t.torrent_shows_address.to_string(), false));
            }
        }
        notes
    }

    /// The folder it goes to, as its button has it.
    fn place(&self, t: &SonariStrings) -> String {
        if self.folder == self.usual { usual_name(&self.usual, t) } else { folder_name(&self.folder) }
    }
}

/// The last part of the path of a folder, or a disk as it is.
pub(super) fn folder_name(folder: &str) -> String {
    let path = std::path::Path::new(folder);
    path.file_name().map_or_else(|| folder.to_string(), |name| name.to_string_lossy().into_owned())
}

/// What the folder files go to as a rule is called: Windows' own by its name in the language.
pub(super) fn usual_name(folder: &str, t: &SonariStrings) -> String {
    let name = folder_name(folder);
    if name.eq_ignore_ascii_case("downloads") { t.downloads_folder.to_string() } else { name }
}

/// How tall a row of the list is, in pixels.
pub(super) fn line_h(s: f32) -> f32 {
    (LINE * s).round()
}

/// The row `y` pixels down the list, from the top of all of it.
pub(super) fn row_at(y: f32, s: f32) -> usize {
    ((y - (4.0 * s).round()) / line_h(s)).max(0.0) as usize
}

/// Lays the sheet out over a page of `page_w` by `page_h` pixels.
pub(super) fn geometry(text: &mut TextEngine, words: &Words, new: &NewTorrent, t: &'static SonariStrings, (page_w, page_h): (f32, f32), s: f32) -> Geom {
    let px = |v: f32| (v * s).round();
    let (title_px, body, small) = (px(Typography::CARD_TITLE), px(Typography::BODY), px(SMALL));
    let edge = px(12.0);
    let mut button_w = |caption: &str| px(BUTTON_LEAST).max(text.measure_width(caption, FontFace::Regular, body).ceil() + px(24.0));
    let (primary_w, secondary_w) = (button_w(words.primary), button_w(words.secondary));
    let width = px(WIDTH).max(px(PAD) * 2.0 + primary_w + secondary_w + px(10.0)).min(page_w - edge * 2.0);
    let inner = width - px(PAD) * 2.0;
    let beside = px(PAD + ICON + 16.0);
    let room = width - beside - px(PAD);
    // Room for what turns, before what is said while it does.
    let turns = matches!(new.stage, Stage::Looking { slow: false });
    let lead = if turns { px(18.0) } else { 0.0 };
    let title = wrap(&words.title, room, 2, &mut |t| text.measure_width(t, FontFace::Semibold, title_px));
    let message = wrap(&words.message, room - lead, 4, &mut |t| text.measure_width(t, FontFace::Regular, small));
    let notes: Vec<(Vec<String>, bool)> = new.notes(t).into_iter().map(|(note, off)| (wrap(&note, inner, 6, &mut |t| text.measure_width(t, FontFace::Regular, small)), off)).collect();
    let (title_h, small_h) = ((title_px * 1.4).round(), (small * 1.4).round());
    let words_h = title_h * title.len() as f32 + px(4.0) + small_h * message.len() as f32;
    let head = words_h.max(px(ICON));

    let goes = matches!(new.stage, Stage::Looking { .. } | Stage::Ready(_));
    let several = new.several();
    let folder_h = if goes { px(ROW) } else { 0.0 };
    let files_h = if several.is_some() { px(CONTROL_H + 6.0) } else { 0.0 };
    let notes_h: f32 = notes.iter().map(|(lines, _)| small_h * lines.len() as f32 + px(8.0)).sum();
    // All but the list, which takes what the page has left.
    let rest = px(PAD) + head + px(18.0) + folder_h + files_h + notes_h + px(14.0 + CONTROL_H) + px(PAD - 2.0);
    let line = line_h(s);
    let lines = several.filter(|_| new.open).map_or(0, Contents::rows) as f32;
    let list_h = if lines > 0.0 {
        let fits = page_h - edge * 2.0 - rest - px(10.0);
        (line * lines + px(8.0)).min((line * MOST_LINES).round()).min(fits).max(line * LEAST_LINES)
    } else {
        0.0
    };
    let height = rest + if list_h > 0.0 { list_h + px(10.0) } else { 0.0 };
    let x = ((page_w - width) * 0.5).round();
    // Its top stays where it is while it grows, unless it would not fit.
    let usual = px(PAD) + px(ICON) + px(18.0 + ROW + CONTROL_H * 2.0 + 20.0 + PAD);
    let least = px(8.0);
    let y = ((page_h - usual) * 0.3).round().min(page_h - height - least).max(least);

    let mut geom = Geom { panel: RectF::new(x, y, width, height), icon: Some(RectF::new(x + px(PAD), y + px(PAD), px(ICON), px(ICON))), ..Geom::default() };
    let left = x + px(PAD);
    // In the middle beside the icon, when it is the taller.
    let mut cursor = y + px(PAD) + ((head - words_h) * 0.5).round();
    for line in title {
        geom.title.push((line, RectF::new(x + beside, cursor, room, title_h)));
        cursor += title_h;
    }
    cursor += px(4.0);
    for line in message {
        geom.message.push((line, RectF::new(x + beside + lead, cursor, room - lead, small_h)));
        cursor += small_h;
    }
    cursor = y + px(PAD) + head + px(18.0);
    if goes {
        let name = fill(t.form_label, &[&t.torrent_save_to]);
        let name_w = text.measure_width(&name, FontFace::Regular, body).ceil();
        geom.labels.push(RectF::new(left, cursor, name_w, px(CONTROL_H)));
        let from = left + name_w + px(AXIS);
        geom.parts.push((Part::Folder, RectF::new(from, cursor, left + inner - from, px(CONTROL_H))));
        cursor += folder_h;
    }
    if let Some(contents) = several {
        let name_w = text.measure_width(t.torrent_files, FontFace::Regular, body).ceil();
        geom.parts.push((Part::Files, RectF::new(left - px(4.0), cursor, px(4.0 + 18.0 + 8.0) + name_w, px(CONTROL_H))));
        cursor += files_h;
        if list_h > 0.0 {
            let view = RectF::new(left, cursor, inner, list_h);
            let most = (line * lines + px(8.0) - list_h).max(0.0);
            let scroll = new.scroll.clamp(0.0, most);
            let first = ((scroll - px(4.0)) / line).floor().max(0.0) as usize;
            for row in first..contents.rows() {
                let top = view.y + px(4.0) + line * row as f32 - scroll;
                if top >= view.bottom() {
                    break;
                }
                let (from, to) = (top.max(view.y), (top + line).min(view.bottom()));
                if to > from {
                    geom.parts.push((Part::File(row), RectF::new(view.x, from, view.width, to - from)));
                }
            }
            geom.list = Some((view, most));
            cursor += list_h + px(10.0);
        }
    }
    for (lines, off) in notes {
        for line in lines {
            geom.notes.push((line, RectF::new(left, cursor, inner, small_h), off));
            cursor += small_h;
        }
        cursor += px(8.0);
    }
    cursor += px(14.0);
    geom.primary = RectF::new(left + inner - primary_w, cursor, primary_w, px(CONTROL_H));
    geom.secondary = (!matches!(new.stage, Stage::Failed(_))).then(|| RectF::new(geom.primary.x - px(10.0) - secondary_w, cursor, secondary_w, px(CONTROL_H)));
    geom
}

/// What turns while something is waited for: spokes round a middle, the one lit going round.
fn draw_spokes(canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), lit: u8, argb: u32, s: f32) {
    for spoke in 0..SPOKES {
        let (sin, cos) = (std::f32::consts::TAU * f32::from(spoke) / f32::from(SPOKES)).sin_cos();
        let behind = f32::from((lit + SPOKES - spoke) % SPOKES) / f32::from(SPOKES);
        let at = |r: f32| (cx + sin * r * s, cy - cos * r * s);
        super::marks::stroke(canvas, at(2.8), at(5.4), 1.5 * s, with_alpha(argb, 0.85 - 0.67 * behind));
    }
}

impl Scene {
    /// Draws what is on the sheet. The veil and the glass are its layer's.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_torrent(&mut self, canvas: &mut Canvas<'_>, words: &Words, sheet: &Sheet, new: &NewTorrent, geom: &Geom, t: &'static SonariStrings, palette: &Palette, s: f32) {
        let (body, small) = ((Typography::BODY * s).round(), (SMALL * s).round());
        let ink = with_alpha(palette.primary, 0.92);
        let soft = with_alpha(palette.primary, 0.62);
        if let Some(rect) = geom.icon {
            match &new.icon {
                Some(icon) => canvas.blit_bitmap(icon, rect, 1.0),
                None => {
                    let mask = self.glyphs.mask(cup::ARROW_DOWN_CIRCLE, (ICON * 0.86 * s).round() as u32);
                    canvas.blit_centered_mask(mask, rect.center_x(), rect.center_y(), with_alpha(palette.blue, 0.9));
                }
            }
        }
        for (line, rect) in &geom.title {
            self.text.draw_text_in_rect(canvas, line, *rect, FontFace::Semibold, (Typography::CARD_TITLE * s).round(), palette.primary);
        }
        for (line, rect) in &geom.message {
            self.text.draw_text_in_rect(canvas, line, *rect, FontFace::Regular, small, soft);
        }
        if let (Some(lit), Some((_, rect))) = (new.spoke, geom.message.first()) {
            draw_spokes(canvas, (rect.x - 12.0 * s, rect.center_y()), lit, palette.primary, s);
        }
        if let Some(rect) = geom.labels.first() {
            let name = fill(t.form_label, &[&t.torrent_save_to]);
            self.text.draw_text_in_rect(canvas, &name, *rect, FontFace::Regular, body, ink);
        }
        let radius = (6.0 * s).round();
        for &(part, rect) in &geom.parts {
            let over = sheet.hover == Some(part);
            let held = over && sheet.pressed == Some(part);
            match part {
                Part::Folder => self.draw_popup(canvas, rect, &new.place(t), false, false, over, held, palette, s),
                Part::Files => {
                    if over {
                        canvas.fill_rounded_rect(rect, radius, with_alpha(palette.primary, if held { 0.10 } else { 0.05 }));
                    }
                    let (cx, cy) = (rect.x + 13.0 * s, rect.center_y());
                    // Down while the files are shown, else to the side they come out of.
                    let turn = |x: f32, y: f32| if new.open { (cx - y * s, cy + x * s) } else { (cx + x * s, cy + y * s) };
                    super::marks::stroke(canvas, turn(-1.6, -3.4), turn(1.8, 0.0), 1.6 * s, soft);
                    super::marks::stroke(canvas, turn(1.8, 0.0), turn(-1.6, 3.4), 1.6 * s, soft);
                    let name = RectF::new(rect.x + (22.0 * s).round(), rect.y, rect.width - (22.0 * s).round(), rect.height);
                    self.text.draw_text_in_rect(canvas, t.torrent_files, name, FontFace::Regular, body, ink);
                }
                _ => continue,
            }
            if sheet.focus == Some(part) {
                canvas.focus_ring(rect, radius, with_alpha(palette.blue, 0.6), s);
            }
        }
        if let (Some((view, most)), Some(contents)) = (geom.list, new.contents()) {
            self.draw_files(canvas, sheet, contents, geom, (view, new.scroll.clamp(0.0, most), most), t, palette, s);
        }
        for (line, rect, off) in &geom.notes {
            self.text.draw_text_in_rect(canvas, line, *rect, FontFace::Regular, small, if *off { palette.primary } else { soft });
        }
        for (part, rect, caption) in [(Part::Secondary, geom.secondary, words.secondary), (Part::Primary, Some(geom.primary), words.primary)] {
            let Some(rect) = rect else {
                continue;
            };
            let off = part == Part::Primary && sheet.is_off();
            let over = sheet.hover == Some(part) && !off;
            let (fill, ink) = button_ink(palette, part == Part::Primary && !off, off, over, over && sheet.pressed == Some(part));
            canvas.fill_rounded_rect(rect, radius, fill);
            self.text.draw_text_centered(canvas, caption, rect, FontFace::Regular, body, ink);
            if sheet.focus == Some(part) {
                canvas.focus_ring(rect, radius, with_alpha(palette.blue, 0.6), s);
            }
        }
    }

    /// The list of the files, in its own ground.
    #[allow(clippy::too_many_arguments)]
    fn draw_files(&mut self, canvas: &mut Canvas<'_>, sheet: &Sheet, contents: &Contents, geom: &Geom, (view, scroll, most): (RectF, f32, f32), t: &'static SonariStrings, palette: &Palette, s: f32) {
        let (body, small) = ((Typography::BODY * s).round(), (SMALL * s).round());
        let mark = t.decimal_mark.chars().next().unwrap_or('.');
        let ground = (8.0 * s).round();
        let sheet_ground = if palette.dark { super::night::dusk(super::material::GROUND) } else { 0xFF_FFFFFF };
        canvas.fill_rounded_rect(view, ground, sheet_ground);
        let edge = with_alpha(palette.primary, 0.16);
        canvas.stroke_rounded_rect_specular(view, ground, edge, edge);
        let one = (1.0 * s).round().max(1.0);
        let inside = RectF::new(view.x + one, view.y + one, view.width - one * 2.0, view.height - one * 2.0);
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(inside));
        let line = line_h(s);
        for &(part, _) in &geom.parts {
            let Part::File(n) = part else {
                continue;
            };
            let Some(row) = contents.rows.get(n) else {
                continue;
            };
            let rect = RectF::new(view.x, view.y + (4.0 * s).round() + line * n as f32 - scroll, view.width, line);
            if sheet.hover == Some(part) {
                let lit = RectF::new(rect.x + (4.0 * s).round(), rect.y, rect.width - (8.0 * s).round(), rect.height);
                canvas.fill_rounded_rect(lit, (5.0 * s).round(), with_alpha(palette.primary, if sheet.pressed == Some(part) { 0.10 } else { 0.05 }));
            }
            let side = (BOX * s).round();
            let tick = RectF::new(rect.x + ((12.0 + STEP * row.deep.min(DEEPEST) as f32) * s).round(), (rect.center_y() - side * 0.5).round(), side, side);
            let radius = (3.5 * s).round();
            match contents.ticked(n) {
                Ticked::No => {
                    let edge = with_alpha(palette.primary, if sheet.hover == Some(part) { 0.42 } else { 0.28 });
                    canvas.stroke_rounded_rect_specular(tick, radius, edge, edge);
                }
                all => {
                    canvas.fill_rounded_rect(tick, radius, palette.blue);
                    if all == Ticked::All {
                        draw_tick(&mut canvas, tick, 0xFF_FFFFFF, s * BOX / 16.0);
                    } else {
                        let (y, x) = (tick.center_y(), tick.center_x());
                        super::marks::stroke(&mut canvas, (x - 3.0 * s, y), (x + 3.0 * s, y), 1.8 * s, 0xFF_FFFFFF);
                    }
                }
            }
            if sheet.focus == Some(part) {
                canvas.focus_ring(tick, radius, with_alpha(palette.blue, 0.75), s);
            }
            let size = format_size(contents.weight(row.from, row.to, true), mark);
            let size_w = self.text.measure_width(&size, FontFace::Regular, small).ceil();
            let size_at = RectF::new(rect.right() - (14.0 * s).round() - size_w, rect.y, size_w, rect.height);
            self.text.draw_text_right(&mut canvas, &size, size_at, FontFace::Regular, small, with_alpha(palette.primary, 0.62));
            let from = tick.right() + (8.0 * s).round();
            let name = RectF::new(from, rect.y, (size_at.x - (10.0 * s).round() - from).max(1.0), rect.height);
            self.text.draw_text_in_rect(&mut canvas, &row.name, name, FontFace::Regular, body, with_alpha(palette.primary, 0.92));
        }
        draw_overlay_scrollbar(&mut canvas, inside, scroll, most, if most > 0.0 { 1.0 } else { 0.0 }, false, palette, s);
    }
}

#[cfg(test)]
#[path = "torrent_sheet_tests.rs"]
pub(super) mod tests;
