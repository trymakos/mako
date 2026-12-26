//! Pixel-snapped DIP layout, hit testing, and Tab focus order for Mako Media (`mako-media.exe`).
//!
//! The controls lie on loose pieces of glass over what plays or is looked at, and each kind of file
//! has those it needs: a film its round buttons in the middle and its time along the bottom, music a
//! card under its cover, a photo its zoom, pages their number. Pure geometry with no Win32 or GPU,
//! so every rect is unit-tested across 100%, 150%, and 200% DPI.

use mako_chrome::{
    ChromeLayout, ChromeStyle, TrafficLightMetrics, TrafficLightSide, WindowCapabilities,
};
use media_core::{PlaybackSpeed, VideoViewport};
use shell_ui::RectF;

use crate::media::SubtitleRenderContent;

/// Standard title bar height in DIPs.
pub(crate) const TOP_BAR_H_DIP: f32 = 44.0;
/// Between a piece of glass and the edge of the window, or the list beside it.
const EDGE: f32 = 14.0;
/// Between two pieces, one above the other.
const BETWEEN: f32 = 8.0;
/// How high a capsule of controls is, and how wide a button in it.
const PIECE_H: f32 = 36.0;
const CELL: f32 = 32.0;
/// The room at each end of a capsule, before its first button and after its last.
const ENDS: f32 = 6.0;
/// The round buttons in the middle of a film: play, ten seconds, another film.
const PLAY: f32 = 76.0;
const TEN: f32 = 52.0;
const SKIP: f32 = 44.0;
/// Those at the sides of a picture.
const TURN: f32 = 40.0;
/// How thick the rail of a slider is, and how much of its knob goes past its ends.
const RAIL: f32 = 5.0;
const KNOB_PAST: f32 = 10.0;
/// The card under the cover of a song.
const CARD_H: f32 = 88.0;
const CARD_RADIUS: f32 = 26.0;
/// The panel with the list.
pub(crate) const PLAYLIST_W_DIP: f32 = 280.0;
pub(crate) const PLAYLIST_RADIUS: f32 = 20.0;
/// Single playlist row height in DIPs.
pub(crate) const PLAYLIST_ROW_H_DIP: f32 = 40.0;

/// Interactive control identifiers shared by layout, hit-testing, Tab focus, and painting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Control {
    OpenFile,
    PlaylistToggle,
    OptionsMenu,
    SeekBar,
    Mute,
    VolumeSlider,
    Previous,
    BackTen,
    PlayPause,
    ForwardTen,
    Next,
    SpeedMenu,
    SubtitlesMenu,
    Shuffle,
    Fullscreen,
    ZoomOut,
    ZoomLevel,
    ZoomIn,
    ZoomMenu,
    /// The slider of what does not play: how large a picture is, the frame of one that moves, the
    /// page of a document.
    StillBar,
    PlaylistRepeat,
    PlaylistShuffle,
    PlaylistAdd,
    PlaylistRow(usize),
}

impl Control {
    /// It is moved along, not pushed.
    pub(crate) const fn is_slider(self) -> bool {
        matches!(self, Self::SeekBar | Self::VolumeSlider | Self::StillBar)
    }
}

/// What does not play, as far as its controls are concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StillKind {
    Picture,
    /// A picture of so many frames that it can be held at any.
    Moving,
    /// More than one page.
    Pages,
    /// A document of one page.
    Page,
    Words,
}

/// The controls of what does not play: a picture, pages or words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StillControls {
    pub kind: StillKind,
    pub can_previous: bool,
    pub can_next: bool,
}

/// Layout inputs evaluated on resize, DPI change, media load, or playlist drawer animation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LayoutInput {
    pub width: u32,
    pub height: u32,
    pub dpi_scale: f32,
    pub full_screen: bool,
    pub has_media: bool,
    pub has_video: bool,
    pub still: Option<StillControls>,
    pub hud_alpha: f32,
    /// Animated `0.0..=1.0` playlist drawer reveal progress.
    pub playlist_progress: f32,
    pub playlist_len: usize,
    pub playlist_scroll_px: f32,
}

/// Hit-testable control entry in Tab traversal order.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ControlRect {
    pub control: Control,
    pub rect: RectF,
    pub enabled: bool,
    /// Enough of it shows to be used, or it does not hide at all.
    pub there: bool,
}

/// A piece of glass that controls lie on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Slab {
    pub rect: RectF,
    pub radius: f32,
    /// It is all one button, and lights up with it.
    pub button: Option<Control>,
    /// Those of the same one are near each other, and are drawn at once.
    pub group: u8,
}

/// Complete pixel-snapped layout frame for Mako Media.
#[derive(Debug, Clone)]
pub(crate) struct Layout {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub full_screen: bool,
    pub chrome: ChromeLayout,
    pub top_bar: RectF,
    pub title_rect: RectF,
    /// Where a film, a cover or a picture has its place. A film goes on under the list.
    pub stage_rect: RectF,
    /// What the list leaves of the window.
    pub room: RectF,
    /// The glass of the controls, that comes and goes with them.
    pub slabs: Vec<Slab>,
    /// The piece along the bottom, which the previews of the timeline stand on.
    pub hud_capsule: RectF,
    /// The controls show on top of a film, and hide what is behind them.
    pub hud_over_film: bool,
    /// Where words over a film end while the controls show.
    words_end: f32,
    pub seek_track: RectF,
    pub seek_hit: RectF,
    pub time_elapsed_rect: RectF,
    pub time_total_rect: RectF,
    pub volume_track: RectF,
    pub volume_hit: RectF,
    /// The slider of what does not play, and where it says how far that is.
    pub still_track: RectF,
    pub still_text: RectF,
    pub empty_card: RectF,
    pub cover: RectF,
    pub audio_meta_rect: RectF,
    pub playlist_drawer: RectF,
    pub playlist_list_rect: RectF,
    pub controls: Vec<ControlRect>,
}

