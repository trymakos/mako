//! What of a page went out at its top goes on under the toolbar, blurred, as in Safari. The engine
//! draws nothing past the page's own edge, so what it showed is kept here, small (it is only ever seen
//! out of focus), by how far down the page it is.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// So many of the window's points to a row, and to a column, of what is kept.
pub(super) const GRAIN: f32 = 4.0;
/// The rows kept of the page in front (four thousand points of it), and of one that is not.
const MOST: usize = 1024;
const FEW: usize = 96;
/// The columns kept of a row, of a page wider than its window.
const WIDEST: i32 = 4096;
/// The blurred ones kept, on each side of where the page begins: what is under the toolbar and more.
const SOFT: i32 = 64;
/// While a page scrolls it is seen again once it went this much of its own height or width, or this long
/// after the last time: what goes under the toolbar was in the last picture of it, or was there before.
const SEEN_AGAIN: f32 = 0.5;
const SEEN_FOR: Duration = Duration::from_millis(400);
/// How far the blur reaches, in rows, each of the [`PASSES`] times it is done: 10 points in all.
const REACH: usize = 2;
const PASSES: usize = 3;
/// Extra separable box passes on top of `blur10` to reach Apple's `blurFill.blurRadius = 16.0` DIP.
const WIDE_REACH: usize = 3;
const WIDE_PASSES: usize = 2;
/// How much of the page is seen at the window's top edge, and where the page begins.
const FAR: f32 = 0.14;
const NEAR: f32 = 0.36;
/// What goes through glass comes out a little richer in colour.
const RICHER: f32 = 1.4;
/// The brightest the toolbar gets under light text, and the darkest under dark text.
const UNDER_LIGHT: f32 = 112.0;
const UNDER_DARK: f32 = 158.0;
/// What adds nothing to a colour, in a channel of what [`Past::through`] draws.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) const NOTHING: u32 = 0x80;

/// What a page says of itself while it scrolls (`under_bar.js`), in the screen's pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Scrolled {
    pub down: f64,
    pub across: f64,
    /// It is a new page: nothing of the one before it is above it.
    pub begun: bool,
    /// It stopped.
    pub still: bool,
    /// Two fingers made it larger than its window: where it is says little.
    pub pinched: bool,
    /// How tall what stays at its top is, and whether that hides what goes under it.
    pub head: f32,
    pub solid: bool,
    /// Its own colour.
    pub back: Option<u32>,
    /// How wide its scroll bar is.
    pub bar: f32,
    /// How wide all of it is, in points of its own: laid out anew, or a picture made larger, it is
    /// another. Zero when it did not say.
    pub wide: f32,
}

/// What `message`, a page's, says of how it scrolls, if it is about that.
pub(super) fn said(message: &str) -> Option<Scrolled> {
    if !message.starts_with(r#"{"sonari":"scroll""#) {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(message).ok()?;
    let number = |name: &str, most: f64| v[name].as_f64().filter(|n| n.is_finite()).unwrap_or(0.0).clamp(0.0, most);
    Some(Scrolled {
        down: number("y", 1e9),
        across: number("x", 1e9),
        begun: v["begun"] == true,
        still: v["still"] == true,
        pinched: v["pinched"] == true,
        head: number("head", 1e5) as f32,
        solid: v["solid"] == true,
        back: v["back"].as_str().and_then(shell_core::sonari::parse_css_color),
        bar: number("bar", 100.0) as f32,
        wide: number("wide", 1e7) as f32,
    })
}

/// How much larger two fingers on the trackpad would make the page, if `message` is about that.
pub(super) fn fingers(message: &str) -> Option<f32> {
    if !message.starts_with(r#"{"sonari":"pinch""#) {
        return None;
    }
    let by = serde_json::from_str::<serde_json::Value>(message).ok()?["by"].as_f64()?;
    Some(by.clamp(-1.0, 1.0) as f32)
}

/// A small picture of all of the page that is seen, its lengths in points.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shot<'a> {
    pub wide: usize,
    pub tall: usize,
    pub pixels: &'a [u32],
    /// How far down the page its first row is, and how far across its first column.
    pub down: f32,
    pub across: f32,
    pub width: f32,
    pub height: f32,
    /// What stays at the top hides the page as far as here.
    pub head: f32,
    pub bar: f32,
}

/// The toolbar the page is seen through, its lengths in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Band {
    pub down: f32,
    pub across: f32,
    pub tall: f32,
    /// Its own colour, and whether what is written on it is light.
    pub colour: u32,
    pub dark: bool,
    /// The page's own colour: where it shows nothing else the toolbar stays as it is.
    pub back: u32,
}

/// Where and when a page was last seen, its lengths in points.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen {
    pub down: f32,
    pub across: f32,
    pub width: f32,
    pub height: f32,
    pub at: Instant,
}

impl Seen {
    /// Whether a page that is now `across` and `down` is to be seen again at `now`.
    pub(super) fn is_past(&self, (across, down): (f32, f32), now: Instant) -> bool {
        (down - self.down).abs() > self.height * SEEN_AGAIN
            || (across - self.across).abs() > self.width * SEEN_AGAIN
            || now.saturating_duration_since(self.at) > SEEN_FOR
    }
}

