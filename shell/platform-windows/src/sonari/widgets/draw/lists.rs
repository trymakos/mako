//! What lists pages: the search field, the tiles and lines, a shortcut and the privacy report.

use super::*;

impl Scene {
    pub(super) fn draw_search(&mut self, canvas: &mut Canvas<'_>, panel: &Panel, over: bool, ink: &Ink, look: &PageLook<'_>) {
        let (rect, s) = (panel.rect, ink.s);
        if over {
            canvas.fill_rounded_rect(rect, panel.radius, with_alpha(ink.main(), 0.06));
        }
        self.mark(canvas, ink, cup::SEARCH, 16.0, (rect.x + 26.0 * s, rect.center_y()), ink.soft());
        let words = RectF::new(rect.x + 46.0 * s, rect.y, rect.width - 60.0 * s, rect.height);
        self.say(canvas, ink, look.strings.address_placeholder, words, Along::Left, FontFace::Regular, 15.0, ink.soft());
    }

    pub(super) fn draw_monitor(&mut self, canvas: &mut Canvas<'_>, rect: RectF, title: Option<&str>, cells: &[(String, String); 4], ink: &Ink) {
        let s = ink.s;
        let mut top = rect.center_y() - 20.0 * s;
        if let Some(title) = title {
            let line = RectF::new(rect.x + PAD * s, rect.y + 10.0 * s, rect.width - PAD * s * 2.0, 20.0 * s);
            self.say(canvas, ink, title, line, Along::Left, FontFace::Semibold, Typography::FOOTNOTE, ink.soft());
            top = rect.y + 30.0 * s + ((rect.height - 80.0 * s) * 0.5).max(0.0);
        }
        let (size, columns) = self.monitor_columns(rect.width - PAD * s * 2.0, s, cells);
        let mut x = rect.x + PAD * s;
        for ((name, value), (column, wide)) in cells.iter().zip(columns) {
            let at = |y: f32, h: f32| RectF::new(x, top + y * s, wide, h * s);
            self.say_whole(canvas, ink, value, at(0.0, 22.0), Along::Left, FontFace::Semibold, 17.0, ink.main());
            self.say(canvas, ink, name, at(22.0, 16.0), Along::Left, FontFace::Regular, size, ink.soft());
            x += column;
        }
    }

    /// How large the names of the monitor are, and in `inside` pixels how far each of its columns
    /// goes and how wide its words may be: all the same where that is enough, or else as each name
    /// needs. The figures do not count, for the columns to stay where they are as they run.
    pub(super) fn monitor_columns(&mut self, inside: f32, s: f32, cells: &[(String, String); 4]) -> (f32, [(f32, f32); 4]) {
        let (even, least) = (inside / 4.0, 5.0 * s);
        let mut size = Typography::CAPTION;
        loop {
            let needs: [f32; 4] = std::array::from_fn(|n| {
                let name = self.text.measure_width(&cells[n].0, FontFace::Regular, (size * s).round()).ceil() + s;
                // And what their longest figures need: "1,24 GB", "12,4%".
                name.max([66.0, 44.0, 53.0, 47.0][n] * s)
            });
            if needs.iter().all(|need| need + 8.0 * s <= even) {
                return (size, [(even, even - 8.0 * s); 4]);
            }
            let gap = (inside - needs.iter().sum::<f32>()) / 3.0;
            if gap >= least || size <= 10.0 {
                return (size, needs.map(|need| (need + gap.max(least), need)));
            }
            size -= 1.0;
        }
    }

