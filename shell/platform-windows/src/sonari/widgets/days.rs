//! The widgets of the days: the sun's, the moon, how much of the year is gone, a timer that goes from
//! work to rest and back, and habits ticked day by day. What each shows, where it is pressed and how
//! it is drawn.

use std::f32::consts::TAU;
use std::sync::OnceLock;

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::Typography;
use mako_ui::widgets::text_field::TextField;
use shell_core::SonariStrings;
use shell_core::calendar::date::{Date, TimeOfDay};
use shell_core::calendar::text::format_time;
use shell_core::i18n::format::format_percent;
use shell_core::i18n::{Language, UiStrings, fill};
use shell_core::sonari::start::focus::Focus;
use shell_core::sonari::start::habits::Habit;
use shell_core::sonari::start::sun::{Moon, Phase, SunDay};
use windows::Win32::Globalization::{GEO_LATITUDE, GEOCLASS_NATION, GetGeoInfoW, GetUserGeoID};

use super::draw::{Along, Ink, inset, ring, ring_over};
use super::{Part, timer_buttons, writing};
use crate::sonari::pages::PageHit;
use crate::sonari::scene::Scene;

/// How many days of a habit are seen, by how wide its widget is.
const MOST_DAYS: usize = 14;

/// A month of the year: its short name, how many days it has, and on which day of a week that begins
/// on a Sunday its first one falls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::sonari) struct MonthOf {
    name: &'static str,
    days: usize,
    first: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) enum DayView {
    Sun(SunView),
    Moon { part: f32, south: bool, name: String, lit: String, next: String },
    /// `gone` of the year, of so many days: today is the `today`th.
    Year { year: String, gone: f32, percent: String, left: String, today: u16, days: u16, months: Box<[MonthOf; 12]> },
    Focus { text: String, gone: f32, running: bool, fresh: bool, resting: bool, name: String, done: u16, said: String },
    Habits(HabitsView),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::sonari) struct SunView {
    pub city: String,
    /// When it rises and when it sets.
    pub rise: String,
    pub set: String,
    /// How long it is up, in words; or that it does not rise, or does not set.
    pub long: String,
    /// Where it is on its way: 0 as it rises, 1 as it sets; below or over that, it is night.
    pub at: Option<f32>,
    /// In place of all that.
    pub said: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::sonari) struct HabitsView {
    /// The name, how many days in a row where that is worth telling, and which of the last days it
    /// was done on, today last.
    pub items: Vec<(String, String, Vec<bool>)>,
    /// The letters of those days.
    pub days: Vec<&'static str>,
    pub hint: String,
    pub writing: Option<(usize, TextField)>,
}

/// The sun of `date` over `city`, its `spot` in tenths of a degree, at `now` hours of UTC; `zone`
/// is how many hours the computer is ahead of that.
pub(super) fn sun_view(t: &SonariStrings, city: &str, sun: SunDay, now: f64, zone: f64, h24: bool) -> SunView {
    let mut view = SunView { city: city.to_string(), ..SunView::default() };
    // Its minutes, in hours.
    let Some((rise, set)) = sun.over.map(|(rise, set)| (rise / 60.0, set / 60.0)) else {
        view.long = if sun.up { t.sun_all_day } else { t.sun_no_day }.to_string();
        view.at = sun.up.then_some(0.5);
        return view;
    };
    let clock = |hours: f64| {
        let minutes = ((hours + zone).rem_euclid(24.0) * 60.0).round() as u32 % (24 * 60);
        format_time(TimeOfDay::new((minutes / 60) as u8, (minutes % 60) as u8), h24)
    };
    (view.rise, view.set) = (clock(rise), clock(set));
    let light = ((set - rise) * 60.0).round() as u32;
    view.long = fill(t.sun_light, &[&(light / 60), &(light % 60)]);
    // `now` may be of the day before or after the sun's here.
    let far = |from: &f64| (from - sun.noon / 60.0).abs();
    let near = [now - 24.0, now, now + 24.0].into_iter().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(now);
    view.at = Some(((near - rise) / (set - rise)) as f32);
    view
}

pub(super) fn phase_name(t: &SonariStrings, phase: Phase) -> &'static str {
    match phase {
        Phase::New => t.moon_new,
        Phase::Growing => t.moon_growing,
        Phase::FirstQuarter => t.moon_first_quarter,
        Phase::MostlyLit => t.moon_mostly_lit,
        Phase::Full => t.moon_full,
        Phase::LessLit => t.moon_less_lit,
        Phase::LastQuarter => t.moon_last_quarter,
        Phase::Waning => t.moon_waning,
    }
}

