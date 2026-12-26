//! What asks before a file from the internet opens (`crate::from_internet`), laid out as macOS'
//! alert: a house (`house`), what the file is, and the answers under it.

use super::*;

/// What is asked of a file, in the words it is shown in.
pub(crate) struct DownloadQuestion {
    pub title: String,
    pub text: String,
    /// What `?` shows in place of `text`: what it is, how large and where, a line each.
    pub details: Vec<String>,
    pub cancel: String,
    pub open: String,
    /// Nobody vouches for who made it: it is warned about, and not opening it is what stands out.
    pub unknown: bool,
}

/// How long the button that opens takes no answer for, or the end of a double click would be one.
const SETTLES_IN: Duration = Duration::from_millis(350);

const WIDTH: f32 = 288.0;
const RADIUS: f32 = 34.0;
const ICON: (f32, f32) = (22.0, 24.0);
const HELP: UiRect = UiRect::new(247.0, 12.0, 28.0, 28.0);
/// Where the words start and end, from the sides, and the top of the first line.
const INSET: f32 = 22.0;
const WORDS_TOP: f32 = 100.0;
const TITLE_LINE: f32 = 16.0;
const TITLE_GAP: f32 = 9.0;
const BUTTONS_GAP: f32 = 19.0;
const MARGIN: f32 = 16.0;
const BUTTON: f32 = 28.0;
/// Between two buttons side by side, and one over the other.
const BESIDE: f32 = 8.0;
const STACKED: f32 = 6.0;
const DETAIL_LINE: f32 = 14.0;
/// How far its shadow reaches: to the left, above, to the right and below.
const CAST: [f32; 4] = [28.0, 24.0, 28.0, 38.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Cancel,
    Open,
    Help,
}

/// In the order Tab goes through them.
const PARTS: [Part; 3] = [Part::Cancel, Part::Open, Part::Help];

pub(super) struct DownloadedPanel {
    pub(super) question: DownloadQuestion,
    scale: f32,
    title: Vec<String>,
    text: Vec<String>,
    details: Vec<String>,
    /// The house, and how many pixels each side of it has.
    picture: (Vec<u32>, usize),
    pub(super) detailed: bool,
    /// Where the keyboard is. Nowhere until it is used: Enter does not open then either.
    pub(super) focus: Option<Part>,
    pressed: Option<Part>,
    pub(super) shown: Option<Instant>,
    pub(super) opened: bool,
    /// Opens the file. As the button is let go, with the panel still in front: what is opened may
    /// come to the front only for that.
    opens: Option<Box<dyn FnOnce()>>,
}

impl DownloadedPanel {
    pub(super) fn new(question: DownloadQuestion, scale: f32, opens: Box<dyn FnOnce()>) -> Self {
        let fonts = PanelFonts::new(scale);
        let lines = |text: &str, role: FontRole, most: usize| {
            let mut measure = |line: &str| ui_text::measure(line, fonts.style(role));
            super::dialogs::wrap(text, (WIDTH - INSET * 2.0) * scale, most, &mut measure)
        };
        let title = lines(&question.title, FontRole::Strong, 4);
        let text = lines(&question.text, text_role(question.unknown), 6);
        let details = question.details.iter().flat_map(|line| lines(line, FontRole::Small, 2)).collect();
        Self {
            picture: house::picture(scale, question.unknown),
            question,
            scale,
            title,
            text,
            details,
            detailed: false,
            focus: None,
            pressed: None,
            shown: None,
            opened: false,
            opens: Some(opens),
        }
    }

    fn text_line(&self) -> f32 {
        if self.question.unknown { TITLE_LINE } else { DETAIL_LINE }
    }

    /// Where the buttons start: under the words, or under what `?` shows, whichever is taller.
    fn buttons_top(&self) -> f32 {
        let text = self.text.len() as f32 * self.text_line();
        let details = self.details.len() as f32 * DETAIL_LINE;
        WORDS_TOP + self.title.len() as f32 * TITLE_LINE + TITLE_GAP + text.max(details) + BUTTONS_GAP
    }

