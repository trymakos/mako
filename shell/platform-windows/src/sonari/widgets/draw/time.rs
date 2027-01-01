//! What tells the time: clocks, a date, a month, and what counts.

use super::*;

/// The weeks of `grid` with a day of `month`: the last is left out when it is all of the next one.
fn weeks_of(grid: &[Date; 42], month: u8) -> usize {
    if grid[35].month == month { 6 } else { 5 }
}

/// Where a clock's hand points to at `turn` of a whole turn, `far` of the way from the middle.
fn around((cx, cy): (f32, f32), radius: f32, turn: f32, far: f32) -> (f32, f32) {
    let angle = turn * TAU;
    (cx + angle.sin() * radius * far, cy - angle.cos() * radius * far)
}

/// A line with round ends.
fn stroke(canvas: &mut Canvas<'_>, from: (f32, f32), to: (f32, f32), wide: f32, argb: u32) {
    let half = wide * 0.5;
    let by = half + 1.0;
    let bounds = RectF::new(from.0.min(to.0) - by, from.1.min(to.1) - by, (from.0 - to.0).abs() + by * 2.0, (from.1 - to.1).abs() + by * 2.0);
    canvas.fill_sdf(bounds, argb, |x, y| off_line((x, y), from, to, half));
}

/// The hours' hand and the minutes', and what they turn on.
fn hands(canvas: &mut Canvas<'_>, middle: (f32, f32), radius: f32, now: &ClockView, argb: u32) {
    let minutes = f32::from(now.minute) + f32::from(now.second.unwrap_or(0)) / 60.0;
    let hours = f32::from(now.hour % 12) + minutes / 60.0;
    for (turn, far, wide) in [(hours / 12.0, 0.50, 0.075), (minutes / 60.0, 0.78, 0.055)] {
        let (neck, tip) = (around(middle, radius, turn, 0.18), around(middle, radius, turn, far));
        let wide = (radius * wide).max(1.6);
        // Thin by the middle, as a watch's.
        stroke(canvas, middle, neck, (wide * 0.45).max(1.0), argb);
        stroke(canvas, neck, tip, wide, argb);
    }
    canvas.fill_circle(middle.0, middle.1, (radius * 0.05).max(1.8), argb);
}

impl Scene {
    /// A clock with hands: its face alone, or with the day beside it where it is wide.
    pub(super) fn draw_dial(&mut self, canvas: &mut Canvas<'_>, rect: RectF, now: &ClockView, ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(10.0));
        if rect.width < rect.height * 1.5 || now.detail.is_empty() {
            return self.draw_hands(canvas, inside, now, ink);
        }
        let k = (inside.height / (144.0 * s)).clamp(0.7, 1.9);
        let (gap, room) = (18.0 * k * s, inside.width - inside.height);
        let (day, rest) = now.detail.split_once(", ").unwrap_or(("", &now.detail));
        let (head, said) = ((17.0 * k).round(), (14.0 * k).round());
        let mut words = if day.is_empty() { Vec::new() } else { vec![(day.to_string(), FontFace::Semibold, head, ink.main())] };
        words.extend(self.wrapped(rest, room - gap * 2.0, said * s, FontFace::Regular).into_iter().take(3).map(|line| (line, FontFace::Regular, said, ink.soft())));
        // The two together in its middle.
        let wide = words.iter().map(|(text, face, size, _)| self.text.measure_width(text, *face, (size * s).round())).fold(0.0, f32::max).min(room - gap);
        let left = inside.x + ((room - gap - wide) * 0.5).max(0.0).round();
        self.draw_hands(canvas, RectF::new(left, inside.y, inside.height, inside.height), now, ink);
        let x = left + inside.height + gap;
        let mut y = inside.center_y() - words.iter().map(|w| w.2 * 1.3 * s).sum::<f32>() * 0.5;
        for (text, face, size, argb) in &words {
            let line = size * 1.3 * s;
            self.say(canvas, ink, text, RectF::new(x, y, inside.right() - x, line), Along::Left, *face, *size, *argb);
            y += line;
        }
    }

