//! "Sonari Can't Open the Page", as Safari says it: when a whole page fails to load, Sonari's own
//! page stands over the engine's, until another page comes in its place. So it does for two of the
//! engine's warnings: a site without a secure connection, and one whose certificate is wrong. The
//! rest of its warnings (a dangerous site, a computer with the wrong date) keep the engine's page.

use mako_ui::canvas::Canvas;
use mako_ui::color::with_alpha;
use mako_ui::geom::RectF;
use mako_ui::text::{FontFace, TextEngine};
use mako_ui::tokens::{ThemeTokens, Typography};
use mako_ui::widgets::button::{ButtonLook, ButtonVariant, draw_button};
use serde_json::Value;
use shell_core::SonariStrings;
use shell_core::i18n::fill;
use shell_core::sonari::links::file_named;
use shell_core::sonari::settings::site_key;
use shell_ui::WebIcon;
use tidal_glass::math::{Spring1D, SpringParams};

use super::dialog::wrap;
use super::menu_marks::PanelMarks;

/// Why a page did not load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PageError {
    /// No server by that name.
    NotFound,
    /// The server refused or dropped the connection.
    Unreachable,
    Timeout,
    Offline,
    /// A file of this computer.
    File,
    /// The server sent an error with this number, and no page of its own with it.
    Answer(u16),
    /// Whatever else the engine has no kind for: a server that refuses, one that says nothing.
    Other,
    /// It broke each time it was loaded.
    Broke,
    /// The site has no secure connection: a warning, which the person may go past.
    Insecure,
    /// Its certificate does not say it is who it should be. `passable`: the person may go past it.
    Certificate { flaw: Flaw, passable: bool },
}

/// What is wrong with a certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Flaw {
    /// Its time is over, or did not come yet.
    Dated,
    /// It is another address's.
    WrongName,
    /// Whoever gave it is not known.
    Unknown,
    Other,
}

/// The buttons of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Retry,
    /// Away from what the page warns of.
    Leave,
    /// Shows more of why, or puts it away.
    Details,
    /// On to the site, warned.
    GoOn,
}

/// What the engine's own page in a tab is, from what `FAILED_SCRIPT` finds there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stands {
    /// That of a page that did not come.
    Failure,
    /// A warning that Sonari gives in its place.
    Warning(PageError),
    /// A warning of the engine's, to be read as it is.
    Its,
}

impl Stands {
    /// None when the engine's page is there no more.
    pub(super) fn read(said: &str) -> Option<Self> {
        let said: Value = serde_json::from_str(said).ok()?;
        let Some(kind) = said.get("kind").and_then(Value::as_str) else {
            return said.as_bool().map(|failure| if failure { Self::Failure } else { Self::Its });
        };
        let is = |name: &str| said.get(name).and_then(Value::as_bool).unwrap_or(false);
        Some(match kind {
            "HTTPS_ONLY" => Self::Warning(PageError::Insecure),
            "SSL" if !is("clock") => {
                let flaw = match said.get("code").and_then(Value::as_str).unwrap_or_default() {
                    "net::ERR_CERT_DATE_INVALID" => Flaw::Dated,
                    "net::ERR_CERT_COMMON_NAME_INVALID" => Flaw::WrongName,
                    "net::ERR_CERT_AUTHORITY_INVALID" => Flaw::Unknown,
                    _ => Flaw::Other,
                };
                Self::Warning(PageError::Certificate { flaw, passable: is("passable") })
            }
            _ => Self::Its,
        })
    }
}

/// How the details of a warning come out: at once, and without a bounce.
const UNFOLD: SpringParams = SpringParams { stiffness: 420.0, damping: 41.0 };

/// A page that did not load, for as long as no other came in its place.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Failed {
    /// Why. Until the engine says it, only Sonari's background covers what the engine puts up.
    pub why: Option<PageError>,
    /// What did not load: its server, or the file.
    pub what: String,
    /// Whether the engine said why of the last load: it puts up its page first.
    pub told: bool,
    /// How much of a warning's details shows, 0 to 1.
    pub more: Spring1D,
    /// The button the keyboard went to, once it did.
    pub ring: Option<Press>,
}

