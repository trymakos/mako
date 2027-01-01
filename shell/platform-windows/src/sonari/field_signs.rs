//! What the address field tells of besides the page, as Safari's: the speaker, for the sound of the
//! page in front and else for that of the other tabs, and the windows a page was kept from opening.
//! And what the shield's menu has.

use mako_ui::canvas::Canvas;
use shell_core::sonari::{Tab, Tabs, display_address, is_own_page};
use shell_ui::{GlassMenuIcon, WebIcon};

use super::bar_buttons::customize_row;
use super::menus::{Action, Builder};
use super::tab_bar::sounds;
use super::{SonariApp, fill, marks};
use crate::app_window::MakoAppWindow;

/// The most of them that are kept for a page: past that it only wants to be a nuisance.
const MOST_KEPT: usize = 20;

/// Two windows, one over the other: a window that was kept from opening. `(cx, cy)` is its middle.
pub(super) fn window_on_window(canvas: &mut Canvas<'_>, (cx, cy): (f32, f32), ink: u32, s: f32) {
    let thick = (1.15 * s).max(1.0);
    let half = |x: f32| (x * s).round() / 2.0;
    let (w, h) = (half(18.0), half(14.0));
    // The one behind, seen only where the other is not.
    let (l, t) = (cx - w * 0.5 - 1.6 * s, cy - h * 0.5 - 1.6 * s);
    for (from, to) in [((l, t + h * 0.86), (l, t)), ((l, t), (l + w * 0.9, t)), ((l + w * 0.9, t), (l + w * 0.9, t + 1.7 * s)), ((l, t + h * 0.86), (l + 1.7 * s, t + h * 0.86))] {
        marks::stroke(canvas, from, to, thick, ink);
    }
    let (l, t) = (l + 3.2 * s, t + 3.2 * s);
    let (r, b) = (l + w, t + h);
    for (from, to) in [((l, t), (r, t)), ((r, t), (r, b)), ((r, b), (l, b)), ((l, b), (l, t))] {
        marks::stroke(canvas, from, to, thick, ink);
    }
    marks::stroke(canvas, (l, t + 1.0 * s), (r, t + 1.0 * s), thick * 1.5, ink);
}

/// The tabs that sound, or were silenced, and are not the one in front.
fn sounding_beside(tabs: &Tabs) -> impl Iterator<Item = &Tab> {
    let front = tabs.active_id();
    tabs.all().iter().filter(move |tab| Some(tab.id) != front && sounds(tab))
}

/// While only other tabs than the one in front sound: whether every one of them is silenced.
fn beside_silenced(tabs: &Tabs) -> Option<bool> {
    if tabs.active().is_some_and(sounds) || !sounding_beside(tabs).any(|tab| tab.playing_audio) {
        return None;
    }
    Some(sounding_beside(tabs).all(|tab| tab.muted))
}

/// Adds a window its page was kept from opening. Each address is there once.
fn keep(kept: &mut Vec<String>, url: String) {
    if kept.len() < MOST_KEPT && !kept.contains(&url) {
        kept.push(url);
    }
}

impl SonariApp {
    /// Whether the page in front sounds, or was silenced.
    fn sounds_here(&self) -> bool {
        self.tabs.active().is_some_and(sounds)
    }

    pub(super) fn others_sound(&self) -> Option<bool> {
        beside_silenced(&self.tabs)
    }

    pub(super) fn mute_others(&mut self, window: &mut MakoAppWindow, on: bool) {
        let ids: Vec<u64> = sounding_beside(&self.tabs).filter(|tab| tab.muted != on).map(|tab| tab.id).collect();
        for id in ids {
            self.act(window, Action::Mute(id, on));
        }
    }

