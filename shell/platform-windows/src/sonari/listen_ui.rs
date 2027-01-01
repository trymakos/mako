//! Reading a page out loud: the Reader opens, one of Windows' voices reads what is in it, the word
//! being said is marked, and a bar over the page holds it, moves through it and ends it.

use std::rc::Rc;

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use shell_core::i18n::sonari_strings_in;

use super::input::open_external_url;
use super::listen_bar::{self, ListenAct, Part};
use super::voice::{self, Manner, Now, Speaker, State, Voice, tongue};
use super::web::{Aloud, Read, Text};
use super::{Damage, SonariApp};
use crate::app_window::MakoAppWindow;

/// A page being read out loud.
pub(super) struct Listening {
    pub tab: u64,
    /// What it is read from, once the Reader is open.
    read: Option<Read>,
    /// The language the page was found to be in when that was asked for.
    tongue: Option<&'static str>,
    voices: Rc<Vec<Voice>>,
    voice: String,
    speaker: Option<Speaker>,
    now: Now,
    /// Where it goes on from when what is read is asked for again.
    again: Option<usize>,
    hover: Option<Part>,
    /// The page has a sound of its own.
    pub own_sound: bool,
}

/// Whether the pages are not to be heard, as the engine was told: the voices are not either.
fn silent() -> bool {
    std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_ok_and(|told| told.contains("--mute-audio"))
}

/// The language a text is in: what was found out of it, with the country the page says when both
/// agree, else what the page says.
fn spoken(says: &str, found: Option<&str>) -> Option<String> {
    let agrees = found.is_none_or(|found| tongue(found).eq_ignore_ascii_case(tongue(says)));
    if agrees && !says.trim().is_empty() { Some(says.trim().to_string()) } else { found.map(str::to_string) }
}

impl SonariApp {
    pub(super) fn listens_to(&self, id: u64) -> bool {
        self.listening.as_ref().is_some_and(|on| on.tab == id)
    }

    /// Its keys and its line: begins to read the page in front, or holds it, or goes on.
    pub(super) fn listen(&mut self) {
        let Some(id) = self.page_in_front() else {
            return;
        };
        if let Some(on) = self.listening.as_ref().filter(|on| on.tab == id) {
            let held = on.now.state == State::Held;
            return self.hold_listening(!held);
        }
        if !self.can_read(id) {
            return;
        }
        self.stop_listening();
        let own_sound = self.tabs.get(id).is_some_and(|tab| tab.playing_audio);
        self.listening = Some(Listening {
            tab: id,
            read: None,
            tongue: None,
            voices: Rc::default(),
            voice: String::new(),
            speaker: None,
            now: Now::default(),
            again: None,
            hover: None,
            own_sound,
        });
        if self.reader.is_open(id) {
            self.ask_aloud();
        } else {
            self.open_reader(id, false);
        }
    }

    fn ask_aloud(&mut self) {
        let tongue = self.listening.as_ref().and_then(|on| self.tongue_of(on.tab));
        if let Some(on) = self.listening.as_mut() {
            on.tongue = tongue;
            // The one before hushes as it goes, so it goes first.
            on.read = None;
            on.read = self.web.read_aloud(on.tab);
        }
    }

    /// The Reader of page `id` opened, or closed, or the page cannot be read after all.
    pub(super) fn listening_reader(&mut self, id: u64, open: bool, gone: bool) {
        let Some(on) = self.listening.as_ref().filter(|on| on.tab == id) else {
            return;
        };
        if gone {
            self.stop_listening();
        } else if open && on.read.is_none() {
            self.ask_aloud();
        }
    }

    /// What page `id` says of what there is to read in it.
    pub(super) fn aloud_said(&mut self, id: u64, what: Aloud) {
        let Some(on) = self.listening.as_ref().filter(|on| on.tab == id) else {
            return;
        };
        match what {
            Aloud::Changed(changed) => {
                if let Some(speaker) = &on.speaker {
                    speaker.changed(changed);
                }
            }
            Aloud::Text(text) => self.read_out(text.filter(|text| !text.blocks.is_empty())),
        }
    }

