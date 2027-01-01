//! The whole of a page in one file, a picture or a PDF, down to its end. While it is taken the page is
//! behind a picture of what was seen of it, and hears nothing of the mouse.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use mako_ui::geom::RectF;
use shell_core::IconBitmap;
use shell_core::sonari::downloads::DownloadState;
use shell_core::SonariStrings;
use shell_core::sonari::settings::{CaptureKeys, CapturePaper, CapturePlace, site_key};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IPAPERSIZE, LOCALE_RETURN_NUMBER};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR, IWICBitmapEncoder, IWICBitmapFrameEncode, IWICBitmapSource,
    IWICImagingFactory, WICBitmapEncoderNoCache, WICConvertBitmapSource, WICDecodeMetadataCacheOnLoad, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::core::{HSTRING, PCWSTR};

use super::dialogs::{self, Reply};
use super::web::Run;
use super::reader_ui::segment;
use super::{SonariApp, image, in_parts, menus, now_secs, picture};
use crate::app_kit::clipboard;
use crate::app_window::{AppWakeHandle, MakoAppWindow};
use crate::comp_backdrop::TopLayer;

/// How tall a band of the picture is at most, in pixels of the screen: much under what a graphics card
/// takes in one texture, and little enough to be handed over between two frames.
const BAND: f64 = 2400.0;
/// The tallest picture: more than this many programs do not open.
const TALLEST: f64 = 65_000.0;
/// The tallest sheet a PDF can have, in CSS pixels (200 inches), and how many there are at most.
const SHEET: f64 = 19_200.0;
const SHEETS: f64 = 20.0;
/// CSS pixels in an inch.
const INCH: f64 = 96.0;
/// What is left empty around the page on paper, in inches: printers do not reach its edge.
const MARGIN: f64 = 0.4;
/// The largest picture that is copied as one, in pixels: a larger one is copied as its file.
const COPIED: u64 = 40_000_000;
/// With no word of the page for so long, it is given up.
const PATIENCE: Duration = Duration::from_secs(25);
/// So long is waited for the picture over the page, and for the page to be as it was.
pub(super) const SOON: Duration = Duration::from_millis(1800);
/// The longest name given to a file, in letters.
const LONGEST_NAME: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Image,
    Pdf,
}

impl Kind {
    pub(super) fn ending(self) -> &'static str {
        match self {
            Self::Image => "png",
            Self::Pdf => "pdf",
        }
    }
}

/// The paper printers have where the person is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Paper {
    A4,
    Letter,
}

impl Paper {
    /// By the country Windows was told of.
    pub(super) fn here() -> Self {
        let mut told = [0u16; 2];
        // SAFETY: Reads a number, as long as the two units it is given, of the user's own settings.
        unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IPAPERSIZE | LOCALE_RETURN_NUMBER, Some(&mut told)) };
        // Letter and Legal, which go together; the others are A3 and A4.
        if matches!(told[0], 1 | 5) { Self::Letter } else { Self::A4 }
    }

    pub(super) fn name(self, t: &SonariStrings) -> &'static str {
        match self {
            Self::A4 => t.capture_a4,
            Self::Letter => t.capture_letter,
        }
    }

    /// In inches.
    fn size(self) -> (f64, f64) {
        match self {
            Self::A4 => (210.0 / 25.4, 297.0 / 25.4),
            Self::Letter => (8.5, 11.0),
        }
    }
}

/// How a page is put on paper, in inches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sheet {
    pub width: f64,
    pub height: f64,
    pub margin: f64,
    /// How large what is in the page is, 1 as on the screen.
    pub scale: f64,
}

/// How big a page is, in CSS pixels, and how many of the screen's each has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Whole {
    pub width: f64,
    pub height: f64,
    pub dense: f64,
    /// It goes on after what is taken of it.
    pub cut: bool,
    /// It is the article Reader shows, which has a form of its own on paper.
    pub article: bool,
}

