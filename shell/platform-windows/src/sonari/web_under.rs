//! The small pictures the page in front gives of itself while it scrolls, for what goes out at its
//! top (see `under_bar.rs`). Each says exactly how far down the page it was taken.
//!
//! Each is asked for by itself, and the engine told to stop as it comes: while it gives them it copies
//! every frame of the page back from the graphics card, whichever it then sends.
//!
//! They are read on a thread of their own. One takes most of a frame, and the window's thread is the one
//! that hands the page its mouse and moves what is under the toolbar.

use std::sync::mpsc;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use super::super::picture::unbase64;
use super::super::under_bar;
use super::*;

const SCRIPT: &str = include_str!("under_bar.js");

/// The asking for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Turn {
    id: u64,
    /// Which asking it is, of all there were.
    number: u64,
    /// The first of those whose pictures are still of use: of the same page, as wide, with none between.
    since: u64,
    wide: u32,
    /// It is of the page where it stopped: one asked for before that is not enough.
    still: bool,
}

impl Turn {
    fn after(before: Option<Self>, id: u64, number: u64, wide: u32, still: bool) -> Self {
        let since = before.filter(|b| b.id == id && b.wide == wide).map_or(number, |b| b.since);
        Self { id, number, since, wide, still }
    }

    /// Whether the picture it waits for is also the one now asked for.
    fn gives(&self, id: u64, wide: u32, still: bool) -> bool {
        self.id == id && self.wide == wide && (self.still || !still)
    }

    /// Whether a picture of page `id` that asking `number` gave is waited for.
    fn takes(&self, id: u64, number: u64) -> bool {
        self.id == id && (self.since..=self.number).contains(&number)
    }

    /// Whether that one was all there was to wait for.
    fn ends_with(&self, id: u64, number: u64) -> bool {
        self.id == id && self.number == number
    }
}

/// What waits for one of a page.
pub(super) struct Cast {
    turn: Turn,
    view: ICoreWebView2,
    _ear: ICoreWebView2DevToolsProtocolEventReceiver,
}

/// A picture as it came: its page, the asking that gave it, and the engine's event.
type Raw = (u64, u64, String);

/// Reads them as they come, for as long as it is there.
pub(super) struct Reader {
    ask: mpsc::Sender<Raw>,
    read: Arc<Mutex<Vec<(u64, u64, Taken)>>>,
}

impl Reader {
    fn new(wake: AppWakeHandle) -> Self {
        let (ask, asked) = mpsc::channel::<Raw>();
        let read = Arc::<Mutex<Vec<_>>>::default();
        let theirs = Arc::clone(&read);
        let _ = std::thread::Builder::new().name("sonari-under".into()).spawn(move || {
            // SAFETY: Paired with the `CoUninitialize` below, after all made in between is gone.
            let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            while let Ok(mut raw) = asked.recv() {
                // Of more than one the newest shows what the others did.
                while let Ok(newer) = asked.try_recv() {
                    raw = newer;
                }
                let (id, number, json) = raw;
                let Some(shot) = taken(&json) else {
                    continue;
                };
                if let Ok(mut read) = theirs.lock() {
                    read.push((id, number, shot));
                }
                wake.wake();
            }
            if ready {
                // SAFETY: As above.
                unsafe { CoUninitialize() };
            }
        });
        Self { ask, read }
    }
}

impl Cast {
    pub(super) fn is_of(&self, id: u64) -> bool {
        self.turn.id == id
    }

    fn stop(&self) {
        devtools(&self.view, "Page.stopScreencast", "{}", || {});
    }
}

impl Drop for Cast {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A picture of a page, as the engine gave it.
pub(in super::super) struct Taken {
    pub(in super::super) picture: IconBitmap,
    /// How far down and across the page it is of, and how much of it that is, in the window's points.
    pub(in super::super) down: f32,
    pub(in super::super) across: f32,
    pub(in super::super) width: f32,
    pub(in super::super) height: f32,
}

/// Reads the event `json` a picture comes in; `None` for one of a page two fingers made larger.
fn taken(json: &str) -> Option<Taken> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let of = |name: &str| v["metadata"][name].as_f64().map(|n| n as f32);
    if of("pageScaleFactor").is_some_and(|scale| (scale - 1.0).abs() > 0.01) {
        return None;
    }
    let (down, across, width, height) = (of("scrollOffsetY")?, of("scrollOffsetX")?, of("deviceWidth")?, of("deviceHeight")?);
    let picture = super::super::image::decode_bytes(&unbase64(v["data"].as_str()?)?, u32::MAX)?;
    Some(Taken { picture, down, across, width, height })
}

/// Has every page of `view` tell how it scrolls.
pub(super) fn give(view: &ICoreWebView2) {
    // SAFETY: A script for this thread's page.
    let _ = unsafe {
        view.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(SCRIPT),
            &webview2_com::AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))),
        )
    };
}

