//! The widgets of what the computer has and of what was browsed: the battery, the room on its drives,
//! and how many pages were seen each day.

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::cupertino as cup;
use mako_ui::geom::RectF;
use mako_ui::text::FontFace;
use mako_ui::tokens::Typography;
use shell_core::SonariStrings;
use shell_core::i18n::format::format_percent;
use shell_core::i18n::{Language, fill};
use shell_core::menu_bar::BatteryStatus;
use shell_core::sonari::downloads::format_size;
use shell_core::sonari::library::Visit;

use super::draw::{Along, Ink, inset, ring};
use crate::sonari::scene::Scene;

/// How many days are counted, for the widest.
pub(super) const DAYS: usize = 28;
/// The most drives told of.
const MOST_DRIVES: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::sonari) enum MachineView {
    Battery { there: bool, part: f32, percent: String, charging: bool, said: String },
    Storage { title: String, drives: Vec<Drive> },
    /// The pages of each of the last days, today's last, with its letter.
    Activity { title: String, days: Vec<(&'static str, u32)>, today: String, said: String, week: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::sonari) struct Drive {
    pub name: String,
    pub free: String,
    /// How much of it is taken.
    pub part: f32,
    pub percent: String,
}

pub(super) fn battery_view(t: &SonariStrings, lang: Language, now: &BatteryStatus) -> MachineView {
    let said = if !now.present {
        t.battery_none.to_string()
    } else if now.charging {
        t.battery_charging.to_string()
    } else if now.ac_online {
        t.battery_plugged.to_string()
    } else {
        match now.remaining_secs {
            Some(secs) => fill(t.battery_left, &[&(secs / 3600), &(secs / 60 % 60)]),
            None => t.battery_in_use.to_string(),
        }
    };
    MachineView::Battery {
        there: now.present,
        part: f32::from(now.percent) / 100.0,
        percent: format_percent(&now.percent.to_string(), lang),
        charging: now.present && now.charging,
        said,
    }
}

/// `drives` as each is called, with its room and what is left of that, in bytes.
pub(super) fn storage_view(t: &SonariStrings, lang: Language, drives: &[(String, u64, u64)]) -> MachineView {
    let mark = t.decimal_mark.chars().next().unwrap_or('.');
    let told = |(name, all, free): &(String, u64, u64)| {
        let part = if *all == 0 { 0.0 } else { 1.0 - *free as f32 / *all as f32 };
        Drive {
            name: name.clone(),
            free: fill(t.storage_free, &[&format_size(*free, mark), &format_size(*all, mark)]),
            part: part.clamp(0.0, 1.0),
            percent: format_percent(&format!("{:.0}", part * 100.0), lang),
        }
    };
    MachineView::Storage { title: t.widget_name_storage.to_string(), drives: drives.iter().take(MOST_DRIVES).map(told).collect() }
}

/// How many pages of `history` were seen on each of the last days, today's last; `offset` is the
/// user's time from UTC's, in seconds.
pub(super) fn pages_by_day(history: &[Visit], now: i64, offset: i64) -> [u32; DAYS] {
    let day = |at: i64| (at + offset).div_euclid(86_400);
    let today = day(now);
    let mut days = [0; DAYS];
    for visit in history {
        // A page of an older Sonari's has only when it was last seen.
        let last = [visit.last];
        for &at in if visit.days.is_empty() { &last[..] } else { &visit.days } {
            let ago = today - day(at);
            if (0..DAYS as i64).contains(&ago) {
                days[DAYS - 1 - ago as usize] += 1;
            }
        }
    }
    days
}

pub(super) fn activity_view(t: &SonariStrings, days: &[u32; DAYS], today: i64, letters: &[&'static str; 7]) -> MachineView {
    let week: u32 = days[DAYS - 7..].iter().sum();
    MachineView::Activity {
        title: t.widget_name_activity.to_string(),
        // The first of January 1970 was a Thursday.
        days: days.iter().enumerate().map(|(n, &count)| (letters[(today - (DAYS - 1 - n) as i64 + 4).rem_euclid(7) as usize], count)).collect(),
        today: days[DAYS - 1].to_string(),
        said: t.activity_today.to_string(),
        week: fill(t.activity_week, &[&week]),
    }
}

impl Scene {
    pub(super) fn draw_machine(&mut self, canvas: &mut Canvas<'_>, rect: RectF, view: &MachineView, titled: bool, ink: &Ink) {
        match view {
            MachineView::Battery { there, part, percent, charging, said } => self.draw_battery(canvas, rect, (*there, *part, *charging), (percent, said), ink),
            MachineView::Storage { title, drives } => self.draw_storage(canvas, rect, title, titled, drives, ink),
            MachineView::Activity { title, days, today, said, week } => self.draw_activity(canvas, rect, (title, today, said, week), titled, days, ink),
        }
    }

    fn draw_battery(&mut self, canvas: &mut Canvas<'_>, rect: RectF, (there, part, charging): (bool, f32, bool), (percent, said): (&str, &str), ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(16.0));
        if !there {
            self.mark(canvas, ink, cup::BATTERY_EMPTY, 32.0, (rect.center_x(), rect.center_y() - 12.0 * s), ink.soft());
            let words = RectF::new(rect.x + 10.0 * s, rect.center_y() + 8.0 * s, rect.width - 20.0 * s, 34.0 * s);
            self.text.draw_text_two_lines_centered(canvas, said, words, FontFace::Regular, ink.px(Typography::FOOTNOTE), ink.soft(), None);
            return;
        }
        let green = if ink.palette.dark { 0xFF_4CD27A } else { 0xFF_1F9D4D };
        let argb = if part <= 0.2 && !charging { ink.palette.warning } else { green };
        if rect.width > rect.height * 1.4 {
            // Its own shape, filled as far as it is.
            let k = (inside.height / (132.0 * s)).clamp(1.0, 1.6);
            let tall = (54.0 * k * s).round();
            let body = RectF::new(inside.x, inside.y + (inside.height - tall - 30.0 * k * s) * 0.5, inside.width - 9.0 * s, tall);
            let radius = (tall * 0.28).round();
            canvas.fill_rounded_rect(body, radius, with_alpha(ink.main(), 0.13));
            let level = inset(body, (4.0 * s).round());
            canvas.fill_rounded_rect(RectF { width: (level.width * part).max(level.height * 0.5), ..level }, (radius - 4.0 * s).max(2.0), argb);
            let tip = RectF::new(body.right() + 3.0 * s, body.center_y() - tall * 0.17, 4.0 * s, tall * 0.34);
            canvas.fill_rounded_rect(tip, 2.0 * s, with_alpha(ink.main(), 0.28));
            let foot = RectF::new(inside.x, body.bottom() + 10.0 * k * s, inside.width, 22.0 * k * s);
            self.say(canvas, ink, percent, foot, Along::Left, FontFace::Semibold, 17.0 * k, ink.main());
            let left = self.text.measure_width(percent, FontFace::Semibold, ink.px(17.0 * k)).ceil() + 12.0 * s;
            self.say_whole(canvas, ink, said, RectF::new(foot.x + left, foot.y, foot.width - left, foot.height), Along::Right, FontFace::Regular, Typography::BODY * k, ink.soft());
            return;
        }
        let foot = 18.0 * s;
        let r = ((inside.height - foot - 8.0 * s).min(inside.width)) * 0.5;
        let at = (inside.center_x(), inside.y + r);
        let wide = (r * 0.18).clamp(4.0 * s, 16.0 * s);
        ring(canvas, at, r - wide * 0.5, wide, 1.0, with_alpha(ink.main(), 0.14));
        ring(canvas, at, r - wide * 0.5, wide, part.clamp(0.0, 1.0), argb);
        let room = r * 1.2;
        let up = if charging { r * 0.10 } else { 0.0 };
        self.digits(canvas, ink, percent, RectF::new(at.0 - room * 0.5, at.1 - room * 0.5 - up, room, room), Along::Middle, FontFace::Semibold, (r / s * 0.44).clamp(14.0, 56.0), ink.main());
        if charging {
            self.mark(canvas, ink, cup::BOLT_FILL, r / s * 0.26, (at.0, at.1 + r * 0.42), argb);
        }
        self.say_whole(canvas, ink, said, RectF::new(inside.x, inside.bottom() - foot, inside.width, foot), Along::Middle, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
    }

    /// The line of a title, where there is one, and the room left under it.
    fn headed(&mut self, canvas: &mut Canvas<'_>, inside: RectF, title: Option<&str>, ink: &Ink) -> RectF {
        let Some(title) = title else {
            return inside;
        };
        let s = ink.s;
        self.say(canvas, ink, title, RectF::new(inside.x, inside.y - 2.0 * s, inside.width, 18.0 * s), Along::Left, FontFace::Semibold, Typography::BODY, ink.name());
        RectF::new(inside.x, inside.y + 22.0 * s, inside.width, inside.height - 22.0 * s)
    }

    fn draw_storage(&mut self, canvas: &mut Canvas<'_>, rect: RectF, title: &str, titled: bool, drives: &[Drive], ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(16.0));
        let room = self.headed(canvas, inside, titled.then_some(title), ink);
        // Two side by side on a very wide one.
        let columns = if room.width > 520.0 * s && drives.len() > 2 { 2 } else { 1 };
        let down = ((room.height / (44.0 * s)) as usize).max(1);
        let shown = drives.len().min(down * columns);
        if shown == 0 {
            return;
        }
        let down = shown.div_ceil(columns);
        let (tall, wide) = ((room.height / down as f32).min(104.0 * s), (room.width - 24.0 * s * (columns - 1) as f32) / columns as f32);
        // Larger where there is room for it.
        let k = (tall / (62.0 * s)).clamp(1.0, 1.6);
        let (small, least) = (Typography::FOOTNOTE * k, Typography::CAPTION * k);
        for (n, drive) in drives.iter().take(shown).enumerate() {
            let row = RectF::new(room.x + (wide + 24.0 * s) * (n / down) as f32, room.y + tall * (n % down) as f32, wide, tall);
            let top = row.y + (tall - 42.0 * k * s).max(0.0) * 0.5;
            let line = RectF::new(row.x, top, row.width, 17.0 * k * s);
            let argb = if drive.part > 0.9 { ink.palette.warning } else { ink.accent() };
            let right = self.text.measure_width(&drive.percent, FontFace::Semibold, ink.px(small)).ceil() + 8.0 * s;
            self.say(canvas, ink, &drive.name, RectF { width: line.width - right, ..line }, Along::Left, FontFace::Semibold, small, ink.main());
            self.say(canvas, ink, &drive.percent, line, Along::Right, FontFace::Semibold, small, ink.main());
            let bar = RectF::new(row.x, (top + 19.0 * k * s).round(), row.width, (6.0 * k * s).round());
            canvas.fill_rounded_rect(bar, bar.height * 0.5, with_alpha(ink.main(), 0.16));
            canvas.fill_rounded_rect(RectF { width: (bar.width * drive.part).max(bar.height), ..bar }, bar.height * 0.5, argb);
            self.say_whole(canvas, ink, &drive.free, RectF::new(row.x, bar.bottom() + 1.0 * s, row.width, 16.0 * k * s), Along::Left, FontFace::Regular, least, ink.soft());
        }
    }

    fn draw_activity(&mut self, canvas: &mut Canvas<'_>, rect: RectF, (title, today, said, week): (&str, &str, &str, &str), titled: bool, days: &[(&'static str, u32)], ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(16.0));
        let mut room = self.headed(canvas, inside, titled.then_some(title), ink);
        // The figure beside the bars on a wide one, over them on another.
        let shown = match room.width / s {
            w if w > 560.0 => DAYS,
            w if w > 420.0 => 14,
            _ => 7,
        };
        let beside = rect.width > rect.height * 1.4;
        let k = (room.height / (110.0 * s)).clamp(0.8, 1.6);
        let words = if beside { RectF::new(room.x, room.y, (room.width * 0.34).min(170.0 * s), room.height) } else { RectF::new(room.x, room.y, room.width, 50.0 * k * s) };
        let big = (if beside { 40.0 } else { 30.0 } * k * s).round();
        let top = if beside { words.y + ((words.height - big - 36.0 * s) * 0.5).max(0.0) } else { words.y };
        self.digits(canvas, ink, today, RectF::new(words.x, top, words.width, big), Along::Left, FontFace::Semibold, big / s, ink.main());
        self.say_whole(canvas, ink, said, RectF::new(words.x, top + big + 1.0 * s, words.width, 17.0 * s), Along::Left, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
        if beside {
            self.say_whole(canvas, ink, week, RectF::new(words.x, top + big + 18.0 * s, words.width, 17.0 * s), Along::Left, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
            room = RectF::new(words.right() + 16.0 * s, room.y, room.right() - words.right() - 16.0 * s, room.height);
        } else {
            let from = top + big + 26.0 * s;
            room = RectF::new(room.x, from, room.width, (room.bottom() - from).max(0.0));
        }
        let days = &days[days.len().saturating_sub(shown)..];
        let most = days.iter().map(|d| d.1).max().unwrap_or(0).max(1) as f32;
        let step = room.width / days.len().max(1) as f32;
        let lettered = room.height > 46.0 * s && step > 12.0 * s;
        let foot = if lettered { 17.0 * s } else { 0.0 };
        let wide = (step * 0.62).min(26.0 * s).round().max(2.0);
        for (n, (letter, count)) in days.iter().enumerate() {
            let x = room.x + step * n as f32;
            let last = n + 1 == days.len();
            let all = (room.height - foot).max(4.0 * s);
            let tall = (all * *count as f32 / most).max(3.0 * s).round();
            let bar = RectF::new((x + (step - wide) * 0.5).round(), (room.y + all - tall).round(), wide, tall);
            let argb = if last { ink.accent() } else { with_alpha(ink.main(), if *count == 0 { 0.14 } else { 0.34 }) };
            canvas.fill_rounded_rect(bar, (wide * 0.32).min(tall * 0.5), argb);
            if lettered {
                let argb = if last { ink.main() } else { ink.soft() };
                self.say(canvas, ink, letter, RectF::new(x, room.bottom() - 15.0 * s, step, 15.0 * s), Along::Middle, if last { FontFace::Semibold } else { FontFace::Regular }, Typography::CAPTION, argb);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_counted_on_the_users_days() {
        let day = 86_400;
        let now = 100 * day + 3600;
        let page = |days: &[i64]| Visit { url: "https://a.com/".into(), last: days[0], days: days.to_vec(), ..Visit::default() };
        // Three hours behind, an hour past midnight in Greenwich is still the day before.
        let history = [page(&[now, now - day]), page(&[now - 40 * day]), Visit { last: now - 6 * day, ..Visit::default() }];
        let there = pages_by_day(&history, now, 0);
        assert_eq!((there[DAYS - 1], there[DAYS - 2], there[DAYS - 7], there.iter().sum::<u32>()), (1, 1, 1, 3));
        assert_eq!(pages_by_day(&history, now, -3 * 3600), there, "they move together");
        let late = [page(&[100 * day + 1800, 99 * day + 80_000])];
        assert_eq!(pages_by_day(&late, now, -3 * 3600)[DAYS - 1], 2, "both of one evening");
    }
}
