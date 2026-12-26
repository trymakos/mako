//! The pointer on a scrollbar: it is wider under it, stays while it is there, and goes where it is
//! dragged. A press beside the thumb turns a page.

use super::SmoothScroller;
use crate::geom::RectF;
use crate::widgets::scrollbar::{overlay_scrollbar_offset_at, overlay_scrollbar_thumb};

/// How far in from the edge of the view the scrollbar has the pointer, in DIPs.
pub const REACH: f32 = 16.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Grip {
    #[default]
    Away,
    Over,
    /// Held by the thumb, this many pixels under its top.
    Held(f32),
    /// The button went down on something else: what is dragged there may pass over the bar.
    Elsewhere,
}

/// `view` is where the content is seen, in pixels, whatever the scroller goes by; `at` is the pointer.
impl SmoothScroller {
    /// How much of the scrollbar is seen, and whether it is wide.
    pub fn bar(&self) -> (f32, bool) {
        (self.scrollbar_alpha, self.wide)
    }

    pub fn thumb(&self, view: RectF, scale: f32) -> Option<RectF> {
        let unit = self.unit(view);
        overlay_scrollbar_thumb(view, self.offset() * unit, self.max_offset * unit, self.wide, scale)
    }

    /// The strip that the scrollbar is in.
    pub fn bar_strip(view: RectF, scale: f32) -> RectF {
        let width = REACH * scale;
        RectF::new(view.right() - width, view.y, width, view.height)
    }

    /// The pixels in one of what the scroller goes by.
    fn unit(&self, view: RectF) -> f32 {
        if self.view > 0.0 { view.height / self.view } else { 1.0 }
    }

    /// The pointer moved. Whether the scrollbar has it, and nothing under it does.
    pub fn bar_hover(&mut self, view: RectF, at: (f32, f32), scale: f32) -> bool {
        if let Grip::Held(grab) = self.grip {
            let unit = self.unit(view);
            let max = self.max_offset * unit;
            let to = overlay_scrollbar_offset_at(view.height, max, at.1 - view.y, grab, scale) / unit;
            self.jump_to(self.offset());
            self.motion = super::Motion::Jump { to: to.clamp(0.0, self.max_offset) };
            return true;
        }
        if self.grip == Grip::Elsewhere {
            return false;
        }
        let over = self.max_offset > 0.5 && Self::bar_strip(view, scale).contains(at.0, at.1);
        self.grip = if over { Grip::Over } else { Grip::Away };
        self.hold_bar(over);
        over
    }

    /// The button went down. Whether the scrollbar took it.
    pub fn bar_press(&mut self, view: RectF, at: (f32, f32), scale: f32) -> bool {
        self.bar_release();
        let thumb = self.thumb(view, scale);
        let Some(thumb) = thumb.filter(|_| self.bar_hover(view, at, scale)) else {
            self.hold_bar(false);
            self.grip = Grip::Elsewhere;
            return false;
        };
        if at.1 < thumb.y || at.1 >= thumb.bottom() {
            let page = if at.1 < thumb.y { -1.0 } else { 1.0 };
            self.page_by(page, scale / self.unit(view));
        } else {
            self.grip = Grip::Held(at.1 - thumb.y);
        }
        true
    }

    /// The button came up at `at`. Whether it had held the scrollbar.
    pub fn bar_let_go(&mut self, view: RectF, at: (f32, f32), scale: f32) -> bool {
        let held = self.bar_release();
        if held {
            self.bar_hover(view, at, scale);
        }
        held
    }

    /// Nothing holds it any more, wherever the pointer is. Whether something did.
    pub(super) fn bar_release(&mut self) -> bool {
        let held = self.bar_is_held();
        self.grip = if held { Grip::Over } else { Grip::Away };
        held
    }

    /// Something came over the content, or took the pointer: the scrollbar has it no more.
    pub fn bar_drop(&mut self) {
        self.grip = Grip::Away;
        self.hold_bar(false);
    }

    pub fn bar_is_held(&self) -> bool {
        matches!(self.grip, Grip::Held(_))
    }

    /// The pointer is nowhere near any more. What it holds it goes on holding.
    pub fn bar_leave(&mut self) {
        if self.grip == Grip::Over {
            self.grip = Grip::Away;
            self.hold_bar(false);
        }
    }
}
