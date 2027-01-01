//! What is written on: a note, and what there is to do.

use super::*;

impl Scene {
    /// The words of a note from the row it is scrolled to, with the caret and what is chosen while
    /// it is written; or what to do for some.
    pub(super) fn draw_note(&mut self, canvas: &mut Canvas<'_>, panel: &Panel, item: &Item, (text, hint): (&str, &str), at: Option<(usize, usize)>, ink: &Ink) {
        let s = ink.s;
        let set = writing::Set::new(&item.shows, s);
        let (inside, seen) = writing::note_room(panel.rect, set, s);
        if text.trim().is_empty() && at.is_none() {
            self.mark(canvas, ink, cup::PENCIL, 15.0, (inside.x + 8.0 * s, inside.y + 10.0 * s), ink.soft());
            self.say(canvas, ink, hint, RectF::new(inside.x + 22.0 * s, inside.y, inside.width - 22.0 * s, 20.0 * s), Along::Left, FontFace::Regular, Typography::BODY, ink.soft());
            return;
        }
        let line = writing::NOTE_LINE * set.s;
        let size = (writing::NOTE_SIZE * set.s).round();
        let rows = self.note_rows(text, inside.width, set.s);
        let first = writing::first_row(item.scroll, rows.len(), seen);
        let chosen = at.map_or(0..0, |(caret, from)| caret.min(from)..caret.max(from));
        let caret = at.map(|(caret, _)| (writing::row_at(&rows, caret), caret));
        for (n, row) in rows.iter().enumerate().skip(first).take(seen) {
            let face = writing::note_face(text, row);
            let by = self.note_in(text, row, inside.width, set);
            let rect = RectF::new(inside.x + by, inside.y + line * (n - first) as f32, inside.width - by, line);
            let edges = self.text.letter_edges(writing::row_words(text, row), face, size);
            let letters = |to: usize| text[row.start..to.clamp(row.start, row.end)].chars().count();
            if chosen.start < row.end && chosen.end > row.start || (chosen.contains(&row.start) && row.is_empty()) {
                // A line that ends among the words chosen shows that its end is too.
                let past = if chosen.end > row.end { 4.0 * s } else { 0.0 };
                let (from, to) = (letters(chosen.start), letters(chosen.end));
                let mut pieces = edges.pieces(from, to);
                let end = edges.caret(to);
                match pieces.iter_mut().find(|piece| piece.0 == end || piece.1 == end) {
                    Some(piece) if piece.0 == end && piece.1 != end => piece.0 -= past,
                    Some(piece) => piece.1 += past,
                    None => pieces.push((end, end + past)),
                }
                for (from, to) in pieces {
                    let to = to.min(rect.width + past);
                    canvas.fill_rounded_rect(RectF::new(rect.x + from, rect.y, (to - from).max(2.0), line), 3.0 * s, with_alpha(ink.accent(), 0.38));
                }
            }
            if let Some((_, caret)) = caret.filter(|(at, _)| *at == n) {
                let x = (rect.x + edges.caret(letters(caret)).min(rect.width)).round();
                canvas.fill_rect(RectF::new(x, rect.y + 2.0 * s, (1.5 * s).round().max(1.0), line - 4.0 * s), ink.name());
            }
            let more = at.is_none() && n + 1 == first + seen && n + 1 < rows.len();
            let words = writing::row_words(text, row);
            let words = if words.chars().any(mako_ui::script::is_set) { words } else { words.trim_end() };
            let words = if more { Cow::Owned(format!("{words}\u{2026}")) } else { Cow::Borrowed(words) };
            self.say(canvas, ink, &words, rect, Along::Left, face, writing::NOTE_SIZE * set.s / s, ink.main());
        }
    }

