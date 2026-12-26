//! Scrolling, the one of all of Mako: `mako-ui`'s.

pub use mako_ui::scroll::{LINE, SmoothScroller, Travel};

/// How tall a line of a text that is looked at is.
pub const PREVIEW_LINE_HEIGHT_DIP: f32 = 17.5;

/// How tall all of a text that is looked at is, in pixels.
pub fn text_preview_content_height(line_count: usize, truncated: bool, s: f32) -> f32 {
    let line_h = (PREVIEW_LINE_HEIGHT_DIP * s).round();
    let pad = (16.0 * s).round();
    let extra = if truncated { (24.0 * s).round() } else { 0.0 };
    (line_count as f32) * line_h + pad + extra
}