/// What stands in a capsule, from its left to its right, and how wide it is.
#[derive(Clone, Copy)]
enum Cell {
    Button(Control, f32, bool),
    /// A slider.
    Bar(Control, f32),
    Words(f32),
}

impl Cell {
    const fn width(self) -> f32 {
        match self {
            Self::Button(_, wide, _) | Self::Bar(_, wide) | Self::Words(wide) => wide,
        }
    }
}

/// Lays the pieces, and the controls on them.
struct Pieces {
    s: f32,
    slabs: Vec<Slab>,
    controls: Vec<ControlRect>,
    /// The controls can be used now.
    are_there: bool,
    group: u8,
}

impl Pieces {
    fn slab(&mut self, rect: RectF, radius: f32, button: Option<Control>) {
        self.slabs.push(Slab { rect, radius, button, group: self.group });
    }

    fn snap(&self, dip: f32) -> f32 {
        (dip * self.s).round()
    }

    fn control(&mut self, control: Control, rect: RectF, enabled: bool) {
        self.controls.push(ControlRect { control, rect, enabled, there: self.are_there });
    }

    /// A round button of its own, `side` DIPs across, with its middle at `x`, `y`.
    fn round(&mut self, control: Control, (x, y): (f32, f32), side: f32, enabled: bool) {
        let side = self.snap(side);
        let rect = RectF::new((x - side * 0.5).round(), (y - side * 0.5).round(), side, side);
        self.slab(rect, side * 0.5, Some(control));
        self.control(control, rect, enabled);
    }

    /// How wide a capsule with `cells` is.
    fn wide(&self, cells: &[Cell]) -> f32 {
        cells.iter().map(|cell| self.snap(cell.width())).sum::<f32>() + self.snap(ENDS) * 2.0
    }

    /// A capsule with `cells`, from its corner at `x`, `y`. Tells where each of them is.
    fn row(&mut self, (x, y): (f32, f32), cells: &[Cell]) -> (RectF, Vec<RectF>) {
        let slab = RectF::new(x.round(), y.round(), self.wide(cells), self.snap(PIECE_H));
        self.slab(slab, slab.height * 0.5, None);
        let mut x = slab.x + self.snap(ENDS);
        let mut places = Vec::with_capacity(cells.len());
        for cell in cells {
            let rect = RectF::new(x, slab.y, self.snap(cell.width()), slab.height);
            match *cell {
                Cell::Button(control, _, enabled) => self.control(control, rect, enabled),
                Cell::Bar(control, _) => self.control(control, rect, true),
                Cell::Words(_) => {}
            }
            x = rect.right();
            places.push(rect);
        }
        (slab, places)
    }

    /// The rail of a slider that is moved in `rect`.
    fn rail(&self, rect: RectF) -> RectF {
        let (past, thick) = (self.snap(KNOB_PAST), self.snap(RAIL).max(4.0));
        let y = (rect.center_y() - thick * 0.5).round();
        RectF::new(rect.x + past, y, (rect.width - past * 2.0).max(thick), thick)
    }
}

const NOWHERE: RectF = RectF { x: 0.0, y: 0.0, width: 0.0, height: 0.0 };

impl Layout {
    /// Computes pixel-snapped layout geometry for `input`.
    pub(crate) fn compute(input: LayoutInput) -> Self {
        let s = input.dpi_scale.clamp(1.0, 3.0);
        let snap = |dip: f32| (dip * s).round();
        let w = input.width.max(1) as f32;
        let h = input.height.max(1) as f32;

        let chrome = ChromeLayout::compute(
            w,
            h,
            s,
            ChromeStyle::UnifiedTitlebar {
                height_dip: TOP_BAR_H_DIP,
                side: TrafficLightSide::Left,
                margin_x_dip: 14.0,
            },
            WindowCapabilities::STANDARD,
            input.full_screen,
            TrafficLightMetrics::MACOS_STANDARD,
        );
        let top_h = snap(TOP_BAR_H_DIP);
        let top_bar = RectF::new(0.0, 0.0, w, top_h);
        let edge = snap(EDGE);

        // The list slides in from the right, and the controls make room for it.
        let drawer_w = snap(PLAYLIST_W_DIP).min((w * 0.6).round());
        let drawer_vis = input.playlist_progress.clamp(0.0, 1.0);
        let drawer_x = (w - (drawer_w + edge) * drawer_vis).round();
        let playlist_drawer =
            RectF::new(drawer_x, edge, drawer_w, (h - edge * 2.0).max(1.0));
        let room = RectF::new(0.0, 0.0, drawer_x.max(1.0), h);

        let is_film = input.has_video && input.has_media && input.still.is_none();
        let stage_rect = if is_film { RectF::new(0.0, 0.0, w, h) } else { room };

        // What hides by itself is there for as long as it can be seen; the rest always is.
        let hides = is_film || input.still.is_some();
        let mut pieces = Pieces {
            s,
            slabs: Vec::with_capacity(9),
            controls: Vec::with_capacity(24),
            are_there: !hides || input.hud_alpha > 0.15,
            group: 0,
        };
        let mut layout = Self {
            width: w,
            height: h,
            scale: s,
            full_screen: input.full_screen,
            chrome,
            top_bar,
            title_rect: NOWHERE,
            stage_rect,
            room,
            slabs: Vec::new(),
            hud_capsule: RectF::new(room.width * 0.5, h - edge, 0.0, 0.0),
            hud_over_film: is_film && pieces.are_there,
            words_end: h,
            seek_track: NOWHERE,
            seek_hit: NOWHERE,
            time_elapsed_rect: NOWHERE,
            time_total_rect: NOWHERE,
            volume_track: NOWHERE,
            volume_hit: NOWHERE,
            still_track: NOWHERE,
            still_text: NOWHERE,
            empty_card: NOWHERE,
            cover: NOWHERE,
            audio_meta_rect: NOWHERE,
            playlist_drawer,
            playlist_list_rect: NOWHERE,
            controls: Vec::new(),
        };

        if is_film {
            layout.lay_film(&mut pieces, input.playlist_len > 1);
        } else {
            let cells = [
                Cell::Button(Control::PlaylistToggle, CELL, true),
                Cell::Button(Control::OptionsMenu, CELL, true),
            ];
            let x = room.width - edge - pieces.wide(&cells);
            pieces.row((x, edge), &cells);
            pieces.group = 1;
            if let Some(still) = input.still {
                layout.lay_still(&mut pieces, still);
            } else if input.has_media {
                layout.lay_song(&mut pieces, input.playlist_len > 1);
            } else {
                layout.lay_empty(&mut pieces);
            }
        }

        // The title is in the middle, as far as what stands at its sides lets it.
        let row = if input.full_screen {
            RectF::new(0.0, edge, w, snap(PIECE_H))
        } else {
            top_bar
        };
        let (mut left, mut right) =
            (if input.full_screen { edge } else { snap(82.0) }, room.width - edge);
        for slab in pieces.slabs.iter().filter(|slab| {
            slab.rect.y < row.bottom() && slab.rect.bottom() > row.y && slab.rect.y <= edge
        }) {
            if slab.rect.center_x() < room.width * 0.5 {
                left = left.max(slab.rect.right());
            } else {
                right = right.min(slab.rect.x);
            }
        }
        let middle = room.width * 0.5;
        let half = (middle - left).min(right - middle) - snap(12.0);
        layout.title_rect = if half >= snap(60.0) {
            RectF::new((middle - half).round(), row.y, (half * 2.0).round(), row.height)
        } else {
            let wide = (right - left - snap(24.0)).max(0.0);
            RectF::new(left + snap(12.0), row.y, wide, row.height)
        };

        layout.lay_list(&mut pieces, &input);
        layout.slabs = pieces.slabs;
        layout.controls = pieces.controls;
        layout
    }