impl Whole {
    /// What `whole_page.js` answered.
    pub(super) fn told(answer: &str, kind: Kind) -> Option<Self> {
        let answer: serde_json::Value = serde_json::from_str(answer).ok()?;
        let of = |name: &str| answer.pointer("/result/value")?.get(name)?.as_f64().filter(|size| *size > 0.0);
        let (width, height, dense) = (of("width")?.ceil(), of("height")?.ceil(), of("dense")?);
        let most = match kind {
            Kind::Image => (TALLEST / dense).floor(),
            Kind::Pdf => SHEET * SHEETS,
        };
        let article = answer.pointer("/result/value/article").and_then(serde_json::Value::as_bool) == Some(true);
        Some(Self { width, height: height.min(most), dense, cut: height > most, article })
    }

    /// How tall a band is: the most that is a whole number of the screen's pixels too, or they would
    /// not meet.
    fn step(&self) -> f64 {
        let most = (BAND / self.dense).floor().max(1.0);
        let whole = |step: &f64| *step >= 1.0 && (step * self.dense - (step * self.dense).round()).abs() < 0.001;
        (0..200).map(|less| most - f64::from(less)).find(whole).unwrap_or(most)
    }

    /// Where band `n` begins and how tall it is; none after the last.
    pub(super) fn band(&self, n: usize) -> Option<(f64, f64)> {
        let from = self.step() * n as f64;
        (from < self.height).then(|| (from, self.step().min(self.height - from)))
    }

    /// The sheet it is printed on: one of `paper`, as many as it takes, as wide as the page; or a
    /// single one as tall as the page.
    pub(super) fn sheet(&self, paper: Option<Paper>) -> Sheet {
        let Some(paper) = paper else {
            // One more than it needs, or what is left of a rounding would be on a second one.
            return Sheet { width: self.width / INCH, height: (self.height + 1.0).min(SHEET) / INCH, margin: 0.0, scale: 1.0 };
        };
        let (width, height) = paper.size();
        let scale = if self.article { 1.0 } else { ((width - MARGIN * 2.0) * INCH / self.width).clamp(0.1, 1.0) };
        Sheet { width, height, margin: MARGIN, scale }
    }
}

/// What the page hands over, in its order.
pub(super) enum Part {
    Whole(Whole),
    /// A band of the picture, as DevTools answers.
    Band(String),
    /// Whether the PDF was written.
    Printed(bool),
}

/// What came of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Taken {
    Kept { path: PathBuf, size: u64, cut: bool },
    Failed,
}

