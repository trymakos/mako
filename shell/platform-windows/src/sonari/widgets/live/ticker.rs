//! Wakes the window at a moment.

use super::*;

/// Wakes the window at a moment, asleep until then.
pub(super) struct Ticker {
    pub(super) shared: Arc<(Mutex<Tick>, Condvar)>,
    wake: AppWakeHandle,
    pub(super) started: bool,
}

#[derive(Default)]
pub(super) struct Tick {
    pub(super) at: Option<Instant>,
    pub(super) rang: bool,
    pub(super) closed: bool,
}

impl Tick {
    /// It is to ring at another moment too: a page that moves asks for the next one on every frame,
    /// so the one it waits for is never put off. One that came already rings now, `true`: Windows
    /// wakes the thread some 15 ms late.
    pub(super) fn put(&mut self, at: Option<Instant>, now: Instant) -> bool {
        let waits = self.at.filter(|was| *was > now);
        let came = self.at.is_some() && waits.is_none();
        self.at = at.map(|at| waits.map_or(at, |was| was.min(at)));
        self.rang |= came;
        came
    }
}

impl Ticker {
    pub(super) fn new(wake: AppWakeHandle) -> Self {
        Self { shared: Arc::default(), wake, started: false }
    }

    pub(super) fn set(&mut self, at: Option<Instant>) {
        if at.is_none() && !self.started {
            return;
        }
        let mut tick = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        if tick.at == at {
            return;
        }
        // Later than what it waits for: it finds out when it wakes by itself.
        let sooner = tick.at.is_none_or(|was| at.is_some_and(|at| at < was));
        let came = tick.put(at, Instant::now());
        drop(tick);
        if came {
            self.wake.wake();
        }
        if !self.started {
            let (shared, wake) = (self.shared.clone(), self.wake);
            self.started = std::thread::Builder::new().name("sonari-ticker".into()).spawn(move || tick_on(&shared, || wake.wake())).is_ok();
        } else if sooner {
            self.shared.1.notify_all();
        }
    }

    /// Whether the moment came since this was last asked.
    pub(super) fn rang(&self) -> bool {
        self.started && std::mem::take(&mut self.shared.0.lock().unwrap_or_else(PoisonError::into_inner).rang)
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap_or_else(PoisonError::into_inner).closed = true;
        self.shared.1.notify_all();
    }
}

pub(super) fn tick_on(shared: &(Mutex<Tick>, Condvar), wake: impl Fn()) {
    let mut tick = shared.0.lock().unwrap_or_else(PoisonError::into_inner);
    while !tick.closed {
        let now = Instant::now();
        tick = match tick.at {
            Some(at) if at <= now => {
                tick.at = None;
                tick.rang = true;
                wake();
                tick
            }
            Some(at) => shared.1.wait_timeout(tick, at - now).unwrap_or_else(PoisonError::into_inner).0,
            None => shared.1.wait(tick).unwrap_or_else(PoisonError::into_inner),
        };
    }
}
