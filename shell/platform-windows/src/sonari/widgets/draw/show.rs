//! What is only looked at: pictures, the weather, the computer and what plays.

use super::*;

impl Scene {
    pub(super) fn draw_photo(&mut self, canvas: &mut Canvas<'_>, panel: &Panel, (picture, whole): (Option<&IconBitmap>, bool), hint: &str, ink: &Ink) {
        let (rect, s) = (panel.rect, ink.s);
        let Some(picture) = picture else {
            self.mark(canvas, ink, cup::PHOTO, 30.0, (rect.center_x(), rect.center_y() - 12.0 * s), ink.soft());
            let words = RectF::new(rect.x + 10.0 * s, rect.center_y() + 10.0 * s, rect.width - 20.0 * s, 20.0 * s);
            self.say_in_two(canvas, ink, hint, words, Along::Middle, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
            return;
        };
        // A frame of its glass is left round it; it is as large as is needed to fill the rest.
        let frame = if ink.bare { 0.0 } else { ink.px(5.0) };
        let inside = inset(rect, frame);
        let (across, down) = (inside.width / picture.width.max(1) as f32, inside.height / picture.height.max(1) as f32);
        let k = if whole { across.min(down) } else { across.max(down) };
        let (w, h) = (picture.width as f32 * k, picture.height as f32 * k);
        let at = RectF::new(inside.center_x() - w * 0.5, inside.center_y() - h * 0.5, w, h);
        // Whole, it is the picture that has the corners, and its glass is round it.
        let (seen, most) = if whole { (at, 12.0 * s) } else { (inside, f32::MAX) };
        rounded_picture(canvas, picture, at, seen, (panel.radius - frame).clamp(0.0, most));
    }

    pub(super) fn draw_computer(&mut self, canvas: &mut Canvas<'_>, rect: RectF, cells: &[(String, String, f32); 2], ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(12.0));
        let across = rect.width > rect.height * 1.2;
        for (n, (name, value, part)) in cells.iter().enumerate() {
            let cell = if across {
                let wide = inside.width * 0.5;
                let tall = inside.height.min(wide + 18.0 * s);
                RectF::new(inside.x + wide * n as f32, inside.center_y() - tall * 0.5, wide, tall)
            } else {
                RectF::new(inside.x, inside.y + inside.height * 0.5 * n as f32, inside.width, inside.height * 0.5)
            };
            // Its name beside the ring, or under it, larger on a large one.
            let low = !across || cell.height < 86.0 * s;
            let foot = if cell.height > 240.0 * s { 28.0 } else { 20.0 } * s;
            let radius = if low { (cell.height * 0.5).min(cell.width * 0.32) - 4.0 * s } else { ((cell.height - foot) * 0.5).min(cell.width * 0.5 - 4.0 * s) - 5.0 * s };
            let size = (radius / s * if low { 0.24 } else { 0.11 }).clamp(Typography::FOOTNOTE, 18.0);
            let at = if low { (cell.x + radius + 5.0 * s, cell.center_y()) } else { (cell.center_x(), cell.y + radius + 5.0 * s) };
            let wide = (radius * 0.18).clamp(3.0 * s, 9.0 * s);
            let argb = if *part > 0.9 { ink.palette.warning } else { ink.accent() };
            ring(canvas, at, radius, wide, 1.0, with_alpha(ink.main(), 0.14));
            ring(canvas, at, radius, wide, part.clamp(0.0, 1.0), argb);
            let room = radius * 1.3;
            self.digits(canvas, ink, value, RectF::new(at.0 - room * 0.5, at.1 - room * 0.5, room, room), Along::Middle, FontFace::Semibold, (radius / s * 0.42).clamp(12.0, 44.0), ink.main());
            let words = if low {
                let x = at.0 + radius + (radius * 0.2).max(10.0 * s);
                RectF::new(x, cell.y, cell.right() - x, cell.height)
            } else {
                RectF::new(cell.x, cell.bottom() - foot + 4.0 * s, cell.width, foot - 4.0 * s)
            };
            self.say_whole(canvas, ink, name, words, if low { Along::Left } else { Along::Middle }, FontFace::Semibold, size, ink.soft());
        }
    }

    pub(super) fn draw_media(&mut self, canvas: &mut Canvas<'_>, rect: RectF, media: &MediaView, over: Option<Part>, ink: &Ink, look: &PageLook<'_>) {
        let s = ink.s;
        if !media.active {
            self.mark(canvas, ink, cup::MUSIC_NOTE, 28.0, (rect.center_x(), rect.center_y() - 12.0 * s), ink.soft());
            let words = RectF::new(rect.x + 10.0 * s, rect.center_y() + 10.0 * s, rect.width - 20.0 * s, 20.0 * s);
            self.say(canvas, ink, look.strings.widget_nothing_playing, words, Along::Middle, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
            return;
        }
        let cover = media_cover(rect, s);
        if cover.width > 0.0 {
            let radius = ink.px(12.0);
            canvas.drop_shadow(cover, radius, 10.0 * s, 3.0 * s, 0x33_000000);
            match look.cover {
                Some(picture) => {
                    let k = (cover.width / picture.width.max(1) as f32).max(cover.height / picture.height.max(1) as f32);
                    let (w, h) = (picture.width as f32 * k, picture.height as f32 * k);
                    let at = RectF::new(cover.center_x() - w * 0.5, cover.center_y() - h * 0.5, w, h);
                    rounded_picture(canvas, picture, at, cover, radius);
                }
                None => {
                    canvas.fill_rounded_rect(cover, radius, with_alpha(ink.main(), 0.12));
                    self.mark(canvas, ink, cup::MUSIC_NOTE, cover.width / s * 0.36, (cover.center_x(), cover.center_y()), ink.soft());
                }
            }
        }
        let words = media_text(rect, s);
        let along = if media_centred(rect, s) { Along::Middle } else { Along::Left };
        let k = words.height / (40.0 * s);
        self.say(canvas, ink, &media.title, RectF::new(words.x, words.y, words.width, 20.0 * k * s), along, FontFace::Semibold, 14.0 * k, ink.main());
        self.say(canvas, ink, &media.artist, RectF::new(words.x, words.y + 20.0 * k * s, words.width, 18.0 * k * s), along, FontFace::Regular, (Typography::FOOTNOTE + 1.0) * k, ink.soft());
        let play = if media.playing { cup::PAUSE_FILL } else { cup::PLAY_FILL };
        for (at, (glyph, part)) in media_buttons(rect, s).into_iter().zip([(cup::BACKWARD_FILL, Part::Previous), (play, Part::Play), (cup::FORWARD_FILL, Part::Next)]) {
            if over == Some(part) {
                canvas.fill_circle(at.center_x(), at.center_y(), at.width * 0.5, with_alpha(ink.main(), 0.14));
            }
            let size = if part == Part::Play { 20.0 } else { 17.0 };
            self.mark(canvas, ink, glyph, size, (at.center_x(), at.center_y()), ink.main());
        }
    }

    pub(super) fn draw_weather(&mut self, canvas: &mut Canvas<'_>, rect: RectF, weather: &WeatherView, ink: &Ink) {
        let s = ink.s;
        let inside = inset(rect, ink.px(16.0));
        if !weather.said.is_empty() {
            self.mark(canvas, ink, cup::CLOUD, 30.0, (rect.center_x(), rect.center_y() - 14.0 * s), ink.soft());
            let words = RectF::new(rect.x + 12.0 * s, rect.center_y() + 8.0 * s, rect.width - 24.0 * s, 34.0 * s);
            self.text.draw_text_two_lines_centered(canvas, &weather.said, words, FontFace::Regular, ink.px(Typography::FOOTNOTE), ink.soft(), None);
            return;
        }
        let tall = rect.height > 260.0 * s;
        let wide = rect.width > rect.height * 1.4;
        let by_hour = wide && rect.height > 130.0 * s || tall;
        // What is said of now, larger where there is room.
        let k = if tall { 1.3 } else { 1.0 };
        self.say(canvas, ink, &weather.city, RectF::new(inside.x, inside.y, inside.width, 20.0 * k * s), Along::Left, FontFace::Semibold, 15.0 * k, ink.main());
        let warm = RectF::new(inside.x, inside.y + 20.0 * k * s, inside.width * if by_hour { 0.5 } else { 1.0 }, 46.0 * k * s);
        self.say(canvas, ink, &weather.degrees, warm, Along::Left, FontFace::Regular, 40.0 * k, ink.main());
        if by_hour {
            let line = |y: f32, h: f32| RectF::new(inside.x + inside.width * 0.4, inside.y + y * k * s, inside.width * 0.6, h * k * s);
            let said = Typography::FOOTNOTE * k.min(1.15);
            sky(canvas, weather.sky, (inside.right() - 13.0 * k * s, inside.y + 10.0 * k * s), 26.0 * k * s, ink.palette.dark);
            self.say(canvas, ink, &weather.said_sky, line(24.0, 17.0), Along::Right, FontFace::Semibold, said, ink.main());
            self.say(canvas, ink, &weather.range, line(42.0, 17.0), Along::Right, FontFace::Regular, said, ink.soft());
            if tall && !wide {
                // The hours one under the other.
                let top = inside.y + 74.0 * k * s;
                let shown = (((inside.bottom() - top) / (26.0 * s)) as usize).clamp(1, weather.hours.len().max(1));
                let step = ((inside.bottom() - top) / shown as f32).min(38.0 * s);
                canvas.fill_rect(RectF::new(inside.x, (top - 3.0 * s).round(), inside.width, s.max(1.0).round()), with_alpha(ink.main(), 0.14));
                for (n, (when, icon, degrees)) in weather.hours.iter().take(shown).enumerate() {
                    let row = RectF::new(inside.x, top + step * n as f32, inside.width, step);
                    self.say(canvas, ink, when, row, Along::Left, FontFace::Semibold, Typography::BODY, ink.soft());
                    sky(canvas, *icon, (row.center_x(), row.center_y()), 22.0 * s, ink.palette.dark);
                    self.say(canvas, ink, degrees, row, Along::Right, FontFace::Semibold, Typography::BODY + 1.0, ink.main());
                }
                return;
            }
            let each = if tall { 1.7 } else { 1.0 };
            let shown = ((inside.width / (46.0 * each * s)) as usize).clamp(1, weather.hours.len().max(1));
            let step = inside.width / shown as f32;
            // At its foot, or in the middle of what is left.
            let from = inside.y + if tall { 66.0 * k * s } else { 0.0 };
            let y = if tall { from + (inside.bottom() - from - 62.0 * each * s) * 0.5 } else { inside.bottom() - 62.0 * s };
            for (n, (when, icon, degrees)) in weather.hours.iter().take(shown).enumerate() {
                let cell = |dy: f32, h: f32| RectF::new(inside.x + step * n as f32, y + dy * each * s, step, h * each * s);
                self.say(canvas, ink, when, cell(0.0, 16.0), Along::Middle, FontFace::Semibold, Typography::CAPTION * each.min(1.35), ink.soft());
                sky(canvas, *icon, (cell(0.0, 0.0).center_x(), y + 30.0 * each * s), 23.0 * each * s, ink.palette.dark);
                self.say(canvas, ink, degrees, cell(44.0, 18.0), Along::Middle, FontFace::Semibold, Typography::BODY * each.min(1.4), ink.main());
            }
            return;
        }
        let foot = inside.bottom();
        sky(canvas, weather.sky, (inside.x + 12.0 * s, foot - 47.0 * s), 25.0 * s, ink.palette.dark);
        self.say(canvas, ink, &weather.said_sky, RectF::new(inside.x, foot - 34.0 * s, inside.width, 17.0 * s), Along::Left, FontFace::Semibold, Typography::FOOTNOTE, ink.main());
        self.say(canvas, ink, &weather.range, RectF::new(inside.x, foot - 17.0 * s, inside.width, 17.0 * s), Along::Left, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
    }
}
