//! What the window does for words chosen in a page that are to be read in another language: finding
//! where they are and what they are in, having them translated on this computer, and the clicks and
//! keys of the card. What that is and how it is drawn is `words_card.rs`.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use mako_ui::motion::MotionPreference;
use mako_ui::widgets::text_field::Clipboard;
use serde_json::Value;
use shell_core::sonari::translate::{self as tongues, Hints, Pack};

use super::glass_layer::{Hung, Manner, Place};
use super::glide::Scrolls;
use super::translate_card::Pens;
use super::translate_packs::PackState;
use super::translate_ui::{TranslateAct, Trouble};
use super::tongue_hints;
use super::web::Words;
use super::words_card::{self, Card, Part, Stage};
use super::{Damage, SonariApp, command_for};
use crate::app_window::{MakoAppWindow, WinModifiers, vk};
use crate::mac_popover;

/// How long a page has to say where the words are.
const PATIENCE: Duration = Duration::from_millis(150);

/// And how long Windows has to say what they may be in. It was asked as the menu opened
/// ([`SonariApp::hint_words`]), and has said it long before, but where it reads its dictionaries
/// for the first time or has much to do.
const HINTS_PATIENCE: Duration = Duration::from_millis(900);

/// Words whose page is being asked where they are.
#[derive(Debug)]
pub(super) struct Sought {
    tab: u64,
    ask: u64,
    since: Instant,
    text: String,
    editable: bool,
    /// Where its page found them, once it said.
    found: Option<Value>,
    /// What Windows says they may be in, and where that comes.
    hints: Option<Hints>,
    hinted: Receiver<Hints>,
}

impl Sought {
    /// Whether the card can open, this long after it was asked for: with all that is to be known, or
    /// without what took too long.
    fn is_ready(&mut self, waited: Duration) -> bool {
        if self.hints.is_none() {
            self.hints = match self.hinted.try_recv() {
                Ok(hints) => Some(hints),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Hints::default()),
            };
        }
        (self.found.is_some() || waited >= PATIENCE) && (self.hints.is_some() || waited >= HINTS_PATIENCE)
    }
}

impl SonariApp {
    /// A menu is about to offer the translation of `text`: Windows is asked now what that may be in,
    /// and has said it by the time the line is chosen.
    pub(super) fn hint_words(&mut self, window: &MakoAppWindow, text: &str) {
        let asks = text.chars().any(char::is_alphabetic);
        self.translation.hinted = asks.then(|| (text.to_string(), self.ask_hints(window, text)));
    }

    fn ask_hints(&self, window: &MakoAppWindow, text: &str) -> Receiver<Hints> {
        let wake = window.wake_handle();
        tongue_hints::of(text, self.reads_in(), move || wake.wake())
    }

    /// The person asked for the words chosen in the page in front to be translated.
    pub(super) fn translate_words(&mut self, window: &MakoAppWindow, text: String, editable: bool) {
        let Some(tab) = self.page_in_front() else {
            return;
        };
        self.translation.asks += 1;
        let ask = self.translation.asks;
        self.web.find_chosen(tab, ask);
        self.web.wake_in(PATIENCE);
        self.web.wake_in(HINTS_PATIENCE);
        let asked = self.translation.hinted.take().filter(|(of, _)| *of == text);
        let hinted = asked.map_or_else(|| self.ask_hints(window, &text), |(_, hinted)| hinted);
        self.translation.sought = Some(Sought { tab, ask, since: Instant::now(), text, editable, found: None, hints: None, hinted });
    }

    /// Opens the card once all there is to know of the words was said: where they were clicked, when
    /// their page took too long.
    pub(super) fn waited_for_words(&mut self, window: &mut MakoAppWindow) {
        if let Some(sought) = self.translation.sought.take_if(|sought| sought.is_ready(sought.since.elapsed())) {
            self.open_words(window, sought);
        }
    }