impl Failed {
    pub(super) fn of(url: &str, why: Option<PageError>) -> Self {
        let what = site_key(url).or_else(|| file_named(url)).unwrap_or_else(|| url.to_string());
        Self { why, what, told: why.is_some(), more: Spring1D::new(0.0), ring: None }
    }

    /// Whether a warning's details are to be seen.
    pub(super) fn is_open(&self) -> bool {
        self.more.target > 0.5
    }

    /// Shows the details, or puts them away; `still`, at once.
    pub(super) fn unfold(&mut self, still: bool) {
        self.more.set_target(if self.is_open() { 0.0 } else { 1.0 });
        if still {
            self.more = Spring1D::new(self.more.target);
        }
        if !self.is_open() && self.ring == Some(Press::GoOn) {
            self.ring = Some(Press::Details);
        }
    }

    pub(super) fn moving(&self) -> bool {
        self.more.value != self.more.target || self.more.velocity != 0.0
    }

    pub(super) fn step(&mut self, dt: f32) {
        self.more.step(dt, UNFOLD);
    }

    /// The buttons there are, in the order the keyboard goes through them.
    fn presses(&self) -> &'static [Press] {
        match self.why {
            None => &[],
            Some(PageError::Insecure) => &[Press::GoOn, Press::Leave],
            Some(PageError::Certificate { passable: true, .. }) if self.is_open() => &[Press::Details, Press::Leave, Press::GoOn],
            Some(PageError::Certificate { .. }) => &[Press::Details, Press::Leave],
            Some(_) => &[Press::Retry],
        }
    }

    /// The button Enter presses: the one the keyboard is on, else the safe one.
    pub(super) fn chosen(&self) -> Option<Press> {
        let there = self.presses();
        self.ring.filter(|press| there.contains(press)).or_else(|| there.iter().copied().find(|press| matches!(press, Press::Leave | Press::Retry)))
    }

    /// The keyboard goes to the next button, or the one before.
    pub(super) fn turn(&mut self, back: bool) {
        let there = self.presses();
        self.ring = match self.ring.and_then(|ring| there.iter().position(|&press| press == ring)) {
            Some(n) => there.get((n + if back { there.len() - 1 } else { 1 }) % there.len()).copied(),
            None => self.chosen(),
        };
    }

    /// The engine put its page up for `url`, and says why in a moment. What stood there for the same
    /// (`before`) stays meanwhile.
    pub(super) fn coming(url: &str, before: Option<&Self>) -> Self {
        let now = Self::of(url, None);
        let why = before.filter(|before| before.what == now.what).and_then(|before| before.why);
        Self { why, ..now }
    }
}

/// How a load that ended leaves a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ended {
    /// What the engine shows is to be seen.
    Shown,
    Failed(PageError),
    /// The engine put up a page of its own, and only that page says what it is.
    Unsaid,
    /// It came to nothing (a download, a load given up for another): what was there stays.
    AsItWas,
}

impl Ended {
    /// From how the engine says it went: `ok`, or its error status and the server's answer (`http`,
    /// 0 for none). `covered`: the engine put up a page of its own to say so, not the server's.
    pub(super) fn of(ok: bool, status: i32, http: i32, url: &str, covered: bool) -> Self {
        // Certificates (1 to 5), and a sign-in.
        if ok || (matches!(status, 1..=5 | 17 | 18) && !covered) {
            return Self::Shown;
        }
        if let Some(error) = PageError::from_status(status) {
            return Self::Failed(error);
        }
        if !covered {
            return Self::AsItWas;
        }
        match u16::try_from(http) {
            Ok(answer) if answer >= 400 => Self::Failed(PageError::Answer(answer)),
            _ if file_named(url).is_some() => Self::Failed(PageError::File),
            _ => Self::Unsaid,
        }
    }
}