    fn lay_film(&mut self, pieces: &mut Pieces, several: bool) {
        let s = self.scale;
        let snap = |dip: f32| (dip * s).round();
        let (edge, wide) = (snap(EDGE), self.room.width);
        let half = snap(PIECE_H) * 0.5;

        // Under the Marbles, or in the corner where there are none.
        let corner = if self.full_screen { edge } else { snap(TOP_BAR_H_DIP) };
        pieces.round(Control::Fullscreen, (edge + half, corner + half), PIECE_H, true);

        let mut volume = vec![Cell::Button(Control::Mute, CELL, true)];
        if wide >= snap(300.0) {
            volume.push(Cell::Bar(Control::VolumeSlider, 106.0));
        }
        let x = wide - edge - pieces.wide(&volume);
        pieces.group = 1;
        let (_, places) = pieces.row((x, edge), &volume);
        if let Some(&hit) = places.get(1) {
            (self.volume_hit, self.volume_track) = (hit, pieces.rail(hit));
        }

        // The middle of the window, whatever there is of it.
        let (x, y) = ((wide * 0.5).round(), (self.height * 0.5).round());
        let ten = (PLAY + TEN) * 0.5 + 22.0;
        let skip = ten + (TEN + SKIP) * 0.5 + 18.0;
        pieces.group = 2;
        let mut round = |control, off: f32, side| {
            pieces.round(control, (x + off * s, y), side, true);
        };
        let skips = several && wide >= snap(skip * 2.0 + SKIP + EDGE * 2.0);
        if skips {
            round(Control::Previous, -skip, SKIP);
        }
        let tens = wide >= snap(ten * 2.0 + TEN + EDGE * 2.0);
        if tens {
            round(Control::BackTen, -ten, TEN);
        }
        round(Control::PlayPause, 0.0, PLAY);
        if tens {
            round(Control::ForwardTen, ten, TEN);
        }
        if skips {
            round(Control::Next, skip, SKIP);
        }

        pieces.group = 3;
        let bottom = RectF::new(
            edge,
            self.height - edge - snap(PIECE_H),
            (wide - edge * 2.0).max(1.0),
            snap(PIECE_H),
        );
        let tools = [
            Cell::Button(Control::PlaylistToggle, CELL, true),
            Cell::Button(Control::SubtitlesMenu, CELL, true),
            Cell::Button(Control::SpeedMenu, 40.0, true),
            Cell::Button(Control::OptionsMenu, CELL, true),
        ];
        let y = bottom.y - snap(BETWEEN) - snap(PIECE_H);
        pieces.row((bottom.right() - pieces.wide(&tools), y), &tools);
        self.words_end = y;

        pieces.slab(bottom, bottom.height * 0.5, None);
        self.lay_timeline(pieces, bottom, snap(12.0));
        self.hud_capsule = bottom;
    }

    /// The time that went by, the timeline and what is left, in `row`.
    fn lay_timeline(&mut self, pieces: &mut Pieces, row: RectF, pad: f32) {
        let words = pieces.snap(56.0);
        self.time_elapsed_rect = RectF::new(row.x + pad, row.y, words, row.height);
        self.time_total_rect =
            RectF::new(row.right() - pad - words, row.y, words, row.height);
        let x = self.time_elapsed_rect.right();
        let hit = RectF::new(x, row.y, (self.time_total_rect.x - x).max(1.0), row.height);
        (self.seek_hit, self.seek_track) = (hit, pieces.rail(hit));
        pieces.control(Control::SeekBar, hit, true);
    }