    fn read_out(&mut self, text: Option<Text>) {
        let t = self.strings();
        let Some(text) = text else {
            self.stop_listening();
            return self.say(t.listen_failed);
        };
        let set = self.settings().listen.clone();
        let wake = self.web.wakes();
        let Some(on) = self.listening.as_mut() else {
            return;
        };
        on.voices = Rc::new(voice::voices());
        let lang = spoken(&text.lang, on.tongue);
        let chosen = lang.as_deref().and_then(|lang| set.voices.get(&tongue(lang).to_lowercase()));
        let Some(voice) = voice::voice_for(&on.voices, lang.as_deref(), chosen.map(String::as_str)) else {
            self.stop_listening();
            return self.say(t.listen_no_voice);
        };
        on.voice = voice.id.clone();
        let held = on.now.state == State::Held;
        let manner = Manner { voice: voice.id.clone(), speed: set.speed, silent: silent() };
        let speaker = Speaker::new(&text.blocks, on.again.take().unwrap_or(text.at), manner, move || wake.wake());
        if held {
            speaker.hold(true);
        }
        on.speaker = Some(speaker);
        self.listening_sounds();
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// The tab has the sign of one that is heard.
    pub(super) fn listening_sounds(&mut self) {
        let Some((id, plays)) = self.listening.as_ref().map(|on| (on.tab, on.own_sound || on.now.state != State::Held)) else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(id).filter(|tab| tab.playing_audio != plays) {
            tab.playing_audio = plays;
            self.damage.mark(Damage::Full);
        }
    }

    pub(super) fn stop_listening(&mut self) {
        let Some(on) = self.listening.take() else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(on.tab) {
            tab.playing_audio = on.own_sound;
        }
        self.listen_geom = None;
        self.list_dirty = true;
        self.damage.mark(Damage::Full);
    }

    pub(super) fn hold_listening(&mut self, held: bool) {
        if let Some(speaker) = self.listening.as_ref().and_then(|on| on.speaker.as_ref()) {
            speaker.hold(held);
        }
    }

    /// Goes on with what is being read: called as the window hears of anything.
    pub(super) fn listening_goes_on(&mut self) {
        let Some(on) = self.listening.as_ref() else {
            return;
        };
        let id = on.tab;
        if self.tabs.get(id).is_none() || on.speaker.is_some() && !self.reader.is_open(id) {
            return self.stop_listening();
        }
        // It is in another language now: what it says is asked for again, from the same paragraph.
        let turned = on.speaker.is_some() && on.tongue != self.tongue_of(id);
        let Some(on) = self.listening.as_mut() else {
            return;
        };
        if turned {
            on.again = Some(on.now.block);
            on.speaker = None;
            return self.ask_aloud();
        }
        let Some(now) = on.speaker.as_ref().map(Speaker::now).filter(|now| *now != on.now) else {
            return;
        };
        let was = std::mem::replace(&mut on.now, now);
        match now.state {
            State::Over => return self.stop_listening(),
            State::Failed => {
                self.stop_listening();
                let words = self.strings().listen_failed;
                return self.say(words);
            }
            _ => {}
        }
        if (was.block, was.word) != (now.block, now.word)
            && let Some(read) = &on.read
        {
            read.said(now.block, now.word);
        }
        if was.state != now.state {
            self.list_dirty = true;
            self.listening_sounds();
            self.mark_chrome();
        }
    }

    // ----- How it is read -----

    pub(super) fn listen_act(&mut self, window: &mut MakoAppWindow, act: ListenAct) {
        match act {
            ListenAct::Stop => return self.stop_listening(),
            ListenAct::MoreVoices => return open_external_url("ms-settings:speech"),
            ListenAct::Speed(speed) => {
                self.prefs.settings.listen.speed = speed;
                if let Some(speaker) = self.listening.as_ref().and_then(|on| on.speaker.as_ref()) {
                    speaker.speed(speed);
                }
            }
            ListenAct::Voice(tongue, id) => {
                if let Some(on) = self.listening.as_mut() {
                    if let Some(speaker) = &on.speaker {
                        speaker.voice(&id);
                    }
                    on.voice = id.clone();
                }
                self.prefs.settings.listen.voices.insert(tongue.to_lowercase(), id);
            }
        }
        self.list_dirty = true;
        self.settings_changed(window);
    }

    // ----- The bar -----

    /// Whether the mouse message at `(x, y)` is on the bar, which is Sonari's.
    pub(super) fn on_listen_bar(&self, x: f32, y: f32) -> bool {
        self.listen_geom.as_ref().is_some_and(|geom| geom.contains(x, y))
    }

    pub(super) fn listen_hover(&mut self, x: f32, y: f32) {
        let part = self.listen_geom.as_ref().and_then(|geom| geom.part_at(x, y));
        if let Some(on) = self.listening.as_mut()
            && on.hover != part
        {
            on.hover = part;
            self.list_dirty = true;
        }
    }

    /// The part of the bar under the mouse, and what it says.
    pub(super) fn listen_over(&self) -> Option<Part> {
        self.listening.as_ref().filter(|_| self.listen_geom.is_some())?.hover
    }

    pub(super) fn listen_words(&self, part: Part) -> Option<&'static str> {
        let held = self.listening.as_ref()?.now.state == State::Held;
        listen_bar::words(self.strings(), part, held)
    }