    /// What became of the words of page `id`.
    pub(super) fn words_said(&mut self, window: &mut MakoAppWindow, id: u64, said: Words) {
        match said {
            Words::At { ask, found } => {
                if let Some(sought) = self.translation.sought.as_mut().filter(|sought| sought.tab == id && sought.ask == ask) {
                    sought.found = Some(found);
                    self.waited_for_words(window);
                }
            }
            Words::Read { ask, texts } => {
                let Some(card) = self.translation.words.as_mut().filter(|card| card.tab == id && card.ask == ask) else {
                    return;
                };
                match texts {
                    Some(texts) => card.came(texts),
                    None => card.put(Stage::Failed(Trouble::Page)),
                }
                self.list_dirty = true;
                self.read_more_words();
            }
        }
    }

    /// Opens the card, with the words being read already.
    fn open_words(&mut self, window: &mut MakoAppWindow, sought: Sought) {
        let Sought { tab, text, editable, found, hints, .. } = sought;
        let (found, hints) = (found.unwrap_or_default(), hints.unwrap_or_default());
        if self.page_in_front() != Some(tab) {
            return;
        }
        self.end_hiding(window, true);
        self.close_popovers();
        let page = self.layout.page;
        let click = self.translation.clicked;
        let mut card = Card::new(tab, &text, editable, page);
        card.click = click;
        // No more of them than is seen.
        let seen = self.field_rect(&found).map(|at| {
            let (x, y) = (at.x.max(page.x), at.y.max(page.y));
            RectF::new(x, y, at.right().min(page.right()) - x, at.bottom().min(page.bottom()) - y)
        });
        card.words = seen.filter(|at| at.width > 0.0 && at.height > 0.0).unwrap_or(RectF::new(click.0, click.1, 1.0, 1.0));
        let says = found["says"].as_str().and_then(tongues::tongue);
        // What is said of the whole page goes after what its words were found to be in.
        let of_page = self.tongue_of(tab);
        let said = if found["own"] == true { says.or(of_page) } else { of_page.or(says) };
        card.from = tongues::words_tongue(said, &text, &hints, self.reads_in());
        card.into = self.words_into(card.from);
        self.translation.words = Some(card);
        self.rest_pointer();
        self.blur_address();
        window.take_keyboard_focus();
        self.read_words();
    }

    /// What words in `from` are read in: what was chosen for them last, or what is read here.
    fn words_into(&self, from: Option<&'static str>) -> &'static str {
        let chosen = from.and_then(|from| self.translation.chosen.get(from).copied());
        chosen.unwrap_or_else(|| tongues::words_into(from, self.reads_in()))
    }

    fn words_route(&self) -> Option<Vec<&'static Pack>> {
        let card = self.translation.words.as_ref()?;
        tongues::route(card.from?, card.into)
    }

    /// Has the words read, from the first: at once, or when what that takes is here.
    fn read_words(&mut self) {
        let route = self.words_route();
        self.translation.asks += 1;
        let ask = self.translation.asks;
        let packs = self.web.packs();
        let stage = match &route {
            None => Stage::Unknown,
            Some(route) if packs.has(route) => Stage::Working,
            Some(route) => {
                // Heard of through the packs' own changes from here on.
                packs.get(route);
                Stage::Fetching(0.0)
            }
        };
        if let Some(card) = self.translation.words.as_mut() {
            card.ask = ask;
            card.begin(stage);
            self.list_dirty = true;
        }
        self.read_more_words();
    }

    /// Asks for the next of them, while there are any.
    fn read_more_words(&mut self) {
        let route = self.words_route();
        if let Some((card, route)) = self.translation.words.as_mut().zip(route)
            && card.stage == Stage::Working
        {
            let (tab, ask) = (card.tab, card.ask);
            self.web.read_chosen(tab, ask, &route, &card.next());
        }
    }