    fn lay_song(&mut self, pieces: &mut Pieces, several: bool) {
        let s = self.scale;
        let snap = |dip: f32| (dip * s).round();
        let (edge, wide) = (snap(EDGE), self.room.width);
        let card_w = (wide * 0.72).round().clamp(snap(300.0), snap(560.0));
        let card_w = card_w.min((wide - edge * 2.0).max(1.0));
        let card = RectF::new(
            ((wide - card_w) * 0.5).round(),
            self.height - snap(16.0) - snap(CARD_H),
            card_w,
            snap(CARD_H),
        );
        pieces.slab(card, snap(CARD_RADIUS), None);
        self.hud_capsule = card;
        let time = RectF::new(card.x, card.y + snap(8.0), card.width, snap(28.0));
        self.lay_timeline(pieces, time, snap(18.0));

        let y = card.y + snap(59.0);
        let place = |x: f32, wide: f32, high: f32| {
            let (wide, high) = (snap(wide), snap(high));
            RectF::new((x - wide * 0.5).round(), (y - high * 0.5).round(), wide, high)
        };
        let (x, side) = (card.center_x(), snap(34.0));
        pieces.control(Control::Shuffle, place(card.x + snap(16.0) + side * 0.5, 34.0, 34.0), several);
        // With one song alone, back is to its beginning.
        pieces.control(Control::Previous, place(x - 54.0 * s, 34.0, 34.0), true);
        pieces.control(Control::PlayPause, place(x, 44.0, 44.0), true);
        pieces.control(Control::Next, place(x + 54.0 * s, 34.0, 34.0), several);
        let end = card.right() - snap(16.0);
        let bar = if card.width >= snap(360.0) { snap(84.0) } else { 0.0 };
        pieces.control(Control::Mute, place(end - bar - side * 0.5, 34.0, 34.0), true);
        if bar > 0.0 {
            let hit = RectF::new(end - bar, y - side * 0.5, bar, side);
            (self.volume_hit, self.volume_track) = (hit, pieces.rail(hit));
            pieces.control(Control::VolumeSlider, hit, true);
        }

        // The cover, as large as what is above the card has room for, and what it is called.
        let top = self.top_bar.bottom();
        let (gap, meta_h) = (snap(16.0), snap(64.0));
        let high = card.y - top;
        let side = (high - gap - meta_h - snap(24.0))
            .min(wide * 0.6)
            .clamp(snap(48.0), snap(300.0))
            .round();
        let y = (top + (high - side - gap - meta_h) * 0.5).max(top).round();
        self.cover = RectF::new(((wide - side) * 0.5).round(), y, side, side);
        let meta_w = (wide - snap(48.0)).max(1.0);
        self.audio_meta_rect = RectF::new(snap(24.0), self.cover.bottom() + gap, meta_w, meta_h);
    }

    fn lay_still(&mut self, pieces: &mut Pieces, still: StillControls) {
        let s = self.scale;
        let snap = |dip: f32| (dip * s).round();
        let (edge, wide) = (snap(EDGE), self.room.width);
        let (back, on) = (still.can_previous, still.can_next);
        let button = |control, wide| Cell::Button(control, wide, true);
        let full = button(Control::Fullscreen, CELL);
        let zoom = button(Control::ZoomMenu, CELL);
        // The words of each say how far it is, with the longest there can be of them.
        let cells: Vec<Cell> = match still.kind {
            StillKind::Picture => vec![
                button(Control::ZoomOut, CELL),
                Cell::Bar(Control::StillBar, 110.0),
                button(Control::ZoomIn, CELL),
                button(Control::ZoomLevel, 52.0),
                full,
            ],
            StillKind::Moving => vec![
                button(Control::PlayPause, CELL),
                Cell::Bar(Control::StillBar, 140.0),
                Cell::Words(118.0),
                zoom,
                full,
            ],
            StillKind::Pages => vec![
                Cell::Button(Control::Previous, CELL, back),
                Cell::Words(72.0),
                Cell::Bar(Control::StillBar, 120.0),
                Cell::Button(Control::Next, CELL, on),
                zoom,
                full,
            ],
            StillKind::Page => vec![
                button(Control::ZoomOut, CELL),
                button(Control::ZoomLevel, 52.0),
                button(Control::ZoomIn, CELL),
                full,
            ],
            StillKind::Words => vec![
                button(Control::ZoomOut, 36.0),
                button(Control::ZoomLevel, 52.0),
                button(Control::ZoomIn, 36.0),
                full,
            ],
        };
        // In a narrow window the slider gives way, and then the words.
        let mut cells = cells;
        let over = (pieces.wide(&cells) - (wide - edge * 2.0)).max(0.0) / s;
        if over > 0.0 {
            for cell in &mut cells {
                if let Cell::Bar(_, long) = cell {
                    *long = (*long - over).max(44.0);
                }
            }
            if pieces.wide(&cells) > wide - edge * 2.0 {
                cells.retain(|cell| !matches!(cell, Cell::Words(_)));
            }
        }
        let high = snap(PIECE_H);
        let x = ((wide - pieces.wide(&cells)) * 0.5).round();
        let (slab, places) = pieces.row((x, self.height - edge - high), &cells);
        self.hud_capsule = slab;
        for (cell, rect) in cells.iter().zip(places) {
            match cell {
                Cell::Bar(..) => self.still_track = pieces.rail(rect),
                Cell::Words(_) => self.still_text = rect,
                Cell::Button(..) => {}
            }
        }

        let at_sides = matches!(still.kind, StillKind::Picture | StillKind::Moving);
        if at_sides && (back || on) {
            let (y, far) = ((self.height * 0.5).round(), edge + TURN * 0.5 * s);
            pieces.group = 2;
            pieces.round(Control::Previous, (far, y), TURN, back);
            pieces.group = 3;
            pieces.round(Control::Next, (wide - far, y), TURN, on);
        }
    }