/// Whether the user's country, as Windows has it, is south of the equator: the moon is upside down
/// there.
pub(super) fn is_south() -> bool {
    static SOUTH: OnceLock<bool> = OnceLock::new();
    *SOUTH.get_or_init(|| {
        let mut said = [0u16; 32];
        // SAFETY: both only read what Windows knows of a country, into `said` and no further.
        let wrote = unsafe { GetGeoInfoW(GetUserGeoID(GEOCLASS_NATION), GEO_LATITUDE, Some(&mut said), 0) };
        usize::try_from(wrote).is_ok_and(|n| said.get(..n).is_some_and(|said| said.first() == Some(&u16::from(b'-'))))
    })
}

pub(super) fn moon_view(t: &SonariStrings, lang: Language, moon: Moon, south: bool) -> DayView {
    let full = moon.days_to(0.5);
    DayView::Moon {
        part: moon.part as f32,
        south,
        name: phase_name(t, moon.phase()).to_string(),
        lit: fill(t.moon_lit, &[&format_percent(&format!("{:.0}", moon.lit() * 100.0), lang)]),
        next: match full {
            0 => t.moon_full_today.to_string(),
            1 => t.moon_full_tomorrow.to_string(),
            days => fill(t.moon_full_in, &[&days]),
        },
    }
}

pub(super) fn year_view(t: &SonariStrings, ui: &UiStrings, lang: Language, today: Date) -> DayView {
    let first = Date::new(today.year, 1, 1);
    let days = (Date::new(today.year + 1, 1, 1).to_days() - first.to_days()) as u16;
    let at = (today.to_days() - first.to_days()) as u16 + 1;
    let left = days - at;
    DayView::Year {
        year: today.year.to_string(),
        gone: f32::from(at) / f32::from(days),
        percent: format_percent(&format!("{:.0}", f32::from(at) / f32::from(days) * 100.0), lang),
        left: if left == 1 { t.year_day_left.to_string() } else { fill(t.year_days_left, &[&left]) },
        today: at,
        days,
        months: Box::new(std::array::from_fn(|n| {
            let from = first.add_months(n as i64);
            MonthOf { name: ui.months_short[n], days: (from.add_months(1).to_days() - from.to_days()) as usize, first: usize::from(from.weekday().index()) }
        })),
    }
}

pub(super) fn focus_view(t: &SonariStrings, focus: &Focus, now: u64, today: i64) -> DayView {
    let (left, whole) = (focus.left(now), focus.whole());
    let done = focus.done_on(today);
    DayView::Focus {
        text: super::live::span(left.div_ceil(1000)),
        gone: 1.0 - left as f32 / whole.max(1) as f32,
        running: focus.is_running(),
        fresh: !focus.is_running() && focus.left.is_none(),
        resting: focus.resting,
        name: if focus.resting { t.focus_rest } else { t.focus_work }.to_string(),
        done,
        said: fill(t.focus_done, &[&done]),
    }
}

/// How many of the last days a widget `wide` DIPs across shows of each habit.
fn days_shown(wide: f32) -> usize {
    match wide {
        w if w < 200.0 => 0,
        w if w < 300.0 => 5,
        w if w < 520.0 => 7,
        _ => MOST_DAYS,
    }
}