impl PageError {
    /// From the engine's `COREWEBVIEW2_WEB_ERROR_STATUS`. None for what only the engine's page tells
    /// (certificates), what it asks itself (a sign-in), or what there are no words for. Not an
    /// aborted or canceled load: the engine says that of any navigation it gave up for another, or
    /// for a download.
    pub(super) fn from_status(status: i32) -> Option<Self> {
        match status {
            13 => Some(Self::NotFound),
            6 | 10 | 12 | 15 => Some(Self::Unreachable),
            7 => Some(Self::Timeout),
            11 => Some(Self::Offline),
            _ => None,
        }
    }

    fn detail(self, t: &SonariStrings, host: &str) -> String {
        let text = match self {
            Self::NotFound => t.error_not_found,
            Self::Unreachable => t.error_unreachable,
            Self::Timeout => t.error_timeout,
            Self::Offline => return t.error_offline.to_string(),
            Self::File => t.error_file,
            Self::Answer(number) => return fill(t.error_answer, &[&host, &number]),
            Self::Other => t.error_other,
            Self::Broke => t.error_broke,
            Self::Insecure => t.warn_insecure,
            Self::Certificate { .. } => t.warn_private,
        };
        fill(text, &[&host])
    }

    fn title(self, t: &SonariStrings) -> &'static str {
        match self {
            Self::Insecure => t.warn_insecure_title,
            Self::Certificate { .. } => t.warn_private_title,
            _ => t.error_title,
        }
    }

    /// What a warning says once asked for its details.
    fn details(self, t: &SonariStrings) -> Option<[&'static str; 2]> {
        let Self::Certificate { flaw, passable } = self else {
            return None;
        };
        let why = match flaw {
            Flaw::Dated => t.warn_dated,
            Flaw::WrongName => t.warn_wrong_name,
            Flaw::Unknown => t.warn_unknown,
            Flaw::Other => t.warn_flawed,
        };
        Some([why, if passable { t.warn_risk } else { t.warn_no_way }])
    }

    pub(super) fn is_warning(self) -> bool {
        matches!(self, Self::Insecure | Self::Certificate { .. })
    }
}

impl Press {
    fn label(self, t: &SonariStrings, open: bool) -> &'static str {
        match self {
            Self::Retry => t.error_retry,
            Self::Leave => t.warn_leave,
            Self::Details if open => t.warn_less,
            Self::Details => t.warn_details,
            Self::GoOn => t.warn_go_on,
        }
    }
}

/// `words` in as few lines as `width` takes, as even as those can be: the last one is not left with a
/// word alone.
fn even(words: &str, width: f32, most: usize, measure: &mut dyn FnMut(&str) -> f32) -> Vec<String> {
    let mut lines = wrap(words, width, most, measure);
    if lines.len() < 2 || lines.len() == most {
        return lines;
    }
    for step in 1..=12 {
        let narrower = wrap(words, width * (1.0 - 0.035 * step as f32), most, measure);
        if narrower.len() > lines.len() {
            break;
        }
        lines = narrower;
    }
    lines
}

/// Where the page's parts are, in the window.
#[derive(Clone, Debug, Default)]
pub(super) struct ErrorGeom {
    /// The middle of a warning's mark.
    mark: Option<(f32, f32)>,
    title: Vec<(String, RectF)>,
    detail: Vec<(String, RectF)>,
    buttons: Vec<Button>,
    /// A warning's details, under the buttons, and all that comes and goes with them.
    more: Vec<(String, RectF)>,
    under: RectF,
}

#[derive(Clone, Copy, Debug)]
struct Button {
    press: Press,
    label: &'static str,
    rect: RectF,
}

impl ErrorGeom {
    pub(super) fn hit(&self, x: f32, y: f32) -> Option<Press> {
        self.buttons.iter().find(|button| button.rect.contains(x, y)).map(|button| button.press)
    }
}

const TITLE_PX: f32 = 22.0;
const BODY_PX: f32 = 14.0;
const WIDTH: f32 = 520.0;
/// A warning's mark: how much larger than in a panel, the room it takes, and what is left under it.
const MARK: f32 = 2.6;
const MARK_ROOM: f32 = 56.0;
const MARK_GAP: f32 = 10.0;
const BUTTON_H: f32 = 32.0;
const BUTTON_W: f32 = 150.0;
const BUTTON_GAP: f32 = 12.0;
/// The orange of the open padlock in the address field.
const WARNS: u32 = 0xFF_FF9F0A;