/// The name of file `path` until it is whole.
pub(super) fn unfinished(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

/// Writes the file on a thread of its own.
pub(super) struct Writer {
    pub path: PathBuf,
    pub stopped: Arc<AtomicBool>,
    /// How many bands wait to be written.
    pub waiting: Arc<AtomicUsize>,
}

impl Writer {
    pub(super) fn write(&self, parts: &Receiver<Part>) -> Taken {
        let part = unfinished(&self.path);
        let written = self.whole(parts, &part).filter(|_| !self.stopped.load(Ordering::Acquire));
        let kept = written.and_then(|cut| {
            let size = fs::metadata(&part).ok().map(|file| file.len()).filter(|size| *size > 0)?;
            fs::rename(&part, &self.path).ok()?;
            Some(Taken::Kept { path: self.path.clone(), size, cut })
        });
        kept.unwrap_or_else(|| {
            let _ = fs::remove_file(&part);
            Taken::Failed
        })
    }

    /// Writes all of it into `part`. Whether the page went on after it.
    fn whole(&self, parts: &Receiver<Part>, part: &Path) -> Option<bool> {
        let Part::Whole(whole) = parts.recv_timeout(PATIENCE).ok()? else {
            return None;
        };
        match parts.recv_timeout(PATIENCE).ok()? {
            Part::Printed(ok) => ok.then_some(whole.cut),
            Part::Band(first) => {
                // SAFETY: Paired with the `CoUninitialize` below, after all made in between is gone.
                let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                let written = self.bands(first, whole, parts, part);
                if ready {
                    // SAFETY: As above.
                    unsafe { CoUninitialize() };
                }
                written.map(|()| whole.cut)
            }
            Part::Whole(_) => None,
        }
    }

    fn bands(&self, first: String, whole: Whole, parts: &Receiver<Part>, part: &Path) -> Option<()> {
        // SAFETY: Plain WIC calls on objects made here, on this thread's apartment.
        let factory: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let mut picture: Option<Lines> = None;
        let mut band = first;
        for n in 0.. {
            let (bytes, wide, tall) = pixels_of(&factory, &band)?;
            let to = match &mut picture {
                Some(there) => there,
                None => picture.insert(Lines::new(&factory, part, wide, whole.lines(wide))?),
            };
            to.put(&bytes, wide, tall)?;
            self.waiting.fetch_sub(1, Ordering::AcqRel);
            if whole.band(n + 1).is_none() {
                break;
            }
            let Part::Band(next) = parts.recv_timeout(PATIENCE).ok()? else {
                return None;
            };
            band = next;
        }
        picture?.end()
    }
}

impl Whole {
    /// How many lines the picture has, `wide` pixels wide.
    fn lines(&self, wide: u32) -> u32 {
        (self.height * f64::from(wide) / self.width).round().max(1.0) as u32
    }
}

/// The pixels of a band, blue first and three bytes each, and its size.
fn pixels_of(factory: &IWICImagingFactory, answer: &str) -> Option<(Vec<u8>, u32, u32)> {
    let answer: serde_json::Value = serde_json::from_str(answer).ok()?;
    let png = picture::unbase64(answer.get("data")?.as_str()?)?;
    let stream = image::stream_of(&png)?;
    // SAFETY: Plain WIC calls on objects made here, on this thread's apartment; the pixels go into a
    // buffer with a line of three bytes a pixel for each of the band's.
    unsafe {
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad).ok()?;
        let band: IWICBitmapSource = WICConvertBitmapSource(&GUID_WICPixelFormat24bppBGR, &decoder.GetFrame(0).ok()?).ok()?;
        let (mut wide, mut tall) = (0, 0);
        band.GetSize(&mut wide, &mut tall).ok()?;
        let mut bytes = vec![0u8; wide as usize * 3 * tall as usize];
        let all = WICRect { X: 0, Y: 0, Width: wide as i32, Height: tall as i32 };
        band.CopyPixels(&all, wide * 3, &mut bytes).ok()?;
        Some((bytes, wide, tall))
    }
}

/// A PNG file written from its top, some lines at a time.
struct Lines {
    encoder: IWICBitmapEncoder,
    frame: IWICBitmapFrameEncode,
    wide: u32,
    /// How many are still to come.
    left: u32,
    last: Vec<u8>,
}

impl Lines {
    fn new(factory: &IWICImagingFactory, path: &Path, wide: u32, tall: u32) -> Option<Self> {
        // SAFETY: Plain WIC calls on objects made here, on this thread's apartment.
        unsafe {
            let file = factory.CreateStream().ok()?;
            file.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0).ok()?;
            let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).ok()?;
            encoder.Initialize(&file, WICBitmapEncoderNoCache).ok()?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()).ok()?;
            let frame = frame?;
            frame.Initialize(None).ok()?;
            frame.SetSize(wide, tall).ok()?;
            let mut format = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format).ok()?;
            (format == GUID_WICPixelFormat24bppBGR).then_some(Self { encoder, frame, wide, left: tall, last: Vec::new() })
        }
    }

    /// The next `tall` lines, as many of them as there is room for.
    fn put(&mut self, bytes: &[u8], wide: u32, tall: u32) -> Option<()> {
        let (line, lines) = (self.wide as usize * 3, tall.min(self.left));
        let there = bytes.get(..line * lines as usize).filter(|_| wide == self.wide)?;
        if lines > 0 {
            // SAFETY: `there` has `lines` lines of `line` bytes.
            unsafe { self.frame.WritePixels(lines, line as u32, there) }.ok()?;
            self.last = there[there.len() - line..].to_vec();
            self.left -= lines;
        }
        Some(())
    }

    /// A line or two may be missing, from roundings.
    fn end(mut self) -> Option<()> {
        while self.left > 0 {
            let last = std::mem::take(&mut self.last);
            self.put(&last, self.wide, 1)?;
        }
        // SAFETY: The end of what was made in `new`.
        unsafe {
            self.frame.Commit().ok()?;
            self.encoder.Commit().ok()
        }
    }
}

