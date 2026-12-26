//! Takes the whole of a page, down to its end, in a picture or on paper. The engine gives a picture
//! of any part of it, but one taller than a texture comes wrong, so it is asked for in bands; a thread
//! of its own puts them together in the file.

use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Sender, channel};

use webview2_com::PrintToPdfCompletedHandler;

use super::super::dialogs::Reply;
use super::super::picture::unbase64;
use super::super::whole_page::{self, Kind, Paper, Part, Sheet, Taken, Whole};
use super::translate::{own_world, run_in};
use super::*;

const SCRIPT: &str = include_str!("whole_page.js");
/// So many bands may wait for the disk.
const MOST_WAITING: usize = 3;

/// A page being taken.
pub(in super::super) struct Run {
    /// What came of it, once it is over.
    pub(in super::super) done: Reply<Taken>,
    stopped: Arc<AtomicBool>,
}

impl Run {
    /// Nobody wants it any more: what was written of it goes.
    pub(in super::super) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }
}

/// The bands of a page's picture, one asked for after the other.
struct Bands {
    view: ICoreWebView2,
    /// How much larger than usual the page is shown, which the engine measures it in.
    zoom: f64,
    whole: Whole,
    parts: Sender<Part>,
    waiting: Arc<AtomicUsize>,
    stopped: Arc<AtomicBool>,
}

impl Bands {
    /// Asks for band `n`, and then for the others. Left before the last, the thread that writes hears
    /// that nothing more comes.
    fn ask(self: Rc<Self>, n: usize) {
        let Some((from, tall)) = self.whole.band(n).filter(|_| !self.stopped.load(Ordering::Acquire)) else {
            return;
        };
        let view = self.view.clone();
        if self.waiting.load(Ordering::Acquire) > MOST_WAITING {
            let wait = r#"{"expression":"new Promise(done=>setTimeout(done,60))","awaitPromise":true}"#;
            return ask_devtools(&view, "Runtime.evaluate", wait, move |_| self.ask(n));
        }
        let clip = serde_json::json!({
            "x": 0, "y": from * self.zoom, "width": self.whole.width * self.zoom, "height": tall * self.zoom, "scale": 1,
        });
        let what = serde_json::json!({"format": "png", "optimizeForSpeed": true, "captureBeyondViewport": true, "clip": clip});
        ask_devtools(&view, "Page.captureScreenshot", &what.to_string(), move |answer| {
            if !answer.is_empty() {
                self.waiting.fetch_add(1, Ordering::AcqRel);
                let _ = self.parts.send(Part::Band(answer));
                self.ask(n + 1);
            }
        });
    }
}

impl Web {
    /// Where the page in front is in the window.
    pub(in super::super) fn front_bounds(&self) -> Bounds {
        self.front.map_or(self.bounds, |id| self.part_of(id))
    }

