//! Zero-D3D11 in-place CPU scene renderer for Mako Calculator.
//!
//! Draws directly onto `&mut Canvas<'_>` backed by the single [`DibSurface`] (zero duplicate
//! pixel buffers), including the integrated 20 DIP drop shadow, squircle `26 DIP` body clip,
//! crisp analytic SDF math/chrome glyphs, quantized auto-scaling display with 24 DIP left-edge
//! fade mask, and on-demand `tidal-glass` floating History sidebar (`GlassKeep`).

use calc_core::{
    AngleUnit, BinaryOp, CharView, ConvertField, ConvertState, DecimalKind, DisplayState,
    FnLabels, FormatOptions, HistoryBucket, HistoryEntry, NumberSeparators, ProgBase, ProgOp,
    ProgrammerState,
};
use shell_core::converter::UnitCategory;
use mako_chrome::{ChromeAnimSnapshot, TrafficLightRasterCache, WindowChromeState};
use mako_ui::color::{adaptive_veil, mix_argb, with_alpha};
use mako_ui::geom::RectF;
use mako_ui::sdf::rounded_rect_sdf;
use mako_ui::text::{FontFace, SpanDecoration, TextEngine};
use mako_ui::widgets::button::{ButtonLook, ButtonVariant, draw_button};
use mako_ui::widgets::card::{draw_card, draw_divider};
use mako_ui::widgets::chrome::{Lights, draw_traffic_lights};
use mako_ui::widgets::scrollbar::draw_overlay_scrollbar;
use mako_ui::widgets::tooltip::{draw_tooltip_with_alpha, measure_tooltip};
use mako_ui::{
    Canvas, ClipRect, GlassKeep, ThemeTokens, ToolbarIconAtlas, ToolbarIconKind, Typography,
    blit_toolbar_icon,
};
use shell_core::i18n::{calculator_strings_in, ui_strings};
use shell_core::{GlassProfile, Language, ScreenRect};

use super::layered_host::{WINDOW_RADIUS_DIP, integrated_shadow_alpha};
use super::layout::{
    BasicKey, CalcHit, CalcLayout, ConvertLayout, DISPLAY_FADE_DIP, HistoryItemLayout, KeyRole,
    ProgKey, ProgToggle, SIDEBAR_RADIUS_DIP, SciKey,
};
use super::menus::category_label;

/// Quantized display sizes (DIPs) avoiding font glyph cache churn during rapid digit entry.
pub(crate) const DISPLAY_SIZES_DIP: [f32; 7] = [48.0, 44.0, 40.0, 36.0, 32.0, 28.0, 26.0];
/// Baseline offset fraction for `MakoiPanema` inside a line box.
const BASELINE_RATIO: f32 = 0.354;

/// Complete Light/Dark color tokens calibrated to Section 3.2 of the Calculator spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CalcPalette {
    pub(crate) dark: bool,
    pub(crate) body: u32,
    pub(crate) spec_top: u32,
    pub(crate) spec_bottom: u32,
    pub(crate) sidebar_tint: u32,
    pub(crate) sidebar_hover: u32,
    pub(crate) sidebar_selected: u32,
    pub(crate) sidebar_border: u32,
    pub(crate) divider: u32,
    pub(crate) header_btn_rest: u32,
    pub(crate) header_btn_hover: u32,
    pub(crate) header_btn_pressed: u32,
    pub(crate) header_btn_border: u32,
    pub(crate) digit_rest: u32,
    pub(crate) digit_hover: u32,
    pub(crate) digit_pressed: u32,
    pub(crate) digit_border: u32,
    pub(crate) utility_rest: u32,
    pub(crate) utility_hover: u32,
    pub(crate) utility_pressed: u32,
    pub(crate) sci_rest: u32,
    pub(crate) sci_hover: u32,
    pub(crate) sci_pressed: u32,
    pub(crate) sci_toggled: u32,
    pub(crate) sci_toggled_rim: u32,
    pub(crate) op_rest: u32,
    pub(crate) op_hover: u32,
    pub(crate) op_pressed: u32,
    pub(crate) op_unfocused: u32,
    pub(crate) op_selected_bg: u32,
    pub(crate) op_selected_fg: u32,
    pub(crate) text_primary: u32,
    pub(crate) text_secondary: u32,
    pub(crate) text_disabled: u32,
    pub(crate) text_on_op: u32,
    pub(crate) focus_ring: u32,
    pub(crate) alert_accent: (u8, u8, u8),
}