    /// A click on the speaker: this page's sound, and with Alt that of the others. It is theirs too
    /// while this one makes none.
    pub(super) fn press_speaker(&mut self, window: &mut MakoAppWindow) {
        let others = sounding_beside(&self.tabs).any(|tab| !tab.muted);
        if !self.sounds_here() || crate::app_window::current_modifiers().alt {
            return self.mute_others(window, others);
        }
        if let Some((id, muted)) = self.tabs.active().map(|tab| (tab.id, tab.muted)) {
            self.act(window, Action::Mute(id, !muted));
        }
    }

    pub(super) fn speaker_tip(&self) -> &'static str {
        let t = self.strings();
        match (self.others_sound(), self.tabs.active().is_some_and(|tab| tab.muted)) {
            (Some(true), _) => t.tip_unmute_others,
            (Some(false), _) => t.tip_mute_others,
            // What a click does with Alt held.
            (None, _) if crate::app_window::current_modifiers().alt && sounding_beside(&self.tabs).next().is_some() => {
                if sounding_beside(&self.tabs).any(|tab| !tab.muted) { t.tip_mute_others } else { t.tip_unmute_others }
            }
            (None, true) => t.tip_unmute,
            (None, false) => t.tip_mute,
        }
    }

    /// The speaker's menu: this tab's sound, the others', and which those are, to go to one.
    pub(super) fn speaker_menu(&self) -> Builder {
        let (t, none) = (self.strings(), GlassMenuIcon::None);
        let mut b = Builder::default();
        if let Some(tab) = self.tabs.active().filter(|tab| sounds(tab)) {
            b.item(if tab.muted { t.menu_unmute } else { t.menu_mute }, none, None, Action::Mute(tab.id, !tab.muted));
        }
        let others: Vec<_> = sounding_beside(&self.tabs).collect();
        if !others.is_empty() {
            let on = others.iter().any(|tab| !tab.muted);
            b.item(if on { t.menu_mute_others } else { t.menu_unmute_others }, none, None, Action::MuteOthers(on));
            b.separator();
            for tab in others {
                b.item(&super::menus::short(&tab.label(t.page_start), 48), if tab.muted { WebIcon::Mute } else { WebIcon::Sound }, None, Action::BringTab(tab.id));
            }
        }
        b
    }

    /// The page of tab `id` was kept from opening a window at `url`.
    pub(super) fn popup_kept(&mut self, id: u64, url: String) {
        keep(self.kept_popups.entry(id).or_default(), url);
        if self.tabs.active_id() == Some(id) {
            self.say(self.strings().popup_blocked);
        }
    }

    /// How many windows the page in front was kept from opening.
    pub(super) fn popups_here(&self) -> usize {
        let front = self.tabs.active().filter(|tab| !is_own_page(&tab.url));
        front.and_then(|tab| self.kept_popups.get(&tab.id)).map_or(0, Vec::len)
    }

    pub(super) fn popups_tip(&self) -> Option<String> {
        let t = self.strings();
        Some(match self.popups_here() {
            0 => return None,
            1 => t.popups_one.to_string(),
            many => fill(t.popups_many, &[&many.to_string()]),
        })
    }

    /// A click on the sign of them: they open.
    pub(super) fn open_kept_popups(&mut self, window: &mut MakoAppWindow) {
        let kept = self.tabs.active_id().and_then(|id| self.kept_popups.remove(&id)).unwrap_or_default();
        self.mark_chrome();
        for url in kept {
            self.act(window, Action::Open { url, new_tab: true });
        }
    }

    /// Their addresses, each to be opened by itself.
    pub(super) fn popups_menu(&self) -> Builder {
        let mut b = Builder::default();
        for url in self.tabs.active_id().and_then(|id| self.kept_popups.get(&id)).into_iter().flatten() {
            b.item(&super::menus::short(&site_and_path(url), 48), GlassMenuIcon::None, None, Action::Open { url: url.clone(), new_tab: true });
        }
        b
    }

    /// The shield's menu, as Safari's: the number beside it, and the toolbar's own row.
    pub(super) fn shield_menu(&self) -> Builder {
        let t = self.strings();
        let mut b = Builder::default();
        if !self.is_app() {
            let on = self.settings().counts_trackers(self.private);
            b.item(if on { t.trackers_hide_count } else { t.trackers_show_count }, GlassMenuIcon::None, None, Action::CountTrackers(!on));
            b.separator();
        }
        customize_row(&mut b, t);
        b
    }
}

