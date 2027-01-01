//! What some widgets have to wait for, asked on a thread and only while one is seen: the day's
//! exchange rates, of the European Central Bank, and the news of an address the user wrote, without
//! cookies and without saying who asks; and the room on the computer's drives, one of which may be
//! asleep. A private window asks nothing of the internet.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use shell_core::sonari::start::feed::{Feed, asked, read_feed};
use shell_core::sonari::start::rates::{RATES_HOST, RATES_PATH, Rates, read_rates};

use shell_ports::FilesystemPort;

use crate::app_window::AppWakeHandle;
use crate::finder_fs::Win32Filesystem;

/// How long each is good for, and how long until it is asked for again after none came.
const RATES_FOR: Duration = Duration::from_secs(4 * 3600);
const FEED_FOR: Duration = Duration::from_secs(30 * 60);
const DRIVES_FOR: Duration = Duration::from_secs(60);
const AGAIN_AFTER: Duration = Duration::from_secs(5 * 60);
const MOST_ANSWER: usize = 4 << 20;

/// Something asked for: when, whether it is still to come, and what came last.
struct Known<T> {
    asked: Instant,
    waiting: bool,
    came: Option<T>,
}

/// What there is to show of something asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Now<'a, T> {
    Waiting,
    Failed,
    Here(&'a T),
}

impl<T> Known<T> {
    fn lasts(&self, good: Duration) -> Duration {
        if self.came.is_some() { good } else { AGAIN_AFTER }
    }

    fn is_due(&self, good: Duration) -> bool {
        !self.waiting && self.asked.elapsed() >= self.lasts(good)
    }

    /// Asks again: what there was is kept until something better comes.
    fn ask(was: Option<Self>) -> Self {
        Self { asked: Instant::now(), waiting: true, came: was.and_then(|k| k.came) }
    }

    fn take(&mut self, came: Option<T>) {
        (self.waiting, self.asked) = (false, Instant::now());
        self.came = came.or(self.came.take());
    }

    fn now(known: Option<&Self>) -> Now<'_, T> {
        match known {
            Some(Self { came: Some(came), .. }) => Now::Here(came),
            Some(Self { waiting: false, .. }) => Now::Failed,
            _ => Now::Waiting,
        }
    }

    fn due_in(&self, good: Duration) -> Option<u64> {
        (!self.waiting).then(|| self.lasts(good).saturating_sub(self.asked.elapsed()).as_millis() as u64 + 50)
    }
}

enum Said {
    Rates(Option<Rates>),
    Feed(String, Option<Feed>),
    Drives(Vec<Room>),
}

/// A drive as it is called, with its room and what is left of that, in bytes.
pub(super) type Room = (String, u64, u64);

pub(in crate::sonari) struct Online {
    rates: Option<Known<Rates>>,
    feeds: HashMap<String, Known<Feed>>,
    drives: Option<Known<Vec<Room>>>,
    said: (Sender<Said>, Receiver<Said>),
    wake: AppWakeHandle,
}

impl Online {
    pub(super) fn new(wake: AppWakeHandle) -> Self {
        Self { rates: None, feeds: HashMap::new(), drives: None, said: channel(), wake }
    }

    /// Wakes another window from now on. What did not come yet is asked for again.
    pub(super) fn wakes(&mut self, wake: AppWakeHandle) {
        self.wake = wake;
        self.said = channel();
        self.rates.take_if(|k| k.waiting);
        self.drives.take_if(|k| k.waiting);
        self.feeds.retain(|_, k| !k.waiting);
    }

    fn ask(&self, work: impl FnOnce() -> Said + Send + 'static) {
        let (say, wake) = (self.said.0.clone(), self.wake);
        let _ = std::thread::Builder::new().name("sonari-widgets".into()).spawn(move || {
            if say.send(work()).is_ok() {
                wake.wake();
            }
        });
    }