    /// What a widget lists, as tiles or as lines; said in words when that is nothing.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_listed(&mut self, canvas: &mut Canvas<'_>, geom: &StartGeom, n: usize, item: &Item, data: &StartData, hovered: Option<PageHit>, ink: &Ink, look: &PageLook<'_>) {
        let s = ink.s;
        let panel = &geom.panels[n];
        let starred = crate::sonari::shortcuts::told(look.strings.start_no_favorites, look.strings, crate::sonari::Command::AddFavorite);
        let (entries, nothing): (&[Entry], &str) = match &item.view {
            View::Tiles { entries, nothing, .. } | View::Rows { entries, nothing, .. } => (entries, nothing),
            _ => match section_of(item.kind) {
                Some(Section::Favorites) if data.shortcut => (&data.favorites, ""),
                Some(Section::Favorites) => (&data.favorites, &starred),
                Some(section) => (data.section(section), look.strings.widget_nothing_yet),
                None => return,
            },
        };
        if entries.is_empty() && !nothing.is_empty() {
            let rect = panel.rect;
            let line = RectF::new(rect.x + PAD * s, panel.inside.y + 4.0 * s, rect.width - PAD * s * 2.0, 26.0 * s);
            self.say_in_two(canvas, ink, nothing, line, Along::Left, FontFace::Regular, Typography::BODY, ink.soft());
        }
        let mut canvas = canvas.with_clip(ClipRect::from_rect_f(panel.inside));
        let tiles = item.kind.has_icons() && !item.shows.lines;
        for spot in geom.spots.iter().filter(|spot| spot.panel == n) {
            if !canvas.is_visible(spot.rect) {
                continue;
            }
            let over = hovered == Some(spot.hit);
            let entry = match spot.hit {
                PageHit::StartAddShortcut => {
                    let words = look.strings.start_add_shortcut;
                    if tiles {
                        self.draw_add_shortcut(&mut canvas, spot.rect, words, (over, &item.shows), ink);
                    } else {
                        self.draw_add_line(&mut canvas, spot.rect, words, over, ink);
                    }
                    continue;
                }
                PageHit::Start(_, at) | PageHit::Widget(_, Part::Row(at)) => entries.get(at),
                _ => None,
            };
            let Some(entry) = entry else {
                continue;
            };
            // A favorite's place, while it goes with the pointer.
            if entry.dimmed && entry.favorite != 0 {
                continue;
            }
            if geom.held == Some(spot.hit) {
                self.under_held(&mut canvas, spot.rect, 8.0, ink);
            }
            if tiles {
                self.draw_tile(&mut canvas, spot.rect, entry, (over, &item.shows), ink, look);
            } else {
                self.draw_line(&mut canvas, spot.rect, entry, if item.kind == Kind::Groups { cup::RECTANGLE_ON_RECTANGLE } else { cup::DOC_FILL }, over, ink, look);
            }
        }
        if panel.over > 0.0 {
            scroll_mark(&mut canvas, panel, item.scroll * s, ink);
        }
    }

    pub(super) fn draw_tile(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: &Entry, (over, shows): (bool, &Shows), ink: &Ink, look: &PageLook<'_>) {
        let s = ink.s;
        let side = tile_size(shows).2;
        if over {
            canvas.fill_rounded_rect(rect, ink.px(10.0), with_alpha(ink.main(), 0.08));
        }
        let icon = RectF::new((rect.center_x() - side * s * 0.5).round(), rect.y + 6.0 * s, ink.px(side), ink.px(side));
        self.draw_entry_icon(canvas, icon, entry, look.icons, &ink.palette);
        if shows.nameless {
            return;
        }
        let label = RectF::new(rect.x + 4.0 * s, icon.bottom() + 6.0 * s, rect.width - 8.0 * s, 28.0 * s);
        self.label(canvas, ink, &entry.title, label);
    }

    /// A tile's name under it, on two lines at most.
    pub(super) fn label(&mut self, canvas: &mut Canvas<'_>, ink: &Ink, text: &str, rect: RectF) {
        self.label_at(canvas, ink, text, rect, Typography::FOOTNOTE);
    }

    /// The same in letters of `size` DIPs.
    pub(in crate::sonari::widgets) fn label_at(&mut self, canvas: &mut Canvas<'_>, ink: &Ink, text: &str, rect: RectF, size: f32) {
        let size = ink.px(size);
        if ink.bare {
            let shade = with_alpha(if ink.palette.dark { 0x80_000000 } else { 0x80_FFFFFF }, 0.7);
            for dy in [1.0, 2.0] {
                let below = RectF::new(rect.x, rect.y + dy * ink.s, rect.width, rect.height);
                self.text.draw_text_two_lines_centered(canvas, text, below, FontFace::Regular, size, shade, None);
            }
        }
        self.text.draw_text_two_lines_centered(canvas, text, rect, FontFace::Regular, size, ink.main(), None);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_line(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: &Entry, sign: char, over: bool, ink: &Ink, look: &PageLook<'_>) {
        let s = ink.s;
        if over {
            canvas.fill_rounded_rect(rect, ink.px(8.0), with_alpha(ink.main(), 0.08));
        }
        let side = (rect.height - 12.0 * s).min(28.0 * s).round();
        let icon = RectF::new(rect.x + 8.0 * s, (rect.center_y() - side * 0.5).round(), side, side);
        if entry.folder.is_some() {
            self.draw_entry_icon(canvas, icon, entry, look.icons, &ink.palette);
        } else if entry.url.is_empty() {
            // Not a page.
            self.mark(canvas, ink, sign, 20.0, (icon.center_x(), icon.center_y()), ink.soft());
        } else {
            self.draw_site_icon(canvas, icon, &entry.url, &entry.title, look.icons, &ink.palette);
        }
        let x = icon.right() + 10.0 * s;
        let wide = rect.right() - x - 8.0 * s;
        if entry.detail.is_empty() {
            let face = if entry.dimmed { FontFace::Semibold } else { FontFace::Regular };
            self.say(canvas, ink, &entry.title, RectF::new(x, rect.y, wide, rect.height), Along::Left, face, Typography::BODY, ink.main());
            return;
        }
        let half = rect.height * 0.5;
        let main = if entry.dimmed { ink.soft() } else { ink.main() };
        self.say(canvas, ink, &entry.title, RectF::new(x, rect.y + 4.0 * s, wide, half - 2.0 * s), Along::Left, FontFace::Semibold, Typography::BODY, main);
        self.say(canvas, ink, &entry.detail, RectF::new(x, rect.y + half, wide, half - 4.0 * s), Along::Left, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
    }

    /// The line that adds a shortcut, at the end of Favorites in lines.
    fn draw_add_line(&mut self, canvas: &mut Canvas<'_>, rect: RectF, label: &str, over: bool, ink: &Ink) {
        let s = ink.s;
        if over {
            canvas.fill_rounded_rect(rect, ink.px(8.0), with_alpha(ink.main(), 0.08));
        }
        let side = (rect.height - 12.0 * s).min(28.0 * s).round();
        let argb = if over { ink.main() } else { ink.soft() };
        self.mark(canvas, ink, cup::PLUS, 13.0, (rect.x + 8.0 * s + side * 0.5, rect.center_y()), argb);
        let x = rect.x + 18.0 * s + side;
        self.say(canvas, ink, label, RectF::new(x, rect.y, rect.right() - x - 8.0 * s, rect.height), Along::Left, FontFace::Regular, Typography::BODY, argb);
    }

    /// The tile that adds a shortcut, at the end of Favorites.
    pub(super) fn draw_add_shortcut(&mut self, canvas: &mut Canvas<'_>, rect: RectF, label: &str, (over, shows): (bool, &Shows), ink: &Ink) {
        let s = ink.s;
        let side = tile_size(shows).2;
        if over {
            canvas.fill_rounded_rect(rect, ink.px(10.0), with_alpha(ink.main(), 0.08));
        }
        let icon = RectF::new((rect.center_x() - side * s * 0.5).round(), rect.y + 6.0 * s, ink.px(side), ink.px(side));
        let r = ink.px(14.0 * side / ICON);
        canvas.fill_rounded_rect(icon, r, with_alpha(ink.main(), if over { 0.2 } else { 0.13 }));
        canvas.stroke_rounded_rect_specular(icon, r, ink.palette.panel_rim, ink.palette.panel_rim_low);
        self.mark(canvas, ink, cup::PLUS, 22.0 * side / ICON, (icon.center_x(), icon.center_y()), with_alpha(ink.main(), 0.9));
        if shows.nameless {
            return;
        }
        self.label(canvas, ink, label, RectF::new(rect.x + 4.0 * s, icon.bottom() + 6.0 * s, rect.width - 8.0 * s, 28.0 * s));
    }

    pub(super) fn draw_shortcut(&mut self, canvas: &mut Canvas<'_>, rect: RectF, entry: Option<&Entry>, over: bool, ink: &Ink, look: &PageLook<'_>) {
        let s = ink.s;
        let named = rect.height > 90.0 * s;
        let room = rect.height - if named { 46.0 * s } else { 24.0 * s };
        let side = room.min(rect.width - 24.0 * s).min(96.0 * s).round();
        let top = rect.y + (rect.height - side - if named { 24.0 * s } else { 0.0 }) * 0.5;
        let icon = RectF::new((rect.center_x() - side * 0.5).round(), top.round(), side, side);
        let grow = if over { 2.0 * s } else { 0.0 };
        let lit = RectF::new(icon.x - grow, icon.y - grow, side + grow * 2.0, side + grow * 2.0);
        let name = RectF::new(rect.x + 10.0 * s, icon.bottom() + 6.0 * s, rect.width - 20.0 * s, 20.0 * s);
        match entry {
            Some(entry) => {
                self.draw_entry_icon(canvas, lit, entry, look.icons, &ink.palette);
                if named {
                    self.say(canvas, ink, &entry.title, name, Along::Middle, FontFace::Regular, Typography::BODY, ink.main());
                }
            }
            None => {
                canvas.fill_rounded_rect(lit, (side * 0.22).round(), with_alpha(ink.main(), 0.12));
                self.mark(canvas, ink, cup::PLUS, side * 0.4 / s, (lit.center_x(), lit.center_y()), ink.main());
                if named {
                    self.say(canvas, ink, look.strings.widget_choose_page, name, Along::Middle, FontFace::Regular, Typography::FOOTNOTE, ink.soft());
                }
            }
        }
    }
}