pub(super) fn habits_view(t: &SonariStrings, habits: &[Habit], today: i64, letters: &[&'static str; 7], hint: String, writing: Option<(usize, TextField)>) -> HabitsView {
    let row = |habit: &Habit| Some(habit.in_a_row(today)).filter(|days| *days > 1).map_or_else(String::new, |days| fill(t.habit_row, &[&days]));
    let last = |habit: &Habit| (0..MOST_DAYS as i64).rev().map(|ago| habit.is_done(today - ago)).collect();
    HabitsView {
        items: habits.iter().map(|h| (h.name.clone(), row(h), last(h))).collect(),
        // The first of January 1970 was a Thursday.
        days: (0..MOST_DAYS as i64).rev().map(|ago| letters[(today - ago + 4).rem_euclid(7) as usize]).collect(),
        hint,
        writing,
    }
}

/// The room of a line's days, and how wide each is: by its right end, today's the last.
fn habit_days(row: RectF, s: f32) -> (usize, f32, f32) {
    let shown = days_shown(row.width / s);
    let step = 20.0 * s;
    let right = row.right() - 6.0 * s;
    (shown, right - step * shown as f32, step)
}

/// What is pressed on one of these at `rect`, but for the habits' lines.
pub(super) fn spots(view: &DayView, rect: RectF, s: f32) -> Vec<(Part, RectF)> {
    match view {
        DayView::Focus { fresh, resting, .. } => {
            let (play, reset) = timer_buttons(rect, s);
            let mut all = vec![(Part::Play, play)];
            // Only there when it has what to go back from.
            if !fresh || *resting {
                all.push((Part::Reset, reset));
            }
            if let Some(next) = skip_button(rect, s) {
                all.push((Part::Next, next));
            }
            all
        }
        DayView::Sun(sun) if sun.city.is_empty() => vec![(Part::Body, rect)],
        _ => Vec::new(),
    }
}

/// The button to go on to what is next, where there is room for it: between the others, or under.
fn skip_button(rect: RectF, s: f32) -> Option<RectF> {
    let (play, reset) = timer_buttons(rect, s);
    if rect.width > rect.height * 1.4 {
        return None;
    }
    (rect.width > 220.0 * s).then(|| RectF::new((rect.center_x() - play.width * 0.5).round(), reset.y, play.width, play.height))
}

/// The moon's face in the middle of `rect`, `part` of the way from a new one to the next. As it is
/// seen from the north what is lit grows from the right; from the `south` all of it is turned round.
fn moon(canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), r: f32, (part, south): (f32, bool), ink: &Ink) {
    let bounds = RectF::new(cx - r - 1.0, cy - r - 1.0, r * 2.0 + 2.0, r * 2.0 + 2.0);
    canvas.fill_circle(cx, cy, r, with_alpha(ink.main(), if ink.palette.dark { 0.14 } else { 0.16 }));
    // Where the light ends is half an ellipse, from edge to edge as it goes round.
    let turn = (part * TAU).cos();
    let way = if south { -r } else { r };
    let (from_right, lit) = ((part < 0.5) != south, if ink.palette.dark { 0xFF_F4F1E8 } else { 0xFF_FFFDF5 });
    canvas.fill_sdf(bounds, lit, |x, y| {
        let (dx, dy) = (x - cx, y - cy);
        let round = dx.hypot(dy) - r;
        let half = (r * r - dy * dy).max(0.0).sqrt();
        let side = if from_right { dx } else { -dx };
        round.max(half * turn - side)
    });
    // The seas, so faint that they only say what it is.
    for (x, y, size) in [(-0.30, -0.28, 0.26), (0.18, -0.36, 0.17), (0.34, 0.02, 0.20), (-0.12, 0.30, 0.15), (0.12, 0.52, 0.10)] {
        let (mx, my, mr) = (cx + x * way, cy + y * way, size * r);
        let side = if from_right { x * way } else { -x * way };
        let half = (r * r - (y * r) * (y * r)).max(0.0).sqrt();
        if side - mr > half * turn {
            canvas.fill_circle(mx, my, mr, 0x14_3A3428);
        }
    }
    ring(canvas, (cx, cy), r - 0.5, 1.0, 1.0, with_alpha(ink.main(), 0.10));
}

impl Scene {
    pub(super) fn draw_day(&mut self, canvas: &mut Canvas<'_>, rect: RectF, view: &DayView, over: Option<Part>, ink: &Ink, t: &SonariStrings) {
        match view {
            DayView::Sun(sun) => self.draw_sun(canvas, rect, sun, ink, t),
            DayView::Moon { part, south, name, lit, next } => self.draw_moon(canvas, rect, (*part, *south), [name, lit, next], ink),
            DayView::Year { year, gone, percent, left, today, days, months } => self.draw_year(canvas, rect, (year, percent, left), *gone, (*today, *days), months, ink),
            DayView::Focus { text, gone, running, fresh, resting, name, done, said } => {
                self.draw_focus(canvas, rect, (text, name, said), *gone, (*running, *fresh, *resting), *done, over, ink)
            }
            DayView::Habits(_) => {}
        }
    }