pub(super) fn geometry(text: &mut TextEngine, t: &SonariStrings, failed: &Failed, page: RectF, s: f32) -> ErrorGeom {
    let Some(why) = failed.why else {
        // While why is not known there is nothing to say.
        return ErrorGeom::default();
    };
    let width = (WIDTH * s).min(page.width - 48.0 * s).max(120.0 * s);
    let x = (page.center_x() - width * 0.5).round();
    let title_px = (TITLE_PX * s).round();
    let body_px = (BODY_PX * s).round();
    let title = wrap(why.title(t), width, 3, &mut |w| text.measure_width(w, FontFace::Semibold, title_px));
    let mut body = |words: &str| even(words, width, 12, &mut |w| text.measure_width(w, FontFace::Regular, body_px));
    let detail = body(&why.detail(t, &failed.what));
    // Those on their way out still show.
    let shows = failed.is_open() || failed.more.value > 0.0;
    let more: Vec<String> = why.details(t).filter(|_| shows).into_iter().flatten().flat_map(&mut body).collect();
    let title_h = (title_px * 1.4).round();
    let body_h = (body_px * 1.55).round();

    // The buttons are as wide as the widest needs, whatever its label turns into.
    let label_px = (Typography::CAPTION * s).round();
    let presses = failed.presses();
    let (row, under) = presses.split_at(presses.len().min(2));
    let mut wide = |press: &Press| {
        let labels = [press.label(t, false), press.label(t, true)].map(|label| text.measure_width(label, FontFace::Semibold, label_px));
        (labels[0].max(labels[1]) + 36.0 * s).round()
    };
    let button_w = row.iter().map(&mut wide).fold(BUTTON_W * s, f32::max).min(width).round();
    let under_w = under.iter().map(&mut wide).fold(BUTTON_W * s, f32::max).min(width).round();
    let (button_h, gap) = ((BUTTON_H * s).round(), (BUTTON_GAP * s).round());
    let beside = button_w * row.len() as f32 + gap * row.len().saturating_sub(1) as f32;
    let stacked = beside > width;
    let rows = if stacked { row.len() } else { 1 } as f32;
    let buttons_h = button_h * rows + gap * (rows - 1.0);

    let mark_h = if why.is_warning() { ((MARK_ROOM + MARK_GAP) * s).round() } else { 0.0 };
    let above = (8.0 * s).round();
    let before = (if why.is_warning() { 24.0 * s } else { 18.0 * s }).round();
    // The details do not count: what is above them stays where it is as they come.
    let height = mark_h + title.len() as f32 * title_h + above + detail.len() as f32 * body_h + before + buttons_h;
    let mut y = (page.y + ((page.height - height) * 0.38).max(16.0 * s)).round();
    let mut geom = ErrorGeom::default();
    if why.is_warning() {
        geom.mark = Some((page.center_x().round(), (y + MARK_ROOM * s * 0.5).round()));
        y += mark_h;
    }
    let lines = |words: Vec<String>, h: f32, y: &mut f32| -> Vec<(String, RectF)> {
        words
            .into_iter()
            .map(|line| {
                let rect = RectF::new(x, *y, width, h);
                *y += h;
                (line, rect)
            })
            .collect()
    };
    geom.title = lines(title, title_h, &mut y);
    y += above;
    geom.detail = lines(detail, body_h, &mut y);
    y += before;
    let left = (page.center_x() - beside * 0.5).round();
    for (n, &press) in row.iter().enumerate() {
        let rect = if stacked {
            // One over the other, with the safe one on top.
            let up = (row.len() - 1 - n) as f32;
            RectF::new((page.center_x() - button_w * 0.5).round(), y + up * (button_h + gap), button_w, button_h)
        } else {
            RectF::new(left + n as f32 * (button_w + gap), y, button_w, button_h)
        };
        geom.buttons.push(Button { press, label: press.label(t, failed.is_open()), rect });
    }
    y += buttons_h;
    if !more.is_empty() {
        let top = y + gap * 0.5;
        y += before;
        geom.more = lines(more, body_h, &mut y);
        for &press in under {
            y += (16.0 * s).round();
            let rect = RectF::new((page.center_x() - under_w * 0.5).round(), y, under_w, button_h);
            geom.buttons.push(Button { press, label: press.label(t, true), rect });
            y += button_h;
        }
        geom.under = RectF::new(page.x, top, page.width, (y + gap).min(page.bottom()) - top);
    }
    geom
}