    /// `text` in lines no wider than `width` pixels, broken at spaces where there are any.
    pub(in crate::sonari) fn wrapped(&mut self, text: &str, width: f32, size: f32, face: FontFace) -> Vec<String> {
        let mut lines = Vec::new();
        for row in text.split('\n') {
            let mut line = String::new();
            for word in row.split_inclusive(' ') {
                let longer = format!("{line}{word}");
                if self.text.measure_width(longer.trim_end(), face, size) <= width || line.is_empty() && self.text.measure_width(word.trim_end(), face, size) <= width {
                    line = longer;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                // A word wider than the whole line is cut where it must.
                for c in word.chars() {
                    line.push(c);
                    if self.text.measure_width(line.trim_end(), face, size) > width && line.chars().count() > 1 {
                        line.pop();
                        lines.push(std::mem::take(&mut line));
                        line.push(c);
                    }
                }
            }
            lines.push(line);
        }
        lines
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_todos(&mut self, canvas: &mut Canvas<'_>, geom: &StartGeom, n: usize, items: &[Todo], hint: &str, writing: Option<&(usize, TextField)>, over: Option<Part>, ink: &Ink) {
        let s = ink.s;
        let panel = &geom.panels[n];
        // One that is only read, as in a private window, asks for nothing and has nothing to click.
        let over = over.filter(|_| !hint.is_empty());
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(panel.inside));
        let on = |at: usize| matches!(over, Some(Part::Row(n) | Part::Tick(n) | Part::Drop(n)) if n == at);
        for spot in geom.spots.iter().filter(|spot| spot.panel == n && canvas.is_visible(spot.rect)).copied().collect::<Vec<_>>() {
            let rect = spot.rect;
            match spot.hit {
                PageHit::Widget(_, Part::Row(at)) => {
                    let Some(todo) = items.get(at) else {
                        continue;
                    };
                    if geom.held == Some(spot.hit) {
                        self.under_held(&mut canvas, rect, 8.0, ink);
                    } else if on(at) {
                        canvas.fill_rounded_rect(rect, ink.px(8.0), with_alpha(ink.main(), 0.07));
                    }
                    if let Some((_, field)) = writing.filter(|(n, _)| *n == at) {
                        field.draw(&mut self.text, &mut canvas, writing::todo_words(rect, s), &writing::todo_style(ink.accent(), ink.name(), ink.main(), s), true, "");
                        continue;
                    }
                    let argb = if todo.done { ink.palette.muted } else { ink.main() };
                    let cross = if on(at) { rect.height } else { 6.0 * s };
                    let words = RectF::new(rect.x + 32.0 * s, rect.y, rect.width - 32.0 * s - cross, rect.height);
                    self.say(&mut canvas, ink, &todo.text, words, Along::Left, FontFace::Regular, 14.0, argb);
                    if todo.done {
                        let wide = self.text.measure_width(&todo.text, FontFace::Regular, ink.px(14.0)).min(words.width);
                        canvas.fill_rect(RectF::new(words.x, rect.center_y().round(), wide, s.max(1.0).round()), argb);
                    }
                }
                PageHit::Widget(_, Part::Tick(at)) => self.tick(&mut canvas, rect, items.get(at).is_some_and(|t| t.done), over == Some(Part::Tick(at)), ink),
                PageHit::Widget(_, Part::Drop(at)) if on(at) => {
                    let argb = if over == Some(Part::Drop(at)) { ink.main() } else { ink.soft() };
                    self.mark(&mut canvas, ink, cup::XMARK, 10.0, (rect.center_x(), rect.center_y()), argb);
                }
                PageHit::Widget(_, Part::Add) => {
                    let field = writing.filter(|(n, _)| *n >= items.len()).map(|(_, field)| field);
                    self.add_line(&mut canvas, rect, hint, field, over == Some(Part::Add), ink);
                }
                _ => {}
            }
        }
    }

    /// The box of a line, ticked or not.
    pub(in crate::sonari::widgets) fn tick(&mut self, canvas: &mut Canvas<'_>, rect: RectF, done: bool, over: bool, ink: &Ink) {
        let (s, cx, cy) = (ink.s, rect.center_x(), rect.center_y());
        let r = 9.0 * s;
        if done {
            canvas.fill_circle(cx, cy, r, ink.accent());
            self.mark(canvas, &Ink { bare: false, ..*ink }, cup::CHECKMARK, 10.0, (cx, cy), 0xFF_FFFFFF);
        } else {
            ring(canvas, (cx, cy), r - 0.75 * s, 1.5 * s, 1.0, if over { ink.accent() } else { ink.soft() });
        }
    }

    /// The line that adds another, or what is written on it.
    pub(in crate::sonari::widgets) fn add_line(&mut self, canvas: &mut Canvas<'_>, rect: RectF, hint: &str, field: Option<&TextField>, over: bool, ink: &Ink) {
        let s = ink.s;
        let at = (rect.x + rect.height * 0.5, rect.center_y());
        if let Some(field) = field {
            ring(canvas, at, 9.0 * s - 0.75 * s, 1.5 * s, 1.0, ink.soft());
            field.draw(&mut self.text, canvas, writing::todo_words(rect, s), &writing::todo_style(ink.accent(), ink.name(), ink.main(), s), true, "");
            return;
        }
        let argb = if over { ink.main() } else { ink.soft() };
        self.mark(canvas, ink, cup::PLUS, 13.0, at, argb);
        let words = RectF::new(rect.x + 32.0 * s, rect.y, rect.width - 38.0 * s, rect.height);
        self.say(canvas, ink, hint, words, Along::Left, FontFace::Regular, 14.0, argb);
    }
}
