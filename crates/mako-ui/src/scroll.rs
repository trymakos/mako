//! Scrolling as macOS has it: how far a wheel goes, how a page turns, how an end gives way and how
//! long a scrollbar stays. The numbers were measured on macOS 26.7 and the curves fitted to them.
//!
//! How far a notch of the wheel goes grows with how fast it turns: [`WheelPace`] is that growth,
//! [`Travel`] what comes out of it, and [`SmoothScroller`] the one place where every list and page of
//! Mako moves.
//!
//! In three things the wheel is not the Mac's, on purpose: it has to feel right to a hand that knows
//! Windows. There each notch is all there in one frame; here it glides for a moment, [`SETTLE`]. A
//! notch goes [`A_NOTCH`], where a slow one goes one pixel on the Mac. And a wheel that turns fast goes
//! only a little further for it, [`FASTER`].
//!
//! Every curve is a function of time, not a sum of steps, so it is the same at 60 and at 240 Hz.

mod bar;

use crate::motion::bezier;
use bar::Grip;
pub use bar::REACH;

/// How far a line goes, in DIPs, where the content has no rows: twice the Mac's, so that a notch is
/// about as far on a page as in a list. A list goes by the height of its own rows, as on the Mac.
pub const LINE: f32 = 20.0;
/// What a page leaves of the one before, in DIPs.
const PAGE_KEEPS: f32 = 10.0;
/// How long a page takes to turn, in seconds.
const PAGE_TIME: f32 = 0.2;
/// The scrollbar's: how long it stays after the last movement, and how long it takes to go.
const BAR_STAYS: f32 = 0.52;
const BAR_GOES: f32 = 0.25;
/// Two turns of the wheel closer than this, in seconds, are one movement.
const SAME_TURN: f32 = 0.2;
/// Past an end the content goes one pixel for each of these that the fingers go.
const PULL: f32 = 20.0;
/// How fast what was pulled past an end comes back, and how much of the speed it had goes into it.
const BACK_RATE: f32 = 12.5;
const BACK_PUSH: f32 = 0.31;
/// Fingers that send nothing for this long, in seconds, let go.
const LET_GO: f32 = 0.05;
/// This many strokes that got shorter, and none longer among them, are the touchpad's own coasting.
const COASTING: u8 = 4;
/// How long the content takes to stop after a notch of the wheel, in seconds: less is closer to the
/// Mac, where it is there at once, more is softer. It slows down evenly and has no tail.
const SETTLE: f32 = 0.14;
/// Notches further apart than this, in seconds, are each one on its own.
const APART: f32 = 0.15;

/// How far a turn of the wheel, or a stroke on the touchpad, goes. Down and right are positive, as
/// offsets are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Travel {
    /// A wheel's, in lines.
    Lines(f32),
    /// A wheel's, for who asked Windows for a page a notch.
    Pages(f32),
    /// Fingers', in DIPs: the content stays under them.
    Dips(f32),
}

impl Default for Travel {
    fn default() -> Self {
        Self::Lines(0.0)
    }
}

impl Travel {
    /// The distance in pixels, where a line has `line` DIPs and `view` pixels are seen at a time.
    pub fn pixels(self, line: f32, view: f32, scale: f32) -> f32 {
        match self {
            Self::Lines(lines) => lines * line * scale,
            Self::Pages(pages) => pages * page(view, scale),
            Self::Dips(dips) => dips * scale,
        }
    }
}

/// How far a page goes, in pixels, where `view` of them are seen at a time.
pub fn page(view: f32, scale: f32) -> f32 {
    (view - PAGE_KEEPS * scale).max(view * 0.5)
}