/// A row of a page: as it was seen, and blurred along itself from when that is first asked for. It is
/// under the toolbar for many frames, and the same in each. Of a page wider than its window it has all
/// that was seen, from the page's column `first` on.
#[derive(Debug, Default)]
struct Row {
    first: i32,
    seen: Vec<u32>,
    soft: OnceCell<Vec<[f32; 3]>>,
}

impl Row {
    /// Puts `fresh` where it is, from column `first`: with what there is, or in its place when the two do
    /// not meet.
    fn lay(&mut self, first: i32, fresh: &[u32]) {
        self.soft.take();
        let end = first + fresh.len() as i32;
        let (from, to) = (self.first.min(first), (self.first + self.seen.len() as i32).max(end));
        let apart = first > self.first + self.seen.len() as i32 || end < self.first;
        if self.seen.is_empty() || apart || to - from > WIDEST {
            self.first = first;
            self.seen.clear();
            self.seen.extend_from_slice(fresh);
            return;
        }
        self.seen.splice(0..0, std::iter::repeat_n(0, (self.first - from) as usize));
        self.first = from;
        self.seen.resize((to - from) as usize, 0);
        self.seen[(first - from) as usize..][..fresh.len()].copy_from_slice(fresh);
    }

    fn soft(&self) -> &[[f32; 3]] {
        self.soft.get_or_init(|| {
            let mut line: Vec<[f32; 3]> = self.seen.iter().map(|&pixel| parts(pixel)).collect();
            let mut out = Vec::with_capacity(line.len());
            for _ in 0..PASSES {
                smooth(&line, &mut out);
                std::mem::swap(&mut line, &mut out);
            }
            line
        })
    }
}

/// What a page had where it was seen, row by row.
#[derive(Debug, Default)]
pub(super) struct Past {
    wide: usize,
    /// How wide each column is, in points.
    pitch: f32,
    rows: BTreeMap<i32, Row>,
    /// What there is is of another page, or of this one laid out anew: it goes once there is more.
    old: bool,
}

/// What [`Past::through`] and [`Past::backdrop`] work with, kept from one frame to the next.
#[derive(Debug, Default)]
pub(super) struct Work {
    field: Vec<[f32; 3]>,
    next: Vec<[f32; 3]>,
    sum: Vec<[f32; 3]>,
    wide: Vec<[f32; 3]>,
    line: Vec<[f32; 3]>,
}

fn parts(colour: u32) -> [f32; 3] {
    [16, 8, 0].map(|at| (colour >> at & 0xFF) as f32)
}

/// How bright a colour, or a change of one, looks.
fn light([r, g, b]: [f32; 3]) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

/// `a` toward `b` by `t` of 256.
fn between(a: u32, b: u32, t: u32) -> u32 {
    let two = |a: u32, b: u32| ((a & 0x00FF_00FF) * (256 - t) + (b & 0x00FF_00FF) * t) >> 8 & 0x00FF_00FF;
    two(a, b) | two(a >> 8, b >> 8) << 8
}

/// Blurs `line` into `out`, each the mean of those `reach` around it; its ends go on as they are.
fn smooth_reach(line: &[[f32; 3]], out: &mut Vec<[f32; 3]>, reach: usize) {
    let last = line.len() as isize - 1;
    let at = |n: isize| line[n.clamp(0, last) as usize];
    let reach = reach as isize;
    let part = 1.0 / (2 * reach + 1) as f32;
    let mut sum = [0.0f32; 3];
    for n in -reach..=reach {
        (0..3).for_each(|c| sum[c] += at(n)[c]);
    }
    out.clear();
    for n in 0..=last {
        out.push(sum.map(|s| s * part));
        let (enters, leaves) = (at(n + reach + 1), at(n - reach));
        (0..3).for_each(|c| sum[c] += enters[c] - leaves[c]);
    }
}

/// Blurs `line` into `out`, each the mean of those [`REACH`] around it; its ends go on as they are.
fn smooth(line: &[[f32; 3]], out: &mut Vec<[f32; 3]>) {
    smooth_reach(line, out, REACH);
}

/// Blurs `field`, rows of `wide` cells, up and down with radius `reach`: a whole row at a time,
/// which is as it lies in memory.
fn smooth_down_reach(field: &mut Vec<[f32; 3]>, wide: usize, sum: &mut Vec<[f32; 3]>, next: &mut Vec<[f32; 3]>, reach: usize) {
    let last = (field.len() / wide) as isize - 1;
    let row = |n: isize| &field[n.clamp(0, last) as usize * wide..][..wide];
    let reach = reach as isize;
    let part = 1.0 / (2 * reach + 1) as f32;
    sum.clear();
    sum.resize(wide, [0.0; 3]);
    for n in -reach..=reach {
        for (sum, cell) in sum.iter_mut().zip(row(n)) {
            (0..3).for_each(|c| sum[c] += cell[c]);
        }
    }
    next.clear();
    for n in 0..=last {
        next.extend(sum.iter().map(|sum| sum.map(|s| s * part)));
        for ((sum, enters), leaves) in sum.iter_mut().zip(row(n + reach + 1)).zip(row(n - reach)) {
            (0..3).for_each(|c| sum[c] += enters[c] - leaves[c]);
        }
    }
    std::mem::swap(field, next);
}