impl CalcPalette {
    /// Derives the complete Calculator palette directly from Mako UI [`ThemeTokens`] so
    /// surfaces, borders, text, hover/pressed states, focus rings, and accents stay unified.
    pub(crate) fn from_tokens(tokens: &ThemeTokens) -> Self {
        let dark = tokens.dark;
        let op = tokens.warning;
        let op_rgb = (((op >> 16) & 0xFF) as u8, ((op >> 8) & 0xFF) as u8, (op & 0xFF) as u8);
        let (digit_rest, digit_hover, digit_pressed, utility_rest, utility_hover, utility_pressed, sci_rest, sci_hover, sci_pressed, sci_toggled) =
            if dark {
                (
                    mix_argb(tokens.background, tokens.control, 0.85),
                    tokens.control_hover,
                    mix_argb(tokens.control_pressed, tokens.primary, 0.14),
                    mix_argb(tokens.control, tokens.primary, 0.14),
                    mix_argb(tokens.control_hover, tokens.primary, 0.18),
                    mix_argb(tokens.control_pressed, tokens.primary, 0.24),
                    tokens.card,
                    mix_argb(tokens.card, tokens.control_hover, 0.72),
                    tokens.control_pressed,
                    tokens.segment,
                )
            } else {
                (
                    tokens.control,
                    tokens.control_hover,
                    tokens.control_pressed,
                    mix_argb(tokens.track, tokens.card, 0.12),
                    mix_argb(tokens.track, tokens.primary, 0.08),
                    mix_argb(tokens.track, tokens.primary, 0.16),
                    mix_argb(tokens.card, tokens.track, 0.35),
                    mix_argb(tokens.track, tokens.control_hover, 0.4),
                    mix_argb(tokens.track, tokens.primary, 0.14),
                    mix_argb(tokens.track, tokens.primary, 0.2),
                )
            };
        Self {
            dark,
            body: tokens.background,
            spec_top: tokens.panel_rim,
            spec_bottom: tokens.panel_rim_low,
            sidebar_tint: with_alpha(tokens.sidebar, if dark { 0.72 } else { 0.78 }),
            sidebar_hover: tokens.row_hover,
            sidebar_selected: with_alpha(tokens.primary, if dark { 0.14 } else { 0.09 }),
            sidebar_border: tokens.panel_rim,
            divider: tokens.separator,
            header_btn_rest: tokens.control,
            header_btn_hover: tokens.control_hover,
            header_btn_pressed: tokens.control_pressed,
            header_btn_border: tokens.button_rim,
            digit_rest,
            digit_hover,
            digit_pressed,
            digit_border: tokens.button_rim,
            utility_rest,
            utility_hover,
            utility_pressed,
            sci_rest,
            sci_hover,
            sci_pressed,
            sci_toggled,
            sci_toggled_rim: tokens.panel_rim,
            op_rest: op,
            op_hover: mix_argb(op, 0xFF_FFFFFF, if dark { 0.22 } else { 0.14 }),
            op_pressed: mix_argb(op, if dark { 0xFF_FFFFFF } else { 0xFF_000000 }, if dark { 0.42 } else { 0.16 }),
            op_unfocused: mix_argb(op, tokens.background, 0.28),
            op_selected_bg: if dark { 0xFF_FFFFFF } else { tokens.primary },
            op_selected_fg: op,
            text_primary: if dark { 0xFF_FFFFFF } else { tokens.primary },
            text_secondary: tokens.secondary,
            text_disabled: with_alpha(tokens.primary, 0.30),
            text_on_op: 0xFF_FFFFFF,
            focus_ring: tokens.blue,
            alert_accent: op_rgb,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_theme(dark: bool, accent_blue: u32) -> Self {
        Self::from_tokens(&ThemeTokens::new(dark).with_accent(accent_blue))
    }
}

/// Visual interaction snapshot handed to [`CalcScene::draw`].
pub(crate) struct CalcView<'a> {
    pub(crate) layout: &'a CalcLayout,
    pub(crate) tokens: &'a ThemeTokens,
    pub(crate) glass: GlassProfile,
    pub(crate) lang: Language,
    pub(crate) use_thousands: bool,
    pub(crate) display: &'a DisplayState,
    pub(crate) clear_is_ac: bool,
    pub(crate) pending_op: Option<BinaryOp>,
    pub(crate) angle_unit: AngleUnit,
    pub(crate) second_layer: bool,
    pub(crate) has_memory: bool,
    pub(crate) rpn_z: Option<&'a str>,
    pub(crate) rpn_y: Option<&'a str>,
    pub(crate) prog: Option<&'a ProgrammerState>,
    pub(crate) convert: Option<&'a ConvertState>,
    pub(crate) tooltip: Option<(RectF, &'a str)>,
    pub(crate) focused_window: bool,
    pub(crate) modal_open: bool,
    pub(crate) hovered: Option<CalcHit>,
    pub(crate) pressed: Option<CalcHit>,
    pub(crate) kb_focus: Option<CalcHit>,
    pub(crate) chrome: &'a WindowChromeState,
    pub(crate) entries: &'a [HistoryEntry],
    pub(crate) selected_history: Option<u64>,
    pub(crate) hover_pill_y: Option<f32>,
    pub(crate) hover_pill_alpha: f32,
    pub(crate) selection_pill_y: Option<f32>,
    pub(crate) display_scroll_px: f32,
    pub(crate) sidebar_luma: Option<f32>,
    pub(crate) key_press_amount: &'a dyn Fn(BasicKey) -> f32,
    pub(crate) key_hover_amount: &'a dyn Fn(BasicKey) -> f32,
    pub(crate) history_scroll_px: f32,
}

/// Retained minimal rendering state (glass pane cache + toolbar/traffic-light raster caches).
#[derive(Default)]
pub(crate) struct CalcScene {
    pub(crate) sidebar_glass: GlassKeep,
    chrome_cache: TrafficLightRasterCache,
    toolbar_icons: ToolbarIconAtlas,
    /// Cached key glyph label string reused when needed (zero allocs per frame).
    decimal_buf: [u8; 4],
}

impl CalcScene {
    /// Forgets cached sidebar glass without flushing reusable toolbar icon masks.
    pub(crate) fn forget_sidebar_glass(&mut self) {
        self.sidebar_glass.forget();
    }

    /// Releases all optional glass & icon caches (called when sidebar closes or window minimizes).
    pub(crate) fn release_glass(&mut self) {
        self.sidebar_glass.forget();
        self.toolbar_icons.clear();
    }

    /// Computes the largest quantized display size (`48..=26 DIP`) that fits `available_w`.
    pub(crate) fn pick_display_size_px(
        text: &mut TextEngine,
        spans: &DisplayState,
        available_w: f32,
        scale: f32,
        error_text: Option<&str>,
    ) -> (f32, f32) {
        for &dip in &DISPLAY_SIZES_DIP {
            let size_px = (dip * scale).round();
            let width = measure_display_spans(text, spans, size_px, error_text);
            if width <= available_w {
                return (size_px, width);
            }
        }
        let min_px = (DISPLAY_SIZES_DIP[DISPLAY_SIZES_DIP.len() - 1] * scale).round();
        let width = measure_display_spans(text, spans, min_px, error_text);
        (min_px, width)
    }

    /// Renders `dirty` physical-pixel rectangles into `canvas` offset by `frame_origin` (shadow margin).
    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut TextEngine,
        view: &CalcView<'_>,
        dirty: &[ScreenRect],
        frame_origin: (f32, f32),
    ) {
        let layout = view.layout;
        let s = layout.scale;
        let palette = CalcPalette::from_tokens(view.tokens);
        let (ox, oy) = frame_origin;
        let body = RectF::new(ox, oy, layout.body_rect.width, layout.body_rect.height);
        let body_r = (WINDOW_RADIUS_DIP * s).round();

        for &dirty_px in dirty {
            let clip = ClipRect {
                x0: dirty_px.x.max(0),
                y0: dirty_px.y.max(0),
                x1: dirty_px.right().min(canvas.width as i32),
                y1: dirty_px.bottom().min(canvas.height as i32),
            };
            if clip.is_empty() {
                continue;
            }
            let mut sub = canvas.with_clip(clip);
            self.draw_shadow_and_body(
                &mut sub,
                body,
                body_r,
                s,
                view.focused_window,
                palette,
            );
            self.draw_display(&mut sub, text, view, palette, ox, oy);
            self.draw_keypad(&mut sub, text, view, palette, ox, oy);
            if layout.sidebar_card.is_some() {
                self.draw_sidebar(&mut sub, text, view, palette, ox, oy);
            }
            self.draw_header_controls(&mut sub, text, view, palette, ox, oy);
            // Outer specular hairline wrapping the squircle body.
            sub.stroke_rounded_rect_specular(body, body_r, palette.spec_top, palette.spec_bottom);
            if let Some((anchor_local, tip_label)) = view.tooltip {
                let anchor = shift_rect(anchor_local, ox, oy);
                let (tw, th) = measure_tooltip(text, tip_label, s);
                let tx = (anchor.center_x() - tw * 0.5).clamp(body.x + 6.0 * s, (body.right() - tw - 6.0 * s).max(body.x + 6.0 * s));
                let ty = (anchor.y - th - 5.0 * s).max(body.y + 6.0 * s);
                draw_tooltip_with_alpha(&mut sub, text, RectF::new(tx, ty, tw, th), tip_label, view.tokens, s, 1.0);
            }
        }
    }

    fn draw_shadow_and_body(
        &self,
        canvas: &mut Canvas<'_>,
        body: RectF,
        radius: f32,
        scale: f32,
        active: bool,
        palette: CalcPalette,
    ) {
        let clip = canvas.clip;
        let w = canvas.width;
        let body_premul = straight_to_premul(palette.body);
        let body_x0 = body.x as i32;
        let body_y0 = body.y as i32;
        let body_x1 = body.right() as i32;
        let body_y1 = body.bottom() as i32;
        let r_i = radius.ceil() as i32 + 2;

        for y in clip.y0..clip.y1 {
            let py = y as f32 + 0.5;
            let row = y as usize * w;
            let in_flat_y = y >= body_y0 + r_i && y < body_y1 - r_i;
            for x in clip.x0..clip.x1 {
                if in_flat_y && x > body_x0 && x < body_x1 - 1 {
                    canvas.pixels[row + x as usize] = body_premul;
                    continue;
                }
                let px = x as f32 + 0.5;
                let d = rounded_rect_sdf(px, py, body, radius).0;
                if d <= -0.5 {
                    canvas.pixels[row + x as usize] = body_premul;
                } else if d < 0.5 {
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    let sh_a = integrated_shadow_alpha(
                        px,
                        py,
                        body,
                        radius,
                        scale,
                        active,
                        palette.dark,
                    );
                    let sh_px = premul_black(sh_a);
                    let body_px = scale_premul(body_premul, cov);
                    canvas.pixels[row + x as usize] = over_premul(body_px, sh_px);
                } else {
                    let sh_a = integrated_shadow_alpha(
                        px,
                        py,
                        body,
                        radius,
                        scale,
                        active,
                        palette.dark,
                    );
                    canvas.pixels[row + x as usize] = premul_black(sh_a);
                }
            }
        }
    }

    fn draw_display(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut TextEngine,
        view: &CalcView<'_>,
        palette: CalcPalette,
        ox: f32,
        oy: f32,
    ) {
        let layout = view.layout;
        let s = layout.scale;
        let str_tbl = calculator_strings_in(view.lang);

        // Programmer display: strictly the ONLY place `FontFace::Mono` is ever requested.
        if layout.prog.is_some() && view.prog.is_some() {
            self.draw_prog_display(canvas, text, view, palette, ox, oy);
            return;
        }

        // Bidirectional Convert dual-display overlay (`+58 DIP` height).
        if let (Some(cl), Some(conv)) = (&layout.convert, view.convert) {
            self.draw_convert_display(canvas, text, view, cl, conv, palette, ox, oy);
            if view.angle_unit == AngleUnit::Rad
                && let Some(br) = layout.angle_badge_rect
            {
                text.draw_text_in_rect(
                    canvas,
                    str_tbl.label_rad,
                    shift_rect(br, ox, oy),
                    FontFace::Semibold,
                    (11.0 * s).round(),
                    palette.text_secondary,
                );
            }
            return;
        }

        // RPN stack upper registers (`Z`, `Y`) when RPN mode is active.
        if let (Some(zr), Some(z_text)) = (layout.rpn_z_rect, view.rpn_z) {
            text.draw_text_right(
                canvas,
                z_text,
                shift_rect(zr, ox, oy),
                FontFace::Regular,
                (12.0 * s).round(),
                with_alpha(palette.text_secondary, 0.72),
            );
        }
        if let (Some(yr), Some(y_text)) = (layout.rpn_y_rect, view.rpn_y) {
            text.draw_text_right(
                canvas,
                y_text,
                shift_rect(yr, ox, oy),
                FontFace::Regular,
                (14.0 * s).round(),
                palette.text_secondary,
            );
        }

        // Secondary muted expression above the result (e.g. "200+15%").
        if !layout.rpn_enabled
            && let Some(sec) = &view.display.secondary
        {
            let sec_rect = shift_rect(layout.secondary_display, ox, oy);
            let sec_px = (15.0 * s).round();
            text.draw_text_right(
                canvas,
                sec,
                sec_rect,
                FontFace::Regular,
                sec_px,
                palette.text_secondary,
            );
        }

        // Subtle `"Rad"` badge at bottom-left of display when in Radian mode (`final.mp4`).
        if view.angle_unit == AngleUnit::Rad
            && let Some(br) = layout.angle_badge_rect
        {
            text.draw_text_in_rect(
                canvas,
                str_tbl.label_rad,
                shift_rect(br, ox, oy),
                FontFace::Semibold,
                (11.5 * s).round(),
                palette.text_secondary,
            );
        }

        // Compact RPN pills (`x↔y`, `R↓`, `Drop`) rendered with Mako UI `draw_button`.
        for &(pill, pill_local) in &layout.rpn_pills {
            let pr = shift_rect(pill_local, ox, oy);
            let hit = CalcHit::RpnPill(pill);
            draw_button(
                canvas,
                text,
                pr,
                pill.label(view.lang),
                ButtonVariant::Secondary,
                ButtonLook {
                    hovered: view.hovered == Some(hit),
                    pressed: view.pressed == Some(hit),
                    focused: view.kb_focus == Some(hit),
                    disabled: false,
                },
                view.glass,
                view.tokens,
                s,
            );
        }

        let prim_rect = shift_rect(layout.primary_display, ox, oy);
        let error_text = view.display.error.map(|k| match k {
            DecimalKind::Undefined => str_tbl.error_undefined,
            _ => str_tbl.error_generic,
        });
        let (size_px, total_w) =
            Self::pick_display_size_px(text, view.display, prim_rect.width, s, error_text);
        let overflow = (total_w - prim_rect.width).max(0.0);
        let scroll = view.display_scroll_px.clamp(0.0, overflow);
        let start_x = if overflow > 0.5 {
            prim_rect.right() - total_w + scroll
        } else {
            prim_rect.right() - total_w
        };
        let baseline_y = prim_rect.center_y() + size_px * BASELINE_RATIO;

        let clip = ClipRect::from_rect_f(prim_rect).intersect(canvas.clip);
        if clip.is_empty() {
            return;
        }
        let mut sub = canvas.with_clip(clip);

        // Render into a fade-aware region: when overflowing on the left, apply the 24 DIP left fade
        // directly by blending alpha over the body background color (0 extra buffers!).
        if let Some(err) = error_text {
            let _ = text.draw_decorated_span(
                &mut sub,
                err,
                start_x,
                baseline_y,
                FontFace::Regular,
                size_px,
                palette.text_primary,
                SpanDecoration::default(),
            );
        } else {
            let mut cursor_x = start_x;
            for span in &view.display.primary_spans {
                let (span_size, span_y) = if span.superscript {
                    ((size_px * 0.58).round().max(10.0), baseline_y - size_px * 0.38)
                } else {
                    (size_px, baseline_y)
                };
                let adv = text.draw_decorated_span(
                    &mut sub,
                    &span.text,
                    cursor_x,
                    span_y,
                    FontFace::Regular,
                    span_size,
                    palette.text_primary,
                    SpanDecoration::default(),
                );
                cursor_x += adv;
            }
        }

        // Left-edge 24 DIP fade mask when content scrolls past the left bound (`final 1.mp4`).
        if overflow > 0.5 && start_x < prim_rect.x {
            let fade_w = (DISPLAY_FADE_DIP * s).min(prim_rect.width);
            let bg_premul = straight_to_premul(palette.body);
            let fx0 = clip.x0;
            let fx1 = ((prim_rect.x + fade_w).ceil() as i32).min(clip.x1);
            let cw = sub.width;
            for y in clip.y0..clip.y1 {
                let row = y as usize * cw;
                for x in fx0..fx1 {
                    let t = ((x as f32 + 0.5 - prim_rect.x) / fade_w.max(1.0)).clamp(0.0, 1.0);
                    let fade_a = 1.0 - t;
                    let mask_px = scale_premul(bg_premul, fade_a);
                    sub.pixels[row + x as usize] = over_premul(mask_px, sub.pixels[row + x as usize]);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_convert_display(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut TextEngine,
        view: &CalcView<'_>,
        cl: &ConvertLayout,
        conv: &ConvertState,
        palette: CalcPalette,
        ox: f32,
        oy: f32,
    ) {
        let s = view.layout.scale;
        let t = calculator_strings_in(view.lang);
        let labels = FnLabels::for_language(view.lang);
        let is_currency = conv.category == UnitCategory::Currency;
        let offline = is_currency && conv.rates_updated_unix_s.is_none();
        let chevron_sz = (9.0 * s).round().max(10.0) as u32;

        // Category picker pill (`Moeda ▾`, etc.) using Mako UI `draw_button` + `ToolbarIconKind::ChevronDown`.
        let cat_r = shift_rect(cl.category_btn, ox, oy);
        draw_button(
            canvas,
            text,
            cat_r,
            "",
            ButtonVariant::Secondary,
            ButtonLook {
                hovered: view.hovered == Some(CalcHit::ConvertCategory),
                pressed: view.pressed == Some(CalcHit::ConvertCategory),
                focused: view.kb_focus == Some(CalcHit::ConvertCategory),
                disabled: false,
            },
            view.glass,
            view.tokens,
            s,
        );
        let cat_lbl = category_label(conv.category, view.lang);
        let cat_text_r = RectF::new(cat_r.x + 8.0 * s, cat_r.y, (cat_r.width - 22.0 * s).max(1.0), cat_r.height);
        text.draw_text_in_rect(
            canvas,
            cat_lbl,
            cat_text_r,
            FontFace::Semibold,
            (Typography::MICRO * s).round(),
            palette.text_primary,
        );
        blit_toolbar_icon(
            canvas,
            &mut self.toolbar_icons,
            ToolbarIconKind::ChevronDown,
            chevron_sz,
            cat_r.right() - 9.0 * s,
            cat_r.center_y(),
            palette.text_secondary,
        );

        // Status indicator (`≈`, offline, or date on wide Scientific window).
        if is_currency {
            let st_r = shift_rect(cl.status_rect, ox, oy);
            let status_text = if st_r.width >= 130.0 * s {
                if let Some(date) = &conv.rates_date {
                    t.currency_updated_fmt.replace("{0}", date)
                } else {
                    t.currency_offline.to_string()
                }
            } else if offline {
                "≈".to_string()
            } else {
                String::new()
            };
            if !status_text.is_empty() {
                text.draw_text_right(
                    canvas,
                    &status_text,
                    st_r,
                    FontFace::Regular,
                    (10.0 * s).round(),
                    palette.text_secondary,
                );
            }
        }

        // Evaluate active expression and compute converted partner value.
        let (from_val, to_val) = conv.compute_pair(view.angle_unit);
        let fmt_val = |opt: Option<calc_core::CalcDecimal>, show_approx: bool| -> String {
            let Some(v) = opt else {
                return t.error_generic.to_string();
            };
            if !v.is_finite() {
                return if v.kind() == DecimalKind::Undefined {
                    t.error_undefined
                } else {
                    t.error_generic
                }
                .to_string();
            }
            let opts = if is_currency {
                FormatOptions::basic(view.lang, view.use_thousands, Some(2))
            } else {
                FormatOptions::basic(view.lang, view.use_thousands, None)
            };
            let s_val = v.format(opts).unwrap_or_else(|| t.error_generic.to_string());
            if show_approx { format!("≈ {s_val}") } else { s_val }
        };

        let units = conv.category.units();
        let mut draw_field = |c: &mut Canvas<'_>,
                              text: &mut TextEngine,
                              card_local: RectF,
                              unit_local: RectF,
                              val_local: RectF,
                              unit_idx: usize,
                              active: bool,
                              field_hit: CalcHit,
                              unit_hit: CalcHit,
                              value_str: &str| {
            let cr = shift_rect(card_local, ox, oy);
            let ur = shift_rect(unit_local, ox, oy);
            let vr = shift_rect(val_local, ox, oy);
            draw_card(c, cr, view.tokens, s);
            if active {
                let bar = RectF::new(cr.x + 2.5 * s, cr.y + 8.0 * s, 2.5 * s, cr.height - 16.0 * s);
                c.fill_rounded_rect(bar, 1.25 * s, palette.op_rest);
            }
            if view.kb_focus == Some(field_hit) {
                c.focus_ring(cr, 12.0 * s, with_alpha(palette.focus_ring, 0.85), s);
            }

            draw_button(
                c,
                text,
                ur,
                "",
                ButtonVariant::Secondary,
                ButtonLook {
                    hovered: view.hovered == Some(unit_hit),
                    pressed: view.pressed == Some(unit_hit),
                    focused: view.kb_focus == Some(unit_hit),
                    disabled: false,
                },
                view.glass,
                view.tokens,
                s,
            );
            let spec = units.get(unit_idx).copied().unwrap_or(units[0]);
            let ulbl = if is_currency { spec.code } else { spec.symbol };
            let utext_r = RectF::new(ur.x + 8.0 * s, ur.y, (ur.width - 21.0 * s).max(1.0), ur.height);
            text.draw_text_in_rect(
                c,
                ulbl,
                utext_r,
                FontFace::Semibold,
                (Typography::FOOTNOTE * s).round(),
                palette.text_primary,
            );
            blit_toolbar_icon(
                c,
                &mut self.toolbar_icons,
                ToolbarIconKind::ChevronDown,
                chevron_sz,
                ur.right() - 8.5 * s,
                ur.center_y(),
                palette.text_secondary,
            );

            let vclip = ClipRect::from_rect_f(vr).intersect(c.clip);
            if !vclip.is_empty() {
                let mut vsub = c.with_clip(vclip);
                let mut sz = (15.0 * s).round();
                for dip in [24.0f32, 21.0, 18.0, 15.0] {
                    let cand = (dip * s).round();
                    sz = cand;
                    if text.measure_width(value_str, FontFace::Regular, cand) <= vr.width {
                        break;
                    }
                }
                text.draw_text_right(
                    &mut vsub,
                    value_str,
                    vr,
                    FontFace::Regular,
                    sz,
                    if active { palette.text_primary } else { palette.text_secondary },
                );
            }
        };

        let from_str = if conv.active_field == ConvertField::From {
            let plain = conv.from_expr.format_plain(view.lang, view.use_thousands, &labels);
            if plain.is_empty() { "0".to_string() } else { plain }
        } else {
            fmt_val(from_val, offline)
        };
        let to_str = if conv.active_field == ConvertField::To {
            let plain = conv.to_expr.format_plain(view.lang, view.use_thousands, &labels);
            if plain.is_empty() { "0".to_string() } else { plain }
        } else {
            fmt_val(to_val, offline)
        };

        draw_field(
            canvas,
            text,
            cl.from_card,
            cl.from_unit_btn,
            cl.from_value_rect,
            conv.from_unit,
            conv.active_field == ConvertField::From,
            CalcHit::ConvertFromField,
            CalcHit::ConvertFromUnit,
            &from_str,
        );
        draw_field(
            canvas,
            text,
            cl.to_card,
            cl.to_unit_btn,
            cl.to_value_rect,
            conv.to_unit,
            conv.active_field == ConvertField::To,
            CalcHit::ConvertToField,
            CalcHit::ConvertToUnit,
            &to_str,
        );

        // Floating `⇅` swap pill bridging the seam between `from_unit_btn` and `to_unit_btn`.
        let sr = shift_rect(cl.swap_btn, ox, oy);
        let halo = RectF::new(sr.x - 1.5 * s, sr.y - 1.5 * s, sr.width + 3.0 * s, sr.height + 3.0 * s);
        canvas.fill_rounded_rect(halo, halo.height * 0.5, palette.body);
        draw_button(
            canvas,
            text,
            sr,
            "",
            ButtonVariant::Secondary,
            ButtonLook {
                hovered: view.hovered == Some(CalcHit::ConvertSwap),
                pressed: view.pressed == Some(CalcHit::ConvertSwap),
                focused: view.kb_focus == Some(CalcHit::ConvertSwap),
                disabled: false,
            },
            view.glass,
            view.tokens,
            s,
        );
        draw_swap_icon(canvas, sr.center_x(), sr.center_y(), s, palette.text_primary);
    }

    fn draw_prog_display(
        &self,
        canvas: &mut Canvas<'_>,
        text: &mut TextEngine,
        view: &CalcView<'_>,
        palette: CalcPalette,
        ox: f32,
        oy: f32,
    ) {
        let (Some(pl), Some(prog)) = (&view.layout.prog, view.prog) else {
            return;
        };
        let s = view.layout.scale;
        let t = calculator_strings_in(view.lang);

        // Pending bitwise/arithmetic expression above the active integer value.
        if let Some(sec) = prog.pending_expression_label(view.lang, view.use_thousands) {
            text.draw_text_right(
                canvas,
                &sec,
                shift_rect(view.layout.secondary_display, ox, oy),
                FontFace::Mono,
                (12.5 * s).round(),
                palette.text_secondary,
            );
        }

        // Optional ASCII / Unicode decoded character badge on the left.
        let mut prim_rect = shift_rect(view.layout.primary_display, ox, oy);
        if let Some(preview) = prog.char_preview() {
            let badge = shift_rect(pl.char_badge_rect, ox, oy);
            draw_card(canvas, badge, view.tokens, s);
            let label = if prog.char_view == CharView::Unicode {
                format!("{} U+{:04X}", preview.text, preview.codepoint)
            } else {
                format!("{} 0x{:02X}", preview.text, preview.codepoint)
            };
            text.draw_text_centered(
                canvas,
                &label,
                badge,
                FontFace::Mono,
                (10.0 * s).round(),
                if preview.is_control {
                    palette.op_rest
                } else {
                    palette.text_primary
                },
            );
            let shrink = badge.right() + 8.0 * s - prim_rect.x;
            if shrink > 0.0 && shrink < prim_rect.width - 40.0 * s {
                prim_rect.x += shrink;
                prim_rect.width -= shrink;
            }
        }

        // Primary readout auto-scaled in lazy `FontFace::Mono`.
        let prim_text = if prog.error {
            t.error_generic.to_string()
        } else {
            prog.format_in_base(prog.base, view.lang, view.use_thousands)
        };
        let mut size_px = (18.0 * s).round();
        let mut total_w = 0.0f32;
        for dip in [32.0f32, 28.0, 24.0, 21.0, 18.0] {
            let cand_px = (dip * s).round();
            let w = text.measure_width(&prim_text, FontFace::Mono, cand_px);
            size_px = cand_px;
            total_w = w;
            if w <= prim_rect.width {
                break;
            }
        }
        let overflow = (total_w - prim_rect.width).max(0.0);
        let start_x = if overflow > 0.5 {
            prim_rect.right() - total_w + view.display_scroll_px.clamp(0.0, overflow)
        } else {
            prim_rect.right() - total_w
        };
        let clip = ClipRect::from_rect_f(prim_rect).intersect(canvas.clip);
        if !clip.is_empty() {
            let mut sub = canvas.with_clip(clip);
            let baseline_y = prim_rect.center_y() + size_px * BASELINE_RATIO;
            let _ = text.draw_decorated_span(
                &mut sub,
                &prim_text,
                start_x,
                baseline_y,
                FontFace::Mono,
                size_px,
                palette.text_primary,
                SpanDecoration::default(),
            );
            if overflow > 0.5 && start_x < prim_rect.x {
                let fade_w = (DISPLAY_FADE_DIP * s).min(prim_rect.width);
                let bg_premul = straight_to_premul(palette.body);
                let fx0 = clip.x0;
                let fx1 = ((prim_rect.x + fade_w).ceil() as i32).min(clip.x1);
                let cw = sub.width;
                for y in clip.y0..clip.y1 {
                    let row = y as usize * cw;
                    for x in fx0..fx1 {
                        let frac =
                            ((x as f32 + 0.5 - prim_rect.x) / fade_w.max(1.0)).clamp(0.0, 1.0);
                        let mask_px = scale_premul(bg_premul, 1.0 - frac);
                        sub.pixels[row + x as usize] =
                            over_premul(mask_px, sub.pixels[row + x as usize]);
                    }
                }
            }
        }

        // 2×2 Base readout cards (`HEX`, `DEC`, `OCT`, `BIN`) using Mako UI `draw_card`.
        for &(base, row_local) in &pl.base_rows {
            let rr = shift_rect(row_local, ox, oy);
            let hit = CalcHit::ProgBase(base);
            let active = prog.base == base;
            let card_r = (mako_ui::CornerRadius::CARD * s).round().min(rr.height * 0.5);
            draw_card(canvas, rr, view.tokens, s);
            if active {
                canvas.fill_rounded_rect(
                    rr,
                    card_r,
                    with_alpha(palette.op_rest, if palette.dark { 0.14 } else { 0.10 }),
                );
                let accent = RectF::new(
                    rr.x + 2.5 * s,
                    rr.y + 5.0 * s,
                    2.5 * s,
                    rr.height - 10.0 * s,
                );
                canvas.fill_rounded_rect(accent, 1.25 * s, palette.op_rest);
            } else if view.pressed == Some(hit) {
                canvas.fill_rounded_rect(rr, card_r, with_alpha(view.tokens.primary, if palette.dark { 0.14 } else { 0.09 }));
            } else if view.hovered == Some(hit) {
                canvas.fill_rounded_rect(rr, card_r, view.tokens.row_hover);
            }
            if view.kb_focus == Some(hit) {
                canvas.focus_ring(rr, card_r, with_alpha(palette.focus_ring, 0.85), s);
            }
            let base_lbl = match base {
                ProgBase::Hex => t.prog_base_hex,
                ProgBase::Dec => t.prog_base_dec,
                ProgBase::Oct => t.prog_base_oct,
                ProgBase::Bin => t.prog_base_bin,
            };
            let active_lbl_fg = if palette.dark {
                palette.op_rest
            } else {
                mix_argb(palette.op_rest, 0xFF_000000, 0.25)
            };
            let lbl_rect = RectF::new(rr.x + 8.0 * s, rr.y, 32.0 * s, rr.height);
            text.draw_text_in_rect(
                canvas,
                base_lbl,
                lbl_rect,
                FontFace::Semibold,
                (10.0 * s).round(),
                if active { active_lbl_fg } else { palette.text_secondary },
            );
            let val_text = prog.format_in_base(base, view.lang, view.use_thousands);
            let val_rect = RectF::new(rr.x + 40.0 * s, rr.y, (rr.width - 48.0 * s).max(1.0), rr.height);
            let vclip = ClipRect::from_rect_f(val_rect).intersect(canvas.clip);
            if !vclip.is_empty() {
                let mut vsub = canvas.with_clip(vclip);
                let fsz = if val_text.len() > 24 {
                    (9.0 * s).round()
                } else {
                    (10.5 * s).round()
                };
                text.draw_text_right(
                    &mut vsub,
                    &val_text,
                    val_rect,
                    FontFace::Mono,
                    fsz,
                    if active {
                        palette.text_primary
                    } else {
                        palette.text_secondary
                    },
                );
            }
        }

        // Control strip (`NOT`, `+/−`, `64-bit`, `Signed`/`Unsigned`, `ASCII`/`Unicode`, `Binary`).
        let bits_str = prog.word_size.bits().to_string();
        let word_lbl = t.prog_bits_fmt.replace("{0}", &bits_str);
        for &(tog, tog_local) in &pl.toggles {
            let tr = shift_rect(tog_local, ox, oy);
            let hit = CalcHit::ProgToggle(tog);
            let disabled = tog == ProgToggle::Negate && !prog.signed;
            let toggled = (tog == ProgToggle::CharView && prog.char_view != CharView::Off)
                || (tog == ProgToggle::BinaryPanel && prog.show_binary);
            let variant = if toggled && !disabled {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            };
            draw_button(
                canvas,
                text,
                tr,
                "",
                variant,
                ButtonLook {
                    hovered: view.hovered == Some(hit),
                    pressed: view.pressed == Some(hit),
                    focused: view.kb_focus == Some(hit),
                    disabled,
                },
                view.glass,
                view.tokens,
                s,
            );
            let lbl = match tog {
                ProgToggle::Not => "NOT",
                ProgToggle::Negate => "+/−",
                ProgToggle::WordSize => word_lbl.as_str(),
                ProgToggle::Signed => {
                    if prog.signed {
                        t.prog_signed
                    } else {
                        t.prog_unsigned
                    }
                }
                ProgToggle::CharView => match prog.char_view {
                    CharView::Off => t.prog_char_off,
                    CharView::Ascii => t.prog_ascii,
                    CharView::Unicode => t.prog_unicode,
                },
                ProgToggle::BinaryPanel => {
                    if prog.show_binary {
                        t.prog_hide_binary
                    } else {
                        t.prog_show_binary
                    }
                }
            };
            let max_w = (tr.width - 8.0 * s).max(1.0);
            let mut fsz = (Typography::MICRO * s).round();
            if text.measure_width(lbl, FontFace::Semibold, fsz) > max_w {
                fsz = (8.5 * s).round();
            }
            let fg = if disabled {
                palette.text_disabled
            } else if toggled {
                0xFF_FFFFFF
            } else {
                palette.text_primary
            };
            text.draw_text_centered(canvas, lbl, tr, FontFace::Semibold, fsz, fg);
        }

        // Optional 64-bit interactive binary panel (2 rows × 32 clickable bits).
        if let Some(panel_local) = pl.binary_panel {
            let panel = shift_rect(panel_local, ox, oy);
            draw_card(canvas, panel, view.tokens, s);
            let word_bits = prog.word_size.bits();
            for &(bit, bit_local) in &pl.bits {
                let br = shift_rect(bit_local, ox, oy);
                let in_width = u32::from(bit) < word_bits;
                let hit = CalcHit::ProgBit(bit);
                if in_width && view.hovered == Some(hit) {
                    canvas.fill_rounded_rect(br, 3.0 * s, palette.sci_hover);
                }
                let set = in_width && prog.bit(bit);
                let fg = if !in_width {
                    palette.text_disabled
                } else if set {
                    palette.op_rest
                } else {
                    palette.text_secondary
                };
                text.draw_text_centered(
                    canvas,
                    if set { "1" } else { "0" },
                    br,
                    FontFace::Mono,
                    (10.5 * s).round(),
                    fg,
                );
                if matches!(bit, 63 | 47 | 32 | 31 | 15 | 0) {
                    let idx_text = bit.to_string();
                    let idx_rect = RectF::new(br.x - 4.0 * s, br.bottom() - 1.0 * s, br.width + 8.0 * s, 9.0 * s);
                    text.draw_text_centered(
                        canvas,
                        &idx_text,
                        idx_rect,
                        FontFace::Mono,
                        (7.5 * s).round(),
                        palette.text_disabled,
                    );
                }
            }
        }
    }

    fn draw_keypad(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut TextEngine,
        view: &CalcView<'_>,
        palette: CalcPalette,
        ox: f32,
        oy: f32,
    ) {
        let s = view.layout.scale;
        let sep = NumberSeparators::for_language(view.lang);
        let dec_str = sep.decimal.encode_utf8(&mut self.decimal_buf);

        if let (Some(pl), Some(prog)) = (&view.layout.prog, view.prog) {
            for &(key, key_local, radius) in &pl.keys {
                let rect = shift_rect(key_local, ox, oy);
                if !canvas.is_visible(rect) {
                    continue;
                }
                let enabled = key.is_enabled(prog.base);
                let hit = CalcHit::ProgKey(key);
                let hover_a = if enabled && view.hovered == Some(hit) { 1.0 } else { 0.0 };
                let press_a = if enabled && view.pressed == Some(hit) { 1.0 } else { 0.0 };
                let is_pending = matches!(key, ProgKey::Op(op) if prog.pending_operator() == Some(op));
                let is_focused = enabled && view.kb_focus == Some(hit);

                let (bg, fg) = if !enabled {
                    (mix_argb(palette.body, palette.sci_rest, 0.45), palette.text_disabled)
                } else {
                    match key.role() {
                        KeyRole::Digit => {
                            let base = mix_argb(palette.digit_rest, palette.digit_hover, hover_a);
                            (mix_argb(base, palette.digit_pressed, press_a), palette.text_primary)
                        }
                        KeyRole::Utility => {
                            let base = mix_argb(palette.utility_rest, palette.utility_hover, hover_a);
                            (mix_argb(base, palette.utility_pressed, press_a), palette.text_primary)
                        }
                        KeyRole::Scientific if is_pending && view.focused_window => {
                            (palette.op_selected_bg, palette.op_selected_fg)
                        }
                        KeyRole::Scientific => {
                            let base = mix_argb(palette.sci_rest, palette.sci_hover, hover_a);
                            (mix_argb(base, palette.sci_pressed, press_a), palette.text_primary)
                        }
                        KeyRole::Operator if is_pending && view.focused_window => {
                            (palette.op_selected_bg, palette.op_selected_fg)
                        }
                        KeyRole::Operator => {
                            let rest = if view.focused_window {
                                palette.op_rest
                            } else {
                                palette.op_unfocused
                            };
                            let base = mix_argb(rest, palette.op_hover, hover_a);
                            (mix_argb(base, palette.op_pressed, press_a), palette.text_on_op)
                        }
                    }
                };
                if !palette.dark && enabled && key.role() == KeyRole::Digit {
                    canvas.draw_rounded_shadow(rect, radius, 1.5 * s, 0.8 * s, 0x18_000000);
                }
                canvas.fill_rounded_rect(rect, radius, bg);
                if !palette.dark && enabled && key.role() == KeyRole::Digit {
                    canvas.stroke_rounded_rect_specular(
                        rect,
                        radius,
                        palette.digit_border,
                        palette.digit_border,
                    );
                }
                if is_focused {
                    canvas.focus_ring(rect, radius, with_alpha(palette.focus_ring, 0.85), s);
                }
                match key {
                    ProgKey::Backspace => draw_backspace_icon(canvas, rect.center_x(), rect.center_y(), s, fg),
                    ProgKey::Op(ProgOp::Div) => draw_divide_icon(canvas, rect.center_x(), rect.center_y(), s, fg),
                    ProgKey::Op(ProgOp::Mul) => draw_multiply_icon(canvas, rect.center_x(), rect.center_y(), s, fg),
                    ProgKey::Op(ProgOp::Sub) => draw_minus_icon(canvas, rect.center_x(), rect.center_y(), s, fg),
                    ProgKey::Op(ProgOp::Add) => draw_plus_icon(canvas, rect.center_x(), rect.center_y(), s, fg),
                    ProgKey::Equals => draw_equals_icon(canvas, rect.center_x(), rect.center_y(), s, fg),
                    ProgKey::ShiftLeft1
                    | ProgKey::ShiftRight1
                    | ProgKey::Op(ProgOp::ShiftLeft | ProgOp::ShiftRight) => {
                        let lbl = key.label(prog.clear_button_is_ac(), view.lang);
                        let sz = if lbl.len() > 2 {
                            (10.5 * s).round()
                        } else {
                            (12.5 * s).round()
                        };
                        text.draw_text_centered(canvas, lbl, rect, FontFace::Mono, sz, fg);
                    }
                    ProgKey::ByteFlip | ProgKey::WordFlip => {
                        let lbl = key.label(prog.clear_button_is_ac(), view.lang);
                        let sz = (10.5 * s).round();
                        if text.measure_width(lbl, FontFace::Regular, sz) > rect.width - 8.0 * s
                            && let Some((l1, l2)) = lbl.split_once(' ')
                        {
                            let r1 = RectF::new(rect.x, rect.y + 3.0 * s, rect.width, rect.height * 0.45);
                            let r2 = RectF::new(rect.x, rect.center_y() - 1.0 * s, rect.width, rect.height * 0.45);
                            let two_sz = (9.0 * s).round();
                            text.draw_text_centered(canvas, l1, r1, FontFace::Regular, two_sz, fg);
                            text.draw_text_centered(canvas, l2, r2, FontFace::Regular, two_sz, fg);
                        } else {
                            text.draw_text_centered(canvas, lbl, rect, FontFace::Regular, sz, fg);
                        }
                    }
                    ProgKey::Digit(_) => {
                        let lbl = key.label(prog.clear_button_is_ac(), view.lang);
                        text.draw_text_centered(canvas, lbl, rect, FontFace::Regular, (16.5 * s).round(), fg);
                    }
                    other => {
                        let lbl = other.label(prog.clear_button_is_ac(), view.lang);
                        let sz = if lbl.chars().count() >= 4 {
                            (11.0 * s).round()
                        } else {
                            (12.5 * s).round()
                        };
                        text.draw_text_centered(canvas, lbl, rect, FontFace::Regular, sz, fg);
                    }
                }
            }
            return;
        }

        if !view.layout.sci_keys.is_empty() {
            for k in &view.layout.sci_keys {
                let rect = shift_rect(k.rect, ox, oy);
                if !canvas.is_visible(rect) {
                    continue;
                }
                let hit = CalcHit::SciKey(k.key);
                let hover_a = if view.hovered == Some(hit) { 1.0 } else { 0.0 };
                let press_a = if view.pressed == Some(hit) { 1.0 } else { 0.0 };
                let is_toggled = (k.key == SciKey::Second && view.second_layer)
                    || (k.key == SciKey::MemRecall && view.has_memory);
                let is_pending = match k.key {
                    SciKey::Basic(bk) => bk.binary_op().is_some_and(|op| view.pending_op == Some(op)),
                    _ => false,
                };
                let is_focused = view.kb_focus == Some(hit);

                let (bg, fg) = match k.key.role() {
                    KeyRole::Digit => {
                        let base = mix_argb(palette.digit_rest, palette.digit_hover, hover_a);
                        (mix_argb(base, palette.digit_pressed, press_a), palette.text_primary)
                    }
                    KeyRole::Utility => {
                        let base = mix_argb(palette.utility_rest, palette.utility_hover, hover_a);
                        (mix_argb(base, palette.utility_pressed, press_a), palette.text_primary)
                    }
                    KeyRole::Scientific if is_toggled => {
                        let base = mix_argb(palette.sci_toggled, palette.sci_hover, hover_a * 0.3);
                        (mix_argb(base, palette.sci_pressed, press_a), palette.text_primary)
                    }
                    KeyRole::Scientific => {
                        let base = mix_argb(palette.sci_rest, palette.sci_hover, hover_a);
                        (mix_argb(base, palette.sci_pressed, press_a), palette.text_primary)
                    }
                    KeyRole::Operator if is_pending && view.focused_window => {
                        (palette.op_selected_bg, palette.op_selected_fg)
                    }
                    KeyRole::Operator => {
                        let rest = if view.focused_window {
                            palette.op_rest
                        } else {
                            palette.op_unfocused
                        };
                        let base = mix_argb(rest, palette.op_hover, hover_a);
                        (mix_argb(base, palette.op_pressed, press_a), palette.text_on_op)
                    }
                };

                if !palette.dark && k.key.role() == KeyRole::Digit {
                    canvas.draw_rounded_shadow(rect, k.radius, 1.5 * s, 0.8 * s, 0x18_000000);
                }
                canvas.fill_rounded_rect(rect, k.radius, bg);
                if is_toggled {
                    canvas.stroke_rounded_rect_specular(
                        rect,
                        k.radius,
                        palette.sci_toggled_rim,
                        with_alpha(palette.sci_toggled_rim, 0.5),
                    );
                } else if !palette.dark && k.key.role() == KeyRole::Digit {
                    canvas.stroke_rounded_rect_specular(
                        rect,
                        k.radius,
                        palette.digit_border,
                        palette.digit_border,
                    );
                }
                if is_focused {
                    canvas.focus_ring(rect, k.radius, with_alpha(palette.focus_ring, 0.85), s);
                }
                match k.key {
                    SciKey::Basic(bk) => {
                        draw_basic_key_glyph(
                            canvas,
                            text,
                            bk,
                            rect,
                            s,
                            fg,
                            view.clear_is_ac,
                            dec_str,
                            view.layout.rpn_enabled,
                        );
                    }
                    SciKey::LnOrLogY if view.second_layer => {
                        let base_sz = (13.0 * s).round();
                        let sub_sz = (9.5 * s).round();
                        let base_w = text.measure_width("log", FontFace::Regular, base_sz);
                        let sub_w = text.measure_width("y", FontFace::Regular, sub_sz);
                        let start_x = rect.center_x() - (base_w + sub_w) * 0.5;
                        let baseline_y = rect.center_y() + base_sz * BASELINE_RATIO;
                        let adv = text.draw_decorated_span(
                            canvas,
                            "log",
                            start_x,
                            baseline_y,
                            FontFace::Regular,
                            base_sz,
                            fg,
                            SpanDecoration::default(),
                        );
                        let _ = text.draw_decorated_span(
                            canvas,
                            "y",
                            start_x + adv,
                            baseline_y + base_sz * 0.22,
                            FontFace::Regular,
                            sub_sz,
                            fg,
                            SpanDecoration::default(),
                        );
                    }
                    other => {
                        let lbl = other.label(view.second_layer, view.angle_unit, view.lang);
                        let sz = if lbl.chars().count() >= 5 {
                            (11.5 * s).round()
                        } else if lbl.chars().count() >= 4 {
                            (12.5 * s).round()
                        } else {
                            (14.0 * s).round()
                        };
                        text.draw_text_centered(canvas, lbl, rect, FontFace::Regular, sz, fg);
                    }
                }
            }
            return;
        }

        for k in &view.layout.keys {
            let rect = shift_rect(k.rect, ox, oy);
            if !canvas.is_visible(rect) {
                continue;
            }
            let hover_a = (view.key_hover_amount)(k.key).clamp(0.0, 1.0);
            let press_a = (view.key_press_amount)(k.key).clamp(0.0, 1.0);
            let is_pending = k.key.binary_op().is_some_and(|op| view.pending_op == Some(op));
            let is_focused = view.kb_focus == Some(CalcHit::Key(k.key));

            let (bg, fg) = match k.key.role() {
                KeyRole::Digit => {
                    let base = mix_argb(palette.digit_rest, palette.digit_hover, hover_a);
                    (mix_argb(base, palette.digit_pressed, press_a), palette.text_primary)
                }
                KeyRole::Utility => {
                    let base = mix_argb(palette.utility_rest, palette.utility_hover, hover_a);
                    (mix_argb(base, palette.utility_pressed, press_a), palette.text_primary)
                }
                KeyRole::Scientific => {
                    let base = mix_argb(palette.sci_rest, palette.sci_hover, hover_a);
                    (mix_argb(base, palette.sci_pressed, press_a), palette.text_primary)
                }
                KeyRole::Operator if is_pending && view.focused_window => {
                    (palette.op_selected_bg, palette.op_selected_fg)
                }
                KeyRole::Operator => {
                    let rest = if view.focused_window {
                        palette.op_rest
                    } else {
                        palette.op_unfocused
                    };
                    let base = mix_argb(rest, palette.op_hover, hover_a);
                    (mix_argb(base, palette.op_pressed, press_a), palette.text_on_op)
                }
            };

            if !palette.dark && k.key.role() == KeyRole::Digit {
                canvas.draw_rounded_shadow(rect, k.radius, 1.5 * s, 0.8 * s, 0x18_000000);
            }
            canvas.fill_rounded_rect(rect, k.radius, bg);
            if !palette.dark && k.key.role() == KeyRole::Digit {
                canvas.stroke_rounded_rect_specular(
                    rect,
                    k.radius,
                    palette.digit_border,
                    palette.digit_border,
                );
            }
            if is_focused {
                canvas.focus_ring(rect, k.radius, with_alpha(palette.focus_ring, 0.85), s);
            }

            // Crisp analytic SDF icons for Backspace, ±, ÷, ×, −, +, =; tabular text for digits/AC/C/%.
            draw_basic_key_glyph(
                canvas,
                text,
                k.key,
                rect,
                s,
                fg,
                view.clear_is_ac,
                dec_str,
                view.layout.rpn_enabled,
            );
        }
    }

    fn draw_sidebar(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut TextEngine,
        view: &CalcView<'_>,
        palette: CalcPalette,
        ox: f32,
        oy: f32,
    ) {
        let Some(card_local) = view.layout.sidebar_card else {
            return;
        };
        let s = view.layout.scale;
        let card = shift_rect(card_local, ox, oy);
        let radius = (SIDEBAR_RADIUS_DIP * s).round();

        // Adaptive translucent tint matching Mako's Dock / Sidebar glass (`tidal-glass` CPU).
        let veil = adaptive_veil(palette.sidebar_tint, palette.dark, view.sidebar_luma);
        self.sidebar_glass
            .panel(canvas, card, radius, s, view.glass, veil);
        canvas.stroke_rounded_rect_specular(
            card,
            radius,
            palette.sidebar_border,
            with_alpha(palette.sidebar_border, 0.4),
        );

        let Some(list_local) = view.layout.sidebar_list_rect else {
            return;
        };
        let list_rect = shift_rect(list_local, ox, oy);
        let clip = ClipRect::from_rect_f(list_rect).intersect(canvas.clip);
        if clip.is_empty() {
            return;
        }
        let mut sub = canvas.with_clip(clip);
        let str_tbl = calculator_strings_in(view.lang);

        if view.entries.is_empty() {
            text.draw_text_centered(
                &mut sub,
                str_tbl.history_empty,
                list_rect,
                FontFace::Regular,
                (12.5 * s).round(),
                palette.text_secondary,
            );
            return;
        }

        // Gliding hover / selection capsules (`SidebarPhysics`).
        if let Some(sy) = view.selection_pill_y
            && let Some(first) = view.layout.history_items.iter().find_map(|i| match *i {
                HistoryItemLayout::Entry { rect, .. } => Some(rect),
                _ => None,
            })
        {
            let pr = RectF::new(
                list_rect.x + 2.0 * s,
                oy + sy - first.height * 0.5,
                list_rect.width - 4.0 * s,
                first.height,
            );
            sub.fill_rounded_rect(pr, 9.0 * s, palette.sidebar_selected);
        }
        if view.hover_pill_alpha > 0.01
            && let Some(hy) = view.hover_pill_y
            && let Some(first) = view.layout.history_items.iter().find_map(|i| match *i {
                HistoryItemLayout::Entry { rect, .. } => Some(rect),
                _ => None,
            })
        {
            let pr = RectF::new(
                list_rect.x + 2.0 * s,
                oy + hy - first.height * 0.5,
                list_rect.width - 4.0 * s,
                first.height,
            );
            sub.fill_rounded_rect(pr, 9.0 * s, with_alpha(palette.sidebar_hover, view.hover_pill_alpha));
        }

        for item in &view.layout.history_items {
            match *item {
                HistoryItemLayout::Header {
                    bucket,
                    year,
                    month,
                    rect,
                    divider_before,
                } => {
                    let r = shift_rect(rect, ox, oy);
                    if divider_before {
                        let dy = (r.y - 3.0 * s).round();
                        draw_divider(&mut sub, r.x + 8.0 * s, dy, r.width - 16.0 * s, view.tokens, s);
                    }
                    let owned_label;
                    let label = match bucket {
                        HistoryBucket::Today => str_tbl.history_today,
                        HistoryBucket::Yesterday => str_tbl.history_yesterday,
                        HistoryBucket::Last7Days => str_tbl.history_last_7_days,
                        HistoryBucket::Last30Days => str_tbl.history_last_30_days,
                        HistoryBucket::MonthYear { .. } => {
                            let m = ui_strings(view.lang).months_full[(month.saturating_sub(1) as usize) % 12];
                            owned_label = format!("{m} {year}");
                            &owned_label
                        }
                    };
                    text.draw_text_in_rect(
                        &mut sub,
                        label,
                        RectF::new(r.x + 10.0 * s, r.y, r.width - 16.0 * s, r.height),
                        FontFace::Semibold,
                        (11.5 * s).round(),
                        palette.text_secondary,
                    );
                }
                HistoryItemLayout::Entry { id, rect } => {
                    let Some(entry) = view.entries.iter().find(|e| e.id == id) else {
                        continue;
                    };
                    let r = shift_rect(rect, ox, oy);
                    if !sub.is_visible(r) {
                        continue;
                    }
                    if view.selected_history == Some(id) && view.selection_pill_y.is_none() {
                        sub.fill_rounded_rect(
                            RectF::new(r.x + 2.0 * s, r.y, r.width - 4.0 * s, r.height),
                            9.0 * s,
                            palette.sidebar_selected,
                        );
                    }
                    if view.kb_focus == Some(CalcHit::HistoryRow(id)) {
                        sub.focus_ring(
                            RectF::new(r.x + 2.0 * s, r.y, r.width - 4.0 * s, r.height),
                            9.0 * s,
                            with_alpha(palette.focus_ring, 0.8),
                            s,
                        );
                    }
                    let pad_x = 10.0 * s;
                    let expr_rect = RectF::new(r.x + pad_x, r.y + 4.0 * s, r.width - pad_x * 2.0, 18.0 * s);
                    let res_rect = RectF::new(r.x + pad_x, r.y + 21.0 * s, r.width - pad_x * 2.0, 22.0 * s);
                    text.draw_text_in_rect(
                        &mut sub,
                        &entry.expr_plain,
                        expr_rect,
                        FontFace::Regular,
                        (11.5 * s).round(),
                        palette.text_secondary,
                    );
                    let compact = entry
                        .compact_result(view.lang, view.use_thousands)
                        .unwrap_or_else(|| entry.result_exact.clone());
                    text.draw_text_in_rect(
                        &mut sub,
                        &compact,
                        res_rect,
                        FontFace::Semibold,
                        (14.5 * s).round(),
                        palette.text_primary,
                    );
                }
            }
        }

        // Thin overlay scrollbar matching all Mako apps (`mako_ui::widgets::scrollbar`).
        if view.layout.history_max_scroll > 1.0 {
            draw_overlay_scrollbar(
                &mut sub,
                list_rect,
                view.history_scroll_px,
                view.layout.history_max_scroll,
                0.85,
                false,
                view.tokens,
                s,
            );
        }
    }

    fn draw_header_controls(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut TextEngine,
        view: &CalcView<'_>,
        palette: CalcPalette,
        ox: f32,
        oy: f32,
    ) {
        let s = view.layout.scale;
        let mut shifted_tl = view.layout.traffic_lights;
        shifted_tl.group_rect.x += ox;
        shifted_tl.group_rect.y += oy;
        shifted_tl.close.x += ox;
        shifted_tl.close.y += oy;
        shifted_tl.minimize.x += ox;
        shifted_tl.minimize.y += oy;
        shifted_tl.maximize.x += ox;
        shifted_tl.maximize.y += oy;

        let lights = Lights {
            state: *view.chrome,
            anim: ChromeAnimSnapshot::from_state(view.chrome),
        };
        draw_traffic_lights(canvas, &shifted_tl, &lights, view.tokens, &mut self.chrome_cache);

        let draw_btn = |canvas: &mut Canvas<'_>,
                        text: &mut TextEngine,
                        rect: RectF,
                        hit: CalcHit,
                        disabled: bool,
                        icon: fn(&mut Canvas<'_>, f32, f32, f32, u32)| {
            let r = shift_rect(rect, ox, oy);
            draw_button(
                canvas,
                text,
                r,
                "",
                ButtonVariant::Secondary,
                ButtonLook {
                    hovered: view.hovered == Some(hit),
                    pressed: view.pressed == Some(hit),
                    focused: view.kb_focus == Some(hit),
                    disabled,
                },
                view.glass,
                view.tokens,
                s,
            );
            let fg = if disabled {
                palette.text_disabled
            } else {
                palette.text_primary
            };
            icon(canvas, r.center_x(), r.center_y(), s, fg);
        };

        draw_btn(
            canvas,
            text,
            view.layout.sidebar_btn,
            CalcHit::SidebarToggle,
            view.modal_open,
            draw_sidebar_icon,
        );
        if let Some(trash_rect) = view.layout.trash_btn {
            draw_btn(
                canvas,
                text,
                trash_rect,
                CalcHit::Trash,
                view.entries.is_empty() || view.modal_open,
                draw_trash_icon,
            );
        }
        if let Some(ov_rect) = view.layout.overflow_btn {
            draw_btn(
                canvas,
                text,
                ov_rect,
                CalcHit::Overflow,
                view.modal_open,
                draw_overflow_icon,
            );
        }
        draw_btn(
            canvas,
            text,
            view.layout.mode_btn,
            CalcHit::ModeButton,
            view.modal_open,
            draw_mode_icon,
        );
    }
}

fn measure_display_spans(
    text: &mut TextEngine,
    state: &DisplayState,
    size_px: f32,
    error_text: Option<&str>,
) -> f32 {
    if let Some(err) = error_text {
        return text.measure_width(err, FontFace::Regular, size_px);
    }
    state
        .primary_spans
        .iter()
        .map(|span| {
            let sz = if span.superscript {
                (size_px * 0.58).round().max(10.0)
            } else {
                size_px
            };
            text.measure_width(&span.text, FontFace::Regular, sz)
        })
        .sum()
}

#[inline]
fn shift_rect(r: RectF, ox: f32, oy: f32) -> RectF {
    RectF::new(r.x + ox, r.y + oy, r.width, r.height)
}

#[inline]
fn straight_to_premul(argb: u32) -> u32 {
    let a = (argb >> 24) & 0xFF;
    let r = ((argb >> 16) & 0xFF) * a / 255;
    let g = ((argb >> 8) & 0xFF) * a / 255;
    let b = (argb & 0xFF) * a / 255;
    (a << 24) | (r << 16) | (g << 8) | b
}

#[inline]
fn scale_premul(px: u32, factor: f32) -> u32 {
    let f = (factor.clamp(0.0, 1.0) * 255.0).round() as u32;
    let a = ((px >> 24) & 0xFF) * f / 255;
    let r = ((px >> 16) & 0xFF) * f / 255;
    let g = ((px >> 8) & 0xFF) * f / 255;
    let b = (px & 0xFF) * f / 255;
    (a << 24) | (r << 16) | (g << 8) | b
}

#[inline]
fn premul_black(alpha: f32) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    a << 24
}

#[inline]
fn over_premul(src: u32, dst: u32) -> u32 {
    let inv_a = 255 - ((src >> 24) & 0xFF);
    let a = ((src >> 24) & 0xFF) + ((dst >> 24) & 0xFF) * inv_a / 255;
    let r = ((src >> 16) & 0xFF) + ((dst >> 16) & 0xFF) * inv_a / 255;
    let g = ((src >> 8) & 0xFF) + ((dst >> 8) & 0xFF) * inv_a / 255;
    let b = (src & 0xFF) + (dst & 0xFF) * inv_a / 255;
    (a.min(255) << 24) | (r.min(255) << 16) | (g.min(255) << 8) | b.min(255)
}

#[allow(clippy::too_many_arguments)]
fn draw_basic_key_glyph(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    key: BasicKey,
    rect: RectF,
    s: f32,
    fg: u32,
    clear_is_ac: bool,
    dec_str: &str,
    rpn_enabled: bool,
) {
    let cx = rect.center_x();
    let cy = rect.center_y();
    match key {
        BasicKey::Backspace => draw_backspace_icon(canvas, cx, cy, s, fg),
        BasicKey::Negate => draw_plus_minus_icon(canvas, cx, cy, s, fg),
        BasicKey::Divide => draw_divide_icon(canvas, cx, cy, s, fg),
        BasicKey::Multiply => draw_multiply_icon(canvas, cx, cy, s, fg),
        BasicKey::Subtract => draw_minus_icon(canvas, cx, cy, s, fg),
        BasicKey::Add => draw_plus_icon(canvas, cx, cy, s, fg),
        BasicKey::Equals if rpn_enabled => {
            text.draw_text_centered(
                canvas,
                "Enter",
                rect,
                FontFace::Semibold,
                (11.5 * s).round(),
                fg,
            );
        }
        BasicKey::Equals => draw_equals_icon(canvas, cx, cy, s, fg),
        BasicKey::Clear => {
            let label = if clear_is_ac { "AC" } else { "C" };
            text.draw_text_centered(canvas, label, rect, FontFace::Regular, (18.0 * s).round(), fg);
        }
        BasicKey::Percent => {
            text.draw_text_centered(canvas, "%", rect, FontFace::Regular, (19.0 * s).round(), fg);
        }
        BasicKey::Decimal => {
            text.draw_text_centered(canvas, dec_str, rect, FontFace::Regular, (24.0 * s).round(), fg);
        }
        BasicKey::Digit(d) => {
            let buf = [b'0' + d];
            let digit_str = std::str::from_utf8(&buf).unwrap_or("0");
            text.draw_text_centered(canvas, digit_str, rect, FontFace::Regular, (22.0 * s).round(), fg);
        }
    }
}

fn seg_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = bax * bax + bay * bay;
    let h = if denom > 1e-6 {
        ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}

fn draw_plus_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let half = 6.5 * s;
    let t = (1.0 * s).max(0.9);
    let b = RectF::new(cx - half - 2.0, cy - half - 2.0, (half + 2.0) * 2.0, (half + 2.0) * 2.0);
    c.fill_sdf(b, color, |x, y| {
        seg_dist(x, y, cx - half, cy, cx + half, cy)
            .min(seg_dist(x, y, cx, cy - half, cx, cy + half))
            - t
    });
}

fn draw_minus_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let half = 6.5 * s;
    let t = (1.0 * s).max(0.9);
    let b = RectF::new(cx - half - 2.0, cy - t - 2.0, (half + 2.0) * 2.0, (t + 2.0) * 2.0);
    c.fill_sdf(b, color, |x, y| seg_dist(x, y, cx - half, cy, cx + half, cy) - t);
}

fn draw_multiply_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let half = 5.0 * s;
    let t = (1.0 * s).max(0.9);
    let b = RectF::new(cx - half - 2.0, cy - half - 2.0, (half + 2.0) * 2.0, (half + 2.0) * 2.0);
    c.fill_sdf(b, color, |x, y| {
        seg_dist(x, y, cx - half, cy - half, cx + half, cy + half)
            .min(seg_dist(x, y, cx + half, cy - half, cx - half, cy + half))
            - t
    });
}

fn draw_divide_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let half = 6.5 * s;
    let t = (1.0 * s).max(0.9);
    let dot_off = 4.6 * s;
    let dot_r = 1.45 * s;
    let b = RectF::new(cx - half - 2.0, cy - dot_off - dot_r - 2.0, (half + 2.0) * 2.0, (dot_off + dot_r + 2.0) * 2.0);
    c.fill_sdf(b, color, |x, y| {
        let bar = seg_dist(x, y, cx - half, cy, cx + half, cy) - t;
        let top = ((x - cx).powi(2) + (y - (cy - dot_off)).powi(2)).sqrt() - dot_r;
        let bot = ((x - cx).powi(2) + (y - (cy + dot_off)).powi(2)).sqrt() - dot_r;
        bar.min(top).min(bot)
    });
}