/// Turns further apart than this, in milliseconds, have nothing to do with each other.
const FORGETS: f32 = 500.0;
/// The longest gap that counts, in milliseconds. Slower than this, all turns are as slow.
const SLOWEST: f32 = 150.0;
/// What a notch goes, in lines, at any pace at which the Mac's goes no further: Windows' own three.
const A_NOTCH: f32 = 3.0;
/// How much of what the Mac's goes further than that is kept. With all of it a fast wheel flies past
/// what is looked for; with none it takes long to get to the end of a long list.
const FASTER: f32 = 0.2;
/// The lines a notch goes on the Mac, by how fast the wheel turns. Straight from one point to the next,
/// and on past the last one.
const GROWTH: [(f32, f32); 9] = [
    (0.0, 0.0),
    (0.059_402_466, 0.056_736_83),
    (0.134_323_12, 0.219_478_27),
    (0.578_643_8, 1.163_202_9),
    (1.611_938_5, 5.436_110_5),
    (3.079_208_4, 8.482_452),
    (3.926_513_7, 9.529_292),
    (4.629_150_4, 10.111_716),
    (5.373_123, 10.657_329),
];

/// How fast a wheel turns, and how many lines each notch goes for it.
///
/// It looks at the last eight notches, no further back than half a second. A notch on its own goes
/// three lines; one each 20 ms, a little more than four, where the Mac's goes nine.
#[derive(Clone, Copy, Debug, Default)]
pub struct WheelPace {
    /// The last notches, newest first: the milliseconds since the one before, and how many came.
    notches: [(f32, f32); 8],
    held: usize,
    last: Option<f64>,
    forward: bool,
    /// The parts of a notch that a fine wheel sent and that do not make a whole one yet.
    part: (f32, f32),
    /// How far a whole notch goes at the pace of now.
    a_notch: f32,
}

impl WheelPace {
    /// How many lines `notches` go, that came at `at` milliseconds. The sign is kept.
    pub fn lines(&mut self, at: f64, notches: f32) -> f32 {
        if notches == 0.0 {
            return 0.0;
        }
        let gap = self.last.map_or(f32::MAX, |last| (at - last).max(0.0) as f32);
        self.last = Some(at);
        if gap > FORGETS || self.forward != (notches > 0.0) {
            (self.held, self.part, self.a_notch) = (0, (0.0, 0.0), A_NOTCH);
            self.forward = notches > 0.0;
        }
        let turned = notches.abs();
        self.part = (self.part.0 + gap, self.part.1 + turned);
        // A fine wheel sends a notch in parts. They all go as far as the last whole one did.
        if self.part.1 > 0.99 {
            let whole = self.part.1;
            self.notches.copy_within(0..7, 1);
            self.notches[0] = self.part;
            self.held = (self.held + 1).min(8);
            self.part = (0.0, 0.0);
            self.a_notch = ours(growth(self.speed())) / whole;
        }
        self.a_notch * notches
    }

    fn speed(&self) -> f32 {
        let (mut time, mut turned, mut count) = (0.0, 0.0, 0.0f32);
        for &(gap, notches) in &self.notches[..self.held] {
            turned += notches;
            count += 1.0;
            time += gap.min(SLOWEST);
            if gap > SLOWEST || time >= FORGETS {
                break;
            }
        }
        let gap = (time / count).clamp(1.0, SLOWEST);
        let speed = (2.0 * gap * gap - 955.0 * gap + 98_369.0) / 65_536.0 * turned / count;
        if count >= 3.0 { speed * count.sqrt() } else { speed }
    }
}

/// The lines a notch goes here, that goes `macs` lines on the Mac.
fn ours(macs: f32) -> f32 {
    A_NOTCH + (macs - A_NOTCH).max(0.0) * FASTER
}

fn growth(speed: f32) -> f32 {
    let at = GROWTH[1..GROWTH.len() - 1].iter().take_while(|(end, _)| speed > *end).count();
    let ((from, low), (to, high)) = (GROWTH[at], GROWTH[at + 1]);
    low + (high - low) * (speed - from) / (to - from)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    Still,
    /// There at the next frame.
    Jump { to: f32 },
    /// A wheel's: at `speed` until the next notch should come, and then it stops, within [`SETTLE`].
    /// `left` is the time until it has.
    Glide { to: f32, speed: f32, left: f32 },
    /// A page, or a row that comes into view: half a wave from `from` to `to`. One that begins while
    /// another is on its way starts further into the wave, at the speed that one had.
    Turn { from: f32, to: f32, start: f32, time: f32 },
}