    /// Where `part` is, in DIPs.
    pub(super) fn rect_of(&self, part: Part) -> UiRect {
        let (top, wide) = (self.buttons_top(), WIDTH - MARGIN * 2.0);
        let half = (wide - BESIDE) / 2.0;
        match (part, self.question.unknown) {
            (Part::Help, _) => HELP,
            (Part::Cancel, true) => UiRect::new(MARGIN, top, wide, BUTTON),
            (Part::Open, true) => UiRect::new(MARGIN, top + BUTTON + STACKED, wide, BUTTON),
            (Part::Cancel, false) => UiRect::new(MARGIN, top, half, BUTTON),
            (Part::Open, false) => UiRect::new(MARGIN + half + BESIDE, top, half, BUTTON),
        }
    }

    fn part_at(&self, lx: f32, ly: f32) -> Option<Part> {
        let (x, y) = (lx / self.scale, ly / self.scale);
        PARTS.into_iter().find(|&part| self.rect_of(part).contains(x, y))
    }

    fn answer(&mut self, part: Part) -> PanelAction {
        match part {
            Part::Help => {
                self.detailed = !self.detailed;
                PanelAction::Redraw
            }
            Part::Cancel => PanelAction::Close(PanelOutcome::Closed),
            Part::Open if self.shown.is_none_or(|at| at.elapsed() < SETTLES_IN) => PanelAction::Redraw,
            Part::Open => {
                self.opened = true;
                if let Some(opens) = self.opens.take() {
                    opens();
                }
                PanelAction::Close(PanelOutcome::Closed)
            }
        }
    }

    fn draw_button(&self, c: &mut PanelCanvas<'_>, part: Part, hover_pt: Option<(f32, f32)>) {
        let rect = scaled(self.rect_of(part), c.scale);
        let radius = rect.h / 2.0;
        let (hovered, pressed) = (c.over(hover_pt, rect), self.pressed == Some(part));
        let main = self.question.unknown && part == Part::Cancel;
        let hovered = hovered || (part == Part::Help && self.detailed);
        // As the buttons of Mako's other alerts (`ConfirmPanel`).
        let (rgb, alpha) = match (main, pressed, hovered) {
            (true, true, _) => (c.accent_rgb(), 0.74),
            (true, false, true) => (c.accent_rgb(), 0.98),
            (true, false, false) => (c.accent_rgb(), 0.90),
            (false, true, _) => (c.hover_rgb(), 0.22),
            (false, false, true) => (c.hover_rgb(), 0.14),
            (false, false, false) => (c.hover_rgb(), 0.075),
        };
        c.fill_rounded_rect(rect, radius, rgb, alpha);
        let (label, role) = match part {
            Part::Cancel => (self.question.cancel.as_str(), FontRole::Regular),
            Part::Open => (self.question.open.as_str(), FontRole::Regular),
            Part::Help => ("?", FontRole::Help),
        };
        let rgb = if main { (255, 255, 255) } else { c.text_rgb() };
        c.draw_text(label, rect, role, TextAlign::Center, rgb, 0.96);
        if self.focus == Some(part) {
            c.draw_focus_ring(rect, radius);
        }
    }
}

/// The words under a warning are as large as the title; those that only tell are smaller.
fn text_role(unknown: bool) -> FontRole {
    if unknown { FontRole::Regular } else { FontRole::Small }
}

fn scaled(rect: UiRect, scale: f32) -> UiRect {
    UiRect::new(rect.x * scale, rect.y * scale, rect.w * scale, rect.h * scale)
}

impl GlassPanelController for DownloadedPanel {
    fn supports_scrub(&self) -> bool {
        false
    }

    fn waits_for_answer(&self) -> bool {
        true
    }

    fn is_alert(&self) -> bool {
        true
    }

    fn window_pads(&self) -> Option<[i32; 4]> {
        Some(CAST.map(|dips| (dips * self.scale).round() as i32))
    }

    fn corner_radius_dip(&self) -> f32 {
        RADIUS
    }

    fn size_dip(&self) -> (f32, f32) {
        (WIDTH, self.rect_of(Part::Open).bottom() + MARGIN)
    }