/// Blurs `field`, rows of `wide` cells, up and down as [`smooth`] does along one: a whole row at a time,
/// which is as it lies in memory.
fn smooth_down(field: &mut Vec<[f32; 3]>, wide: usize, sum: &mut Vec<[f32; 3]>, next: &mut Vec<[f32; 3]>) {
    smooth_down_reach(field, wide, sum, next, REACH);
}

fn pack_rgb([r, g, b]: [f32; 3]) -> u32 {
    0xFF00_0000
        | ((r.round().clamp(0.0, 255.0) as u32) << 16)
        | ((g.round().clamp(0.0, 255.0) as u32) << 8)
        | (b.round().clamp(0.0, 255.0) as u32)
}

impl Past {
    /// What there is is of something else now: it stays only until there is a new picture.
    pub(super) fn outdate(&mut self) {
        self.old = true;
    }

    pub(super) fn forget(&mut self) {
        self.rows.clear();
        self.old = false;
    }

    /// The page went to the back: only what is by its place, `down`, stays.
    pub(super) fn shrink(&mut self, down: f32) {
        self.keep(FEW, down);
    }

    /// At most `most` rows stay, the nearest to `down`.
    fn keep(&mut self, most: usize, down: f32) {
        let here = (down / GRAIN) as i32;
        while self.rows.len() > most {
            let (Some(&first), Some(&last)) = (self.rows.keys().next(), self.rows.keys().next_back()) else {
                return;
            };
            self.rows.remove(if here - first > last - here { &first } else { &last });
        }
    }

    /// Keeps what `shot` shows of the page.
    pub(super) fn take(&mut self, shot: Shot<'_>) {
        if shot.wide == 0 || shot.tall < 2 || shot.pixels.len() < shot.wide * shot.tall || shot.height <= 0.0 || shot.width <= 0.0 {
            return;
        }
        if self.wide != shot.wide || self.old {
            self.forget();
            self.wide = shot.wide;
        }
        self.pitch = shot.width / shot.wide as f32;
        let step = shot.height / shot.tall as f32;
        // The page's scroll bar is no part of it.
        let clear = ((shot.wide as f32 * (1.0 - shot.bar / shot.width)) as usize).clamp(1, shot.wide);
        // The page's own columns there, and how far into one of the picture's each is.
        let start = shot.across.max(0.0) / self.pitch;
        let column = start.ceil();
        let aside = ((column - start) * 256.0) as u32;
        let mut fresh = Vec::with_capacity(clear);
        let first = ((shot.down + shot.head + step * 0.5) / GRAIN - 0.5).ceil().max(0.0) as i32;
        for row in first.. {
            let y = (row as f32 + 0.5) * GRAIN - shot.down;
            let from = y / step - 0.5;
            if from > (shot.tall - 1) as f32 {
                break;
            }
            let from = from.max(0.0);
            let (n, t) = (from as usize, (from.fract() * 256.0) as u32);
            let above = &shot.pixels[n * shot.wide..][..shot.wide];
            let below = &shot.pixels[(n + 1).min(shot.tall - 1) * shot.wide..][..shot.wide];
            fresh.clear();
            fresh.extend(above.iter().zip(below).take(clear).map(|(&a, &b)| between(a, b, t)));
            if aside > 0 {
                (1..clear).for_each(|n| fresh[n - 1] = between(fresh[n - 1], fresh[n], aside));
                fresh.truncate((clear - 1).max(1));
            }
            self.rows.entry(row).or_default().lay(column as i32, &fresh);
        }
        self.keep(MOST, shot.down);
        // What went far from the toolbar is blurred again if it comes back.
        let here = (shot.down / GRAIN) as i32;
        for (_, row) in self.rows.iter_mut().filter(|(n, _)| (*n - here).abs() > SOFT) {
            row.soft.take();
        }
    }

    /// Row `n` of the page. Of what was never seen, above what was, the rest is the likeness: it goes
    /// on as in a mirror. `None` above the page's own top.
    fn row(&self, n: i32) -> Option<&Row> {
        if n < 0 {
            return None;
        }
        if let Some(row) = self.rows.get(&n) {
            return Some(row);
        }
        let nearest = self.rows.range(n..).next().or_else(|| self.rows.range(..n).next_back());
        let (&edge, row) = nearest?;
        Some(self.rows.get(&(2 * edge - n)).unwrap_or(row))
    }

    /// The colour of the page `down` it, from `from` to `to` across it, all in points; `None` before
    /// anything of it was seen.
    pub(super) fn mean(&self, down: f32, from: f32, to: f32) -> Option<[f32; 3]> {
        if self.pitch <= 0.0 {
            return None;
        }
        let row = self.row((down / GRAIN).floor().max(0.0) as i32)?;
        let last = row.seen.len().checked_sub(1)?;
        let [from, to] = [from, to].map(|x| x / self.pitch - row.first as f32);
        let start = (from.max(0.0) as usize).min(last);
        let end = (to.max(0.0).ceil() as usize).clamp(start + 1, last + 1);
        let (mut sum, mut whole) = ([0.0f32; 3], 0.0);
        for (n, &colour) in row.seen.iter().enumerate().take(end).skip(start) {
            // As much of a column as is between them.
            let much = to.min(n as f32 + 1.0) - from.max(n as f32);
            if much > 0.0 {
                let is = parts(colour);
                (0..3).for_each(|c| sum[c] += is[c] * much);
                whole += much;
            }
        }
        // Past what is seen of it, the last there is goes on.
        Some(if whole > 0.0 { sum.map(|c| c / whole) } else { parts(row.seen[start]) })
    }