fn draw_equals_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let half = 6.2 * s;
    let gap = 2.8 * s;
    let t = (1.0 * s).max(0.9);
    let b = RectF::new(cx - half - 2.0, cy - gap - t - 2.0, (half + 2.0) * 2.0, (gap + t + 2.0) * 2.0);
    c.fill_sdf(b, color, |x, y| {
        seg_dist(x, y, cx - half, cy - gap, cx + half, cy - gap)
            .min(seg_dist(x, y, cx - half, cy + gap, cx + half, cy + gap))
            - t
    });
}

fn draw_plus_minus_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let t = (0.85 * s).max(0.75);
    let b = RectF::new(cx - 8.5 * s, cy - 8.5 * s, 17.0 * s, 17.0 * s);
    c.fill_sdf(b, color, |x, y| {
        let slash = seg_dist(x, y, cx - 4.6 * s, cy + 5.2 * s, cx + 4.6 * s, cy - 5.2 * s);
        let p_h = seg_dist(x, y, cx - 6.8 * s, cy - 3.6 * s, cx - 1.8 * s, cy - 3.6 * s);
        let p_v = seg_dist(x, y, cx - 4.3 * s, cy - 6.1 * s, cx - 4.3 * s, cy - 1.1 * s);
        let minus = seg_dist(x, y, cx + 1.8 * s, cy + 3.6 * s, cx + 6.8 * s, cy + 3.6 * s);
        slash.min(p_h).min(p_v).min(minus) - t
    });
}