/// What was pulled past an end, on its way back.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Back {
    stretch: f32,
    speed: f32,
    time: f32,
}

impl Back {
    fn at(self) -> f32 {
        (self.stretch + BACK_PUSH * self.speed * self.time) * (-BACK_RATE * self.time).exp()
    }

    fn is_over(self) -> bool {
        self.time > 1.0 / BACK_RATE && self.at().abs() < 0.5
    }
}

/// The fingers on the touchpad. Windows sends their strokes as a wheel's and says neither when they
/// let go nor when it goes on by itself: both are told from the strokes.
#[derive(Clone, Copy, Debug, Default)]
struct Fingers {
    /// How far they pulled past the end, in pixels.
    pull: f32,
    since: f32,
    stroke: f32,
    /// How many strokes got shorter without one that got longer.
    shorter: u8,
    /// It was coasting and the end stopped it: what still comes of it goes nowhere.
    spent: bool,
    /// How far they went since the last frame, and how fast they go.
    moved: f32,
    speed: f32,
}

/// Where a list or a page is scrolled to, how it moves there, and its scrollbar.
#[derive(Debug, Clone)]
pub struct SmoothScroller {
    /// Always between the ends: what goes past them is in `fingers` and `back`.
    at: f32,
    motion: Motion,
    fingers: Fingers,
    back: Option<Back>,
    view: f32,
    /// What a movement had over whole pixels, for the next one.
    rest: f32,
    /// The time since the last notch of the wheel, and how far apart they have been in this turn, in
    /// seconds: 0 for the first one.
    since_notch: f32,
    between: f32,
    pub max_offset: f32,
    pub scrollbar_alpha: f32,
    /// How long the scrollbar has been there with nothing moving.
    bar_age: f32,
    bar_held: bool,
    grip: Grip,
    /// Whether the scrollbar is drawn wide: at the frame after the pointer came on it.
    wide: bool,
    reduced_motion: bool,
}

impl Default for SmoothScroller {
    fn default() -> Self {
        Self::new()
    }
}

impl SmoothScroller {
    pub fn new() -> Self {
        Self {
            at: 0.0,
            motion: Motion::Still,
            fingers: Fingers::default(),
            back: None,
            view: 0.0,
            rest: 0.0,
            since_notch: f32::MAX,
            between: 0.0,
            max_offset: 0.0,
            scrollbar_alpha: 0.0,
            bar_age: BAR_STAYS + BAR_GOES,
            bar_held: false,
            grip: Grip::Away,
            wide: false,
            reduced_motion: false,
        }
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        if reduced && !self.reduced_motion && self.is_moving() {
            self.arrive_at(self.target());
        }
        self.reduced_motion = reduced;
    }

    #[inline]
    pub const fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Where the content is. Below 0 or over `max_offset` while it is pulled past an end.
    #[inline]
    pub fn offset(&self) -> f32 {
        self.at + self.stretch()
    }

    /// How far past an end it is pulled, which is part of [`Self::offset`].
    pub fn stretch(&self) -> f32 {
        self.back.map_or(self.fingers.pull / PULL, Back::at)
    }

    /// Where it will be when it stops.
    #[inline]
    pub fn target(&self) -> f32 {
        match self.motion {
            Motion::Still => (self.at + self.fingers.moved).clamp(0.0, self.max_offset),
            Motion::Jump { to } | Motion::Turn { to, .. } | Motion::Glide { to, .. } => to,
        }
    }