    /// A press on the bar. True when it was on it.
    pub(super) fn listen_press(&mut self, x: f32, y: f32) -> bool {
        let Some(geom) = self.listen_geom.as_ref().filter(|geom| geom.contains(x, y)) else {
            return false;
        };
        let Some(on) = self.listening.as_ref() else {
            return false;
        };
        let held = on.now.state == State::Held;
        match (geom.part_at(x, y), on.speaker.as_ref()) {
            (Some(Part::Done), _) => self.stop_listening(),
            (Some(Part::Hold), _) => self.hold_listening(!held),
            (Some(Part::Back), Some(speaker)) => speaker.skip(false),
            (Some(Part::Forward), Some(speaker)) => speaker.skip(true),
            (Some(Part::Manner), _) => {
                let menu = listen_bar::manner_menu(self.strings(), self.settings().listen.speed, &on.voices, &on.voice);
                self.menu_below(geom.in_window(Part::Manner), menu);
            }
            _ => {}
        }
        true
    }

    /// Draws the bar in Find on Page's layer, under that one's own. False when there is none.
    pub(super) fn show_listening(&mut self) -> bool {
        let covered = self.privacy.report_open() || self.welcome.open() || self.bar_edit.open() || self.print.open();
        let front = self.page_in_front();
        let there = self.listening.as_ref().filter(|on| !covered && Some(on.tab) == front && on.speaker.is_some());
        let Some((held, hover)) = there.map(|on| (on.now.state == State::Held, on.hover)) else {
            self.listen_geom = None;
            return false;
        };
        let rate = self.settings().listen.speed;
        let palette = self.tokens_on(self.find_layer.as_ref());
        let Some(layer) = self.find_layer.as_mut() else {
            return false;
        };
        let t = sonari_strings_in(self.lang);
        let geom = listen_bar::geometry(&mut self.scene.text, t, self.layout.page, self.scale);
        let (w, h) = (geom.layer.width as usize, geom.layer.height as usize);
        self.find_pixels.clear();
        self.find_pixels.resize(w * h, 0);
        let mut canvas = Canvas::new(&mut self.find_pixels, w, h);
        listen_bar::draw(&mut canvas, &mut self.scene.text, t, (held, rate), hover, &geom, &palette, self.scale);
        let bar = RectF::new(geom.layer.x + geom.bar.x, geom.layer.y + geom.bar.y, geom.bar.width, geom.bar.height);
        let glass = super::glass::panel_glass(bar, geom.layer, (geom.bar.height * 0.5).round());
        let _ = layer.show_panel(geom.layer.x as i32, geom.layer.y as i32, w as u32, h as u32, &self.find_pixels, Some(glass));
        self.listen_geom = Some(geom);
        self.damage.mark(Damage::Clean);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_in_what_was_found_and_in_the_country_the_page_says() {
        let of = |says: &str, found: Option<&str>| spoken(says, found);
        assert_eq!(of("pt-PT", Some("pt")).as_deref(), Some("pt-PT"));
        assert_eq!(of("en", Some("pt")).as_deref(), Some("pt"), "many pages say that they are in English");
        assert_eq!(of("ja", None).as_deref(), Some("ja"));
        assert_eq!((of("", Some("es")).as_deref(), of(" ", None)), (Some("es"), None));
    }
}