fn draw_backspace_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let t = (0.85 * s).max(0.75);
    let b = RectF::new(cx - 11.0 * s, cy - 8.5 * s, 22.0 * s, 17.0 * s);
    c.fill_sdf(b, color, |x, y| {
        let tip_x = cx - 8.2 * s;
        let l_x = cx - 3.5 * s;
        let r_x = cx + 8.0 * s;
        let top = cy - 5.8 * s;
        let bot = cy + 5.8 * s;
        let outline = seg_dist(x, y, tip_x, cy, l_x, top)
            .min(seg_dist(x, y, l_x, top, r_x, top))
            .min(seg_dist(x, y, r_x, top, r_x, bot))
            .min(seg_dist(x, y, r_x, bot, l_x, bot))
            .min(seg_dist(x, y, l_x, bot, tip_x, cy));
        let x1 = seg_dist(x, y, cx - 0.5 * s, cy - 2.3 * s, cx + 4.3 * s, cy + 2.3 * s);
        let x2 = seg_dist(x, y, cx + 4.3 * s, cy - 2.3 * s, cx - 0.5 * s, cy + 2.3 * s);
        outline.min(x1).min(x2) - t
    });
}

fn draw_sidebar_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let t = (0.7 * s).max(0.65);
    let r = RectF::new(cx - 6.8 * s, cy - 5.2 * s, 13.6 * s, 10.4 * s);
    let b = RectF::new(cx - 9.0 * s, cy - 7.5 * s, 18.0 * s, 15.0 * s);
    c.fill_sdf(b, color, |x, y| {
        let frame = rounded_rect_sdf(x, y, r, 2.0 * s).0.abs();
        let split = seg_dist(x, y, cx - 2.0 * s, r.y + 0.8 * s, cx - 2.0 * s, r.bottom() - 0.8 * s);
        frame.min(split) - t
    });
}