    fn lay_empty(&mut self, pieces: &mut Pieces) {
        let s = self.scale;
        let snap = |dip: f32| (dip * s).round();
        let (wide, top_h) = (self.room.width, self.top_bar.height);
        let card_w = snap(400.0).min((wide - snap(32.0)).max(200.0));
        let card_h = snap(220.0).min((self.height - top_h - snap(32.0)).max(150.0));
        let card = RectF::new(
            ((wide - card_w) * 0.5).round(),
            (top_h + ((self.height - top_h - card_h) * 0.48)).round(),
            card_w,
            card_h,
        );
        self.empty_card = card;
        let (open_w, open_h) = (snap(152.0), snap(34.0));
        let open = RectF::new(
            (card.center_x() - open_w * 0.5).round(),
            (card.bottom() - snap(24.0) - open_h).round(),
            open_w,
            open_h,
        );
        pieces.control(Control::OpenFile, open, true);
    }

    /// The buttons and the rows of the list, while it can be used.
    fn lay_list(&mut self, pieces: &mut Pieces, input: &LayoutInput) {
        let s = self.scale;
        let snap = |dip: f32| (dip * s).round();
        let (drawer, header_h) = (self.playlist_drawer, snap(46.0));
        let list = RectF::new(
            drawer.x,
            drawer.y + header_h,
            drawer.width,
            (drawer.height - header_h - snap(8.0)).max(0.0),
        );
        self.playlist_list_rect = list;
        if input.playlist_progress <= 0.5 {
            return;
        }
        pieces.are_there = true;
        let side = snap(28.0);
        let y = drawer.y + ((header_h - side) * 0.5).round();
        let mut x = drawer.right() - snap(12.0) - side;
        let mut buttons = Vec::with_capacity(3);
        for control in [Control::PlaylistAdd, Control::PlaylistShuffle, Control::PlaylistRepeat] {
            buttons.push((control, RectF::new(x, y, side, side)));
            x -= side + snap(4.0);
        }
        for (control, rect) in buttons.into_iter().rev() {
            pieces.control(control, rect, true);
        }
        let (row_h, pad) = (snap(PLAYLIST_ROW_H_DIP), snap(8.0));
        for idx in 0..input.playlist_len {
            let y = list.y + idx as f32 * row_h - input.playlist_scroll_px;
            if y + row_h < list.y || y > list.bottom() {
                continue;
            }
            let wide = (list.width - pad * 2.0).max(20.0);
            let row = RectF::new(list.x + pad, y.round(), wide, (row_h - snap(2.0)).max(16.0));
            pieces.control(Control::PlaylistRow(idx), row, true);
        }
    }

    /// Finds the topmost enabled control containing `(x, y)`.
    pub(crate) fn hit_test(&self, x: f32, y: f32) -> Option<Control> {
        self.controls
            .iter()
            .rev()
            .find(|c| c.enabled && c.there && c.rect.contains(x, y) && self.is_in_sight(c.control, y))
            .map(|c| c.control)
    }

    /// A row that is scrolled under the head of the list is not to be had there.
    fn is_in_sight(&self, control: Control, y: f32) -> bool {
        let list = self.playlist_list_rect;
        !matches!(control, Control::PlaylistRow(_)) || (y >= list.y && y < list.bottom())
    }

    /// Finds the rect for `control` regardless of enabled state (for painting dimmed disabled buttons).
    pub(crate) fn rect_of(&self, control: Control) -> Option<ControlRect> {
        self.controls.iter().find(|c| c.control == control).copied()
    }

    /// Returns all currently enabled focusable controls in Tab order.
    pub(crate) fn focusable_controls(&self) -> Vec<Control> {
        self.controls
            .iter()
            .filter(|c| c.enabled && c.there)
            .map(|c| c.control)
            .collect()
    }

    /// The piece of glass that `control` lies on.
    pub(crate) fn slab_of(&self, control: Control) -> Option<Slab> {
        let rect = self.rect_of(control)?.rect;
        let (x, y) = (rect.center_x(), rect.center_y());
        self.slabs.iter().find(|slab| slab.rect.contains(x, y)).copied()
    }

    /// Where what does not play shows: under the title, or on all of a full display.
    pub(crate) fn still_area(&self, full_screen: bool) -> RectF {
        let top = if full_screen {
            0.0
        } else {
            self.top_bar.bottom()
        };
        RectF::new(
            0.0,
            top,
            self.stage_rect.width,
            (self.height - top).max(1.0),
        )
    }

    /// Computes normalized seek fraction (`0.0..=1.0`) for pointer coordinate `x`.
    pub(crate) fn seek_fraction_at(&self, x: f32) -> f64 {
        f64::from(along(self.seek_track, x))
    }

    /// Computes normalized volume (`0.0..=1.0`) for pointer coordinate `x`.
    pub(crate) fn volume_at(&self, x: f32) -> f32 {
        along(self.volume_track, x)
    }

    /// How far along the slider of what does not play `x` is.
    pub(crate) fn still_fraction_at(&self, x: f32) -> f32 {
        along(self.still_track, x)
    }

    /// Calculates pixel-snapped popover bounds for scrub hover preview at normalized `fraction`.
    /// Audio-only files get a compact timestamp pill without any video thumbnail box; video files
    /// get a box as large as the preview it shows. It stands on the timeline.
    pub(crate) fn scrub_popover_rect(
        &self,
        fraction: f64,
        has_video: bool,
        thumb_w: u32,
        thumb_h: u32,
        has_chapter_label: bool,
    ) -> RectF {
        let s = self.scale;
        let snap = |dip: f32| (dip * s).round();
        let (pop_w, pop_h) = if has_video {
            let pad = snap(6.0);
            let label_h = snap(if has_chapter_label { 36.0 } else { 22.0 });
            // Dot for dot: the pictures come in the size they are shown in.
            let (img_w, img_h) = if thumb_w > 0 && thumb_h > 0 {
                (thumb_w as f32, thumb_h as f32)
            } else {
                (snap(160.0), snap(90.0))
            };
            // An upright film still leaves room for the time under it.
            let inner_w = img_w.max(snap(64.0));
            (inner_w + pad * 2.0, img_h + label_h + pad * 2.0)
        } else if has_chapter_label {
            (snap(152.0), snap(38.0))
        } else {
            (snap(72.0), snap(26.0))
        };

        let anchor_x =
            self.seek_track.x + self.seek_track.width * (fraction.clamp(0.0, 1.0) as f32);
        let margin = snap(EDGE);
        let x = (anchor_x - pop_w * 0.5)
            .clamp(margin, (self.room.width - pop_w - margin).max(margin))
            .round();
        let y = (self.hud_capsule.y - pop_h - snap(BETWEEN))
            .max(self.top_bar.bottom() + snap(6.0))
            .round();
        RectF::new(x, y, pop_w, pop_h)
    }