/// Puts the file at `path` on the clipboard, without holding the window: a picture as one, to be
/// pasted where files are not taken, and the others as files. `copied` hears whether it is there.
fn copy_away(path: PathBuf, copied: Option<Reply<bool>>, wake: AppWakeHandle) {
    let _ = std::thread::Builder::new().name("sonari-copy".into()).spawn(move || {
        // SAFETY: Paired with the `CoUninitialize` below, on this thread.
        let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let picture = fs::read(&path).ok().filter(|bytes| is_copied_as_picture(bytes));
        let there = picture.is_some_and(|png| clipboard::set_picture(&png)) || clipboard::set_file(&path);
        if ready {
            // SAFETY: As above.
            unsafe { CoUninitialize() };
        }
        if let Some(copied) = copied {
            copied.set(there);
            wake.wake();
        }
    });
}

/// Whether the file with `bytes` is a PNG that is not too large to be handed over as a picture.
fn is_copied_as_picture(bytes: &[u8]) -> bool {
    let side = |at: usize| bytes.get(at..at + 4).and_then(|side| side.try_into().ok()).map(|side| u64::from(u32::from_be_bytes(side)));
    bytes.starts_with(b"\x89PNG") && side(16).zip(side(20)).is_some_and(|(wide, tall)| wide * tall <= COPIED)
}

/// What the file of the page `title` at `url` is called: Windows keeps some signs for itself, and some
/// names.
pub(super) fn file_name(title: &str, url: &str, app: &str, kind: Kind) -> String {
    let fine = |c: char| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c };
    let clean = |words: &str| {
        let words: String = words.chars().map(fine).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        let short: String = words.chars().take(LONGEST_NAME).collect();
        short.trim_matches(['.', ' ']).to_string()
    };
    let own = |name: &str| {
        let first = name.split('.').next().unwrap_or_default().trim().to_ascii_uppercase();
        let numbered = |of: &str| first.strip_prefix(of).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
        ["CON", "PRN", "AUX", "NUL"].contains(&first.as_str()) || numbered("COM") || numbered("LPT")
    };
    let name = [clean(title), clean(&site_key(url).unwrap_or_default())].into_iter().find(|name| !name.is_empty() && !own(name));
    format!("{}.{}", name.as_deref().unwrap_or(app), kind.ending())
}

/// A page being taken whole.
pub(super) struct Taking {
    tab: u64,
    kind: Kind,
    /// The paper it goes on, sheet after sheet; none on a single one.
    paper: Option<Paper>,
    url: String,
    /// Where the page is: moved or made another size, it is given up.
    page: RectF,
    /// Where the file goes, being asked.
    asked: Option<Reply<Option<String>>>,
    path: Option<PathBuf>,
    /// The picture that goes over it, asked for.
    cover: Option<Reply<Option<IconBitmap>>>,
    run: Option<Run>,
    /// It is over, and being put back.
    back: Option<Reply<()>>,
}

impl SonariApp {
    /// Whether the page in front can be taken.
    pub(super) fn can_take_page(&self) -> bool {
        self.page_in_front().is_some_and(|id| !self.errors.contains_key(&id))
    }

