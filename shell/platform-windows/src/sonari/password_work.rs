//! Saved passwords in the settings at work: before one is shown, copied or changed, Windows says
//! who is there (Windows Hello or the account's PIN, else its password). Its word holds for a while,
//! and is forgotten sooner when the passwords are left, the window is left or Windows locks; a
//! shown password is hidden then too. The page itself is in `prefs_login.rs`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

use shell_core::sonari::autofill::{LoginRefused, login_key};
use shell_core::sonari::secrets::{CONFIRMED_FOR, Confirmation, ON_THE_CLIPBOARD_FOR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::dialog::{Answer, Ask, AskKind, TypedLogin};
use super::prefs_lists::login_id;
use super::prefs_places::{Kept, Place};
use super::{Damage, SonariApp};
use crate::app_window::MakoAppWindow;

const SECRET_TIMER: usize = 0x50_57;
const WM_TIMER: u32 = 0x0113;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 7;

const NO_ANSWER: u8 = 0;
const IS_THERE: u8 = 1;
const IS_NOT: u8 = 2;

/// What was asked for of a password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Want {
    Show,
    Copy,
    Edit,
}

/// What happened last on the page of a password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Said {
    Copied,
    Refused,
}

#[derive(Default)]
pub(super) struct Secrets {
    there: Confirmation,
    /// Windows is asking, for what and of which.
    asking: Option<(Want, String)>,
    answer: Arc<AtomicU8>,
    /// The password shown, by its key.
    pub shown: Option<String>,
    pub said: Option<Said>,
}

/// Whether the passwords are looked at from `place`.
fn of_passwords(place: &Place) -> bool {
    matches!(place, Place::Kept(Kept::Passwords) | Place::Login(_))
}

impl SonariApp {
    /// Does `want` to the password known by `key`, once Windows said who is there.
    pub(super) fn want_password(&mut self, window: &mut MakoAppWindow, want: Want, key: &str) {
        self.secrets.said = None;
        if !self.secrets.there.needed(Instant::now()) {
            return self.do_want(window, want, key);
        }
        if self.secrets.asking.is_some() {
            return;
        }
        self.secrets.asking = Some((want, key.to_string()));
        let t = self.strings();
        let (title, says) = (t.pane_passwords.to_string(), t.password_asks.to_string());
        let (answer, wake, over) = (self.secrets.answer.clone(), window.wake_handle(), window.hwnd().0 as isize);
        std::thread::spawn(move || {
            let there = super::private_lock::who_is_there(HWND(over as *mut _), &title, &says);
            answer.store(if there { IS_THERE } else { IS_NOT }, Ordering::Release);
            wake.wake();
        });
    }

    /// Windows may have answered.
    pub(super) fn secret_answered(&mut self, window: &mut MakoAppWindow) {
        if self.secrets.asking.is_none() {
            return;
        }
        let answer = self.secrets.answer.swap(NO_ANSWER, Ordering::AcqRel);
        if answer == NO_ANSWER {
            return;
        }
        let Some((want, key)) = self.secrets.asking.take() else {
            return;
        };
        // What was asked about may have been left meanwhile.
        if !of_passwords(&self.prefs_nav.place) || want == Want::Show && self.prefs_nav.place != Place::Login(key.clone()) {
            return;
        }
        if answer == IS_THERE {
            self.secrets.there.confirmed(Instant::now());
            // SAFETY: A timer of this thread's window.
            unsafe { SetTimer(Some(window.hwnd()), SECRET_TIMER, CONFIRMED_FOR.as_millis() as u32, None) };
            self.do_want(window, want, &key);
        } else {
            self.secrets.said = Some(Said::Refused);
            self.secrets_changed();
        }
    }

    fn do_want(&mut self, window: &mut MakoAppWindow, want: Want, key: &str) {
        self.forms.refresh();
        let Some(login) = self.forms.store.login(key) else {
            return;
        };
        match want {
            Want::Show => self.secrets.shown = Some(key.to_string()),
            Want::Copy => {
                if crate::app_kit::clipboard::set_secret(&login.password, ON_THE_CLIPBOARD_FOR) {
                    self.secrets.said = Some(Said::Copied);
                }
            }
            Want::Edit => {
                let typed = TypedLogin { key: Some(key.to_string()), site: login.origin.clone(), username: login.username.clone(), password: login.password.clone(), message: String::new() };
                self.ask_login_sheet(window, typed);
            }
        }
        self.secrets_changed();
    }

    /// The button that shows the password of the page, or hides it again.
    pub(super) fn toggle_password(&mut self, window: &mut MakoAppWindow, key: &str) {
        if self.secrets.shown.as_deref() == Some(key) {
            self.secrets.shown = None;
            self.secrets_changed();
        } else {
            self.want_password(window, Want::Show, key);
        }
    }

    fn secrets_changed(&mut self) {
        self.prefs_changed();
        self.damage.mark(Damage::Full);
    }

    /// The settings went to `place`: what was shown is hidden, and Windows' word is forgotten once
    /// the passwords are left.
    pub(super) fn secrets_entered(&mut self, place: &Place) {
        (self.secrets.shown, self.secrets.said) = (None, None);
        if !of_passwords(place) {
            self.secrets.there.forget();
        }
    }