    /// A clock's face in the middle of `rect`, with its hands.
    pub(super) fn draw_hands(&mut self, canvas: &mut Canvas<'_>, rect: RectF, now: &ClockView, ink: &Ink) {
        let radius = rect.width.min(rect.height) * 0.5;
        let (cx, cy) = (rect.center_x(), rect.center_y());
        canvas.fill_circle(cx, cy, radius, with_alpha(ink.main(), if ink.palette.dark { 0.10 } else { 0.07 }));
        let at = |turn: f32, far: f32| around((cx, cy), radius, turn, far);
        let small = radius < 34.0 * ink.s;
        for tick in 0..60 {
            let hour = tick % 5 == 0;
            if !hour && small {
                continue;
            }
            let turn = tick as f32 / 60.0;
            let (from, wide, argb) = if hour { (0.84, 0.030, ink.soft()) } else { (0.90, 0.012, with_alpha(ink.main(), 0.32)) };
            stroke(canvas, at(turn, from), at(turn, 0.93), (radius * wide).max(1.0), argb);
        }
        if radius > 54.0 * ink.s {
            for hour in 1..=12 {
                let (x, y) = at(hour as f32 / 12.0, 0.69);
                let side = radius * 0.4;
                self.say(canvas, ink, &hour.to_string(), RectF::new(x - side * 0.5, y - side * 0.5, side, side), Along::Middle, FontFace::Semibold, radius * 0.19 / ink.s, ink.main());
            }
        }
        hands(canvas, (cx, cy), radius, now, ink.main());
        if now.second.is_some() {
            let turn = f32::from(now.second.unwrap_or(0)) / 60.0;
            stroke(canvas, at(turn + 0.5, 0.16), at(turn, 0.86), (radius * 0.022).max(1.0), ink.accent());
            canvas.fill_circle(cx, cy, (radius * 0.05).max(1.8), ink.accent());
        }
    }

    /// The face of a city's clock: white by day and black by night, whatever is behind it.
    fn draw_city_face(&mut self, canvas: &mut Canvas<'_>, rect: RectF, now: &ClockView, ink: &Ink) {
        let s = ink.s;
        let radius = rect.width.min(rect.height) * 0.5;
        let (cx, cy) = (rect.center_x(), rect.center_y());
        let day = (6..18).contains(&now.hour);
        let (face, over) = if day { (0xFF_FFFFFF, 0xFF_1C1C1E) } else { (0xFF_1C1C1E, 0xFF_FFFFFF) };
        canvas.drop_shadow(RectF::new(cx - radius, cy - radius, radius * 2.0, radius * 2.0), radius, 5.0 * s, 2.0 * s, 0x38_000000);
        canvas.fill_circle(cx, cy, radius, face);
        if !day {
            // Told from a dark glass.
            ring(canvas, (cx, cy), radius - 0.5 * s, s, 1.0, 0x26_FFFFFF);
        }
        // The hands stop short of the numbers, to be read at any time.
        let small = radius < 28.0 * s;
        if small {
            for hour in 0..12 {
                let long = if hour % 3 == 0 { 0.70 } else { 0.78 };
                let (turn, argb) = (hour as f32 / 12.0, with_alpha(over, if hour % 3 == 0 { 0.9 } else { 0.4 }));
                stroke(canvas, around((cx, cy), radius, turn, long), around((cx, cy), radius, turn, 0.86), (radius * 0.05).max(s), argb);
            }
        } else {
            let (own, side) = (ink.on_card(), radius * 0.5);
            for hour in 1..=12 {
                let (x, y) = around((cx, cy), radius, hour as f32 / 12.0, 0.80);
                self.say(canvas, &own, &hour.to_string(), RectF::new(x - side * 0.5, y - side * 0.5, side, side), Along::Middle, FontFace::Semibold, radius * 0.235 / s, over);
            }
        }
        hands(canvas, (cx, cy), radius * if small { 0.92 } else { 0.83 }, now, over);
        canvas.fill_circle(cx, cy, (radius * 0.022).max(0.8 * s), face);
    }