/// How the page is at this moment.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Look {
    pub hovered: Option<Press>,
    pub pressed: Option<Press>,
    pub ring: Option<Press>,
    /// How much of the details shows, 0 to 1.
    pub more: f32,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut TextEngine,
    marks: &mut PanelMarks,
    geom: &ErrorGeom,
    page: RectF,
    look: Look,
    palette: &ThemeTokens,
    glass: shell_core::GlassProfile,
    s: f32,
) {
    let ground = palette.background | 0xFF00_0000;
    canvas.fill_rect(page, ground);
    // Why is not known yet.
    if geom.title.is_empty() {
        return;
    }
    if let Some(at) = geom.mark {
        marks.draw(canvas, WebIcon::Unlock, at, WARNS, s * MARK);
    }
    let title_px = (TITLE_PX * s).round();
    let body_px = (BODY_PX * s).round();
    for (line, rect) in &geom.title {
        text.draw_text_centered(canvas, line, *rect, FontFace::Semibold, title_px, palette.primary);
    }
    let quiet = with_alpha(palette.primary, 0.6);
    for (line, rect) in geom.detail.iter().chain(&geom.more) {
        text.draw_text_centered(canvas, line, *rect, FontFace::Regular, body_px, quiet);
    }
    for button in &geom.buttons {
        let on = |press: Option<Press>| press == Some(button.press);
        let state = ButtonLook { hovered: on(look.hovered), pressed: on(look.pressed) && on(look.hovered), focused: on(look.ring), disabled: false };
        // What is safe stands out; to try again is all there is to do, and needs no colour.
        let variant = if button.press == Press::Leave { ButtonVariant::Primary } else { ButtonVariant::Secondary };
        draw_button(canvas, text, button.rect, button.label, variant, state, glass, palette, s);
    }
    // The details come out of the page's own background.
    if !geom.more.is_empty() && look.more < 1.0 {
        canvas.fill_rect(geom.under, with_alpha(ground, 1.0 - look.more.max(0.0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_tells_a_network_failure_and_its_page_the_rest() {
        assert_eq!(PageError::from_status(13), Some(PageError::NotFound));
        assert_eq!(PageError::from_status(12), Some(PageError::Unreachable));
        assert_eq!(PageError::from_status(7), Some(PageError::Timeout));
        assert_eq!(PageError::from_status(11), Some(PageError::Offline));
        for certificate in 1..=5 {
            assert_eq!(PageError::from_status(certificate), None);
        }
        assert_eq!(PageError::from_status(14), None, "a canceled load is not an error page");
        assert_eq!(PageError::from_status(9), None, "nor an aborted one, as a redirect leaves");
    }

    #[test]
    fn no_failure_leaves_the_engines_page_in_sight_unasked() {
        let site = "https://a.com/x";
        let file = "file:///C:/Users/Ana/nada.html";
        let ended = |status, http, url| Ended::of(false, status, http, url, true);
        // Refused, or nothing said: of no kind the engine names.
        assert_eq!(ended(0, 0, site), Ended::Unsaid);
        assert_eq!(ended(8, 0, site), Ended::Unsaid);
        assert_eq!(ended(0, 0, file), Ended::Failed(PageError::File));
        assert_eq!(ended(0, 500, site), Ended::Failed(PageError::Answer(500)));
        assert_eq!(ended(13, 0, site), Ended::Failed(PageError::NotFound));
        assert_eq!(ended(17, 401, site), Ended::Failed(PageError::Answer(401)));
        // Given up once the engine had its page up: that one is not to show either.
        assert_eq!(ended(9, 0, site), Ended::Unsaid);
        for certificate in 1..=5 {
            assert_eq!(ended(certificate, 0, site), Ended::Unsaid);
            assert_eq!(Ended::of(false, certificate, 0, site, false), Ended::Shown);
        }
        // A page the site itself sent with its error is the site's.
        assert_eq!(Ended::of(false, 0, 404, site, false), Ended::AsItWas);
        assert_eq!(Ended::of(false, 17, 401, site, false), Ended::Shown);
        assert_eq!(Ended::of(false, 9, 0, site, false), Ended::AsItWas, "a download leaves what was there");
        assert_eq!(Ended::of(true, 0, 200, site, true), Ended::Shown);
    }

    #[test]
    fn what_did_not_load_is_named_as_a_person_would() {
        let named = |url: &str| Failed::of(url, None).what;
        assert_eq!(named("https://www.a.com/b?c"), "a.com");
        assert_eq!(named("file:///C:/Meus%20arquivos/nada.html"), r"C:\Meus arquivos\nada.html");
        assert_eq!(named("data:text/html,a"), "data:text/html,a");
    }

    #[test]
    fn trying_again_keeps_what_was_said_until_there_is_something_new() {
        let said = Failed::of("https://a.com/", Some(PageError::Offline));
        assert!(said.told);
        let again = Failed::coming("https://a.com/other", Some(&said));
        assert_eq!((again.why, again.told), (Some(PageError::Offline), false));
        let elsewhere = Failed::coming("https://b.com/", Some(&said));
        assert_eq!((elsewhere.why, elsewhere.what.as_str(), elsewhere.told), (None, "b.com", false));
        assert_eq!(Failed::coming("https://a.com/", None), Failed::of("https://a.com/", None));
    }

    const HTTP: PageError = PageError::Insecure;

    fn certificate(passable: bool) -> PageError {
        PageError::Certificate { flaw: Flaw::Unknown, passable }
    }

    #[test]
    fn the_engines_page_says_what_it_is() {
        assert_eq!(Stands::read("null"), None, "another page is there by now");
        assert_eq!(Stands::read(""), None);
        assert_eq!(Stands::read("true"), Some(Stands::Failure));
        assert_eq!(Stands::read("false"), Some(Stands::Its));
        assert_eq!(Stands::read(r#"{"kind":"HTTPS_ONLY","passable":false}"#), Some(Stands::Warning(HTTP)));
        let ssl = |code: &str, passable: bool| Stands::read(&format!(r#"{{"kind":"SSL","code":"net::{code}","passable":{passable},"clock":false}}"#));
        let warns = |flaw, passable| Some(Stands::Warning(PageError::Certificate { flaw, passable }));
        assert_eq!(ssl("ERR_CERT_AUTHORITY_INVALID", true), warns(Flaw::Unknown, true));
        assert_eq!(ssl("ERR_CERT_COMMON_NAME_INVALID", true), warns(Flaw::WrongName, true));
        assert_eq!(ssl("ERR_CERT_DATE_INVALID", false), warns(Flaw::Dated, false));
        assert_eq!(ssl("ERR_CERT_REVOKED", false), warns(Flaw::Other, false));
        // Not said to be passable: it is not.
        assert_eq!(Stands::read(r#"{"kind":"SSL"}"#), warns(Flaw::Other, false));
        // A dangerous site, and a computer with the wrong date, are the engine's to tell.
        assert_eq!(Stands::read(r#"{"kind":"SAFEBROWSING","passable":true}"#), Some(Stands::Its));
        assert_eq!(Stands::read(r#"{"kind":"SSL","clock":true,"passable":true}"#), Some(Stands::Its));
    }

    #[test]
    fn enter_never_goes_past_a_warning_by_itself() {
        for why in [HTTP, certificate(true), certificate(false)] {
            let mut failed = Failed::of("https://a.com/", Some(why));
            assert_eq!(failed.chosen(), Some(Press::Leave), "{why:?}");
            failed.unfold(true);
            assert_eq!(failed.chosen(), Some(Press::Leave), "{why:?} with its details");
        }
        assert_eq!(Failed::of("https://a.com/", Some(PageError::Timeout)).chosen(), Some(Press::Retry));
        assert_eq!(Failed::of("https://a.com/", None).chosen(), None);
    }

    #[test]
    fn the_keyboard_goes_round_the_buttons_there_are() {
        let mut failed = Failed::of("https://a.com/", Some(certificate(true)));
        let mut rings = |back: bool, times: usize| (0..times).map(|_| { failed.turn(back); failed.ring }).collect::<Vec<_>>();
        assert_eq!(rings(false, 3), [Some(Press::Leave), Some(Press::Details), Some(Press::Leave)]);
        assert_eq!(rings(true, 1), [Some(Press::Details)]);
        failed.unfold(true);
        failed.turn(true);
        assert_eq!(failed.chosen(), Some(Press::GoOn));
        // Put away, the button under them goes, and the keyboard is back on what put them away.
        failed.unfold(true);
        assert_eq!((failed.ring, failed.chosen()), (Some(Press::Details), Some(Press::Details)));
        // No way past: no button for it.
        let mut shut = Failed::of("https://a.com/", Some(certificate(false)));
        shut.unfold(true);
        assert!(!shut.presses().contains(&Press::GoOn));
    }

    #[test]
    fn a_word_is_not_left_alone_in_the_last_line() {
        let mut measure = |words: &str| words.chars().count() as f32;
        let words = "one two three four five six seven eight nine ten a";
        let plain = wrap(words, 48.0, 9, &mut measure);
        assert_eq!((plain.len(), plain[1].as_str()), (2, "a"));
        let lines = even(words, 48.0, 9, &mut measure);
        assert_eq!((lines.len(), lines.join(" ").as_str()), (2, words));
        assert!(lines[1].len() > 12, "{lines:?}");
        assert_eq!(even("one", 48.0, 9, &mut measure), ["one"]);
    }

    #[test]
    fn the_details_come_out_and_come_to_rest() {
        let mut failed = Failed::of("https://a.com/", Some(certificate(true)));
        failed.unfold(false);
        assert!(failed.moving() && failed.is_open());
        let steps = (0..2000).find(|_| { failed.step(1.0 / 120.0); !failed.moving() }).expect("it settles");
        assert!(steps < 90, "{steps} frames");
        assert_eq!(failed.more.value, 1.0);
        failed.unfold(true);
        assert!(!failed.moving() && !failed.is_open());
    }

    #[test]
    fn the_buttons_fit_a_page_and_stay_where_they_are_as_the_details_come() {
        use shell_core::i18n::{Language, sonari_strings_in};
        use shell_ports::FontSourcePort;
        let mut text = TextEngine::from_system_fonts(&crate::finder_fonts::Win32FontSource.load_ui_fonts());
        for s in [1.0, 1.5, 2.0] {
            for (w, h) in [(1200.0, 700.0), (360.0, 640.0), (300.0, 420.0)] {
                let page = RectF::new(40.0 * s, 90.0 * s, w * s, h * s);
                for lang in Language::ALL {
                    let t = sonari_strings_in(lang);
                    for why in [HTTP, certificate(true), PageError::Timeout] {
                        let mut failed = Failed::of("https://loja.example/", Some(why));
                        let shut = geometry(&mut text, t, &failed, page, s);
                        for button in &shut.buttons {
                            let r = button.rect;
                            assert!(r.x >= page.x && r.right() <= page.right() && r.bottom() <= page.bottom(), "{lang:?} {why:?} {w}x{h} at {s}");
                            assert_eq!(shut.hit(r.center_x(), r.center_y()), Some(button.press));
                        }
                        assert!(shut.more.is_empty());
                        failed.unfold(true);
                        let open = geometry(&mut text, t, &failed, page, s);
                        let same = shut.buttons.iter().zip(&open.buttons).all(|(a, b)| a.press == b.press && a.rect == b.rect);
                        assert!(same && open.buttons.len() >= shut.buttons.len(), "{lang:?} {why:?}");
                    }
                }
            }
        }
    }
}