    /// Takes the page in front whole.
    pub(super) fn take_page(&mut self, window: &mut MakoAppWindow, kind: Kind) {
        if self.taking.is_some() || !self.can_take_page() {
            return;
        }
        self.end_hiding(window, true);
        let Some((tab, title, url)) = self.page_in_front().and_then(|id| self.tabs.get(id)).map(|tab| (tab.id, tab.title.clone(), tab.url.clone())) else {
            return;
        };
        let name = file_name(&title, &url, self.strings().app_title, kind);
        let home = || std::env::var("USERPROFILE").map(|home| format!(r"{home}\Downloads")).unwrap_or_default();
        let set = self.settings();
        let (place, paper) = (set.captures.place, (kind == Kind::Pdf && set.captures.paper == CapturePaper::Sheets).then(Paper::here));
        // A folder that is no longer there gives way to that of downloads.
        let own = Some(&set.captures.folder).filter(|folder| place == CapturePlace::Folder && Path::new(folder).is_dir());
        let folder = own.or(Some(&set.download_folder)).filter(|folder| !folder.is_empty()).cloned();
        let asks = place == CapturePlace::Ask || place == CapturePlace::Downloads && set.downloads_ask;
        let path = Path::new(&folder.or_else(|| self.web.downloads_folder(tab)).unwrap_or_else(home)).join(name);
        let mut taking = Taking { tab, kind, paper, url, page: self.layout.page, asked: None, path: None, cover: None, run: None, back: None };
        if asks {
            let asked: Reply<Option<String>> = Reply::default();
            taking.asked = Some(asked.clone());
            let suggested = path.to_string_lossy().into_owned();
            dialogs::ask(window.hwnd(), window.wake_handle(), move |owner| asked.set(dialogs::save_file(owner, &suggested)));
        } else {
            taking.path = Some(in_parts::free_name(&path));
        }
        self.taking = Some(taking);
        self.taking_goes_on(window);
    }

    /// The keys for the whole page: what they do is one of the settings.
    pub(super) fn take_page_by_keys(&mut self, window: &mut MakoAppWindow) {
        match self.settings().captures.keys {
            CaptureKeys::Image => self.take_page(window, Kind::Image),
            CaptureKeys::Pdf => self.take_page(window, Kind::Pdf),
            CaptureKeys::Ask if self.taking.is_none() && self.can_take_page() => {
                self.close_popovers();
                self.blur_address();
                let read = self.page_in_front().is_some_and(|id| self.reader.is_open(id));
                let button = if read { segment(self.layout.address) } else { self.layout.page_menu };
                // With no toolbar there is no button either.
                let shown = button.width > 0.0 && self.full_screen.is_none() && !self.is_bare();
                let at = if shown { button } else { RectF::new(self.layout.page.x, self.layout.page.y, 1.0, 1.0) };
                self.menu_below(at, menus::page_kinds(self.strings()));
            }
            CaptureKeys::Ask => {}
        }
    }

    /// Goes on with the page being taken as far as it can: called as the window hears of anything.
    pub(super) fn taking_goes_on(&mut self, window: &mut MakoAppWindow) {
        let front = self.page_in_front();
        let page = self.layout.page;
        let words = self.strings();
        if self.copied.take() == Some(true) {
            self.say(words.capture_copied);
        }
        let Some(taking) = self.taking.as_mut() else {
            return;
        };
        if let Some(asked) = &taking.asked {
            let Some(answer) = asked.take() else {
                return;
            };
            let Some(path) = answer else {
                self.taking = None;
                return;
            };
            let path = PathBuf::from(path);
            let ends = path.extension().is_some_and(|end| end.eq_ignore_ascii_case(taking.kind.ending()));
            taking.path = Some(if ends { path } else { in_parts::free_name(&PathBuf::from(format!("{}.{}", path.display(), taking.kind.ending()))) });
            (taking.asked, taking.page) = (None, page);
        }
        let away = front != Some(taking.tab) || page != taking.page;
        if let Some(back) = &taking.back {
            if away || back.take().is_some() {
                self.taking = None;
                self.uncover();
            }
            return;
        }
        if away {
            // What it is of is out of sight, where the engine draws nothing of it.
            if let Some(run) = &taking.run {
                run.stop();
            }
            let tab = taking.tab;
            self.taking = None;
            self.web.put_back(tab, Reply::default());
            self.uncover();
            return self.say(words.page_unsaved);
        }
        let Some(run) = &taking.run else {
            return self.take_covered(window);
        };
        let Some(taken) = run.done.take() else {
            return;
        };
        let back = Reply::default();
        taking.back = Some(back.clone());
        let (tab, url) = (taking.tab, taking.url.clone());
        self.web.put_back(tab, back);
        match taken {
            Taken::Kept { path, size, cut } => {
                self.file_made(window, &url, &path, size);
                if cut {
                    self.say(words.page_cut);
                }
                if self.settings().captures.copy {
                    // That it was cut is told instead of that it was copied.
                    copy_away(path, (!cut).then(|| self.copied.clone()), window.wake_handle());
                }
            }
            Taken::Failed => self.say(words.page_unsaved),
        }
    }