    fn draw_sun(&mut self, canvas: &mut Canvas<'_>, rect: RectF, sun: &SunView, ink: &Ink, t: &SonariStrings) {
        let s = ink.s;
        let inside = inset(rect, ink.px(16.0));
        if !sun.said.is_empty() {
            self.mark(canvas, ink, cup::SUN_MAX_FILL, 30.0, (rect.center_x(), rect.center_y() - 14.0 * s), ink.soft());
            let words = RectF::new(rect.x + 12.0 * s, rect.center_y() + 8.0 * s, rect.width - 24.0 * s, 34.0 * s);
            self.text.draw_text_two_lines_centered(canvas, &sun.said, words, FontFace::Regular, ink.px(Typography::FOOTNOTE), ink.soft(), None);
            return;
        }
        let k = if inside.height > 230.0 * s { 1.3 } else { 1.0 };
        self.say(canvas, ink, &sun.city, RectF::new(inside.x, inside.y, inside.width, 20.0 * k * s), Along::Left, FontFace::Semibold, 15.0 * k, ink.main());
        let long = rect.width > 230.0 * s;
        let foot = if sun.rise.is_empty() { 20.0 } else if long { 36.0 } else { 34.0 } * k * s;
        // Its way over the ground, and under it before and after.
        let field = RectF::new(inside.x, inside.y + 24.0 * k * s, inside.width, (inside.height - 24.0 * k * s - foot - 6.0 * s).max(1.0));
        let ground = field.y + field.height * 0.74;
        let (tall, half) = (field.height * 0.70, field.width * 0.33);
        let mid = field.center_x();
        // One wave all along: over the ground between rising and setting.
        let way = |at: f32| (mid + (at - 0.5) * half * 2.0, ground - (at * TAU * 0.5).sin() * tall * if (0.0..=1.0).contains(&at) { 1.0 } else { 0.36 });
        let (first, last) = (0.5 - field.width / (half * 4.0), 0.5 + field.width / (half * 4.0));
        // Whole at midnight too, when it is at one end or the other.
        let r = 6.5 * k * s;
        let whole = (r / (half * 2.0)).min((last - first) * 0.49);
        let at = sun.at.map(|at| at.clamp(first + whole, last - whole));
        let sun_at = at.map(way);
        let gold = if ink.palette.dark { 0xFF_FFC73D } else { 0xFF_F09A00 };
        let wide = (2.5 * k * s).max(1.5);
        let mut clip = canvas.with_clip(ClipRect::from_rect_f(RectF::new(field.x - 2.0, field.y - 8.0 * s, field.width + 4.0, field.height + 10.0 * s)));
        // How high it goes over each column of pixels, and how much its slope brings it nearer.
        let left = field.x.floor();
        let columns: Vec<(f32, f32)> = (0..=field.width.ceil() as usize + 1)
            .map(|n| {
                let a = 0.5 + (left + n as f32 + 0.5 - mid) / (half * 2.0);
                let (y, step) = (way(a).1, 0.5 / (half * 2.0));
                let slope = way(a + step).1 - way(a - step).1;
                (y, 1.0 / (1.0 + slope * slope).sqrt())
            })
            .collect();
        let now = at.unwrap_or(first).clamp(0.0, 1.0);
        for (from, to, argb) in [(first, 0.0, with_alpha(ink.main(), 0.18)), (0.0, now, gold), (now, 1.0, with_alpha(ink.main(), 0.34)), (1.0, last, with_alpha(ink.main(), 0.18))] {
            let (from, to) = (way(from).0.round(), way(to).0.round());
            if to > from {
                clip.fill_sdf(RectF::new(from, field.y - 8.0 * s, to - from, field.height + 10.0 * s), argb, |x, y| {
                    let (at, near) = columns[((x - left) as usize).min(columns.len() - 1)];
                    let line = (y - at).abs() * near - wide * 0.5;
                    // Nothing of its way is seen through it.
                    sun_at.map_or(line, |(cx, cy)| line.max(r - 0.5 - (x - cx).hypot(y - cy)))
                });
            }
        }
        clip.fill_rect(RectF::new(field.x, ground.round(), field.width, s.max(1.0).round()), with_alpha(ink.main(), 0.22));
        if let Some(at) = at {
            let (x, y) = way(at);
            let day = (0.0..=1.0).contains(&at);
            if day {
                clip.fill_circle(x, y, r * 1.9, with_alpha(gold, 0.22));
            }
            clip.fill_circle(x, y, r, if day { gold } else { ink.soft() });
        }
        if sun.rise.is_empty() {
            self.say(canvas, ink, &sun.long, RectF::new(inside.x, inside.bottom() - foot, inside.width, foot), Along::Middle, FontFace::Semibold, Typography::FOOTNOTE * k, ink.main());
            return;
        }
        let line = |y: f32, h: f32| RectF::new(inside.x, inside.bottom() - foot + y * k * s, inside.width, h * k * s);
        self.say(canvas, ink, t.sun_rise, line(0.0, 15.0), Along::Left, FontFace::Regular, Typography::CAPTION * k, ink.soft());
        self.say(canvas, ink, &sun.rise, line(15.0, 19.0), Along::Left, FontFace::Semibold, 14.0 * k, ink.main());
        self.say(canvas, ink, t.sun_set, line(0.0, 15.0), Along::Right, FontFace::Regular, Typography::CAPTION * k, ink.soft());
        self.say(canvas, ink, &sun.set, line(15.0, 19.0), Along::Right, FontFace::Semibold, 14.0 * k, ink.main());
        if long {
            self.say(canvas, ink, &sun.long, line(16.0, 17.0), Along::Middle, FontFace::Regular, Typography::FOOTNOTE * k, ink.soft());
        }
    }

