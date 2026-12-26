//! Words in the window of Mako Media: broken into rows as wide as it is, of which only those that
//! show are drawn.

use std::collections::HashMap;
use std::sync::Arc;

use mako_ui::canvas::Canvas;
use mako_ui::text::{FontFace, SpanDecoration, TextEngine};
use media_core::flow::{Flow, pieces, rows};
use media_core::texts::Text;
use shell_ui::RectF;

/// How large the letters are, and how far apart the rows, in sizes.
const SIZE_DIP: f32 = 13.0;
const LEAD: f32 = 1.5;
/// A document is not read in rows wider than this.
const WIDEST_DIP: f32 = 760.0;
/// The empty space at the sides, above the first row and under the last, where the controls are.
const SIDE_DIP: f32 = 28.0;
const TOP_DIP: f32 = 16.0;
const BOTTOM_DIP: f32 = 84.0;
/// From the middle of a row down to where its letters stand, in sizes.
const BASELINE: f32 = 0.354;

/// How wide each letter is, asked once of each.
#[derive(Default)]
struct Wides {
    plain: Vec<f32>,
    others: HashMap<char, f32>,
}

impl Wides {
    fn known(&self, c: char) -> Option<f32> {
        match self.plain.get(c as usize) {
            Some(&wide) => Some(wide),
            None => self.others.get(&c).copied(),
        }
    }
}

pub(super) struct Words {
    text: Arc<Text>,
    face: FontFace,
    flow: Flow,
    wides: Wides,
    zoom: f32,
    size: f32,
    row_h: f32,
    left: f32,
    top: f32,
    bottom: f32,
}

impl Words {
    pub(super) fn new(text: Arc<Text>, in_columns: bool, engine: &TextEngine) -> Self {
        Self {
            text,
            face: if in_columns && engine.has_mono() {
                FontFace::Mono
            } else {
                FontFace::Regular
            },
            flow: Flow::new(&Text::new(String::new(), false), 1.0, &mut |_| 1.0),
            wides: Wides::default(),
            zoom: 1.0,
            size: 0.0,
            row_h: 1.0,
            left: 0.0,
            top: 0.0,
            bottom: 0.0,
        }
    }

    pub(super) const fn zoom(&self) -> f32 {
        self.zoom
    }

    pub(super) fn is_cut(&self) -> bool {
        self.text.is_cut
    }

    /// How much there is to scroll through.
    pub(super) fn height(&self) -> f32 {
        self.top + self.flow.len() as f32 * self.row_h + self.bottom
    }

    pub(super) const fn row_height(&self) -> f32 {
        self.row_h
    }

    /// Breaks the rows anew for an area that is `wide`. `at` is how far it was scrolled; how far
    /// it has to be for the same line to stay on top comes back.
    pub(super) fn lay(
        &mut self,
        wide: f32,
        scale: f32,
        zoom: f32,
        at: f32,
        engine: &mut TextEngine,
    ) -> f32 {
        let on_top = ((at - self.top) / self.row_h).max(0.0) as usize;
        let (line, row) = self
            .flow
            .line_of(on_top.min(self.flow.len().saturating_sub(1)));
        let was_at_top = at < self.top;

        let size = (SIZE_DIP * scale * zoom).round().max(4.0);
        if size != self.size {
            self.size = size;
            self.wides = Wides {
                plain: (0..128u8)
                    .map(|c| {
                        let mut one = [0; 4];
                        engine.measure_width((c as char).encode_utf8(&mut one), self.face, size)
                    })
                    .collect(),
                others: HashMap::new(),
            };
        }
        self.zoom = zoom;
        self.row_h = (size * LEAD).round();
        self.top = (TOP_DIP * scale).round();
        self.bottom = (BOTTOM_DIP * scale).round();
        let side = (SIDE_DIP * scale).round();
        let mut width = (wide - side * 2.0).max(size);
        if self.face == FontFace::Regular {
            width = width.min((WIDEST_DIP * scale * zoom).round());
        }
        self.left = ((wide - width) * 0.5).round();

        let (wides, face) = (&mut self.wides, self.face);
        self.flow = Flow::new(&self.text, width, &mut |c| {
            wides.known(c).unwrap_or_else(|| {
                let mut one = [0; 4];
                let wide = engine.measure_width(c.encode_utf8(&mut one), face, size);
                wides.others.insert(c, wide);
                wide
            })
        });
        if was_at_top {
            return at;
        }
        self.top + (self.flow.first_row(line) + row) as f32 * self.row_h
    }

    pub(super) fn paint(
        &self,
        canvas: &mut Canvas<'_>,
        engine: &mut TextEngine,
        area: RectF,
        at: f32,
        ink: u32,
    ) {
        let first = ((at - self.top) / self.row_h).floor().max(0.0) as usize;
        let last = ((at + area.height - self.top) / self.row_h).ceil().max(0.0) as usize;
        let last = last.min(self.flow.len());
        // Each letter was asked for when the rows were broken.
        let mut wide = |c: char| self.wides.known(c).unwrap_or(self.size * 0.5);
        let mut row = first;
        while row < last {
            let (line, skipped) = self.flow.line_of(row);
            let body = &self.text.body[self.text.line(line)];
            let next = self.flow.first_row(line + 1).max(row + 1);
            for part in rows(body, self.flow.width(), &mut wide)
                .into_iter()
                .skip(skipped)
            {
                if row >= last.min(next) {
                    break;
                }
                let middle = area.y + self.top + (row as f32 + 0.5) * self.row_h - at;
                for (x, words) in pieces(&body[part], &mut wide) {
                    engine.draw_decorated_span(
                        canvas,
                        words,
                        area.x + self.left + x,
                        (middle + self.size * BASELINE).round(),
                        self.face,
                        self.size,
                        ink,
                        SpanDecoration::default(),
                    );
                }
                row += 1;
            }
            row = row.max(next);
        }
    }
}