    /// Where the message with `words` that wide stands.
    pub(crate) fn banner_rect(&self, words: f32) -> RectF {
        let snap = |dip: f32| (dip * self.scale).round();
        let wide = (words + snap(32.0)).min((self.room.width - snap(32.0)).max(snap(120.0)));
        RectF::new(
            ((self.room.width - wide) * 0.5).round(),
            self.title_rect.bottom().max(self.top_bar.bottom()) + snap(10.0),
            wide.round(),
            snap(32.0),
        )
    }

    /// Returns whether `(x, y)` sits over controls that stay for as long as the pointer is there. The
    /// round ones in the middle do not: that is where the pointer is left.
    pub(crate) fn is_over_chrome(&self, x: f32, y: f32, playlist_visible: bool) -> bool {
        self.top_bar.contains(x, y)
            || self.slabs.iter().any(|slab| slab.button.is_none() && slab.rect.contains(x, y))
            || (playlist_visible && self.playlist_drawer.contains(x, y))
    }

    /// Returns whether `(x, y)` is on any of the glass.
    pub(crate) fn is_on_glass(&self, x: f32, y: f32) -> bool {
        self.slabs.iter().any(|slab| slab.rect.contains(x, y))
    }

    /// Returns the `VideoViewport` covering the stage area for subtitle compositing.
    pub(crate) fn subtitle_viewport(&self) -> VideoViewport {
        VideoViewport {
            x: self.stage_rect.x,
            y: self.stage_rect.y,
            width: self.stage_rect.width,
            height: self.stage_rect.height,
        }
    }

    /// Where `content` is painted. Plain words move above the controls while these show; pictures
    /// and styled subtitles have a place of their own on the film.
    pub(crate) fn subtitle_place(&self, content: &SubtitleRenderContent<'_>) -> VideoViewport {
        let mut place = self.subtitle_viewport();
        if self.hud_over_film && matches!(content, SubtitleRenderContent::Text(_)) {
            place.height = (self.words_end - place.y).clamp(0.0, place.height);
        }
        place
    }
}

/// How far along `rail` the point `x` is, from zero to one.
fn along(rail: RectF, x: f32) -> f32 {
    if rail.width <= 1.0 {
        return 0.0;
    }
    ((x - rail.x) / rail.width).clamp(0.0, 1.0)
}