    /// Page `id` gives way to another: what was being taken of it is no longer there.
    pub(super) fn taken_page_began(&mut self, id: u64) {
        if self.taking.as_ref().is_some_and(|taking| taking.tab == id && taking.run.is_some()) {
            let kept = self.taking.as_ref().is_some_and(|taking| taking.back.is_some());
            self.drop_page();
            self.uncover();
            if !kept {
                self.say(self.strings().page_unsaved);
            }
        }
    }

    /// Asks for the picture that goes over the page, puts it there once it came, and begins.
    fn take_covered(&mut self, window: &MakoAppWindow) {
        let words = self.strings();
        let Some(taking) = self.taking.as_mut() else {
            return;
        };
        let (tab, kind, paper) = (taking.tab, taking.kind, taking.paper);
        let picture = match &taking.cover {
            None => {
                let cover = Reply::default();
                taking.cover = Some(cover.clone());
                if self.web.picture_of(tab, cover) {
                    return self.say(words.page_saving);
                }
                None
            }
            Some(cover) => match cover.take() {
                Some(picture) => picture,
                None => return,
            },
        };
        let Some(path) = taking.path.clone() else {
            return;
        };
        if let Some(picture) = picture {
            let cover = self.cover.get_or_insert_with(|| window.top_layer());
            if let Some(cover) = cover {
                cover.set_animated(false);
                let at = self.web.front_bounds();
                let _ = cover.show(at.x, at.y, picture.width, picture.height, &picture.bgra_premul);
            }
        }
        taking.run = self.web.take_whole(tab, kind, paper, path);
        if taking.run.is_none() {
            self.taking = None;
            self.uncover();
            self.say(words.page_unsaved);
        }
    }

    /// Whether the page is behind its picture, where the mouse does nothing.
    pub(super) fn is_page_taken(&self) -> bool {
        self.taking.as_ref().is_some_and(|taking| taking.run.is_some())
    }

    /// The window closes: a page not all taken is given up.
    pub(super) fn drop_page(&mut self) {
        if let Some(run) = self.taking.take().and_then(|taking| taking.run) {
            run.stop();
        }
    }

    fn uncover(&mut self) {
        if let Some(Some(cover)) = self.cover.as_mut() {
            // It keeps no picture while it is out of sight.
            let _ = cover.show(0, 0, 1, 1, &[0]);
            cover.hide();
        }
    }

    /// A file Sonari made of the page at `url` is in, as one that was downloaded.
    pub(super) fn file_made(&mut self, window: &MakoAppWindow, url: &str, path: &Path, size: u64) {
        let (now, kept) = (now_secs(), self.settings().downloads_kept);
        let id = self.library.downloads.start(url, &path.to_string_lossy(), Some(size), now);
        self.library.downloads.finish(id, DownloadState::Completed, now, kept);
        self.file_came(window, id);
    }
}