/// The note for `message`, if it is of a page's scrolling, or of two fingers on it.
pub(super) fn note(id: u64, message: &str) -> Option<Note> {
    under_bar::said(message)
        .map(|said| Note::Scrolled { id, said })
        .or_else(|| under_bar::fingers(message).map(|by| Note::Fingers { id, by }))
}

impl Web {
    /// Asks page `id` for a picture of itself `wide` pixels across, unless one is on its way: as it
    /// scrolls, or where it stopped (`still`).
    pub(in super::super) fn cast(&mut self, id: u64, wide: u32, still: bool) {
        let before = self.cast.as_ref().map(|cast| cast.turn);
        if before.is_some_and(|turn| turn.gives(id, wide, still)) {
            return;
        }
        let Some((view, stirred)) = self.page(id).map(|page| (page.view.clone(), (still && !page.bare.get()).then(|| page.controller.clone()))) else {
            return;
        };
        // The one there was stops first: they are the same page's, and the engine has one for each.
        self.cast = None;
        self.casts += 1;
        let turn = Turn::after(before, id, self.casts, wide, still);
        let number = turn.number;
        let wake = self.wake;
        let ask = self.reader.get_or_insert_with(|| Reader::new(wake)).ask.clone();
        let page = view.clone();
        let came = std::cell::Cell::new(false);
        let hear = move |json: String, _| {
            if !came.replace(true) {
                devtools(&page, "Page.stopScreencast", "{}", || {});
                let _ = ask.send((id, number, json));
            }
        };
        let Some(ear) = on_devtools(&view, "Page.screencastFrame", hear) else {
            return;
        };
        let how = serde_json::json!({
            "format": "jpeg", "quality": 60, "maxWidth": wide, "maxHeight": 16384, "everyNthFrame": 1,
        });
        devtools(&view, "Page.startScreencast", &how.to_string(), move || {
            // A page that stands still gives none for more than a second: what is behind it changes by
            // the least there is, which nobody sees, for the engine to have it to show again.
            if let Some(controller) = stirred {
                put_behind(&controller, PAGE_WHITE ^ (number & 1) as u32);
            }
        });
        self.cast = Some(Cast { turn, view, _ear: ear });
    }

    /// Adds the pictures read since the last time to `notes`, those that are waited for.
    pub(super) fn take_shots(&mut self, notes: &mut Vec<Note>) {
        let read = self.reader.as_ref().and_then(|reader| reader.read.lock().ok().map(|mut read| std::mem::take(&mut *read)));
        for (id, number, shot) in read.unwrap_or_default() {
            if self.cast.as_ref().is_some_and(|cast| cast.turn.takes(id, number)) {
                self.cast.take_if(|cast| cast.turn.ends_with(id, number));
                notes.push(Note::Shot { id, shot });
            }
        }
    }

    pub(in super::super) fn end_cast(&mut self) {
        self.cast = None;
    }

    /// What pages said of how they scroll, when nothing else waits: it is all that comes, at each of
    /// the screen's frames, while one goes by.
    pub(in super::super) fn take_scrolls(&mut self) -> Vec<Note> {
        if !self.notes.borrow().iter().all(|note| matches!(note, Note::Scrolled { .. })) {
            return Vec::new();
        }
        let mut out = self.notes.borrow_mut().drain(..).collect();
        self.take_shots(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_read_late_is_still_the_pages_and_one_of_another_is_not() {
        let first = Turn::after(None, 7, 1, 480, false);
        // It stopped: one more is asked for while one of the first is still being read.
        let still = Turn::after(Some(first), 7, 2, 480, true);
        assert!(still.takes(7, 1) && still.takes(7, 2) && !still.takes(8, 2));
        assert!(!still.ends_with(7, 1), "what came late is not the one waited for");
        assert!(still.ends_with(7, 2) && first.ends_with(7, 1));
        // Of another width, or after another page, what was asked for before is of no use.
        assert!(!Turn::after(Some(still), 7, 3, 300, false).takes(7, 2));
        let other = Turn::after(Some(still), 8, 3, 480, false);
        assert!(!other.takes(7, 2) && !Turn::after(Some(other), 7, 4, 480, false).takes(7, 2));
    }

    #[test]
    fn one_is_asked_for_at_a_time() {
        let going = Turn::after(None, 7, 1, 480, false);
        assert!(going.gives(7, 480, false));
        assert!(!going.gives(7, 480, true), "where it stopped it is seen once more");
        let still = Turn::after(Some(going), 7, 2, 480, true);
        assert!(still.gives(7, 480, true) && still.gives(7, 480, false));
        assert!(!still.gives(7, 300, true) && !still.gives(8, 480, true));
    }
}