    pub fn set_bounds(&mut self, content_size: f32, viewport_size: f32) {
        self.view = viewport_size;
        self.max_offset = (content_size - viewport_size).max(0.0);
        let went = self.target();
        let to = went.clamp(0.0, self.max_offset);
        if self.at > self.max_offset {
            self.at = self.max_offset;
            self.motion = Motion::Still;
        }
        if let Motion::Jump { to: goes } = &mut self.motion {
            *goes = to;
        } else if to != went {
            self.turn_to(to);
        }
        if self.max_offset <= 0.5 {
            (self.fingers.pull, self.back) = (0.0, None);
        }
    }

    /// Goes to `offset` at once.
    pub fn jump_to(&mut self, offset: f32) {
        self.at = offset.clamp(0.0, self.max_offset);
        self.motion = Motion::Still;
        (self.fingers, self.back, self.rest) = (Fingers::default(), None, 0.0);
    }

    pub fn set_immediate(&mut self, offset: f32) {
        self.jump_to(offset);
    }

    /// Goes to `offset` as a page turns. Nothing happens when it is there or on its way.
    pub fn scroll_to(&mut self, offset: f32) {
        let to = offset.clamp(0.0, self.max_offset);
        if self.max_offset > 0.5 && to != self.target() {
            self.turn_to(to);
            self.show_bar();
        }
    }