fn draw_trash_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let t = (0.7 * s).max(0.65);
    let b = RectF::new(cx - 8.5 * s, cy - 9.0 * s, 17.0 * s, 18.0 * s);
    c.fill_sdf(b, color, |x, y| {
        let lid = seg_dist(x, y, cx - 5.5 * s, cy - 4.0 * s, cx + 5.5 * s, cy - 4.0 * s);
        let handle = seg_dist(x, y, cx - 2.2 * s, cy - 6.0 * s, cx + 2.2 * s, cy - 6.0 * s);
        let left = seg_dist(x, y, cx - 4.2 * s, cy - 4.0 * s, cx - 3.6 * s, cy + 5.8 * s);
        let right = seg_dist(x, y, cx + 4.2 * s, cy - 4.0 * s, cx + 3.6 * s, cy + 5.8 * s);
        let bot = seg_dist(x, y, cx - 3.6 * s, cy + 5.8 * s, cx + 3.6 * s, cy + 5.8 * s);
        let rib = seg_dist(x, y, cx, cy - 1.5 * s, cx, cy + 4.0 * s);
        lid.min(handle).min(left).min(right).min(bot).min(rib) - t
    });
}

fn draw_mode_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let t = (0.7 * s).max(0.65);
    let body = RectF::new(cx - 4.8 * s, cy - 6.4 * s, 9.6 * s, 12.8 * s);
    let b = RectF::new(cx - 8.0 * s, cy - 9.0 * s, 16.0 * s, 18.0 * s);
    c.fill_sdf(b, color, |x, y| {
        let frame = rounded_rect_sdf(x, y, body, 1.8 * s).0.abs() - t;
        let screen = seg_dist(x, y, cx - 2.6 * s, cy - 3.4 * s, cx + 2.6 * s, cy - 3.4 * s) - t;
        let mut dots = f32::MAX;
        for row in [0.0f32, 2.8] {
            for col in [-2.2f32, 0.0, 2.2] {
                let d = ((x - (cx + col * s)).powi(2) + (y - (cy + row * s)).powi(2)).sqrt()
                    - 0.72 * s;
                dots = dots.min(d);
            }
        }
        frame.min(screen).min(dots)
    });
}

