//! Mako Passwords as the companion vault: filling from it and saving to it go over a short-lived
//! pipe of their own, while the navigation IPC only gets a nonce. Without the integration the
//! browser keeps its own saved passwords.
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;
use shell_core::i18n::fill;
use shell_core::sonari::autofill::{FieldKind, Offer, origin_of};

use super::dialog::{Ask, AskKind};
use super::vault_link::{Reply, Request, Row, exchange};
use crate::app_window::{AppWakeHandle, MakoAppWindow};

fn companion() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.with_file_name("mako-passwords.exe");
    path.is_file().then_some(path)
}

pub(super) fn available() -> bool {
    companion().is_some()
}

fn valid_host(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

fn host(url: &str) -> Option<String> {
    let origin = origin_of(url)?;
    let name = origin.strip_prefix("https://")?;
    valid_host(name).then(|| name.to_owned())
}

/// The bare host of a login's origin (`https://host`), as the vault keeps it.
fn site_of(origin: &str) -> Option<String> {
    let name = origin.strip_prefix("https://")?;
    valid_host(name).then(|| name.to_owned())
}

/// A random-looking 32-digit name for one exchange's pipe.
fn nonce() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mut first = std::collections::hash_map::RandomState::new().build_hasher();
    first.write_u128(now);
    first.write_u32(std::process::id());
    let a = first.finish();
    let mut second = std::collections::hash_map::RandomState::new().build_hasher();
    second.write_u64(a);
    second.write_u128(now.rotate_left(37));
    let b = second.finish();
    format!("{a:016x}{b:016x}")
}

/// One request to the vault, answered off the window's thread; `None` when it did not answer.
fn ask(request: Request) -> Option<Reply> {
    let token = nonce();
    let name = token.clone();
    let notify = move || {
        let send = || shell_ipc::open_passwords("link", &name);
        if send().is_ok() {
            return true;
        }
        let Some(path) = companion() else { return false };
        if std::process::Command::new(path).spawn().is_err() {
            return false;
        }
        shell_ipc::once_it_listens(Duration::from_secs(5), send).is_ok()
    };
    exchange(&token, request, notify)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub(super) fn offer(kind: FieldKind, otp: bool) -> Option<Offer> {
    match kind {
        FieldKind::Username | FieldKind::CurrentPassword => Some(Offer::Vault),
        FieldKind::NewPassword => Some(Offer::VaultNew),
        FieldKind::Secret if otp => Some(Offer::VaultCode),
        _ => None,
    }
}

pub(super) fn open(action: &'static str, host: &str) {
    let Some(path) = companion() else { return };
    let name = host.to_owned();
    std::thread::spawn(move || {
        let send = || shell_ipc::open_passwords(action, &name);
        if let Err(e) = send() && e.is_nobody() && std::process::Command::new(path).spawn().is_ok() {
            let _ = shell_ipc::once_it_listens(Duration::from_secs(5), send);
        }
    });
}

/// A fill asked of the vault that has not been answered yet.
struct PendingFill {
    serial: u64,
    tab: u64,
    field: u64,
    host: String,
    origin: String,
}

/// What the vault answered to one request, back on the window's thread.
pub(super) enum Done {
    Fill { serial: u64, reply: Option<Reply> },
    Save { reply: Option<Reply> },
    Import { reply: Option<Reply> },
}

/// The vault requests of this window, each on a thread of its own.
pub(super) struct Work {
    tx: Sender<Done>,
    rx: Receiver<Done>,
    wake: AppWakeHandle,
    serial: u64,
    pending: Option<PendingFill>,
    /// The sign-ins of an import waiting for the question to be answered.
    import_rows: Vec<Row>,
    importing: bool,
}

impl Work {
    pub(super) fn new(wake: AppWakeHandle) -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, wake, serial: 0, pending: None, import_rows: Vec::new(), importing: false }
    }

    pub(super) fn wakes(&mut self, wake: AppWakeHandle) {
        self.wake = wake;
    }

    fn run(&mut self, job: impl FnOnce() -> Done + Send + 'static) {
        let (tx, wake) = (self.tx.clone(), self.wake);
        let _ = std::thread::Builder::new().name("sonari-vault".into()).spawn(move || {
            let done = job();
            let _ = tx.send(done);
            wake.wake();
        });
    }

    fn take(&mut self) -> Option<Done> {
        self.rx.try_recv().ok()
    }
}

impl super::SonariApp {
    pub(super) fn vault_host(&self, id: u64) -> Option<String> {
        if self.private || self.tabs.active_id() != Some(id) || self.errors.contains_key(&id) || !available() {
            return None;
        }
        host(&self.engine_url(id)?)
    }

    /// Whether the vault is the password manager: the setting is on and the companion is there.
    pub(super) fn vault_on(&self) -> bool {
        self.settings().mako_passwords && available()
    }

    /// Asks the vault for the account of `field`, and fills the page when it says yes.
    pub(super) fn vault_fill(&mut self, field: &super::autofill::PageField) {
        if self.private || !self.vault_on() {
            return;
        }
        let Some(host) = self.vault_host(field.tab) else { return };
        if self.engine_url(field.tab).and_then(|url| origin_of(&url)).as_deref() != Some(field.origin.as_str()) {
            return;
        }
        // The typed user name of a sign-in field narrows the account asked for.
        let user = if field.kind == FieldKind::Username { field.value.trim().to_owned() } else { String::new() };
        self.vault.serial = self.vault.serial.wrapping_add(1);
        let serial = self.vault.serial;
        self.vault.pending = Some(PendingFill { serial, tab: field.tab, field: field.id, host: host.clone(), origin: field.origin.clone() });
        self.vault.run(move || Done::Fill { serial, reply: ask(Request::Fill(host, user)) });
    }