/// The picture over a page being taken; none until the first, and none where there is no compositor.
pub(super) type Cover = Option<Option<TopLayer>>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn whole(width: f64, height: f64, dense: f64) -> Whole {
        Whole { width, height, dense, cut: false, article: false }
    }

    #[test]
    fn the_bands_meet_and_reach_the_end_of_the_page() {
        for dense in [1.0, 1.25, 1.5, 1.75, 2.0, 0.67, 3.3, 1.15, 1.25 * 1.15] {
            for height in [1.0, 708.0, 2400.0, 2401.0, 30_938.0] {
                let page = whole(1200.0, height, dense);
                let bands: Vec<(f64, f64)> = (0..).map_while(|n| page.band(n)).collect();
                assert_eq!(bands[0].0, 0.0);
                assert!(bands.windows(2).all(|pair| pair[0].0 + pair[0].1 == pair[1].0), "{height} at {dense}");
                assert!(bands.iter().all(|band| band.1 > 0.0 && band.1 * dense <= BAND));
                let pixels = page.step() * dense;
                assert!((pixels - pixels.round()).abs() < 0.001 && pixels > BAND * 0.9, "{pixels} at {dense}");
                let last = bands.last().unwrap();
                assert_eq!(last.0 + last.1, height);
            }
        }
    }

    #[test]
    fn a_page_without_an_end_is_cut() {
        let answer = r#"{"result":{"type":"object","value":{"width":1200,"height":500000.4,"dense":2}}}"#;
        let picture = Whole::told(answer, Kind::Image).unwrap();
        assert_eq!((picture.height, picture.cut), (32_500.0, true));
        assert!(Whole::told(answer, Kind::Pdf).unwrap().cut);
        let short = Whole::told(r#"{"result":{"value":{"width":1200,"height":900.2,"dense":1.5}}}"#, Kind::Pdf).unwrap();
        assert_eq!(short, whole(1200.0, 901.0, 1.5));
        let one = |width: f64, height: f64| Sheet { width, height, margin: 0.0, scale: 1.0 };
        assert_eq!(short.sheet(None), one(12.5, 902.0 / 96.0), "one sheet, as tall as it");
        assert_eq!(whole(960.0, 50_000.0, 1.0).sheet(None), one(10.0, 200.0), "as tall as a sheet can be");
        assert_eq!(Whole::told("", Kind::Image), None);
        assert_eq!(Whole::told(r#"{"exceptionDetails":{}}"#, Kind::Image), None);
    }

    #[test]
    fn a_page_is_as_wide_as_the_sheets_it_goes_on() {
        let page = whole(1200.0, 9000.0, 1.0);
        for (paper, wide, tall) in [(Paper::A4, 8.2677, 11.6929), (Paper::Letter, 8.5, 11.0)] {
            let sheet = page.sheet(Some(paper));
            assert!((sheet.width - wide).abs() < 0.001 && (sheet.height - tall).abs() < 0.001, "{paper:?}");
            let room = (sheet.width - sheet.margin * 2.0) * INCH;
            assert!((sheet.scale * page.width - room).abs() < 0.001, "all of its width is there: {}", sheet.scale);
        }
        assert_eq!(whole(400.0, 900.0, 1.0).sheet(Some(Paper::A4)).scale, 1.0, "nothing is made larger");
        assert_eq!(whole(20_000.0, 900.0, 1.0).sheet(Some(Paper::A4)).scale, 0.1, "the least the engine takes");
        let told = Whole::told(r#"{"result":{"value":{"width":1200,"height":900,"dense":1,"article":true}}}"#, Kind::Pdf).unwrap();
        assert_eq!(told.sheet(Some(Paper::A4)).scale, 1.0, "an article has a form of its own on paper");
    }

    #[test]
    fn a_picture_too_large_to_be_handed_over_is_copied_as_its_file() {
        let png = |wide: u32, tall: u32| [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &wide.to_be_bytes(), &tall.to_be_bytes()].concat();
        assert!(is_copied_as_picture(&png(1200, 15_708)));
        assert!(!is_copied_as_picture(&png(1200, 65_000)));
        assert!(!is_copied_as_picture(b"%PDF-1.7 and so on, long enough"));
        assert!(!is_copied_as_picture(b"\x89PNG"));
    }

    #[test]
    fn a_file_is_called_as_its_page_when_windows_lets_it() {
        let name = |title: &str| file_name(title, "https://www.news.example/a?b", "Sonari", Kind::Image);
        assert_eq!(name("Receita: bolo de fubá / fácil?"), "Receita bolo de fubá fácil.png");
        assert_eq!(name("  \n "), "news.example.png");
        assert_eq!(name("..."), "news.example.png");
        assert_eq!(name("CON"), "news.example.png");
        assert_eq!(name("com1.txt"), "news.example.png");
        assert_eq!(name("Console"), "Console.png");
        assert_eq!(name(&"é".repeat(400)).chars().count(), LONGEST_NAME + 4);
        assert_eq!(file_name("", "", "Sonari", Kind::Pdf), "Sonari.pdf");
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("sonari-whole-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A band of one colour, as DevTools answers.
    fn band(wide: u32, tall: u32, colour: u32) -> Part {
        let png = image::png_of(&IconBitmap::new(wide, tall, vec![colour; (wide * tall) as usize])).unwrap();
        Part::Band(serde_json::json!({"data": shell_core::sonari::extensions::base64(&png)}).to_string())
    }

    fn writer(path: &Path) -> Writer {
        Writer { path: path.to_path_buf(), stopped: Arc::default(), waiting: Arc::new(AtomicUsize::new(9)) }
    }

    #[test]
    fn the_bands_are_one_picture_in_the_file() {
        // SAFETY: For the pictures made here, on this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let folder = folder("bands");
        let path = folder.join("página.png");
        let (send, parts) = channel();
        // Twice as dense: 5000 lines, of which the last band brings one less.
        send.send(Part::Whole(whole(10.0, 2500.0, 2.0))).unwrap();
        send.send(band(20, 2400, 0xFF_FF0000)).unwrap();
        send.send(band(20, 2400, 0xFF_00FF00)).unwrap();
        send.send(band(20, 199, 0xFF_0000FF)).unwrap();
        let Taken::Kept { path: kept, size, cut } = writer(&path).write(&parts) else {
            panic!("nothing was written");
        };
        assert_eq!((kept.as_path(), cut), (path.as_path(), false));
        assert_eq!(size, fs::metadata(&path).unwrap().len());
        let read = image::decode_away(&fs::read(&path).unwrap(), u32::MAX).unwrap();
        assert_eq!((read.width, read.height), (20, 5000));
        let line = |y: usize| read.bgra_premul[y * 20 + 7];
        assert_eq!([line(0), line(2399), line(2400), line(4799), line(4800), line(4999)], [0xFF_FF0000, 0xFF_FF0000, 0xFF_00FF00, 0xFF_00FF00, 0xFF_0000FF, 0xFF_0000FF]);
        assert!(!unfinished(&path).exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_is_left_of_a_page_that_was_not_taken_to_its_end() {
        // SAFETY: For the pictures made here, on this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let folder = folder("stopped");
        let path = folder.join("a.png");
        let empty = || fs::read_dir(&folder).unwrap().next().is_none();
        // The page went before its second band came.
        let (send, parts) = channel();
        send.send(Part::Whole(whole(10.0, 3000.0, 1.0))).unwrap();
        send.send(band(10, 2400, 0xFF_FF0000)).unwrap();
        drop(send);
        assert_eq!(writer(&path).write(&parts), Taken::Failed);
        assert!(empty());
        // Nobody wants it any more.
        let (send, parts) = channel();
        send.send(Part::Whole(whole(10.0, 100.0, 1.0))).unwrap();
        send.send(band(10, 100, 0xFF_FF0000)).unwrap();
        let stopped = writer(&path);
        stopped.stopped.store(true, Ordering::Release);
        assert_eq!(stopped.write(&parts), Taken::Failed);
        assert!(empty());
        // It could not be printed.
        let (send, parts) = channel();
        send.send(Part::Whole(whole(10.0, 100.0, 1.0))).unwrap();
        send.send(Part::Printed(false)).unwrap();
        assert_eq!(writer(&path).write(&parts), Taken::Failed);
        assert!(empty());
        fs::remove_dir_all(folder).unwrap();
    }
}