fn draw_swap_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let t = (0.68 * s).max(0.62);
    let b = RectF::new(cx - 8.0 * s, cy - 7.0 * s, 16.0 * s, 14.0 * s);
    c.fill_sdf(b, color, |x, y| {
        let lx = cx - 3.0 * s;
        let rx = cx + 3.0 * s;
        let top = cy - 4.0 * s;
        let bot = cy + 4.0 * s;
        let up_shaft = seg_dist(x, y, lx, bot, lx, top);
        let up_l = seg_dist(x, y, lx, top, lx - 2.1 * s, top + 2.2 * s);
        let up_r = seg_dist(x, y, lx, top, lx + 2.1 * s, top + 2.2 * s);
        let dn_shaft = seg_dist(x, y, rx, top, rx, bot);
        let dn_l = seg_dist(x, y, rx, bot, rx - 2.1 * s, bot - 2.2 * s);
        let dn_r = seg_dist(x, y, rx, bot, rx + 2.1 * s, bot - 2.2 * s);
        up_shaft.min(up_l).min(up_r).min(dn_shaft).min(dn_l).min(dn_r) - t
    });
}

fn draw_overflow_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, s: f32, color: u32) {
    let t = (0.75 * s).max(0.7);
    let b = RectF::new(cx - 8.0 * s, cy - 7.0 * s, 16.0 * s, 14.0 * s);
    c.fill_sdf(b, color, |x, y| {
        let c1 = seg_dist(x, y, cx - 4.0 * s, cy - 3.2 * s, cx - 0.8 * s, cy)
            .min(seg_dist(x, y, cx - 0.8 * s, cy, cx - 4.0 * s, cy + 3.2 * s));
        let c2 = seg_dist(x, y, cx + 0.8 * s, cy - 3.2 * s, cx + 4.0 * s, cy)
            .min(seg_dist(x, y, cx + 4.0 * s, cy, cx + 0.8 * s, cy + 3.2 * s));
        c1.min(c2) - t
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_hover_and_pressed_always_differ_from_rest_and_body() {
        for dark in [true, false] {
            let p = CalcPalette::for_theme(dark, 0xFF_0A84FF);
            assert_ne!(p.digit_rest, p.body);
            assert_ne!(p.digit_hover, p.digit_rest);
            assert_ne!(p.digit_hover, p.body);
            assert_ne!(p.digit_pressed, p.digit_hover);
            assert_ne!(p.utility_hover, p.utility_rest);
            assert_ne!(p.utility_pressed, p.utility_hover);
            assert_ne!(p.op_hover, p.op_rest);
            assert_ne!(p.op_pressed, p.op_hover);
            assert_ne!(p.op_unfocused, p.op_rest);
        }
    }
}