/// Formats microseconds into compact `MM:SS` or `H:MM:SS` playback timestamps.
pub(crate) fn format_time_us(us: i64) -> String {
    let total_secs = (us.max(0) / 1_000_000) as u64;
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Formats playback speed cleanly (`1×`, `1.25×`, `1.5×`, `0.75×`).
pub(crate) fn format_speed(speed: PlaybackSpeed) -> String {
    let v = speed.as_f32();
    if (v - v.round()).abs() < 0.01 {
        format!("{:.0}\u{00D7}", v.round())
    } else if ((v * 10.0) - (v * 10.0).round()).abs() < 0.01 {
        format!("{v:.1}\u{00D7}")
    } else {
        format!("{v:.2}\u{00D7}")
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A window of `size` DIPs at `scale` with nothing in it.
    pub(in crate::media::ui) fn window(size: (f32, f32), scale: f32) -> LayoutInput {
        LayoutInput {
            width: (size.0 * scale) as u32,
            height: (size.1 * scale) as u32,
            dpi_scale: scale,
            full_screen: false,
            has_media: false,
            has_video: false,
            still: None,
            hud_alpha: 1.0,
            playlist_progress: 0.0,
            playlist_len: 1,
            playlist_scroll_px: 0.0,
        }
    }

    pub(in crate::media::ui) fn film(size: (f32, f32), scale: f32) -> LayoutInput {
        LayoutInput { has_media: true, has_video: true, ..window(size, scale) }
    }

    fn song(size: (f32, f32), scale: f32) -> LayoutInput {
        LayoutInput { has_media: true, ..window(size, scale) }
    }

    fn still(kind: StillKind, size: (f32, f32), scale: f32) -> LayoutInput {
        let still = Some(StillControls { kind, can_previous: false, can_next: true });
        LayoutInput { still, ..window(size, scale) }
    }

    const KINDS: [StillKind; 5] = [
        StillKind::Picture,
        StillKind::Moving,
        StillKind::Pages,
        StillKind::Page,
        StillKind::Words,
    ];
    /// The smallest window there is, the one it opens with and all of a display.
    const SIZES: [(f32, f32); 3] = [(640.0, 400.0), (1040.0, 640.0), (1920.0, 1080.0)];

    fn all_there_is() -> Vec<LayoutInput> {
        let mut all = Vec::new();
        for scale in [1.0_f32, 1.5, 2.0] {
            for size in SIZES {
                all.extend([window(size, scale), film(size, scale), song(size, scale)]);
                all.extend(KINDS.map(|kind| still(kind, size, scale)));
            }
        }
        let with = |change: fn(&mut LayoutInput)| {
            let changed = all.iter().map(move |input| {
                let mut input = *input;
                change(&mut input);
                input
            });
            changed.collect::<Vec<_>>()
        };
        let list = with(|input| (input.playlist_len, input.playlist_progress) = (30, 1.0));
        let full = with(|input| (input.playlist_len, input.full_screen) = (3, true));
        all.extend(list);
        all.extend(full);
        all
    }

    fn meet(a: RectF, b: RectF) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn each_piece_has_a_place_of_its_own_in_the_window_and_each_control_one_on_it() {
        for input in all_there_is() {
            let layout = Layout::compute(input);
            let (room, s) = (layout.room, layout.scale);
            for (i, slab) in layout.slabs.iter().enumerate() {
                let rect = slab.rect;
                assert!(rect.x >= 0.0 && rect.right() <= room.right(), "{input:?} {rect:?}");
                assert!(rect.y >= 0.0 && rect.bottom() <= layout.height, "{input:?} {rect:?}");
                assert_eq!((rect.x, rect.y), (rect.x.round(), rect.y.round()));
                for other in &layout.slabs[i + 1..] {
                    assert!(!meet(rect, other.rect), "{input:?}\n{rect:?}\n{:?}", other.rect);
                }
                if !input.full_screen {
                    let marbles = layout.chrome.traffic_lights.group_rect;
                    let marbles = RectF::new(marbles.x, marbles.y, marbles.width, marbles.height);
                    assert!(!meet(rect, marbles), "{input:?} {rect:?}");
                }
            }
            for (i, control) in layout.controls.iter().enumerate() {
                let (x, y) = (control.rect.center_x(), control.rect.center_y());
                let is_row = matches!(control.control, Control::PlaylistRow(_));
                if control.enabled && !(is_row && y >= layout.playlist_list_rect.bottom()) {
                    assert_eq!(layout.hit_test(x, y), Some(control.control), "{input:?}");
                }
                assert!(control.rect.width >= 24.0 * s && control.rect.height >= 14.0 * s);
                for other in &layout.controls[i + 1..] {
                    assert!(
                        !meet(control.rect, other.rect),
                        "{input:?}\n{control:?}\n{other:?}"
                    );
                }
            }
            if !input.has_media || input.has_video {
                continue;
            }
            // The cover and the name of a song stand between the title and the card.
            assert!(layout.cover.y >= layout.top_bar.bottom());
            assert!(layout.audio_meta_rect.bottom() <= layout.hud_capsule.y, "{input:?}");
        }
    }

    #[test]
    fn a_film_is_played_in_the_middle_and_moved_through_along_the_bottom() {
        for scale in [1.0_f32, 1.5, 2.0] {
            let layout = Layout::compute(film((1040.0, 640.0), scale));
            let place = |control| layout.rect_of(control).unwrap().rect;
            let play = place(Control::PlayPause);
            assert_eq!((play.center_x(), play.center_y()), (520.0 * scale, 320.0 * scale));
            assert_eq!(play.width, 76.0 * scale);
            let (back, on) = (place(Control::BackTen), place(Control::ForwardTen));
            assert_eq!(play.x - back.right(), on.x - play.right());
            assert_eq!(back.width, 52.0 * scale);
            let time = layout.hud_capsule;
            assert_eq!((time.x, time.right()), (14.0 * scale, 1026.0 * scale));
            assert_eq!(time.bottom(), 626.0 * scale);
            let full = place(Control::Fullscreen);
            assert!(full.y >= layout.chrome.traffic_lights.group_rect.bottom());
            // With one film alone there is no other to go to.
            assert!(layout.rect_of(Control::Next).is_none());
            let several = Layout::compute(LayoutInput {
                playlist_len: 2,
                ..film((1040.0, 640.0), scale)
            });
            assert!(several.rect_of(Control::Next).unwrap().rect.x > on.right());
            // Out in the open, the title gives way to what is beside it.
            let title = layout.title_rect;
            assert!(title.right() <= place(Control::Mute).x && title.width > 200.0 * scale);
        }
    }

    #[test]
    fn what_hides_catches_no_pointer_while_it_is_hidden() {
        for input in all_there_is() {
            let layout = Layout::compute(LayoutInput { hud_alpha: 0.0, ..input });
            let hides = input.still.is_some() || (input.has_media && input.has_video);
            let is_of_list = |c: &ControlRect| {
                use Control::{PlaylistAdd, PlaylistRepeat, PlaylistRow, PlaylistShuffle};
                matches!(c.control, PlaylistAdd | PlaylistRepeat | PlaylistRow(_) | PlaylistShuffle)
            };
            let mut there = layout.controls.iter().filter(|c| c.there);
            assert_eq!(there.all(is_of_list), hides, "{input:?}");
            let focusable = layout.focusable_controls();
            let only_list = focusable.iter().all(|&c| {
                use Control::{PlaylistAdd, PlaylistRepeat, PlaylistRow, PlaylistShuffle};
                matches!(c, PlaylistAdd | PlaylistRepeat | PlaylistRow(_) | PlaylistShuffle)
            });
            assert_eq!(only_list, hides, "{input:?}");
        }
    }

    #[test]
    fn each_kind_of_file_has_the_controls_it_needs() {
        let of = |kind| {
            let layout = Layout::compute(still(kind, (1040.0, 640.0), 1.0));
            layout.controls.iter().map(|c| c.control).collect::<Vec<_>>()
        };
        use Control::{Fullscreen, Next, PlayPause, Previous, StillBar, ZoomIn, ZoomLevel, ZoomMenu, ZoomOut};
        let all = [Previous, Next, PlayPause, StillBar, ZoomOut, ZoomIn, ZoomLevel, ZoomMenu];
        for (kind, has) in [
            (StillKind::Picture, vec![Previous, Next, StillBar, ZoomOut, ZoomIn, ZoomLevel]),
            (StillKind::Moving, vec![Previous, Next, PlayPause, StillBar, ZoomMenu]),
            (StillKind::Pages, vec![Previous, Next, StillBar, ZoomMenu]),
            (StillKind::Page, vec![ZoomOut, ZoomIn, ZoomLevel]),
            (StillKind::Words, vec![ZoomOut, ZoomIn, ZoomLevel]),
        ] {
            let there = of(kind);
            assert!(there.contains(&Fullscreen), "{kind:?}");
            for control in all {
                assert_eq!(there.contains(&control), has.contains(&control), "{kind:?} {control:?}");
            }
            for never in [Control::SeekBar, Control::VolumeSlider, Control::OpenFile] {
                assert!(!there.contains(&never), "{kind:?}");
            }
        }
    }

    #[test]
    fn a_slider_goes_from_one_end_to_the_other() {
        let layout = Layout::compute(film((1040.0, 640.0), 1.5));
        let ends = |rail: RectF| [rail.x - 9.0, rail.x, rail.center_x(), rail.right(), 9_999.0];
        assert_eq!(ends(layout.volume_track).map(|x| layout.volume_at(x)), [0.0, 0.0, 0.5, 1.0, 1.0]);
        assert_eq!(
            ends(layout.seek_track).map(|x| layout.seek_fraction_at(x)),
            [0.0, 0.0, 0.5, 1.0, 1.0]
        );
        let page = Layout::compute(still(StillKind::Pages, (640.0, 400.0), 1.0));
        assert_eq!(
            ends(page.still_track).map(|x| page.still_fraction_at(x)),
            [0.0, 0.0, 0.5, 1.0, 1.0]
        );
        // One that is not there does not divide by nothing.
        assert_eq!(page.volume_at(50.0), 0.0);
    }

    #[test]
    fn the_list_floats_over_a_film_and_beside_anything_else() {
        let open = |input: LayoutInput| {
            Layout::compute(LayoutInput { playlist_progress: 1.0, playlist_len: 60, ..input })
        };
        let layout = open(film((1040.0, 640.0), 1.0));
        assert_eq!(layout.stage_rect.width, 1040.0);
        assert!(layout.hud_capsule.right() < layout.playlist_drawer.x);
        assert_eq!(layout.playlist_drawer.right(), 1026.0);
        let layout = open(still(StillKind::Picture, (1040.0, 640.0), 1.0));
        assert_eq!(layout.stage_rect.width, layout.playlist_drawer.x);
        // A row that is scrolled under the head of the list, or out below it, is not to be had.
        let list = layout.playlist_list_rect;
        let x = list.center_x();
        assert!(layout.hit_test(x, list.bottom() + 1.0).is_none());
        assert_eq!(layout.hit_test(x, list.y + 5.0), Some(Control::PlaylistRow(0)));
    }

    #[test]
    fn the_pointer_keeps_the_controls_but_not_from_the_middle_of_a_film() {
        let layout = Layout::compute(film((1040.0, 640.0), 1.0));
        let bar = layout.hud_capsule;
        assert!(layout.is_over_chrome(bar.center_x(), bar.center_y(), false));
        assert!(!layout.is_over_chrome(520.0, 320.0, false));
        assert!(layout.is_on_glass(520.0, 320.0));
        let list = layout.playlist_drawer;
        assert!(!layout.is_over_chrome(list.x + 20.0, 320.0, false));
    }

    #[test]
    fn words_go_above_the_controls_while_these_show_and_come_back() {
        let shown = |hud_alpha| {
            Layout::compute(LayoutInput { hud_alpha, ..film((1040.0, 640.0), 1.0) })
        };
        let words = SubtitleRenderContent::Text(Vec::new());
        let (with, without) = (shown(1.0), shown(0.0));
        let place = with.subtitle_place(&words);
        let tools = with.slab_of(Control::SubtitlesMenu).unwrap().rect;
        assert_eq!(place.y + place.height, tools.y);
        assert_eq!(without.subtitle_place(&words), without.subtitle_viewport());
        // What has a place of its own on the film stays there.
        let own = with.subtitle_place(&SubtitleRenderContent::Empty);
        assert_eq!(own, with.subtitle_viewport());
    }

    #[test]
    fn the_preview_stands_on_the_timeline_and_stays_in_the_window() {
        for scale in [1.0_f32, 1.5, 2.0] {
            let layout = Layout::compute(film((960.0, 600.0), scale));
            for fraction in [0.0, 0.5, 1.0] {
                let pop = layout.scrub_popover_rect(fraction, true, 240, 135, true);
                assert!(pop.x >= 0.0 && pop.right() <= layout.room.width);
                assert!(pop.bottom() < layout.hud_capsule.y);
            }
            let song = Layout::compute(song((960.0, 600.0), scale));
            let audio_pill = song.scrub_popover_rect(0.5, false, 0, 0, false);
            let audio_chapter = song.scrub_popover_rect(0.5, false, 0, 0, true);
            let video_pop = layout.scrub_popover_rect(0.5, true, 0, 0, false);
            assert!(audio_pill.height < 40.0 * scale && audio_pill.width < video_pop.width);
            assert!(audio_chapter.height > audio_pill.height);
            assert!(audio_chapter.height < video_pop.height * 0.5);
        }
    }

    #[test]
    fn times_and_speeds_read_cleanly() {
        assert_eq!(format_time_us(0), "00:00");
        assert_eq!(format_time_us(65_000_000), "01:05");
        assert_eq!(format_time_us(3_661_000_000), "1:01:01");
        assert_eq!(format_speed(PlaybackSpeed::new(1.0)), "1\u{00D7}");
        assert_eq!(format_speed(PlaybackSpeed::new(1.5)), "1.5\u{00D7}");
        assert_eq!(format_speed(PlaybackSpeed::new(1.25)), "1.25\u{00D7}");
    }
}