    pub(super) fn draw_digital(&mut self, canvas: &mut Canvas<'_>, rect: RectF, now: &ClockView, ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(14.0));
        let dated = !now.detail.is_empty() && inside.height > 60.0 * s;
        let below = if dated { (inside.height * 0.22).clamp(16.0 * s, 34.0 * s) } else { 0.0 };
        let face = if inside.height > 90.0 * s { FontFace::Regular } else { FontFace::Semibold };
        // The two together in its middle.
        let room = RectF::new(inside.x, inside.y, inside.width, inside.height - below);
        let tall = (self.digits_fit(&now.text, room, face, 190.0 * s).0 * 1.02).min(room.height);
        let time = RectF::new(inside.x, inside.center_y() - (tall + below) * 0.5, inside.width, tall);
        let line = self.digits(canvas, ink, &now.text, time, Along::Middle, face, 190.0, ink.main());
        if dated {
            let y = (line.bottom() + 2.0 * s).min(inside.bottom() - below);
            let size = (below / s * 0.6).clamp(11.0, 18.0);
            let fits = self.text.measure_width(&now.detail, FontFace::Semibold, (size * 0.9 * s).round()) <= inside.width;
            let day = if fits || now.short.is_empty() { &now.detail } else { &now.short };
            self.say_whole(canvas, ink, day, RectF::new(inside.x, y, inside.width, below), Along::Middle, FontFace::Semibold, size, ink.soft());
        }
    }

    pub(super) fn draw_world(&mut self, canvas: &mut Canvas<'_>, geom: &StartGeom, n: usize, cities: &[ClockView], ink: &Ink, look: &PageLook<'_>) {
        let s = ink.s;
        let rect = geom.panels[n].rect;
        let inside = inset(rect, ink.px(14.0));
        let lines: Vec<(usize, RectF)> = geom
            .spots
            .iter()
            .filter(|spot| spot.panel == n)
            .filter_map(|spot| if let PageHit::Widget(_, Part::Row(at)) = spot.hit { Some((at, spot.rect)) } else { None })
            .collect();
        if cities.is_empty() {
            self.say(canvas, ink, look.strings.widget_choose_cities, inside, Along::Middle, FontFace::Regular, Typography::BODY, ink.soft());
            return;
        }
        let over = |at: usize| geom.held == Some(PageHit::Widget(geom.panels[n].id, Part::Row(at)));
        let held = |scene: &mut Self, canvas: &mut Canvas<'_>, at: usize, rect: RectF| {
            if over(at) {
                scene.under_held(canvas, roomy(rect, geom.panels[n].rect, s), 10.0, ink);
            }
        };
        if world_wide(rect) {
            // Side by side, each with its face. The names are as large as leaves them all whole.
            let room = lines.first().map_or(0.0, |line| line.1.width) - 6.0 * s;
            let whole = cities.iter().take(lines.len()).all(|city| self.text.measure_width(&city.name, FontFace::Semibold, (Typography::BODY * s).round()) <= room);
            let name = if whole { Typography::BODY } else { Typography::CAPTION };
            for (at, place) in lines {
                let Some(city) = cities.get(at) else {
                    continue;
                };
                held(self, canvas, at, place);
                let (x, wide) = (place.x, place.width);
                let face = (inside.height - 42.0 * s).min(wide - 14.0 * s).max(30.0 * s);
                let top = (place.center_y() - (face + 42.0 * s) * 0.5).round();
                let dial = RectF::new((x + (wide - face) * 0.5).round(), top, face, face);
                self.draw_city_face(canvas, dial, city, ink);
                let line = |y: f32, h: f32| RectF::new(x + 3.0 * s, dial.bottom() + y * s, room, h * s);
                self.say_whole(canvas, ink, &city.name, line(7.0, 18.0), Along::Middle, FontFace::Semibold, name, ink.main());
                let far = self.city_detail(&city.detail, room, Typography::FOOTNOTE * s);
                self.say(canvas, ink, far, line(25.0, 16.0), Along::Middle, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
            }
            return;
        }
        // Where there is room, a small face by each name says whether it is day there.
        let faces = inside.width >= 230.0 * s;
        let still = !(0..cities.len()).any(over);
        for (at, line) in lines {
            let Some(city) = cities.get(at) else {
                continue;
            };
            held(self, canvas, at, line);
            let tall = line.height;
            let side = (tall * 0.68).min(42.0 * s).round();
            let lead = if faces { side + (12.0 * s).round() } else { 0.0 };
            if faces {
                self.draw_city_face(canvas, RectF::new(line.x, (line.center_y() - side * 0.5).round(), side, side), city, ink);
            }
            if at > 0 && still {
                canvas.fill_rect(RectF::new(line.x + lead, line.y.round(), line.width - lead, 1.0), with_alpha(ink.main(), 0.12));
            }
            // Where it is narrow, it leaves the names theirs.
            let k = (tall / (40.0 * s)).min((((inside.width - lead) / s - 90.0) / 62.0).max(1.0));
            let down = (tall - 40.0 * s * k) * 0.5;
            let most = RectF::new(line.right() - 62.0 * s * k, line.y, 62.0 * s * k, tall * 0.95);
            // The name has all that the time leaves.
            let clock = self.digits_fit(&city.text, most, FontFace::Regular, 23.0 * k * s).1.ceil() + 6.0 * s;
            let room = line.width - lead - clock;
            let words = |y: f32, h: f32| RectF::new(line.x + lead, line.y + down + y * s * k, room, h * s * k);
            self.say_whole(canvas, ink, &city.name, words(3.0, 18.0), Along::Left, FontFace::Semibold, Typography::BODY * k.min(1.3), ink.main());
            let far = self.city_detail(&city.detail, room, Typography::CAPTION * k.min(1.25) * s);
            self.say_whole(canvas, ink, far, words(20.0, 15.0), Along::Left, FontFace::Regular, Typography::CAPTION * k.min(1.25), ink.soft());
            self.digits(canvas, ink, &city.text, most, Along::Right, FontFace::Regular, 23.0 * k, ink.main());
        }
    }