    fn draw_moon(&mut self, canvas: &mut Canvas<'_>, rect: RectF, part: (f32, bool), [name, lit, next]: [&String; 3], ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(16.0));
        if rect.width > rect.height * 1.4 {
            // Beside its words.
            let r = inside.height.min(inside.width * 0.42) * 0.5;
            moon(canvas, (inside.x + r, inside.center_y()), r, part, ink);
            let x = inside.x + r * 2.0 + 18.0 * s;
            let (wide, mid, k) = (inside.right() - x, inside.center_y(), (r / (62.0 * s)).clamp(1.0, 1.5));
            self.say_whole(canvas, ink, name, RectF::new(x, mid - 34.0 * k * s, wide, 24.0 * k * s), Along::Left, FontFace::Semibold, 17.0 * k, ink.main());
            self.say_whole(canvas, ink, lit, RectF::new(x, mid - 8.0 * k * s, wide, 18.0 * k * s), Along::Left, FontFace::Regular, Typography::BODY * k, ink.soft());
            self.say_whole(canvas, ink, next, RectF::new(x, mid + 12.0 * k * s, wide, 18.0 * k * s), Along::Left, FontFace::Regular, Typography::BODY * k, ink.soft());
            return;
        }
        let large = inside.height > 220.0 * s;
        let words = if large { 72.0 } else { 38.0 } * s;
        let r = ((inside.height - words - 6.0 * s).min(inside.width) * 0.5).max(8.0 * s);
        moon(canvas, (inside.center_x(), inside.y + (inside.height - words) * 0.5), r, part, ink);
        let line = |y: f32, h: f32| RectF::new(inside.x, inside.bottom() - words + y * s, inside.width, h * s);
        if large {
            self.say_whole(canvas, ink, name, line(8.0, 24.0), Along::Middle, FontFace::Semibold, 18.0, ink.main());
            self.say_whole(canvas, ink, lit, line(33.0, 18.0), Along::Middle, FontFace::Regular, Typography::BODY, ink.soft());
            self.say_whole(canvas, ink, next, line(52.0, 18.0), Along::Middle, FontFace::Regular, Typography::BODY, ink.soft());
        } else {
            self.say_whole(canvas, ink, name, line(4.0, 17.0), Along::Middle, FontFace::Semibold, Typography::BODY, ink.main());
            self.say_whole(canvas, ink, next, line(21.0, 15.0), Along::Middle, FontFace::Regular, Typography::CAPTION, ink.soft());
        }
    }