    /// Windows' word and what is shown are forgotten.
    fn forget_secrets(&mut self, window: &MakoAppWindow) {
        // SAFETY: A timer of this thread's window.
        let _ = unsafe { KillTimer(Some(window.hwnd()), SECRET_TIMER) };
        self.secrets.there.forget();
        self.secrets.shown = None;
        self.secrets.said = None;
        for sheet in &mut self.sheets {
            if matches!(sheet.ask.kind, AskKind::Login(_)) {
                sheet.forget_password();
                self.list_dirty = true;
            }
        }
        if self.is_settings() {
            self.secrets_changed();
            self.mark_chrome();
        }
    }

    /// The window came to the front, or was left.
    pub(super) fn secrets_left(&mut self, window: &MakoAppWindow, active: bool) {
        // Windows' own question takes the front while it asks.
        if !active && self.is_settings() && self.secrets.asking.is_none() {
            self.forget_secrets(window);
        }
    }

    /// Whether the message was this module's alone: Windows' word ran out. Windows locking is
    /// heard here and by the private windows.
    pub(super) fn secret_message(&mut self, window: &MakoAppWindow, msg: u32, wparam: usize) -> bool {
        match (msg, wparam) {
            (WM_TIMER, SECRET_TIMER) => {
                self.forget_secrets(window);
                true
            }
            (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) if self.is_settings() => {
                self.sheets.retain(|sheet| !matches!(sheet.ask.kind, AskKind::Login(_)));
                self.forget_secrets(window);
                false
            }
            _ => false,
        }
    }

    /// Asks for a sign-in to add by hand, or one to change.
    pub(super) fn ask_login_sheet(&mut self, window: &mut MakoAppWindow, typed: TypedLogin) {
        let Some(tab) = self.tabs.active_id() else {
            return;
        };
        self.sheets.retain(|sheet| !matches!(sheet.ask.kind, AskKind::Login(_)));
        self.ask(window, Ask { request: 0, tab, url: String::new(), origin: String::new(), kind: AskKind::Login(typed), message: String::new() });
        // The window may have to grow for it.
        self.damage.mark(Damage::Full);
    }

    /// What was typed into the sheet of a sign-in.
    pub(super) fn login_typed(&mut self, window: &mut MakoAppWindow, was: &TypedLogin, [site, username, password]: [String; 3], answer: &Answer) {
        self.damage.mark(Damage::Full);
        if *answer != Answer::Allow {
            return;
        }
        self.forms.refresh();
        // Left empty, the password of a saved one stays as it is.
        let password = match was.key.as_ref().and_then(|key| self.forms.store.login(key)) {
            Some(login) if password.is_empty() => login.password.clone(),
            _ => password,
        };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let store = &mut self.forms.store;
        let kept = match &was.key {
            Some(key) => store.change_login(key, &site, &username, &password, now),
            None => store.add_login(&site, &username, &password, now),
        };
        match kept {
            Ok(key) => {
                self.forms.save();
                self.refresh_offers();
                if was.key.is_some() {
                    let scroll = self.prefs_scroll;
                    self.enter(Place::Login(key), scroll, 0.0);
                } else {
                    self.go_to(Place::Login(key));
                }
            }
            // Asked again, saying why.
            Err(LoginRefused::Taken(_)) => {
                let message = self.strings().password_exists.to_string();
                self.ask_login_sheet(window, TypedLogin { key: was.key.clone(), site, username, password, message });
            }
            Err(_) => self.go_to(Place::Kept(Kept::Passwords)),
        }
    }

    /// Takes the password known by `key` away, from its page: back to the list, which offers to
    /// undo it.
    pub(super) fn remove_login(&mut self, window: &mut MakoAppWindow, key: &str) {
        self.forms.refresh();
        let Some(id) = self.forms.store.login(key).map(login_id) else {
            return;
        };
        self.prefs_up();
        // Come from the search of the settings, the way back is not to the list.
        if self.prefs_nav.place != Place::Kept(Kept::Passwords) {
            self.go_to(Place::Kept(Kept::Passwords));
        }
        self.remove_lines(window, std::collections::HashSet::from([id]));
    }

    /// The key of the password a line of the list is of, by the line's id.
    pub(super) fn password_of_line(id: &str) -> Option<String> {
        id.split_once('\n').map(|(origin, username)| login_key(origin, username))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_passwords_pages_keep_windows_word() {
        assert!(of_passwords(&Place::Kept(Kept::Passwords)));
        assert!(of_passwords(&Place::Login("0123456789abcdef".into())));
        assert!(!of_passwords(&Place::Kept(Kept::Entries)));
        assert!(!of_passwords(&Place::default()));
    }

    #[test]
    fn a_line_of_the_list_is_the_password_of_its_site_and_user() {
        assert_eq!(SonariApp::password_of_line("https://a.example\nana"), Some(login_key("https://a.example", "ana")));
        assert_eq!(SonariApp::password_of_line("nothing"), None);
    }
}