    /// The day and how far off a city is, or only how far where there is no room for both.
    pub(super) fn city_detail<'a>(&mut self, detail: &'a str, wide: f32, px: f32) -> &'a str {
        match detail.split_once(", ") {
            Some((_, far)) if self.text.measure_width(detail, FontFace::Regular, px.round()) > wide => far,
            _ => detail,
        }
    }

    pub(super) fn draw_date(&mut self, canvas: &mut Canvas<'_>, rect: RectF, [weekday, day, month]: [&String; 3], ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(14.0));
        let red = if ink.palette.dark { 0xFF_FF6961 } else { 0xFF_E5352B };
        // As a calendar's, where red can be told from what is behind.
        let red = match (ink.chosen, ink.level) {
            (true, _) => ink.accent(),
            (_, Some(level)) if told_from(red, level) < 2.2 => ink.main(),
            _ => red,
        };
        if rect.width > rect.height * 1.5 {
            // The number, and the words beside it.
            let k = (inside.height / (132.0 * s)).clamp(1.0, 1.7);
            let mut words = 0.0_f32;
            for (text, face, size) in [(weekday, FontFace::Semibold, 17.0), (month, FontFace::Regular, 15.0)] {
                words = words.max(self.text.measure_width(text, face, (size * k * s).round()).ceil() + 2.0 * s);
            }
            // The words are read whole: the number takes what they leave.
            let room = (inside.width - 16.0 * k * s - words).max(inside.width * 0.3).min(inside.height * 1.15);
            let number = RectF::new(inside.x, inside.y, room, inside.height);
            let wide = self.digits_fit(day, number, FontFace::Semibold, 130.0 * k * s).1;
            let left = inside.x + ((inside.width - wide - 16.0 * k * s - words) * 0.5).max(0.0);
            let line = self.digits(canvas, ink, day, RectF { x: left, ..number }, Along::Left, FontFace::Semibold, 130.0 * k, ink.main());
            let x = line.right() + 16.0 * k * s;
            let (wide, mid) = (inside.right() - x, inside.center_y());
            self.say(canvas, ink, weekday, RectF::new(x, mid - 27.0 * k * s, wide, 26.0 * k * s), Along::Left, FontFace::Semibold, 17.0 * k, red);
            self.say(canvas, ink, month, RectF::new(x, mid + 1.0 * s, wide, 24.0 * k * s), Along::Left, FontFace::Regular, 15.0 * k, ink.soft());
            return;
        }
        let line = (inside.height * 0.17).clamp(14.0 * s, 40.0 * s);
        let size = (line / s * 0.78).clamp(11.0, 28.0);
        self.say(canvas, ink, weekday, RectF::new(inside.x, inside.y, inside.width, line), Along::Middle, FontFace::Semibold, size, red);
        let number = RectF::new(inside.x, inside.y + line, inside.width, inside.height - line * 2.0);
        self.digits(canvas, ink, day, number, Along::Middle, FontFace::Semibold, 210.0, ink.main());
        self.say(canvas, ink, month, RectF::new(inside.x, inside.bottom() - line, inside.width, line), Along::Middle, FontFace::Regular, size, ink.soft());
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_calendar(&mut self, canvas: &mut Canvas<'_>, rect: RectF, [title, following]: [&str; 2], days: &[&'static str; 7], grid: &[Date; 42], month: u8, today: Date, over: Option<Part>, ink: &Ink) {
        let s = ink.s;
        let pad = ink.px(14.0);
        let shape = calendar_shape(rect, s);
        let (previous, next) = calendar_steps(rect, s);
        for (at, glyph, part) in [(previous, cup::CHEVRON_LEFT, Part::Previous), (next, cup::CHEVRON_RIGHT, Part::Next)] {
            if over == Some(part) {
                canvas.fill_circle(at.center_x(), at.center_y(), at.width * 0.5, with_alpha(ink.main(), 0.12));
            }
            self.mark(canvas, ink, glyph, 12.0, (at.center_x(), at.center_y()), ink.soft());
        }
        if shape == CalendarShape::Beside {
            // The day it is, large, over the arrows; the month has all of the height.
            let k = (rect.height / (164.0 * s)).clamp(0.8, 1.5);
            let left = (rect.width * 0.34).min(150.0 * k * s);
            let words = RectF::new(rect.x + pad, rect.y + 12.0 * s, left - pad, 22.0 * k * s);
            self.say(canvas, ink, title, words, Along::Left, FontFace::Semibold, 15.0 * k, ink.name());
            let number = RectF::new(words.x, words.bottom(), words.width, previous.y - words.bottom() - 2.0 * s);
            // Of the month it is only.
            if grid[15].first_of_month() == today.first_of_month() {
                self.digits(canvas, ink, &today.day.to_string(), number, Along::Left, FontFace::Semibold, 76.0 * k, ink.main());
            }
            let month_at = RectF::new(rect.x + left, rect.y + 10.0 * s, rect.width - left - 10.0 * s, rect.height - 20.0 * s);
            return self.draw_month(canvas, month_at, days, (grid, month, weeks_of(grid, month)), today, ink);
        }
        let half = if shape == CalendarShape::Two { (rect.width * 0.5).round() } else { rect.width };
        let head = RectF::new(rect.x + pad, rect.y + 12.0 * s, previous.x.min(rect.x + half) - rect.x - pad, 22.0 * s);
        self.say(canvas, ink, title, head, Along::Left, FontFace::Semibold, 14.0, ink.name());
        let inside = RectF::new(rect.x + 10.0 * s, head.bottom() + 4.0 * s, half - 20.0 * s, rect.bottom() - head.bottom() - 12.0 * s);
        // Two side by side have as many weeks, so that their lines meet.
        let then = grid[15].first_of_month().add_months(1);
        let following_grid = month_grid(then.year, then.month, grid[0].weekday());
        let weeks = if shape == CalendarShape::Two { weeks_of(grid, month).max(weeks_of(&following_grid, then.month)) } else { weeks_of(grid, month) };
        self.draw_month(canvas, inside, days, (grid, month, weeks), today, ink);
        if shape == CalendarShape::Two {
            let next_head = RectF::new(rect.x + half + pad - 4.0 * s, head.y, previous.x - rect.x - half - pad, head.height);
            self.say(canvas, ink, following, next_head, Along::Left, FontFace::Semibold, 14.0, ink.name());
            self.draw_month(canvas, RectF { x: inside.x + half, ..inside }, days, (&following_grid, then.month, weeks), today, ink);
        }
    }

    /// The days of a month, so many weeks of them, under the letters of the week.
    fn draw_month(&mut self, canvas: &mut Canvas<'_>, inside: RectF, days: &[&'static str; 7], (grid, month, weeks): (&[Date; 42], u8, usize), today: Date, ink: &Ink) {
        let s = ink.s;
        let (wide, tall) = (inside.width / 7.0, inside.height / (weeks + 1) as f32);
        let size = (tall / s * 0.52).min(wide / s * 0.5).clamp(8.0, 15.0);
        for (n, day) in days.iter().enumerate() {
            let cell = RectF::new(inside.x + wide * n as f32, inside.y, wide, tall);
            self.say(canvas, ink, day, cell, Along::Middle, FontFace::Semibold, size * 0.86, ink.palette.muted);
        }
        for (n, date) in grid.iter().take(weeks * 7).enumerate() {
            let cell = RectF::new(inside.x + wide * (n % 7) as f32, inside.y + tall * (n / 7 + 1) as f32, wide, tall);
            let own = date.month == month;
            if *date == today {
                canvas.fill_circle(cell.center_x(), cell.center_y(), wide.min(tall) * 0.48, ink.accent());
                self.say(canvas, &Ink { bare: false, ..*ink }, &date.day.to_string(), cell, Along::Middle, FontFace::Semibold, size, 0xFF_FFFFFF);
            } else {
                let argb = if own { ink.main() } else { with_alpha(ink.main(), 0.3) };
                self.say(canvas, ink, &date.day.to_string(), cell, Along::Middle, FontFace::Regular, size, argb);
            }
        }
    }

    pub(super) fn draw_countdown(&mut self, canvas: &mut Canvas<'_>, rect: RectF, [name, number, unit, date]: [&String; 4], ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(16.0));
        if rect.width > rect.height * 1.5 {
            // The number, and what it is of beside it.
            let k = (inside.height / (132.0 * s)).clamp(0.8, 1.8);
            let gap = 16.0 * k * s;
            let mut words = 0.0_f32;
            for (text, face, size) in [(unit, FontFace::Semibold, 17.0), (name, FontFace::Semibold, 14.0), (date, FontFace::Regular, 13.0)] {
                words = words.max(self.text.measure_width(text, face, (size * k * s).round()).ceil() + 2.0 * s);
            }
            let room = (inside.width - gap - words).max(inside.width * 0.35);
            let big = RectF::new(inside.x, inside.y, room, inside.height);
            let wide = self.digits_fit(number, big, FontFace::Semibold, 130.0 * k * s).1;
            let left = inside.x + ((inside.width - wide - gap - words) * 0.5).max(0.0);
            let line = self.digits(canvas, ink, number, RectF { x: left, ..big }, Along::Left, FontFace::Semibold, 130.0 * k, ink.main());
            let x = line.right() + gap;
            let at = |y: f32, h: f32| RectF::new(x, inside.center_y() + y * k * s, inside.right() - x, h * k * s);
            self.say(canvas, ink, unit, at(-35.0, 25.0), Along::Left, FontFace::Semibold, 17.0 * k, ink.main());
            self.say(canvas, ink, name, at(-8.0, 21.0), Along::Left, FontFace::Semibold, 14.0 * k, ink.name());
            self.say(canvas, ink, date, at(13.0, 20.0), Along::Left, FontFace::Regular, 13.0 * k, ink.soft());
            return;
        }
        self.say(canvas, ink, name, RectF::new(inside.x, inside.y, inside.width, 20.0 * s), Along::Left, FontFace::Semibold, 14.0, ink.name());
        let foot = if inside.height > 100.0 * s { 16.0 * s } else { 0.0 };
        let middle = RectF::new(inside.x, inside.y + 22.0 * s, inside.width, inside.height - 22.0 * s - foot);
        let line = (middle.height * 0.26).clamp(14.0 * s, 34.0 * s);
        let big = RectF::new(middle.x, middle.y, middle.width, middle.height - line);
        self.digits(canvas, ink, number, big, Along::Left, FontFace::Semibold, 200.0, ink.main());
        self.say(canvas, ink, unit, RectF::new(middle.x, big.bottom(), middle.width, line), Along::Left, FontFace::Semibold, (line / s * 0.7).min(24.0), ink.main());
        if foot > 0.0 {
            self.say(canvas, ink, date, RectF::new(inside.x, inside.bottom() - foot, inside.width, foot), Along::Left, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_timer(&mut self, canvas: &mut Canvas<'_>, rect: RectF, text: &str, gone: f32, running: bool, over: bool, hit: Option<Part>, ink: &Ink) {
        let s = ink.s;
        let (play, reset) = timer_buttons(rect, s);
        let beside = rect.width > rect.height * 1.4;
        let argb = if over { ink.palette.warning } else { ink.accent() };
        let pad = ink.px(14.0);
        let (at, radius) = if beside {
            let room = RectF::new(rect.x + pad, rect.y + pad, play.x - rect.x - pad * 2.0, rect.height - pad * 2.0);
            ((room.center_x(), room.center_y()), room.width.min(room.height) * 0.5 - 4.0 * s)
        } else {
            ring_over(rect, play, s)
        };
        let wide = (radius * 0.10).clamp(3.0 * s, 9.0 * s);
        ring(canvas, at, radius, wide, 1.0, with_alpha(ink.main(), 0.14));
        ring(canvas, at, radius, wide, if over { 1.0 } else { 1.0 - gone }, argb);
        let words = RectF::new(at.0 - radius * 0.76, at.1 - radius * 0.5, radius * 1.52, radius);
        self.digits(canvas, ink, text, words, Along::Middle, FontFace::Semibold, 88.0, if over { argb } else { ink.main() });
        self.round_button(canvas, play, if running { cup::PAUSE_FILL } else { cup::PLAY_FILL }, hit == Some(Part::Play), true, ink);
        if gone > 0.0 || over || running {
            self.round_button(canvas, reset, cup::ARROW_CLOCKWISE, hit == Some(Part::Reset), false, ink);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_stopwatch(&mut self, canvas: &mut Canvas<'_>, rect: RectF, text: &str, running: bool, fresh: bool, hit: Option<Part>, ink: &Ink, look: &PageLook<'_>) {
        let s = ink.s;
        let (play, reset) = timer_buttons(rect, s);
        let pad = ink.px(16.0);
        let beside = rect.width > rect.height * 1.4;
        let (right, foot) = if beside { (play.x - pad, rect.bottom() - pad) } else { (rect.right() - pad, play.y - 4.0 * s) };
        let mut room = RectF::new(rect.x + pad, rect.y + pad, right - rect.x - pad, foot - rect.y - pad);
        if room.height > 60.0 * s {
            let line = RectF::new(room.x, room.y, room.width, 18.0 * s);
            self.say(canvas, ink, look.strings.widget_stopwatch, line, Along::Left, FontFace::Semibold, Typography::BODY, ink.soft());
            room = RectF::new(room.x, room.y + 18.0 * s, room.width, room.height - 18.0 * s);
        }
        self.digits(canvas, ink, text, room, if beside { Along::Left } else { Along::Middle }, FontFace::Semibold, if rect.height > 200.0 * s { 150.0 } else { 72.0 }, ink.main());
        self.round_button(canvas, play, if running { cup::PAUSE_FILL } else { cup::PLAY_FILL }, hit == Some(Part::Play), true, ink);
        if !fresh {
            self.round_button(canvas, reset, cup::ARROW_CLOCKWISE, hit == Some(Part::Reset), false, ink);
        }
    }
}