    /// The year as a square for each of its days on a large one, else as a line that fills.
    #[allow(clippy::too_many_arguments)]
    fn draw_year(&mut self, canvas: &mut Canvas<'_>, rect: RectF, (year, percent, left): (&str, &str, &str), gone: f32, (today, days): (u16, u16), months: &[MonthOf; 12], ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(16.0));
        let head = RectF::new(inside.x, inside.y, inside.width, 20.0 * s);
        self.say(canvas, ink, year, head, Along::Left, FontFace::Semibold, 15.0, ink.name());
        if inside.height > 200.0 * s {
            self.say(canvas, ink, percent, head, Along::Right, FontFace::Semibold, 15.0, ink.main());
            let foot = RectF::new(inside.x, inside.bottom() - 18.0 * s, inside.width, 18.0 * s);
            self.say(canvas, ink, left, foot, Along::Left, FontFace::Regular, Typography::BODY, ink.soft());
            let top = head.bottom() + 10.0 * s;
            let room = RectF::new(inside.x, top, inside.width, foot.y - 8.0 * s - top);
            let of = |n: usize| match n.cmp(&usize::from(today)) {
                std::cmp::Ordering::Less => ink.main(),
                std::cmp::Ordering::Equal => ink.accent(),
                std::cmp::Ordering::Greater => with_alpha(ink.main(), 0.18),
            };
            if inside.width > 560.0 * s {
                // Month by month on a wide one, each by its weeks.
                let (wide, tall, name) = (room.width / 6.0, room.height * 0.5, 18.0 * s);
                let step = ((wide - 14.0 * s) / 7.0).min((tall - name - 6.0 * s) / 6.0);
                // The first and the last reach the sides.
                let between = (room.width - step * 7.0) / 5.0;
                let mut n = 0;
                for (m, month) in months.iter().enumerate() {
                    let (x, y) = (room.x + between * (m % 6) as f32, room.y + tall * (m / 6) as f32);
                    self.say(canvas, ink, month.name, RectF::new(x + step * 0.14, y, step * 7.0, name), Along::Left, FontFace::Semibold, Typography::FOOTNOTE, ink.soft());
                    for day in month.first..month.first + month.days {
                        n += 1;
                        canvas.fill_circle(x + step * ((day % 7) as f32 + 0.5), y + name + step * ((day / 7) as f32 + 0.5), step * 0.36, of(n));
                    }
                }
                return;
            }
            // As many across as make them square.
            let across = { (1..=60).max_by_key(|&n| ((room.width / n as f32).min(room.height / f32::from(days).div_euclid(n as f32).max(1.0)) * 100.0) as i32).unwrap_or(24) };
            let down = usize::from(days).div_ceil(across);
            let step = (room.width / across as f32).min(room.height / down as f32);
            let left = room.x + (room.width - step * across as f32) * 0.5;
            let r = step * 0.36;
            for n in 0..usize::from(days) {
                let (x, y) = (n % across, n / across);
                let (cx, cy) = (left + step * (x as f32 + 0.5), room.y + step * (y as f32 + 0.5));
                canvas.fill_circle(cx, cy, r, of(n + 1));
            }
            return;
        }
        let bar = (10.0 * s).round();
        let foot = RectF::new(inside.x, inside.bottom() - 17.0 * s, inside.width, 17.0 * s);
        let track = RectF::new(inside.x, foot.y - bar - 8.0 * s, inside.width, bar);
        let big = RectF::new(inside.x, head.bottom(), inside.width, track.y - head.bottom() - 4.0 * s);
        self.digits(canvas, ink, percent, big, Along::Left, FontFace::Semibold, 54.0, ink.main());
        canvas.fill_rounded_rect(track, bar * 0.5, with_alpha(ink.main(), 0.16));
        canvas.fill_rounded_rect(RectF { width: (track.width * gone).max(bar), ..track }, bar * 0.5, ink.accent());
        self.say_whole(canvas, ink, left, foot, Along::Left, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_focus(&mut self, canvas: &mut Canvas<'_>, rect: RectF, (text, name, said): (&str, &str, &str), gone: f32, (running, fresh, resting): (bool, bool, bool), done: u16, hit: Option<Part>, ink: &Ink) {
        let s = ink.s;
        let (play, reset) = timer_buttons(rect, s);
        let beside = rect.width > rect.height * 1.4;
        let argb = if resting { if ink.palette.dark { 0xFF_4CD27A } else { 0xFF_1F9D4D } } else { ink.accent() };
        let pad = ink.px(14.0);
        let (at, radius) = if beside {
            let side = (rect.height - pad * 2.0).min((play.x - rect.x) * 0.5);
            ((rect.x + pad + side * 0.5, rect.center_y()), side * 0.5 - 4.0 * s)
        } else if skip_button(rect, s).is_some() {
            // Over the three buttons, one of which is right under it.
            let top = rect.y + 13.0 * s;
            let radius = ((reset.y - 8.0 * s - top) * 0.5).min(rect.width * 0.5 - 13.0 * s);
            ((rect.center_x(), top + radius), radius)
        } else {
            ring_over(rect, play, s)
        };
        let wide = (radius * 0.10).clamp(3.0 * s, 9.0 * s);
        ring(canvas, at, radius, wide, 1.0, with_alpha(ink.main(), 0.14));
        ring(canvas, at, radius, wide, 1.0 - gone, argb);
        let named = radius > 50.0 * s;
        let words = RectF::new(at.0 - radius * 0.76, at.1 - radius * 0.5 - if named { 6.0 * s } else { 0.0 }, radius * 1.52, radius);
        self.digits(canvas, ink, text, words, Along::Middle, FontFace::Semibold, 88.0, ink.main());
        if beside {
            // What it is for, and how many were done, between the ring and the buttons.
            let x = at.0 + radius + 18.0 * s;
            let wide = play.x - x - 8.0 * s;
            let mid = rect.center_y();
            self.say_whole(canvas, ink, name, RectF::new(x, mid - 32.0 * s, wide, 24.0 * s), Along::Left, FontFace::Semibold, 17.0, ink.main());
            self.say_whole(canvas, ink, said, RectF::new(x, mid - 8.0 * s, wide, 18.0 * s), Along::Left, FontFace::Regular, Typography::BODY, ink.soft());
            self.focus_dots(canvas, (x, mid + 22.0 * s), done, argb, ink);
        } else if named {
            self.say(canvas, ink, name, RectF::new(at.0 - radius * 0.7, at.1 + radius * 0.30, radius * 1.4, 18.0 * s), Along::Middle, FontFace::Semibold, Typography::FOOTNOTE, ink.soft());
        }
        self.round_button(canvas, play, if running { cup::PAUSE_FILL } else { cup::PLAY_FILL }, hit == Some(Part::Play), true, ink);
        if !fresh || resting {
            self.round_button(canvas, reset, cup::ARROW_CLOCKWISE, hit == Some(Part::Reset), false, ink);
        }
        if let Some(next) = skip_button(rect, s) {
            self.round_button(canvas, next, cup::FORWARD_FILL, hit == Some(Part::Next), false, ink);
        }
    }

    /// A mark for each of four, as many as were done of them.
    fn focus_dots(&mut self, canvas: &mut Canvas<'_>, (x, y): (f32, f32), done: u16, argb: u32, ink: &Ink) {
        let s = ink.s;
        let of = if done > 0 && done.is_multiple_of(4) { 4 } else { done % 4 };
        for n in 0..4 {
            canvas.fill_circle(x + 5.0 * s + 15.0 * s * f32::from(n), y, 4.5 * s, if n < of { argb } else { with_alpha(ink.main(), 0.18) });
        }
    }

    /// The habits' lines, each at one of `spots`, with the days before today.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_habits(&mut self, canvas: &mut Canvas<'_>, inside: RectF, (spots, held): (&[(PageHit, RectF)], Option<PageHit>), view: &HabitsView, over: Option<Part>, ink: &Ink) {
        let s = ink.s;
        // One that is only read, as in a private window, has nothing to click.
        let over = over.filter(|_| !view.hint.is_empty());
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(inside));
        for &(hit, rect) in spots {
            if !canvas.is_visible(rect) {
                continue;
            }
            let field = |at: usize| view.writing.as_ref().filter(|(n, _)| *n == at).map(|(_, field)| field);
            match hit {
                PageHit::Widget(_, Part::Row(at)) => {
                    let Some((name, row, done)) = view.items.get(at) else {
                        continue;
                    };
                    let on = matches!(over, Some(Part::Row(n) | Part::Tick(n) | Part::Drop(n)) if n == at);
                    if held == Some(hit) {
                        self.under_held(&mut canvas, rect, 8.0, ink);
                    } else if on {
                        canvas.fill_rounded_rect(rect, ink.px(8.0), with_alpha(ink.main(), 0.07));
                    }
                    let (shown, left, step) = habit_days(rect, s);
                    if let Some(field) = field(at) {
                        field.draw(&mut self.text, &mut canvas, writing::todo_words(rect, s), &writing::todo_style(ink.accent(), ink.name(), ink.main(), s), true, "");
                        continue;
                    }
                    for (n, done) in done.iter().skip(done.len() - shown).enumerate() {
                        let (cx, cy) = (left + step * (n as f32 + 0.5), rect.center_y());
                        canvas.fill_circle(cx, cy, 5.0 * s, if *done { with_alpha(ink.accent(), 0.92) } else { with_alpha(ink.main(), 0.16) });
                    }
                    let cross = if on { rect.height } else { 4.0 * s };
                    let words = RectF::new(rect.x + 32.0 * s, rect.y, left.min(rect.right() - cross) - rect.x - 38.0 * s, rect.height);
                    // How many in a row beside the name, where both fit.
                    let told = self.text.measure_width(row, FontFace::Regular, ink.px(Typography::FOOTNOTE)).ceil() + 1.0;
                    let named = self.text.measure_width(name, FontFace::Regular, ink.px(14.0)).ceil();
                    self.say(&mut canvas, ink, name, words, Along::Left, FontFace::Regular, 14.0, ink.main());
                    if !row.is_empty() && named + told + 10.0 * s <= words.width {
                        self.say(&mut canvas, ink, row, RectF::new(words.x + named + 10.0 * s, rect.y, told, rect.height), Along::Left, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
                    }
                }
                PageHit::Widget(_, Part::Tick(at)) => {
                    let done = view.items.get(at).and_then(|(_, _, days)| days.last()).copied().unwrap_or(false);
                    self.tick(&mut canvas, rect, done, over == Some(Part::Tick(at)), ink);
                }
                PageHit::Widget(_, Part::Drop(at)) if matches!(over, Some(Part::Row(n) | Part::Tick(n) | Part::Drop(n)) if n == at) && field(at).is_none() => {
                    // Over the days, which are read again once the pointer goes.
                    canvas.fill_circle(rect.center_x(), rect.center_y(), 11.0 * s, with_alpha(if ink.palette.dark { 0xFF_000000 } else { 0xFF_FFFFFF }, 0.55));
                    let argb = if over == Some(Part::Drop(at)) { ink.main() } else { ink.soft() };
                    self.mark(&mut canvas, ink, cup::XMARK, 10.0, (rect.center_x(), rect.center_y()), argb);
                }
                PageHit::Widget(_, Part::Add) => self.add_line(&mut canvas, rect, &view.hint, field(view.items.len()), over == Some(Part::Add), ink),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::sonari::start::sun::sun_day;
    use shell_core::sonari_strings_in;
    use shell_ports::FontSourcePort;

    use crate::finder_fonts::Win32FontSource;

    #[test]
    fn the_moon_is_turned_round_in_the_south() {
        let ink = crate::sonari::widgets::draw::ink_of(shell_core::sonari::start::WidgetLook::default(), &mako_ui::tokens::ThemeTokens::new(true), None, 1.0);
        let face = |part, south| {
            let mut pixels = vec![0u32; 101 * 101];
            moon(&mut Canvas::new(&mut pixels, 101, 101), (50.5, 50.5), 48.0, (part, south), &ink);
            pixels
        };
        for part in [0.12, 0.3, 0.5, 0.8] {
            let mut turned = face(part, false);
            turned.reverse();
            assert_eq!(turned, face(part, true), "{part}");
        }
        let lit = |pixels: &[u32], x: usize| pixels[50 * 101 + x] == 0xFF_F4F1E8;
        assert!(lit(&face(0.25, false), 85) && !lit(&face(0.25, false), 15), "it grows from the right");
        assert!(lit(&face(0.25, true), 15) && !lit(&face(0.25, true), 85), "and there from the left");
    }

    #[test]
    fn the_sun_is_where_it_is_on_its_way() {
        let t = sonari_strings_in(Language::PtBr);
        // São Paulo, three hours behind.
        let sun = sun_day(Date::new(2026, 12, 21), (-235, -466));
        let at = |utc: f64| sun_view(t, "São Paulo", sun, utc, -3.0, true);
        let noon = at(15.0);
        assert!((noon.at.unwrap() - 0.5).abs() < 0.05, "{noon:?}");
        assert_eq!((&noon.rise[..2], &noon.set[..2]), ("05", "18"));
        assert!(at(4.0).at.unwrap() < 0.0 && at(23.5).at.unwrap() > 1.0 && at(0.5).at.unwrap() > 1.0, "after midnight in Greenwich it is still that evening there");
        let night = sun_view(t, "Tromsø", sun_day(Date::new(2026, 12, 21), (696, 189)), 11.0, 1.0, true);
        assert_eq!((night.rise.as_str(), night.at), ("", None));
        assert_eq!(night.long, t.sun_no_day);
    }

    /// At midnight it is at the end of its way, and nothing of it is cut off nor seen through it.
    #[test]
    fn the_sun_is_whole_at_midnight() {
        let t = sonari_strings_in(Language::PtBr);
        let sun = sun_day(Date::new(2026, 12, 31), (-235, -466));
        let ink = crate::sonari::widgets::draw::ink_of(shell_core::sonari::start::WidgetLook::default(), &mako_ui::tokens::ThemeTokens::new(false), None, 1.0);
        let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
        for (w, h) in [(164usize, 164usize), (344, 164), (344, 344)] {
            for utc in [3.0, 2.98] {
                let view = sun_view(t, "", sun, utc, -3.0, true);
                let mut pixels = vec![0u32; w * h];
                scene.draw_sun(&mut Canvas::new(&mut pixels, w, h), RectF::new(0.0, 0.0, w as f32, h as f32), &view, &ink, t);
                // As much of it from side to side as from top to bottom, over the words under it.
                let (soft, foot) = (ink.soft() >> 24, if h > 300 { 280 } else { 111 });
                let of = |x: usize, y: usize| (pixels[y * w + x] >> 24).abs_diff(soft) <= 2;
                let wide = (0..foot).map(|y| (0..w).filter(|x| of(*x, y)).count()).max().unwrap();
                let tall = (0..w).map(|x| (0..foot).filter(|y| of(x, *y)).count()).max().unwrap();
                assert!(wide >= 12 && wide.abs_diff(tall) <= 1, "{w} by {h} at {utc}: {wide} across, {tall} down");
            }
        }
    }

    #[test]
    fn the_year_counts_today_as_gone() {
        let (t, lang) = (sonari_strings_in(Language::EnUs), Language::EnUs);
        let ui = shell_core::i18n::ui_strings(lang);
        let of = |date: Date| match year_view(t, ui, lang, date) {
            DayView::Year { gone, today, days, left, .. } => (gone, today, days, left),
            _ => unreachable!(),
        };
        assert_eq!(of(Date::new(2026, 12, 31)), (1.0, 365, 365, fill(t.year_days_left, &[&0])));
        assert_eq!(of(Date::new(2028, 12, 30)).2, 366);
        let DayView::Year { months, .. } = year_view(t, ui, lang, Date::new(2028, 6, 1)) else { unreachable!() };
        assert_eq!(months.iter().map(|m| m.days).sum::<usize>(), 366);
        // The 1st of January of 2028 is a Saturday, and February has its 29 days from a Tuesday.
        assert_eq!((months[0].first, months[1].first, months[1].days), (6, 2, 29));
        assert_eq!(of(Date::new(2028, 12, 30)).3, t.year_day_left);
    }

    #[test]
    fn a_habit_shows_its_last_days_with_today_at_the_end() {
        let mut habit = Habit::new("Read");
        let today = Date::new(2026, 12, 31).to_days();
        for day in [today, today - 1, today - 3] {
            habit.turn(day);
        }
        let view = habits_view(sonari_strings_in(Language::EnUs), &[habit], today, &["S", "M", "T", "W", "T", "F", "S"], String::new(), None);
        let (_, row, days) = &view.items[0];
        assert_eq!((row.contains('2'), days.len()), (true, MOST_DAYS));
        assert_eq!(&days[MOST_DAYS - 4..], [true, false, true, true]);
        assert_eq!(view.days[MOST_DAYS - 1], "T", "a Thursday");
    }
}