    /// The packs changed: goes on with words that waited for theirs.
    pub(super) fn words_follow_packs(&mut self) {
        if !self.translation.words.as_ref().is_some_and(|card| matches!(card.stage, Stage::Fetching(_))) {
            return;
        }
        let route = self.words_route().unwrap_or_default();
        let stage = match self.web.packs().standing(&route) {
            PackState::Ready => return self.read_words(),
            PackState::Failed => Stage::Failed(Trouble::Fetching),
            // Given up, here or in another window.
            PackState::Missing => self.words_stopped(&route),
            PackState::Waiting => Stage::Fetching(0.0),
            PackState::Coming(here) => Stage::Fetching(here),
        };
        if let Some(card) = self.translation.words.as_mut() {
            card.put(stage);
            self.list_dirty = true;
        }
    }

    fn words_stopped(&self, route: &[&'static Pack]) -> Stage {
        let packs = self.web.packs();
        Stage::Stopped(tongues::megabytes(route.iter().filter(|pack| packs.state(pack) != PackState::Ready).map(|pack| pack.packed()).sum()))
    }

    /// Whether a card of the translation is open: the page's, or that of words chosen in it.
    pub(super) fn translate_open(&self) -> bool {
        self.translation.card.is_some() || self.translation.words.is_some()
    }

    pub(super) fn close_words(&mut self) {
        self.translation.sought = None;
        if self.translation.words.take().is_some() {
            self.translation.words_geom = None;
            self.glide.stop();
            self.list_dirty = true;
        }
    }

    /// The words are elsewhere, or not seen any more: the card has nothing to hang from.
    pub(super) fn words_keep_place(&mut self) {
        let (front, page) = (self.page_in_front(), self.layout.page);
        if self.translation.words.as_ref().is_some_and(|card| card.page != page || Some(card.tab) != front) {
            self.close_words();
        }
    }

    /// Does what `act` says to the words of the card.
    pub(super) fn words_act(&mut self, act: TranslateAct) {
        let Some(card) = self.translation.words.as_mut() else {
            return;
        };
        match act {
            TranslateAct::WordsFrom(from) => {
                card.from = Some(from);
                let into = card.into;
                // What it is read in stays, where one can be turned into the other.
                if tongues::route(from, into).is_none() {
                    let into = self.words_into(Some(from));
                    if let Some(card) = self.translation.words.as_mut() {
                        card.into = into;
                    }
                }
            }
            TranslateAct::WordsInto(into) => {
                card.into = into;
                if let Some(from) = card.from {
                    self.translation.chosen.insert(from, into);
                }
            }
            _ => return,
        }
        self.read_words();
    }

    /// A press while the card is open. True when it was on it (or closed it).
    pub(super) fn words_press(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        let Some((card, geom)) = self.translation.words.as_mut().zip(self.translation.words_geom.as_ref()) else {
            return false;
        };
        if !geom.in_window().contains(x, y) {
            self.close_words();
            return false;
        }
        let part = geom.part_at(card, x, y);
        // The keyboard goes on from what was clicked, with no ring round it.
        (card.focus, card.hover) = (None, part);
        match part {
            // A list opens on the press, as every pop-up button's.
            Some(part @ (Part::From | Part::Into)) => self.activate_words(window, part),
            Some(_) => {
                card.pressed = part;
                window.capture_pointer();
            }
            None => {}
        }
        self.list_dirty = true;
        true
    }

    pub(super) fn words_release(&mut self, window: &mut MakoAppWindow, x: f32, y: f32) -> bool {
        let Some(part) = self.translation.words.as_mut().and_then(|card| card.pressed.take()) else {
            return false;
        };
        window.release_pointer();
        self.list_dirty = true;
        if self.words_part(x, y) == Some(part) {
            self.activate_words(window, part);
        }
        true
    }

    fn words_part(&self, x: f32, y: f32) -> Option<Part> {
        let (card, geom) = self.translation.words.as_ref().zip(self.translation.words_geom.as_ref())?;
        geom.part_at(card, x, y)
    }

    pub(super) fn words_hover(&mut self, x: f32, y: f32) {
        let part = self.words_part(x, y);
        if let Some(card) = self.translation.words.as_mut() {
            let part = self.pointer_rest.choose(part, card.hover);
            self.list_dirty |= std::mem::replace(&mut card.hover, part) != part;
        }
    }

    /// The wheel over the card. True when it was over it.
    pub(super) fn words_wheel(&mut self, x: f32, y: f32, by: f32) -> bool {
        let over = self.translation.words_geom.as_ref().is_some_and(|geom| geom.in_window().contains(x, y));
        if over {
            self.glide_by(Scrolls::Words, by);
        }
        over
    }

    fn activate_words(&mut self, window: &mut MakoAppWindow, part: Part) {
        let Some(card) = self.translation.words.as_ref() else {
            return;
        };
        let (tab, from, into) = (card.tab, card.from, card.into);
        match part {
            Part::From | Part::Into => {
                if let Some(at) = self.translation.words_geom.as_ref().and_then(|geom| geom.part_in_window(part)) {
                    let act: fn(&'static str) -> TranslateAct = if part == Part::From { TranslateAct::WordsFrom } else { TranslateAct::WordsInto };
                    self.tongues_below(at, (from, into), part == Part::From, act);
                }
            }
            Part::Again => self.read_words(),
            Part::Cancel => {
                let route = self.words_route().unwrap_or_default();
                let packs = self.web.packs();
                route.iter().filter(|pack| packs.state(pack).is_under_way()).for_each(|pack| packs.cancel(pack));
                let stage = self.words_stopped(&route);
                if let Some(card) = self.translation.words.as_mut() {
                    card.put(stage);
                    self.list_dirty = true;
                }
            }
            Part::Copy => {
                let words = card.translation();
                crate::app_kit::clipboard::SystemClipboard.set_text(&words);
                self.close_words();
                self.focus_page(window);
            }
            Part::Replace => {
                let words = card.translation();
                self.close_words();
                // The page's field has the keyboard again, and the words in it are still chosen.
                self.focus_page(window);
                self.web.write_over(tab, &words);
            }
        }
    }

    /// A key while the card is open. True when it was its.
    pub(super) fn words_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) -> bool {
        if self.translation.words.is_none() {
            return false;
        }
        // Ctrl+C is of what was read.
        if key == u16::from(b'C') && mods.ctrl && !mods.shift && !mods.alt {
            if self.translation.words.as_ref().is_some_and(|card| card.answers(Part::Copy)) {
                self.activate_words(window, Part::Copy);
            }
            return true;
        }
        if command_for(key, mods).is_some() {
            self.close_words();
            return false;
        }
        let Some((card, geom)) = self.translation.words.as_mut().zip(self.translation.words_geom.as_ref()) else {
            return true;
        };
        let (line, page) = (words_card::line(self.scale), words_card::page(self.scale));
        let by = match key {
            _ if geom.most_scroll <= 0.0 => None,
            vk::DOWN => Some(line),
            vk::UP => Some(-line),
            vk::PAGE_DOWN => Some(page),
            vk::PAGE_UP => Some(-page),
            vk::HOME => Some(-geom.most_scroll),
            vk::END => Some(geom.most_scroll),
            _ => None,
        };
        if let Some(by) = by {
            self.glide_by(Scrolls::Words, by);
            return true;
        }
        let to = match key {
            vk::TAB => card.beside(if mods.shift { -1 } else { 1 }),
            vk::RIGHT | vk::DOWN => card.beside(1),
            vk::LEFT | vk::UP => card.beside(-1),
            vk::ESCAPE => {
                self.close_words();
                self.focus_page(window);
                return true;
            }
            vk::ENTER | vk::SPACE => {
                let part = card.focus.or_else(|| card.lit().filter(|_| key == vk::ENTER));
                if let Some(part) = part {
                    self.activate_words(window, part);
                }
                return true;
            }
            _ => None,
        };
        if to.is_some() {
            (card.focus, card.hover) = (to, None);
            self.list_dirty = true;
        }
        true
    }

    pub(super) fn step_words(&mut self, dt: f32) {
        let motion = MotionPreference::from_reduced(self.reduced_motion());
        if let Some(card) = self.translation.words.as_mut().filter(|card| card.moving()) {
            self.list_dirty |= card.step(dt, motion);
        }
    }

    /// Draws the card in the layer over the page. False when it is not open.
    pub(super) fn show_words(&mut self) -> bool {
        let palette = self.tokens_on(self.top_layer.as_ref());
        let (t, s) = (self.strings(), self.scale);
        let top = self.layout.page.y;
        let room = RectF::new(0.0, top, self.layout.width, self.height as f32 - top);
        let Some(card) = self.translation.words.as_mut() else {
            return false;
        };
        let geom = words_card::geometry(&mut self.scene.text, t, card, room, s);
        card.scroll = card.scroll.clamp(0.0, geom.most_scroll);
        let (w, h) = (geom.layer.width as usize, geom.layer.height as usize);
        self.list_pixels.clear();
        self.list_pixels.resize(w * h, 0);
        let mut canvas = Canvas::new(&mut self.list_pixels, w, h);
        let mut pens = Pens { text: &mut self.scene.text, symbols: &mut self.scene.symbols, palette: &palette, glass: self.appearance.glass };
        words_card::draw(&mut canvas, &mut pens, t, card, &geom, s);
        if let Some(layer) = self.top_layer.as_mut() {
            let glass = super::glass::panel_glass(geom.in_window(), geom.layer, mac_popover::RADIUS * s);
            let place = Place::of(geom.layer);
            let _ = match geom.hangs {
                Some(words) => layer.show_balloon(Hung::Words, words, place, &self.list_pixels, glass),
                None => layer.show_as(Manner::Sprung, place, &self.list_pixels, glass),
            };
        }
        self.list = None;
        self.popover_panel = Some(geom.in_window());
        self.translation.words_geom = Some(geom);
        self.damage.mark(Damage::Clean);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    /// The card opened before Windows had said what the words were in, and took an English sentence
    /// for Portuguese because its page was.
    #[test]
    fn the_card_waits_for_what_the_words_are_in() {
        let (tell, hinted) = channel();
        let sought = |hinted| Sought { tab: 1, ask: 1, since: Instant::now(), text: "Get it while it is hot".into(), editable: false, found: None, hints: None, hinted };
        let mut one = sought(hinted);
        let ms = Duration::from_millis;
        assert!(!one.is_ready(ms(5)), "nobody said anything");
        one.found = Some(Value::Null);
        assert!(!one.is_ready(ms(5)) && !one.is_ready(PATIENCE), "where they are is not enough");
        tell.send(Hints { likely: vec!["en".into()], right: Some(0.3) }).unwrap();
        assert!(one.is_ready(ms(6)));
        assert_eq!(one.hints.as_ref().and_then(|hints| hints.right), Some(0.3));
        // A page that says nothing is waited for less than Windows is, and neither for ever.
        let (tell, hinted) = channel();
        let mut other = sought(hinted);
        tell.send(Hints::default()).unwrap();
        assert!(!other.is_ready(ms(20)) && other.is_ready(PATIENCE));
        let (_tell, hinted) = channel();
        assert!(sought(hinted).is_ready(HINTS_PATIENCE));
        // Nobody left to say it.
        let (tell, hinted) = channel::<Hints>();
        drop(tell);
        let mut alone = sought(hinted);
        alone.found = Some(Value::Null);
        assert!(alone.is_ready(ms(1)));
    }
}