    /// Sends a sign-in to the vault. The local copy is the browser's fallback when the integration
    /// is turned off, so `password_answered` keeps both.
    pub(super) fn vault_save(&mut self, origin: &str, username: &str, password: &str) {
        if self.private || !self.vault_on() {
            return;
        }
        let Some(host) = site_of(origin) else { return };
        let row = Row { site: host, user: username.to_owned(), password: password.to_owned() };
        self.vault.run(move || Done::Save { reply: ask(Request::Save(row)) });
    }

    /// Asks before sending the browser's own saved sign-ins to the vault.
    pub(super) fn ask_vault_import(&mut self, window: &mut MakoAppWindow) {
        if self.vault.importing {
            return;
        }
        self.forms.refresh();
        self.vault.import_rows = self
            .forms
            .store
            .logins
            .iter()
            .filter_map(|login| Some(Row { site: site_of(&login.origin)?, user: login.username.clone(), password: login.password.clone() }))
            .collect();
        let Some(tab) = self.tabs.active_id() else { return };
        let t = self.strings();
        self.sheets.retain(|sheet| !matches!(sheet.ask.kind, AskKind::VaultImport));
        let (kind, message) = if self.vault.import_rows.is_empty() {
            (AskKind::Help, t.vault_import_none.to_owned())
        } else {
            (AskKind::VaultImport, String::new())
        };
        self.ask(window, Ask { request: 0, tab, url: String::new(), origin: String::new(), kind, message });
        self.damage.mark(super::Damage::Full);
    }

    /// Sends the sign-ins kept from the question to the vault, which keeps its own and skips the
    /// accounts it already has.
    pub(super) fn start_vault_import(&mut self) {
        let rows = std::mem::take(&mut self.vault.import_rows);
        if rows.is_empty() || self.vault.importing {
            return;
        }
        self.vault.importing = true;
        self.vault.run(move || Done::Import { reply: ask(Request::Import(rows)) });
    }

    /// The question about importing was answered no: what was kept for it goes.
    pub(super) fn discard_vault_import(&mut self) {
        self.vault.import_rows.clear();
    }

    /// Takes whatever the vault answered since the window last looked.
    pub(super) fn vault_arrived(&mut self, window: &mut MakoAppWindow) {
        while let Some(done) = self.vault.take() {
            match done {
                Done::Fill { serial, reply } => self.vault_filled(serial, reply),
                Done::Save { reply } => {
                    let t = self.strings();
                    self.say(if matches!(reply, Some(Reply::Saved)) { t.vault_saved } else { t.vault_save_failed });
                }
                Done::Import { reply } => {
                    self.vault.importing = false;
                    let t = self.strings();
                    let message = match reply {
                        Some(Reply::Imported(added, skipped)) => fill(t.vault_import_done, &[&added, &skipped]),
                        _ => t.vault_import_failed.to_owned(),
                    };
                    let Some(tab) = self.tabs.active_id() else { continue };
                    self.sheets.retain(|sheet| !matches!(sheet.ask.kind, AskKind::VaultImport));
                    self.ask(window, Ask { request: 0, tab, url: String::new(), origin: t.pane_passwords.to_owned(), kind: AskKind::Help, message });
                    self.damage.mark(super::Damage::Full);
                }
            }
        }
    }

    fn vault_filled(&mut self, serial: u64, reply: Option<Reply>) {
        let Some(pending) = self.vault.pending.as_ref().filter(|p| p.serial == serial) else {
            return;
        };
        let (tab, field, host, origin) = (pending.tab, pending.field, pending.host.clone(), pending.origin.clone());
        self.vault.pending = None;
        match reply {
            Some(Reply::Filled(row)) => {
                if self.tabs.get(tab).is_some() {
                    self.web.post_json(tab, &json!({"sonari": "af", "k": "login", "f": field, "user": row.user, "pass": row.password}).to_string());
                }
                // The vault stays the one saved in; the browser's copy only keeps the next submit
                // from asking to save what the vault already has.
                self.forms.refresh();
                let at = now();
                self.forms.store.used_login(&origin, &row.user, at);
                self.forms.store.save_login(&origin, &row.user, &row.password, at);
                self.forms.save();
            }
            Some(Reply::Missing) => open("login", &host),
            Some(Reply::Cancelled) => {}
            _ => {
                let t = self.strings();
                self.say(t.vault_fill_failed);
            }
        }
        self.forms.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_offers_are_explicit_and_site_only() {
        assert_eq!(host("https://Example.org:443/a?a=1#fragment").as_deref(), Some("example.org"));
        for value in ["http://example.org", "https://example.org:444", "file:///a", "https://a..org"] {
            assert_eq!(host(value), None);
        }
        assert!(offer(FieldKind::Secret, false).is_none());
        assert_eq!(offer(FieldKind::Secret, true), Some(Offer::VaultCode));
        assert_eq!(offer(FieldKind::NewPassword, false), Some(Offer::VaultNew));
        assert!(!shell_core::sonari::settings::SonariSettings::default().mako_passwords);
    }

    #[test]
    fn a_saved_origin_becomes_the_bare_host_and_a_nonce_is_a_pipe_name() {
        assert_eq!(site_of("https://example.org").as_deref(), Some("example.org"));
        assert_eq!(site_of("https://example.org:444"), None);
        assert_eq!(site_of("http://example.org"), None);
        let one = nonce();
        let two = nonce();
        assert_eq!(one.len(), 32);
        assert_ne!(one, two);
        assert!(one.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}