    /// What the page adds to the toolbar's colours, for each of its points: opaque, with
    /// [`NOTHING`] in a channel where it adds none. One column more than the page has on each side, and
    /// one row more above and below, for the edges to be drawn without what is past them; the last row
    /// but one is where the page begins. Its width and height; `None` when there is nothing to be seen.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn through(&self, band: Band, work: &mut Work, out: &mut Vec<u32>) -> Option<(usize, usize)> {
        let wide = self.wide;
        let tall = (band.tall / GRAIN).ceil() as usize;
        if wide == 0 || tall == 0 || self.rows.is_empty() || band.down <= 0.0 {
            return None;
        }
        // What the blur reaches above the toolbar's top edge; under the page's the last row goes on.
        let over = REACH * PASSES;
        let lines = over + tall;
        let back = parts(band.back);
        let start = band.across.max(0.0) / self.pitch;
        let (column, aside) = (start.floor() as i32, start.fract());
        let field = &mut work.field;
        field.clear();
        field.resize(lines * wide, [0.0; 3]);
        for n in 0..lines {
            // The row's middle, from the page's top.
            let y = band.down + (n as f32 - lines as f32 + 0.5) * GRAIN;
            let at = y / GRAIN - 0.5;
            let (row, t) = (at.floor(), at - at.floor());
            let into = &mut field[n * wide..][..wide];
            for (part, row) in [(1.0 - t, self.row(row as i32)), (t, self.row(row as i32 + 1))] {
                let Some(row) = row.filter(|_| part > 0.0) else {
                    continue;
                };
                // Past what was seen of it, its ends go on.
                let (soft, from) = (row.soft(), column - row.first);
                let last = soft.len() as i32 - 1;
                for (x, cell) in (from..).zip(into.iter_mut()) {
                    let (is, next) = (soft[x.clamp(0, last) as usize], soft[(x + 1).clamp(0, last) as usize]);
                    (0..3).for_each(|c| cell[c] += (is[c] + (next[c] - is[c]) * aside - back[c]) * part);
                }
            }
        }
        for _ in 0..PASSES {
            smooth_down(field, wide, &mut work.sum, &mut work.next);
        }
        let own = light(parts(band.colour));
        // How much brighter, and how much darker, it may get with what is on it still read.
        let (up, down) = if band.dark { ((UNDER_LIGHT - own).max(0.0), 255.0) } else { (255.0, (own - UNDER_DARK).max(0.0)) };
        out.clear();
        let mut seen = false;
        for n in std::iter::once(0).chain(0..tall).chain(std::iter::once(tall - 1)) {
            let t = (n as f32 + 0.5) / tall as f32;
            let through = FAR + (NEAR - FAR) * t * t * (3.0 - 2.0 * t);
            let row = &field[(over + n) * wide..][..wide];
            for x in std::iter::once(0).chain(0..wide).chain(std::iter::once(wide - 1)) {
                let change = row[x].map(|c| c * through);
                let l = light(change);
                let room = if l > 0.0 { up } else { down };
                let fits = if l.abs() > room { room / l.abs() } else { 1.0 };
                let pixel = change.iter().fold(0xFF, |all, &c| {
                    let c = (l + (c - l) * RICHER) * fits;
                    all << 8 | (NOTHING as f32 + c).round().clamp(0.0, 255.0) as u32
                });
                seen |= pixel != 0xFF80_8080;
                out.push(pixel);
            }
        }
        seen.then_some((wide + 2, tall + 2))
    }

    /// Two real blurred optical planes of what sits behind the toolbar, for Apple's `glassBackground`
    /// pipeline:
    /// - `blur10` (`r ≈ 10 DIP`, 3 separable box passes at `GRAIN = 4` DIP): primary refraction and
    ///   chromatic aberration source.
    /// - `blur16` (`r ≈ 16 DIP`, +2 wide passes): Apple's `blurFill` (`r = 16`) and `edgeBleed`
    ///   source.
    ///
    /// It is made of the rows of the page that went under the toolbar, and of `band.colour` above the
    /// page's own top. At the top nothing is there yet, and the bar is of its own colour whatever the
    /// page begins with: a photo, a gradient, a coloured heading that goes away with it. Safari 27.2's
    /// is, and nothing jumps when the page is scrolled or comes back. `None` when there is nothing to
    /// be seen: such a bar costs nothing.
    pub(super) fn backdrop(
        &self,
        band: Band,
        work: &mut Work,
        blur10: &mut Vec<u32>,
        blur16: &mut Vec<u32>,
    ) -> Option<(usize, usize)> {
        let wide = self.wide;
        let tall = (band.tall / GRAIN).ceil() as usize;
        if wide == 0 || tall == 0 || self.pitch <= 0.0 {
            return None;
        }
        let own = parts(band.colour);
        let start = band.across.max(0.0) / self.pitch;
        let (column, aside) = (start.floor() as i32, start.fract());

        if band.down <= 0.0 || self.rows.is_empty() {
            return None;
        }
        let over = REACH * PASSES;
        let lines = over + tall;
        let field = &mut work.field;
        field.clear();
        field.resize(lines * wide, [0.0; 3]);
        for n in 0..lines {
            let y = band.down + (n as f32 - lines as f32 + 0.5) * GRAIN;
            let at = y / GRAIN - 0.5;
            let (row_idx, t) = (at.floor(), at - at.floor());
            let into = &mut field[n * wide..][..wide];
            for (part, row) in [(1.0 - t, self.row(row_idx as i32)), (t, self.row(row_idx as i32 + 1))] {
                if part <= 0.0 {
                    continue;
                }
                let Some(row) = row else {
                    for cell in into.iter_mut() {
                        (0..3).for_each(|c| cell[c] += own[c] * part);
                    }
                    continue;
                };
                let (soft, from) = (row.soft(), column - row.first);
                let last = soft.len() as i32 - 1;
                for (x, cell) in (from..).zip(into.iter_mut()) {
                    let (is, next) = (soft[x.clamp(0, last) as usize], soft[(x + 1).clamp(0, last) as usize]);
                    (0..3).for_each(|c| cell[c] += (is[c] + (next[c] - is[c]) * aside) * part);
                }
            }
        }
        for _ in 0..PASSES {
            smooth_down(field, wide, &mut work.sum, &mut work.next);
        }
        let visible = &field[over * wide..(over + tall) * wide];
        let mut varied = false;
        for &px in visible {
            if (0..3).any(|c| (px[c] - own[c]).abs() > 3.5) {
                varied = true;
                break;
            }
        }
        if !varied {
            return None;
        }
        // Apply Apple's `NSScrollPocket` progressive smoked/frosted veil so the open toolbar
        // background and the refracting `NSGlassEffectView` capsules sample the exact same
        // optically coherent pocket (smoked dark glass in Dark, airy frosted glass in Light,
        // never turning neon yellow/pink over bright scrolled thumbnails).
        let pocket = |src: &[[f32; 3]], out: &mut Vec<u32>| {
            out.clear();
            out.reserve(wide * tall);
            for n in 0..tall {
                let t = (n as f32 + 0.5) / tall as f32;
                let s = t * t * (3.0 - 2.0 * t);
                let w = if band.dark { 0.26 + 0.22 * s } else { 0.32 + 0.28 * s };
                let row = &src[n * wide..(n + 1) * wide];
                for &px in row {
                    let mut c = [
                        own[0] + (px[0] - own[0]) * w,
                        own[1] + (px[1] - own[1]) * w,
                        own[2] + (px[2] - own[2]) * w,
                    ];
                    let luma = light(c);
                    if band.dark && luma > 125.0 {
                        let scale = (125.0 + (luma - 125.0) * 0.25) / luma;
                        c = [c[0] * scale, c[1] * scale, c[2] * scale];
                    } else if !band.dark && luma < 155.0 {
                        let lift = (155.0 - luma) * 0.45;
                        c = [(c[0] + lift).min(255.0), (c[1] + lift).min(255.0), (c[2] + lift).min(255.0)];
                    }
                    out.push(pack_rgb(c));
                }
            }
        };
        pocket(visible, blur10);

        // Build `blur16` (`r ≈ 16` DIP) from the visible `blur10` grid via 2 extra wide passes.
        let wide_buf = &mut work.wide;
        wide_buf.clear();
        wide_buf.extend_from_slice(visible);
        for y in 0..tall {
            let row = &mut wide_buf[y * wide..][..wide];
            for _ in 0..WIDE_PASSES {
                smooth_reach(row, &mut work.line, WIDE_REACH);
                row.copy_from_slice(&work.line);
            }
        }
        for _ in 0..WIDE_PASSES {
            smooth_down_reach(wide_buf, wide, &mut work.sum, &mut work.next, WIDE_REACH);
        }
        pocket(wide_buf, blur16);
        Some((wide, tall))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: u32 = 0xFF_FFFFFF;
    const BLACK: u32 = 0xFF_000000;

    /// A page `wide` columns across whose row `n` is `colour(n)`, seen from `down` for `height` points.
    fn see(past: &mut Past, wide: usize, down: f32, height: f32, head: f32, colour: impl Fn(i32) -> u32) {
        see_from(past, wide, (0.0, down), height, head, |_, n| colour(n));
    }

    /// The same of one seen from `across` too, whose row `n` is `colour(c, n)` in column `c`.
    fn see_from(past: &mut Past, wide: usize, (across, down): (f32, f32), height: f32, head: f32, colour: impl Fn(i32, i32) -> u32) {
        let tall = (height / GRAIN) as usize;
        let place = |from: f32, n: usize| ((from + n as f32 * GRAIN) / GRAIN).floor() as i32;
        let pixels: Vec<u32> = (0..tall * wide)
            .map(|n| if ((n / wide) as f32) * GRAIN < head { 0xFF_FF0000 } else { colour(place(across, n % wide), place(down, n / wide)) })
            .collect();
        past.take(Shot { wide, tall, pixels: &pixels, down, across, width: wide as f32 * GRAIN, height, head, bar: 0.0 });
    }

    fn band(down: f32) -> Band {
        Band { down, across: 0.0, tall: 52.0, colour: WHITE, dark: false, back: WHITE }
    }

    /// The middle column of what is seen through `band`, from the top edge to the page's.
    fn column(past: &Past, band: Band) -> Vec<u32> {
        let mut out = Vec::new();
        let Some((wide, tall)) = past.through(band, &mut Work::default(), &mut out) else {
            return Vec::new();
        };
        (1..tall - 1).map(|y| out[y * wide + wide / 2] & 0xFF).collect()
    }

    #[test]
    fn at_the_top_of_a_page_there_is_nothing_to_be_seen() {
        let mut past = Past::default();
        assert!(column(&past, band(0.0)).is_empty());
        see(&mut past, 8, 0.0, 400.0, 0.0, |_| BLACK);
        assert!(column(&past, band(0.0)).is_empty());
        // Its first points come in at the page's edge, and the rest is as it was.
        let come = column(&past, band(16.0));
        assert_eq!(come[0], NOTHING);
        assert!(*come.last().unwrap() < NOTHING - 20, "{come:?}");
        assert!(come.windows(2).all(|two| two[1] <= two[0]), "{come:?}");
    }

    #[test]
    fn a_page_of_its_own_colour_changes_nothing() {
        let mut past = Past::default();
        see(&mut past, 8, 0.0, 400.0, 0.0, |_| WHITE);
        assert!(column(&past, band(200.0)).is_empty());
    }

    #[test]
    fn what_went_out_is_where_the_page_had_it() {
        let mut past = Past::default();
        // Black from 100 points down to 140, and seen before it goes out.
        let page = |n: i32| if (25..35).contains(&n) { BLACK } else { WHITE };
        see(&mut past, 8, 0.0, 400.0, 0.0, page);
        let darkest = |down: f32| {
            let all = column(&past, band(down));
            all.iter().enumerate().min_by_key(|(_, v)| **v).map(|(n, _)| n).unwrap()
        };
        // Its middle, 120, is 26 points up from the page's edge, and goes up as the page does. More of
        // it is seen by that edge, so the darkest of it is a little nearer.
        assert!((6..=8).contains(&darkest(146.0)), "{}", darkest(146.0));
        assert!(darkest(130.0) > darkest(146.0) && darkest(146.0) > darkest(160.0));
        assert!(column(&past, band(300.0)).is_empty(), "all of it is gone");
    }

    #[test]
    fn half_a_row_moves_it_by_half_a_row() {
        let mut past = Past::default();
        see(&mut past, 8, 0.0, 400.0, 0.0, |n| if n < 30 { BLACK } else { WHITE });
        let sum = |down: f32| column(&past, band(down)).iter().sum::<u32>();
        let (a, half, b) = (sum(130.0), sum(132.0), sum(134.0));
        assert!(a < half && half < b, "{a} {half} {b}");
    }

    #[test]
    fn what_stays_at_the_top_is_not_taken_for_the_page() {
        let mut past = Past::default();
        see(&mut past, 8, 0.0, 400.0, 0.0, |_| WHITE);
        // With a heading 60 points tall over it, further down.
        see(&mut past, 8, 100.0, 400.0, 60.0, |_| WHITE);
        assert!(column(&past, band(160.0)).is_empty(), "none of its red is there");
    }

    #[test]
    fn what_was_never_seen_goes_on_from_what_was() {
        let mut past = Past::default();
        see(&mut past, 8, 4000.0, 400.0, 0.0, |_| BLACK);
        let all = column(&past, band(4000.0));
        assert!(all.iter().all(|&v| v < NOTHING), "{all:?}");
    }

    #[test]
    fn more_is_seen_by_the_page_than_at_the_windows_edge() {
        let mut past = Past::default();
        see(&mut past, 8, 0.0, 400.0, 0.0, |_| BLACK);
        let all = column(&past, band(300.0));
        let (top, end) = (NOTHING - all[0], NOTHING - all.last().unwrap());
        assert!((30..45).contains(&top), "{top}");
        assert!((85..=97).contains(&end), "{end}");
    }

    #[test]
    fn what_is_written_on_the_toolbar_is_always_read() {
        let mut past = Past::default();
        see(&mut past, 8, 0.0, 400.0, 0.0, |n| if n < 50 { WHITE } else { BLACK });
        for (colour, dark) in [(0xFF_1C1C1E, true), (0xFF_C8102E, true), (0xFF_FBFBFB, false), (0xFF_C0C8D0, false)] {
            for back in [WHITE, BLACK] {
                for down in [150.0, 350.0] {
                    let mut out = Vec::new();
                    past.through(Band { colour, dark, back, ..band(down) }, &mut Work::default(), &mut out);
                    for pixel in out {
                        let (own, change) = (light(parts(colour)), light(parts(pixel)) - NOTHING as f32);
                        let fine = if dark { change <= 1.0 || own + change <= UNDER_LIGHT + 1.0 } else { change >= -1.0 || own + change >= UNDER_DARK - 1.0 };
                        assert!(fine, "{colour:08X} over {back:08X}: {own} {change}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_page_that_goes_sideways_keeps_what_was_seen_of_it() {
        // A picture wider than its window: a black pillar from column 60 to 70, and white rows from 100 on.
        let page = |c: i32, n: i32| if n < 100 && (60..70).contains(&c) { BLACK } else { WHITE };
        let mut past = Past::default();
        see_from(&mut past, 100, (0.0, 0.0), 800.0, 0.0, page);
        // The row by the page's edge.
        let edge = |past: &Past, across: f32| -> Vec<u32> {
            let mut out = Vec::new();
            let (wide, tall) = past.through(Band { across, ..band(300.0) }, &mut Work::default(), &mut out).expect("the pillar is under the toolbar");
            out[(tall - 2) * wide..][1..wide - 1].iter().map(|p| p & 0xFF).collect()
        };
        let darkest = |past: &Past, across: f32| edge(past, across).into_iter().enumerate().min_by_key(|(_, p)| *p).expect("a row");
        let (at, dark) = darkest(&past, 0.0);
        assert!((63..=66).contains(&at), "{at}");
        // It goes down and across at once, a picture taken at each step: what is above is what it was.
        for n in 1..=10 {
            see_from(&mut past, 100, (n as f32 * 10.0, 300.0 + n as f32), 800.0, 0.0, page);
        }
        let (moved, same) = darkest(&past, 100.0);
        assert!((38..=41).contains(&moved), "{moved}");
        assert!(same.abs_diff(dark) <= 2, "{same} {dark}");
        // Half a column across, each is midway between the two it was.
        let (whole, half) = (edge(&past, 100.0), edge(&past, 102.0));
        assert_ne!(whole, half);
        for (n, (two, one)) in whole.windows(2).zip(&half).enumerate() {
            assert!((two[0] + two[1]).abs_diff(one * 2) <= 3, "{n}: {two:?} {one}");
        }
        // Its rows are as wide as what was seen, no more.
        assert_eq!(past.rows[&(400 / 4)].seen.len(), 125);
        assert_eq!(past.rows[&10].seen.len(), 100);
    }

    #[test]
    fn a_page_is_seen_again_before_what_was_not_goes_under_the_toolbar() {
        let at = Instant::now();
        let seen = Seen { down: 1000.0, across: 0.0, width: 1900.0, height: 1000.0, at };
        let soon = at + Duration::from_millis(40);
        assert!(!seen.is_past((0.0, 1000.0), soon) && !seen.is_past((0.0, 1450.0), soon) && !seen.is_past((900.0, 1000.0), soon));
        for place in [(0.0, 1510.0), (0.0, 490.0), (960.0, 1000.0)] {
            assert!(seen.is_past(place, soon), "{place:?}");
        }
        // A picture or a film may have come where there was none.
        assert!(!seen.is_past((0.0, 1001.0), at + Duration::from_millis(390)) && seen.is_past((0.0, 1001.0), at + Duration::from_millis(410)));
    }

    #[test]
    fn a_row_is_blurred_once_and_again_when_it_is_seen_anew() {
        let mut past = Past::default();
        see(&mut past, 40, 0.0, 400.0, 0.0, |n| if n % 7 < 3 { BLACK } else { WHITE });
        let first = column(&past, band(200.0));
        assert_eq!(first, column(&past, band(200.0)));
        // Nothing of what was blurred stays when the page shows something else there.
        see(&mut past, 40, 0.0, 400.0, 0.0, |_| WHITE);
        assert!(column(&past, band(200.0)).is_empty());
        // And what is far from the toolbar keeps none of it.
        see(&mut past, 40, 0.0, 400.0, 0.0, |_| BLACK);
        column(&past, band(200.0));
        assert!(past.rows.values().any(|row| row.soft.get().is_some()));
        see(&mut past, 40, 2000.0, 400.0, 0.0, |_| BLACK);
        assert!(past.rows.values().all(|row| row.soft.get().is_none()));
    }

    #[test]
    fn little_is_kept_and_less_of_a_page_in_the_back() {
        let mut past = Past::default();
        for n in 0..40 {
            see(&mut past, 8, n as f32 * 300.0, 700.0, 0.0, |_| BLACK);
        }
        assert_eq!(past.rows.len(), MOST);
        assert!(past.rows.contains_key(&(39 * 75)), "what is by its place stays");
        past.shrink(39.0 * 300.0);
        assert_eq!(past.rows.len(), FEW);
        assert!(past.rows.contains_key(&(39 * 75 - 13)), "and all that is under the toolbar");
    }

    #[test]
    fn another_page_or_width_begins_anew_once_it_is_seen() {
        let mut past = Past::default();
        see(&mut past, 8, 0.0, 400.0, 0.0, |_| BLACK);
        past.outdate();
        assert!(!column(&past, band(300.0)).is_empty(), "until then it stays");
        see(&mut past, 8, 300.0, 400.0, 0.0, |_| WHITE);
        assert!(column(&past, band(300.0)).is_empty());
        see(&mut past, 10, 0.0, 400.0, 0.0, |_| BLACK);
        assert_eq!((past.wide, past.rows.len()), (10, 100));
    }

    #[test]
    fn the_pages_scroll_bar_is_no_part_of_it() {
        let mut past = Past::default();
        let pixels: Vec<u32> = (0..100).flat_map(|_| [WHITE, WHITE, WHITE, WHITE, WHITE, WHITE, WHITE, BLACK]).collect();
        past.take(Shot { wide: 8, tall: 100, pixels: &pixels, down: 0.0, across: 0.0, width: 32.0, height: 400.0, head: 0.0, bar: 4.0 });
        assert!(past.rows.values().flat_map(|row| &row.seen).all(|&p| p | 0xFF00_0000 == WHITE || p & 0x00FF_FFFF == 0x00FF_FFFF));
    }

    #[test]
    fn two_fingers_say_how_much() {
        assert_eq!(fingers(r#"{"sonari":"pinch","by":-0.25}"#), Some(-0.25));
        assert_eq!(fingers(r#"{"sonari":"pinch","by":40}"#), Some(1.0));
        for not in [r#"{"sonari":"pinch"}"#, r#"{"sonari":"pinch","by":"2"}"#, r#"{"sonari":"scroll","by":1}"#, "pinch"] {
            assert_eq!(fingers(not), None, "{not}");
        }
    }

    #[test]
    fn a_page_says_where_it_is() {
        let all = said(r#"{"sonari":"scroll","y":812.5,"x":3,"still":true,"pinched":false,"head":60,"solid":true,"back":"rgb(255, 0, 0)","bar":15,"wide":3035}"#).unwrap();
        assert_eq!(all, Scrolled { down: 812.5, across: 3.0, begun: false, still: true, pinched: false, head: 60.0, solid: true, back: Some(0xFF_FF0000), bar: 15.0, wide: 3035.0 });
        assert!(said(r#"{"sonari":"scroll","y":0,"begun":true}"#).unwrap().begun);
        // Whatever a page writes there.
        let odd = said(r#"{"sonari":"scroll","y":-1e99,"x":"a","head":1e99,"back":7}"#).unwrap();
        assert_eq!((odd.down, odd.across, odd.head, odd.back), (0.0, 0.0, 1e5, None));
        assert_eq!(said(r#"{"sonari":"cursor"}"#), None);
        assert_eq!(said(r#"{"sonari":"scroll","#), None);
    }

    #[test]
    fn backdrop_produces_blur10_and_blur16_for_scrolled_content() {
        let mut past = Past::default();
        // Upper half colourful blue/orange checkerboard, lower half white.
        see_from(&mut past, 32, (0.0, 0.0), 400.0, 0.0, |c, n| {
            if n < 30 {
                if (c / 4) % 2 == 0 { 0xFF_1E6AE5 } else { 0xFF_F08020 }
            } else {
                WHITE
            }
        });
        let (mut b10, mut b16) = (Vec::new(), Vec::new());
        let size = past.backdrop(band(110.0), &mut Work::default(), &mut b10, &mut b16);
        let (w, h) = size.expect("scrolled colourful content produces a live backdrop");
        assert_eq!((w, h), (32, 13));
        assert_eq!(b10.len(), w * h);
        assert_eq!(b16.len(), w * h);
        // `blur16` must be smoother (lower horizontal variance across the stripe edge) than `blur10`.
        let span = |buf: &[u32]| {
            let row = &buf[(h / 2) * w..(h / 2 + 1) * w];
            let rs: Vec<i32> = row.iter().map(|&p| ((p >> 16) & 0xFF) as i32).collect();
            rs.iter().max().unwrap() - rs.iter().min().unwrap()
        };
        assert!(span(&b10) > 20, "blur10 preserves visible colour islands: {}", span(&b10));
        assert!(span(&b16) < span(&b10), "blur16 is wider/smoother than blur10: {} vs {}", span(&b16), span(&b10));
    }

    #[test]
    fn backdrop_returns_none_on_flat_matching_pages() {
        let mut past = Past::default();
        see(&mut past, 16, 0.0, 400.0, 0.0, |_| WHITE);
        let (mut b10, mut b16) = (Vec::new(), Vec::new());
        assert_eq!(past.backdrop(band(0.0), &mut Work::default(), &mut b10, &mut b16), None);
        assert_eq!(past.backdrop(band(200.0), &mut Work::default(), &mut b10, &mut b16), None);
    }

    #[test]
    fn the_bar_does_not_jump_when_a_page_leaves_its_top_or_comes_back() {
        let bar = Band { down: 0.0, across: 0.0, tall: 92.0, colour: 0xFF_1D1D1D, dark: true, back: 0xFF_1D1D1D };
        // A navy page that has no one colour, a photo at the top, a navy heading and a white page: at its
        // top Safari's toolbar is its own grey for each of them.
        let pages: [fn(i32, i32) -> u32; 4] = [
            |c, _| if c % 8 < 5 { 0xFF_0A1E3C } else { 0xFF_080E1E },
            |c, _| if c < 12 { 0xFF_104090 } else { 0xFF_D88030 },
            |_, _| 0xFF_131921,
            |_, _| WHITE,
        ];
        for (n, page) in pages.into_iter().enumerate() {
            let mut past = Past::default();
            see_from(&mut past, 24, (0.0, 0.0), 600.0, 0.0, page);
            // The bar's last row, where the page begins: what is nearest to it, and moves the most.
            let at = |down: f32| {
                let (mut near, mut far) = (Vec::new(), Vec::new());
                match past.backdrop(Band { down, ..bar }, &mut Work::default(), &mut near, &mut far) {
                    Some((wide, tall)) => near[(tall - 1) * wide..].iter().map(|&c| parts(c)).collect(),
                    None => vec![parts(bar.colour); 24],
                }
            };
            assert_eq!(at(0.0), vec![parts(bar.colour); 24], "page {n}: at the top the bar is its own colour");
            let mut before = at(0.0);
            for step in 1..=40 {
                let now = at(step as f32);
                let jump = before.iter().zip(&now).flat_map(|(a, b)| (0..3).map(move |k| (a[k] - b[k]).abs())).fold(0.0, f32::max);
                assert!(jump <= 12.0, "page {n}: {jump} levels from {} to {step} points down", step - 1);
                before = now;
            }
        }
    }
}