    /// Asks for what the widgets on screen show, unless there is a good one: the rates, the news of
    /// `feeds`, and the drives.
    pub(super) fn want(&mut self, rates: bool, feeds: &[String], drives: bool) {
        if drives && self.drives.as_ref().is_none_or(|k| k.is_due(DRIVES_FOR)) {
            self.drives = Some(Known::ask(self.drives.take()));
            self.ask(|| Said::Drives(drives_now()));
        }
        if rates && self.rates.as_ref().is_none_or(|k| k.is_due(RATES_FOR)) {
            self.rates = Some(Known::ask(self.rates.take()));
            self.ask(|| {
                let raw = crate::web::download(RATES_HOST, RATES_PATH, MOST_ANSWER);
                Said::Rates(raw.and_then(|raw| read_rates(&String::from_utf8_lossy(&raw))))
            });
        }
        for address in feeds {
            if self.feeds.get(address).is_some_and(|k| !k.is_due(FEED_FOR)) {
                continue;
            }
            let was = self.feeds.remove(address);
            let mut known = Known::ask(was);
            match asked(address) {
                Some((host, path)) => {
                    let name = address.clone();
                    self.ask(move || {
                        let raw = crate::web::download(&host, &path, MOST_ANSWER);
                        Said::Feed(name, raw.and_then(|raw| read_feed(&String::from_utf8_lossy(&raw))))
                    });
                }
                None => known.take(None),
            }
            self.feeds.insert(address.clone(), known);
        }
        self.feeds.retain(|address, k| k.waiting || feeds.contains(address));
    }

    /// Whether an answer came.
    pub(super) fn take(&mut self) -> bool {
        let mut any = false;
        while let Ok(said) = self.said.1.try_recv() {
            any = true;
            match said {
                Said::Rates(rates) => {
                    if let Some(known) = &mut self.rates {
                        known.take(rates);
                    }
                }
                Said::Drives(drives) => {
                    if let Some(known) = &mut self.drives {
                        known.take(Some(drives));
                    }
                }
                Said::Feed(address, feed) => {
                    if let Some(known) = self.feeds.get_mut(&address) {
                        known.take(feed);
                    }
                }
            }
        }
        any
    }

    pub(super) fn rates(&self) -> Now<'_, Rates> {
        Known::now(self.rates.as_ref())
    }

    pub(super) fn feed(&self, address: &str) -> Now<'_, Feed> {
        Known::now(self.feeds.get(address))
    }

    pub(super) fn drives(&self) -> &[Room] {
        self.drives.as_ref().and_then(|k| k.came.as_deref()).unwrap_or_default()
    }

    /// Milliseconds until one of those on screen is to be asked for again.
    pub(super) fn next_look(&self, rates: bool, feeds: &[String], drives: bool) -> Option<u64> {
        let rates = self.rates.as_ref().filter(|_| rates).and_then(|k| k.due_in(RATES_FOR));
        let drives = self.drives.as_ref().filter(|_| drives).and_then(|k| k.due_in(DRIVES_FOR));
        feeds.iter().filter_map(|address| self.feeds.get(address)?.due_in(FEED_FOR)).chain(rates).chain(drives).min()
    }
}

/// The computer's own drives; one of the network may take long to answer.
fn drives_now() -> Vec<Room> {
    let drives = Win32Filesystem.list_drives().unwrap_or_default();
    drives.into_iter().filter(|d| d.total_bytes > 0).map(|d| (d.display_name, d.total_bytes, d.free_bytes)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_came_stays_until_something_better_does() {
        let mut known: Known<u8> = Known::ask(None);
        assert_eq!(Known::now(Some(&known)), Now::Waiting);
        assert!(known.due_in(FEED_FOR).is_none(), "nothing to do but wait");
        known.take(None);
        assert_eq!(Known::now(Some(&known)), Now::Failed);
        assert!(!known.is_due(FEED_FOR), "not at once");
        known.take(Some(7));
        known = Known::ask(Some(known));
        assert_eq!(Known::now(Some(&known)), Now::Here(&7), "the old one while the new one comes");
        known.take(None);
        assert_eq!(Known::now(Some(&known)), Now::Here(&7));
        assert!(known.due_in(FEED_FOR).unwrap() > AGAIN_AFTER.as_millis() as u64);
    }
}