    /// Whether the mouse message `msg` is about the page in front.
    pub(in super::super) fn is_over_page(&self, msg: u32, lparam: isize) -> bool {
        let mut at = windows::Win32::Foundation::POINT { x: i32::from(lparam as u16 as i16), y: i32::from((lparam >> 16) as u16 as i16) };
        // The wheel's are of the screen.
        if matches!(msg, 0x020A | 0x020E) {
            // SAFETY: Maps a point of the screen into this thread's window.
            let _ = unsafe { windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd, &mut at) };
        }
        self.front_bounds().contains(at.x, at.y)
    }

    /// Where the engine puts the files of page `id`.
    pub(in super::super) fn downloads_folder(&self, id: u64) -> Option<String> {
        let profile = profile_of(self.view(id)?)?;
        // SAFETY: Reads this thread's engine's own setting.
        Some(read(|out| unsafe { profile.DefaultDownloadFolderPath(out) })).filter(|folder| !folder.is_empty())
    }

    /// Asks for a picture of what is seen of page `id`, to put over it; `picture` has it, or nothing,
    /// and the window is woken.
    pub(in super::super) fn picture_of(&self, id: u64, picture: Reply<Option<IconBitmap>>) -> bool {
        let Some(view) = self.view(id) else {
            return false;
        };
        let wake = self.wake;
        self.soon(&picture, None);
        // Of the window and not of the page's surface, which waits a second for what stands still.
        let what = r#"{"format":"png","optimizeForSpeed":true,"fromSurface":false}"#;
        ask_devtools(view, "Page.captureScreenshot", what, move |answer| {
            let _ = std::thread::Builder::new().name("sonari-cover".into()).spawn(move || {
                let png = serde_json::from_str::<serde_json::Value>(&answer).ok().and_then(|answer| unbase64(answer.get("data")?.as_str()?));
                picture.set(png.and_then(|png| image::decode_away(&png, u32::MAX)));
                wake.wake();
            });
        });
        true
    }

    /// `reply` has `otherwise` where the engine does not answer in time.
    fn soon<T: Send + 'static>(&self, reply: &Reply<T>, otherwise: T) {
        let (reply, wake) = (reply.clone(), self.wake);
        let _ = std::thread::Builder::new().name("sonari-soon".into()).spawn(move || {
            std::thread::sleep(whole_page::SOON);
            reply.set(otherwise);
            wake.wake();
        });
    }

    /// How much larger than usual page `id` is shown.
    fn zoom_of(&self, id: u64) -> f64 {
        let mut zoom = 1.0f64;
        // SAFETY: Reads the zoom of this thread's page.
        let read = self.page(id).is_some_and(|page| unsafe { page.controller.ZoomFactor(&mut zoom) }.is_ok());
        if read && zoom > 0.0 { zoom } else { 1.0 }
    }

    /// Takes all of page `id` into the file `path`, on sheets of `paper` or on a single one.
    pub(in super::super) fn take_whole(&self, id: u64, kind: Kind, paper: Option<Paper>, path: PathBuf) -> Option<Run> {
        let view = self.view(id)?.clone();
        let environment = self.environment.clone()?;
        let zoom = self.zoom_of(id);
        let (parts, comes) = channel();
        let run = Run { done: Reply::default(), stopped: Arc::default() };
        let waiting = Arc::new(AtomicUsize::new(0));
        let writer = whole_page::Writer { path: path.clone(), stopped: run.stopped.clone(), waiting: waiting.clone() };
        let (done, wake) = (run.done.clone(), self.wake);
        std::thread::Builder::new()
            .name("sonari-whole-page".into())
            .spawn(move || {
                done.set(writer.write(&comes));
                wake.wake();
            })
            .ok()?;
        let stopped = run.stopped.clone();
        own_world(&view.clone(), move |context| {
            let ready = format!("{SCRIPT};sonariWhole.ready({},{})", kind == Kind::Pdf, paper.is_some());
            run_in(&view.clone(), context, &ready, move |answer| {
                let Some(whole) = Whole::told(&answer, kind) else {
                    return;
                };
                let _ = parts.send(Part::Whole(whole));
                match kind {
                    Kind::Image => Rc::new(Bands { view, zoom, whole, parts, waiting, stopped }).ask(0),
                    Kind::Pdf => print(&environment, &view, whole.sheet(paper), !whole.article, whole_page::unfinished(&path), parts),
                }
            });
        });
        Some(run)
    }

    /// Page `id` is as it was before it was taken; `back` hears once that is on the screen.
    pub(in super::super) fn put_back(&self, id: u64, back: Reply<()>) {
        let wake = self.wake;
        self.soon(&back, ());
        let done = move || {
            back.set(());
            wake.wake();
        };
        let Some(view) = self.view(id).cloned() else {
            return done();
        };
        own_world(&view.clone(), move |context| run_in(&view, context, "globalThis.sonariWhole?.back()", move |_| done()));
    }
}

/// Prints `view` into `path` on as many sheets as it takes, `seen` as it looks on the screen.
fn print(environment: &ICoreWebView2Environment, view: &ICoreWebView2, sheet: Sheet, seen: bool, path: PathBuf, parts: Sender<Part>) {
    let settings = || -> windows_core_wv::Result<ICoreWebView2PrintSettings> {
        // SAFETY: This thread's engine makes the settings, which are set here.
        unsafe {
            let set = environment.cast::<ICoreWebView2Environment6>()?.CreatePrintSettings()?;
            set.SetPageWidth(sheet.width)?;
            set.SetPageHeight(sheet.height)?;
            set.SetMarginTop(sheet.margin)?;
            set.SetMarginBottom(sheet.margin)?;
            set.SetMarginLeft(sheet.margin)?;
            set.SetMarginRight(sheet.margin)?;
            set.SetScaleFactor(sheet.scale)?;
            set.SetShouldPrintBackgrounds(true)?;
            set.SetShouldPrintHeaderAndFooter(false)?;
            Ok(set)
        }
    };
    let Ok(set) = settings() else {
        return;
    };
    let page = view.clone();
    let media = if seen { r#"{"media":"screen"}"# } else { r#"{"media":""}"# };
    devtools(view, "Emulation.setEmulatedMedia", media, move || {
        let again = page.clone();
        let handler = PrintToPdfCompletedHandler::create(Box::new(move |result, ok| {
            devtools(&again, "Emulation.setEmulatedMedia", r#"{"media":""}"#, || {});
            let _ = parts.send(Part::Printed(result.is_ok() && ok));
            Ok(())
        }));
        if let Ok(page) = page.cast::<ICoreWebView2_7>() {
            // SAFETY: Prints this thread's page into a file.
            let _ = unsafe { page.PrintToPdf(&HSTRING::from(path.as_os_str()), &set, &handler) };
        }
    });
}