    /// Goes `delta` pixels further than where it is going already, as a page turns.
    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll_to(self.target() + delta);
    }

    /// Page Up and Page Down, and a press on the scrollbar's track. A page that is still turning is
    /// not finished first: the new one is a page from where the content is.
    pub fn page_by(&mut self, pages: f32, scale: f32) {
        self.show_bar();
        self.scroll_to(self.at + pages * page(self.view, scale));
    }

    /// A turn of the wheel, or a stroke on the touchpad, over content whose lines have `line` DIPs
    /// ([`LINE`] where it has no rows). The next [`Self::step`] begins to take it there. False when all
    /// of it is seen.
    pub fn wheel(&mut self, travel: Travel, line: f32, scale: f32) -> bool {
        if self.max_offset <= 0.5 {
            return false;
        }
        let distance = travel.pixels(line, self.view, scale);
        if distance == 0.0 {
            return true;
        }
        self.show_bar();
        if matches!(travel, Travel::Dips(_)) {
            self.stroke(distance);
            return true;
        }
        (self.fingers, self.back) = (Fingers::default(), None);
        if self.rest * distance < 0.0 {
            self.rest = 0.0;
        }
        let from = match self.motion {
            Motion::Jump { to } | Motion::Glide { to, .. } => to,
            _ => self.at,
        };
        // Whole pixels, so that letters stay sharp. What is left over is not lost.
        let whole = (distance + self.rest).trunc();
        self.rest = distance + self.rest - whole;
        let to = (from + whole).clamp(0.0, self.max_offset);
        self.glide_to(to);
        true
    }

    /// Takes the content to `to` as a notch of the wheel does. It holds its speed for as long as the
    /// notches have been apart: a wheel that goes on turning finds it neither slowing down nor stopped.
    fn glide_to(&mut self, to: f32) {
        let since = std::mem::replace(&mut self.since_notch, 0.0);
        self.between = if since > APART {
            0.0
        } else if self.between == 0.0 {
            since
        } else {
            self.between + (since - self.between) * 0.4
        };
        if self.reduced_motion {
            self.motion = if to == self.at { Motion::Still } else { Motion::Jump { to } };
            return;
        }
        // At an end more of the same turn changes nothing, and what is on its way there gets there.
        if to == self.target() {
            return;
        }
        let now = match self.motion {
            Motion::Glide { to, speed, left } => to - speed * glide_left(left),
            _ => self.at,
        };
        let left = self.between.min(SETTLE) + SETTLE;
        self.motion = Motion::Glide { to, speed: (to - now) / glide_left(left), left };
    }

    fn stroke(&mut self, distance: f32) {
        self.at = if let Motion::Jump { to } = self.motion { to } else { self.at };
        self.motion = Motion::Still;
        let fingers = &mut self.fingers;
        let (length, last) = (distance.abs(), fingers.stroke.abs());
        if fingers.stroke * distance <= 0.0 || length > last || fingers.since >= LET_GO {
            (fingers.shorter, fingers.spent) = (0, false);
        } else if length < last {
            fingers.shorter = fingers.shorter.saturating_add(1);
        }
        (fingers.stroke, fingers.since) = (distance, 0.0);
        if fingers.spent {
            return;
        }
        let whole = (distance + self.rest).trunc();
        self.rest = distance + self.rest - whole;
        fingers.moved += whole;
    }

    /// Takes the content where the fingers went since the last frame, and past an end a little.
    fn follow(&mut self, dt: f32) {
        let fingers = &mut self.fingers;
        let moved = std::mem::take(&mut fingers.moved);
        if moved != 0.0 {
            if let Some(back) = self.back.take() {
                fingers.pull = back.at() * PULL;
            }
            let to = self.at + fingers.pull + moved;
            self.at = to.clamp(0.0, self.max_offset);
            fingers.pull = if self.reduced_motion { 0.0 } else { to - self.at };
            if fingers.pull != 0.0 && fingers.shorter >= COASTING {
                fingers.spent = true;
                let speed = if fingers.speed * moved > 0.0 { fingers.speed } else { 0.0 };
                self.let_go(speed);
            }
        }
        let fingers = &mut self.fingers;
        fingers.speed += (moved / dt - fingers.speed) * 0.5;
        fingers.since += dt;
        if fingers.pull != 0.0 && fingers.since >= LET_GO {
            self.let_go(0.0);
        }
    }

    fn let_go(&mut self, speed: f32) {
        // Coasting reaches the end with nothing pulled yet: only its speed goes past it.
        let stretch = if speed == 0.0 { self.fingers.pull / PULL } else { 0.0 };
        self.back = Some(Back { stretch, speed, time: 0.0 });
        self.fingers.pull = 0.0;
    }

    /// Goes to `offset` in one frame, the next: how what the arrow keys choose comes into view.
    pub fn show_at(&mut self, offset: f32) {
        let to = offset.clamp(0.0, self.max_offset);
        if self.max_offset > 0.5 && to != self.target() {
            self.arrive_at(to);
            self.show_bar();
        }
    }

    /// Brings what is between `item_start` and `item_end` into view, going no further than it takes.
    pub fn ensure_visible(&mut self, item_start: f32, item_end: f32, viewport_size: f32) {
        if viewport_size <= 1.0 {
            return;
        }
        let now = self.target();
        let to = if item_start < now {
            item_start
        } else if item_end > now + viewport_size {
            item_end - viewport_size
        } else {
            return;
        };
        self.show_at(to);
    }

    /// Shows the scrollbar as if something had just moved.
    pub fn show_bar(&mut self) {
        (self.scrollbar_alpha, self.bar_age) = (1.0, 0.0);
    }

    /// Keeps the scrollbar while the pointer is on it or drags it, which costs no frames.
    pub fn hold_bar(&mut self, held: bool) {
        if held != self.bar_held {
            self.bar_held = held;
            self.show_bar();
        }
    }

    pub fn is_animating(&self) -> bool {
        self.is_moving() || self.widens() || (self.scrollbar_alpha > 0.0 && !self.bar_held)
    }

    fn widens(&self) -> bool {
        self.wide != self.bar_held
    }

    /// Whether the content is going by, and not only the scrollbar fades. Between two notches of a
    /// wheel it is.
    pub fn is_scrolling(&self) -> bool {
        self.is_moving() || self.bar_age < SAME_TURN
    }

    /// The content itself moves, whatever its scrollbar does.
    pub fn is_moving(&self) -> bool {
        self.motion != Motion::Still
            || self.back.is_some()
            || self.fingers.pull != 0.0
            || self.fingers.moved != 0.0
    }

    fn speed(&self) -> f32 {
        match self.motion {
            Motion::Still | Motion::Jump { .. } => 0.0,
            Motion::Turn { from, to, start, time } => {
                let angle = start + (PI - start) * (time / PAGE_TIME).min(1.0);
                (to - from) * (PI - start) / PAGE_TIME * angle.sin() / (1.0 + start.cos())
            }
            Motion::Glide { speed, left, .. } => speed * (left / SETTLE).min(1.0),
        }
    }

    /// Has the content be at `to` in the next frame, and never before it: who draws it looks at what a
    /// step changes.
    fn arrive_at(&mut self, to: f32) {
        self.jump_to(self.at);
        if to != self.at {
            self.motion = Motion::Jump { to };
        }
    }

    fn turn_to(&mut self, to: f32) {
        let speed = self.speed();
        if self.reduced_motion || (to - self.at).abs() < 0.5 {
            return self.arrive_at(to);
        }
        (self.fingers, self.back, self.rest) = (Fingers::default(), None, 0.0);
        let start = wave_start(speed * PAGE_TIME / (to - self.at));
        self.motion = Motion::Turn { from: self.at, to, start, time: 0.0 };
    }

    /// Moves the content by one frame.
    fn advance(&mut self, dt: f32) {
        match &mut self.motion {
            Motion::Still => {}
            Motion::Jump { to } => {
                self.at = *to;
                self.motion = Motion::Still;
            }
            Motion::Turn { from, to, start, time } => {
                *time += dt;
                if *time >= PAGE_TIME {
                    self.at = *to;
                    self.motion = Motion::Still;
                } else {
                    let angle = *start + (PI - *start) * *time / PAGE_TIME;
                    let gone = (start.cos() - angle.cos()) / (1.0 + start.cos());
                    self.at = *from + (*to - *from) * gone;
                }
            }
            Motion::Glide { to, speed, left } => {
                *left -= dt;
                if *left < 0.001 {
                    self.at = *to;
                    self.motion = Motion::Still;
                } else {
                    // By whole pixels, as the Mac's do: letters stay sharp on the way too.
                    self.at = *to - (*speed * glide_left(*left)).round();
                }
            }
        }
        self.since_notch += dt;
        if dt > 0.0 {
            self.follow(dt);
        }
        if let Some(back) = &mut self.back {
            back.time += dt;
            if back.is_over() {
                self.back = None;
            }
        }
    }

    /// Goes on by `dt` seconds. Returns `true` when that changed something, or when there is more to
    /// come.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.is_animating() {
            return false;
        }
        let dt = dt.clamp(0.0, 0.05);
        let moves = self.is_moving();
        self.wide = self.bar_held;
        self.advance(dt);
        if moves || self.bar_held {
            self.bar_age = 0.0;
        } else {
            self.bar_age += dt;
        }
        let gone = bezier(0.42, 0.0, 0.58, 1.0, (self.bar_age - BAR_STAYS) / BAR_GOES);
        self.scrollbar_alpha = if self.max_offset > 0.5 { self.scrollbar_alpha.min(1.0 - gone) } else { 0.0 };
        true
    }

    /// Alias for [`Self::step`].
    pub fn tick(&mut self, dt: f32) -> bool {
        self.step(dt)
    }
}

const PI: f32 = std::f32::consts::PI;

/// How far into the wave a movement begins that has a speed already: `speed` is in lengths of the
/// movement each [`PAGE_TIME`].
fn wave_start(speed: f32) -> f32 {
    if speed <= 0.0 {
        return 0.0;
    }
    // From 0, at rest, to 2, which only a movement that does nothing but slow down has.
    let (mut low, mut high) = (0.0f32, 3.1);
    for _ in 0..20 {
        let mid = (low + high) * 0.5;
        if (PI - mid) * (mid * 0.5).tan() < speed { low = mid } else { high = mid }
    }
    low
}

/// How far a glide still goes with `left` seconds to go, for each pixel a second of its speed.
fn glide_left(left: f32) -> f32 {
    if left < SETTLE { left * left / (2.0 * SETTLE) } else { left - SETTLE * 0.5 }
}

#[cfg(test)]
mod tests;