/// The site as the field tells it, and what of it: a page often opens more than one of the same site.
fn site_and_path(url: &str) -> String {
    let path = url.split_once("://").and_then(|(_, rest)| rest.find('/').map(|at| &rest[at..])).unwrap_or_default();
    format!("{}{}", display_address(url), path.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_windows_of_one_site_are_told_apart() {
        assert_eq!(site_and_path("https://www.example.com/ad/1?x=2"), format!("{}/ad/1?x=2", display_address("https://www.example.com/")));
        assert_eq!(site_and_path("https://example.com/"), display_address("https://example.com/"));
        assert_ne!(site_and_path("https://example.com/a"), site_and_path("https://example.com/b"));
    }

    fn tabs() -> (Tabs, [u64; 3]) {
        let mut tabs = Tabs::new();
        let ids = [1, 2, 3].map(|n| tabs.open(&format!("https://{n}.com/"), false));
        tabs.select(tabs.index_of(ids[0]).unwrap());
        (tabs, ids)
    }

    #[test]
    fn the_speaker_tells_of_the_other_tabs_only_while_this_one_is_still() {
        let (mut tabs, [here, b, c]) = tabs();
        assert_eq!(beside_silenced(&tabs), None);
        tabs.get_mut(b).unwrap().playing_audio = true;
        assert_eq!(beside_silenced(&tabs), Some(false));
        tabs.get_mut(c).unwrap().muted = true;
        assert_eq!(beside_silenced(&tabs), Some(false), "one of the two can be heard");
        assert_eq!(sounding_beside(&tabs).map(|tab| tab.id).collect::<Vec<_>>(), [b, c]);
        tabs.get_mut(b).unwrap().muted = true;
        assert_eq!(beside_silenced(&tabs), Some(true));
        tabs.get_mut(b).unwrap().playing_audio = false;
        assert_eq!(beside_silenced(&tabs), None, "silenced and still: there is nothing to tell");
        tabs.get_mut(b).unwrap().playing_audio = true;
        tabs.get_mut(here).unwrap().playing_audio = true;
        assert_eq!(beside_silenced(&tabs), None, "then the speaker is this page's");
    }

    #[test]
    fn a_window_kept_from_opening_is_told_of_once() {
        let mut kept = Vec::new();
        for n in 0..100 {
            keep(&mut kept, format!("https://{}.com/", n % 50));
            keep(&mut kept, "https://0.com/".into());
        }
        assert_eq!(kept.len(), MOST_KEPT);
        assert_eq!(kept.iter().filter(|url| *url == "https://0.com/").count(), 1);
    }

    #[test]
    fn the_sign_of_them_stays_inside_its_button() {
        for s in [1.0, 1.5, 2.0] {
            let side = (24.0 * s) as usize;
            let mut pixels = vec![0u32; side * side];
            window_on_window(&mut Canvas::new(&mut pixels, side, side), (12.0 * s, 12.0 * s), 0xFF00_0000, s);
            let seen: Vec<(usize, usize)> = (0..side * side).filter(|n| pixels[*n] >> 24 > 20).map(|n| (n % side, n / side)).collect();
            let (l, r) = (seen.iter().map(|p| p.0).min().unwrap(), seen.iter().map(|p| p.0).max().unwrap());
            let (t, b) = (seen.iter().map(|p| p.1).min().unwrap(), seen.iter().map(|p| p.1).max().unwrap());
            assert!(l > 0 && t > 0 && r < side - 1 && b < side - 1);
            assert!(((l + r) as f32 / 2.0 - 12.0 * s).abs() <= 1.2 * s && ((t + b) as f32 / 2.0 - 12.0 * s).abs() <= 1.2 * s, "in the middle at {s}");
        }
    }
}