    fn on_shown(&mut self) {
        self.shown = Some(Instant::now());
    }

    fn draw(&mut self, c: &mut PanelCanvas<'_>, hover_pt: Option<(f32, f32)>) {
        let s = c.scale;
        let ((pixels, side), at) = (&self.picture, |from: f32| (from - house::AROUND) * s);
        let rect = UiRect::new(at(ICON.0), at(ICON.1), *side as f32, *side as f32);
        c.blit_premul_rect(pixels, *side, *side, rect);

        let wide = (WIDTH - INSET * 2.0) * s;
        let mut top = WORDS_TOP * s;
        for line in &self.title {
            let rect = UiRect::new(INSET * s, top, wide, TITLE_LINE * s);
            c.draw_text(line, rect, FontRole::Strong, TextAlign::Left, c.text_rgb(), 0.98);
            top += TITLE_LINE * s;
        }
        top += TITLE_GAP * s;
        let (lines, role, height) = if self.detailed {
            (&self.details, FontRole::Small, DETAIL_LINE)
        } else {
            (&self.text, text_role(self.question.unknown), self.text_line())
        };
        let rgb = if matches!(role, FontRole::Small) { c.muted_rgb() } else { c.text_rgb() };
        for line in lines {
            c.draw_text(line, UiRect::new(INSET * s, top, wide, height * s), role, TextAlign::Left, rgb, 0.94);
            top += height * s;
        }
        for part in PARTS {
            self.draw_button(c, part, hover_pt);
        }
    }

    fn on_click(&mut self, lx: f32, ly: f32) -> PanelAction {
        self.pressed = self.part_at(lx, ly);
        if self.pressed.is_some() { PanelAction::Redraw } else { PanelAction::None }
    }

    fn on_release(&mut self, lx: f32, ly: f32) -> PanelAction {
        let Some(pressed) = self.pressed.take() else {
            return PanelAction::None;
        };
        if self.part_at(lx, ly) == Some(pressed) { self.answer(pressed) } else { PanelAction::Redraw }
    }

    fn on_key(&mut self, vk: u16) -> PanelAction {
        let back = vk == VK_LEFT.0 || vk == VK_UP.0 || (vk == VK_TAB.0 && current_ui_modifiers().shift);
        if back || vk == VK_TAB.0 || vk == VK_RIGHT.0 || vk == VK_DOWN.0 {
            let at = self.focus.and_then(|focus| PARTS.iter().position(|&part| part == focus));
            let next = match (at, back) {
                (None, false) => 0,
                (None, true) => PARTS.len() - 1,
                (Some(at), false) => (at + 1) % PARTS.len(),
                (Some(at), true) => (at + PARTS.len() - 1) % PARTS.len(),
            };
            self.focus = Some(PARTS[next]);
            PanelAction::Redraw
        } else if vk == VK_ESCAPE.0 {
            self.answer(Part::Cancel)
        } else if vk == VK_RETURN.0 {
            self.answer(self.focus.unwrap_or(Part::Cancel))
        } else if vk == VK_SPACE.0 {
            self.focus.map_or(PanelAction::None, |focus| self.answer(focus))
        } else {
            PanelAction::None
        }
    }
}

/// Asks whether to open a file, on a monitor, and `opens` it on a yes. Returns the answer, or `None`
/// when there was no way to ask.
pub(crate) fn ask_about_download(
    question: DownloadQuestion,
    opens: Box<dyn FnOnce()>,
    monitor_rect: ScreenRect,
    theme: &DockTheme,
    dpi_scale: f32,
    backdrop: GlassBackdropContext<'_>,
) -> Option<bool> {
    let mut panel = DownloadedPanel::new(question, dpi_scale.clamp(1.0, 2.5), opens);
    let _ = run_glass_panel(
        (monitor_rect.x, monitor_rect.y),
        AnchorPlacement::Below,
        true,
        monitor_rect,
        theme,
        dpi_scale,
        backdrop,
        &[],
        None,
        &mut panel,
        None,
    );
    panel.shown.map(|_| panel.opened)
}
