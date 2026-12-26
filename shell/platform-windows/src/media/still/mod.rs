//! What Mako Media shows that does not play: pictures, pages, comics and words. All of it is only
//! read, never written.
//!
//! A thread of its own opens the file and draws what the window asks for, in the size it is shown
//! in. Nothing larger stays: a photo of 48 MB in memory shows as the 3 MB the window has room for.

mod reads;

use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use finder_core::sort::compare_natural;
use media_core::kinds::{Kind, PICTURES, kind_of};
use media_core::look::Part;
use media_core::pictures::{
    self, Drawing, Gif, Held, Leaves, MovingPng, Picture, Place, Stage, Through,
};
use media_core::texts::{self, Text};
use media_core::{MediaError, documents};
use shell_core::IconBitmap;
use windows::Data::Pdf::PdfDocument;
use windows::Win32::Graphics::Direct2D::ID2D1Factory;
use zip::ZipArchive;

use self::reads::{Com, From, Metafile, Natural, Of, Shut, Wic};
use super::WakeCallback;

/// More of a text than this is not read.
const MOST_WORDS: u64 = 16 << 20;
/// Files that are read whole are at most this large.
const MOST_BYTES: u64 = 512 << 20;
/// The first bytes of a file, which tell what it is.
const HEAD: u64 = 4_096;
/// The first bytes of a page of a comic, which tell how large it is.
const PAGE_HEAD: u64 = 64 << 10;
/// How long after the last drawing what it took goes back to Windows, the whole picture included.
const RESTS_AFTER: Duration = Duration::from_secs(4);
/// How many drawn parts may wait for the window.
const WAITING: usize = 3;

/// How it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Dots, as many as it has.
    Picture,
    /// Lines, which are sharp in any size.
    Drawing,
    /// Sheets of paper, one under the other.
    Pages,
    /// Pictures one under the other.
    Comic,
    Words,
}

/// What a file turned out to be.
#[derive(Debug)]
pub(crate) struct Opened {
    pub shape: Shape,
    /// How large each sheet is, in its own dots, or in those of a display of 96 to the inch.
    pub sheets: Vec<(f32, f32)>,
    pub words: Option<Arc<Text>>,
    /// Its letters stand in columns, all as wide as each other.
    pub in_columns: bool,
    pub moves: bool,
}

/// A part of a sheet to be drawn, when the sheet is `whole` dots large.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Want {
    pub sheet: usize,
    pub whole: (u32, u32),
    pub part: Part,
}

pub(crate) struct Tile {
    pub want: Want,
    pub bitmap: IconBitmap,
    /// Told of those that are a whole sheet.
    pub through: Through,
}

pub(crate) enum Told {
    Opened(Opened),
    Failed(Failure),
    Drawn(Tile),
    /// A picture that moves went round as often as it does, and rests on its last frame.
    Ended,
    /// The pictures of the same folder, in the order the Finder has them.
    Beside(Vec<PathBuf>),
}

#[derive(Debug)]
pub(crate) enum Failure {
    /// It asks for a password.
    Locked,
    Other(MediaError),
}

#[derive(Default)]
struct Asked {
    /// Told anew: what was asked before is of no use any more.
    wants: Option<Vec<Want>>,
    plays: bool,
    ends: bool,
}

#[derive(Default)]
struct Shared {
    asked: Mutex<Asked>,
    news: Condvar,
}

impl Shared {
    fn ask(&self, change: impl FnOnce(&mut Asked)) {
        change(&mut self.asked.lock().unwrap_or_else(PoisonError::into_inner));
        self.news.notify_one();
    }
}

/// The thread that reads one file. It ends when this goes.
pub(crate) struct StillReader {
    shared: Arc<Shared>,
    told: Receiver<Told>,
}

impl StillReader {
    /// With `beside`, the other pictures of its folder are told too.
    pub(crate) fn open(
        path: PathBuf,
        kind: Kind,
        beside: bool,
        wake: WakeCallback,
    ) -> Option<Self> {
        let shared = Arc::new(Shared::default());
        let (tell, told) = sync_channel(WAITING);
        let asked = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("mako-media-still".into())
            .spawn(move || {
                let _com = Com::on_this_thread();
                let tell = Tell { to: tell, wake };
                let _ = work(&path, kind, beside, &asked, &tell);
            })
            .ok()?;
        Some(Self { shared, told })
    }

    pub(crate) fn told(&self) -> Option<Told> {
        self.told.try_recv().ok()
    }

    /// Asks for these parts and no longer for any other.
    pub(crate) fn draw(&self, wants: Vec<Want>) {
        self.shared.ask(|asked| asked.wants = Some(wants));
    }

    /// Lets a picture that moves go on, or holds it.
    pub(crate) fn play(&self, plays: bool) {
        self.shared.ask(|asked| asked.plays = plays);
    }
}

impl Drop for StillReader {
    fn drop(&mut self) {
        // Not waited for: it may be in the middle of a large file.
        self.shared.ask(|asked| asked.ends = true);
    }
}

struct Tell {
    to: SyncSender<Told>,
    wake: WakeCallback,
}

impl Tell {
    /// `None` when nobody listens any more.
    fn say(&self, told: Told) -> Option<()> {
        self.to.send(told).ok()?;
        (self.wake)();
        Some(())
    }
}

/// What `path` is, by its name and, where that is not enough, by how it begins.
pub(crate) fn kind_of_file(path: &Path) -> Kind {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let is_two_things = ["ts", "mts", "mod"]
        .iter()
        .any(|e| extension.eq_ignore_ascii_case(e));
    if !is_two_things && let Some(kind) = kind_of(&extension, b"") {
        return kind;
    }
    let mut head = Vec::new();
    if let Ok(file) = File::open(path) {
        let _ = file.take(HEAD).read_to_end(&mut head);
    }
    kind_of(&extension, &head).unwrap_or(Kind::Film)
}

fn bytes_of(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > MOST_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// A picture that Windows reads, told apart by where it is.
enum Source {
    /// Frame `0` of the file, or of the bytes kept from it.
    System {
        kept: Option<Vec<u8>>,
        frame: u32,
        held: u16,
    },
    /// One that Windows does not read, and `media_core` does.
    Own,
    Lines(Drawing, ID2D1Factory),
    Calls(Metafile),
    Paper(PdfDocument),
    /// The frames of one file, as pages.
    Frames,
    Comic(Box<ZipArchive<File>>, Vec<String>),
    Moves(Moves),
}

/// A picture that moves, and which of its frames shows.
struct Moves {
    film: Film,
    stage: Stage,
    at: usize,
    /// How often it goes round, zero for ever, and how often it did.
    rounds: u32,
    gone: u32,
    /// How long the frame that shows does, and until when.
    lasts: Duration,
    due: Instant,
}

enum Film {
    Gif(Gif),
    Png(MovingPng),
    /// Each of its frames is all of the picture. How long each shows.
    Whole(Vec<u32>),
}

impl Film {
    fn len(&self) -> usize {
        match self {
            Self::Gif(gif) => gif.len(),
            Self::Png(png) => png.len(),
            Self::Whole(paces) => paces.len(),
        }
    }
}

impl Moves {
    fn new(film: Film, size: (u32, u32), rounds: u32) -> Option<Self> {
        Some(Self {
            film,
            stage: Stage::new(size.0, size.1)?,
            at: 0,
            rounds,
            gone: 0,
            lasts: Duration::ZERO,
            due: Instant::now(),
        })
    }

    /// Puts frame `at` on the stage.
    fn show(&mut self, wic: &Wic, path: &Path) -> Option<()> {
        if self.at == 0 {
            self.stage.clear();
        }
        let (place, dots) = match &self.film {
            Film::Gif(gif) => gif.frame(self.at)?,
            Film::Png(png) => {
                let (place, png) = png.frame(self.at)?;
                (place, wic.read(From::Bytes(&png), 0, None)?.pixels)
            }
            Film::Whole(paces) => {
                let picture = wic.read(From::File(path), self.at as u32, None)?;
                let place = Place {
                    x: 0,
                    y: 0,
                    width: picture.width,
                    height: picture.height,
                    for_ms: paces[self.at],
                    leaves: Leaves::Itself,
                    over: false,
                };
                (place, picture.pixels)
            }
        };
        self.stage.put(place, &dots);
        self.lasts = Duration::from_millis(u64::from(place.for_ms));
        Some(())
    }

    fn has_ended(&self) -> bool {
        self.at + 1 == self.film.len() && self.rounds > 0 && self.gone + 1 >= self.rounds
    }

    /// Goes to the next frame; a frame that does not open leaves the one before where it is.
    fn next(&mut self, wic: &Wic, path: &Path) {
        self.at += 1;
        if self.at == self.film.len() {
            self.at = 0;
            self.gone = self.gone.saturating_add(1);
        }
        let _ = self.show(wic, path);
        // Late, it goes on from now instead of hurrying after the time.
        self.due = (self.due + self.lasts).max(Instant::now());
    }

    /// Goes on from where it was held or, once it ended, from the start.
    fn starts(&mut self, wic: &Wic, path: &Path) {
        if self.has_ended() {
            (self.at, self.gone) = (0, 0);
            let _ = self.show(wic, path);
        }
        self.due = Instant::now() + self.lasts;
    }
}

struct Reads {
    path: PathBuf,
    wic: Wic,
    source: Source,
    /// The sheet a part was last drawn of, whole.
    whole: Option<(usize, Picture)>,
}

fn failed(path: &Path) -> Failure {
    let path = path.to_string_lossy().into_owned();
    Failure::Other(if Path::new(&path).exists() {
        MediaError::UnsupportedFormat { detail: path }
    } else {
        MediaError::NotFound { path }
    })
}

/// Reads and draws until nobody asks any more, which `None` tells.
fn work(path: &Path, kind: Kind, beside: bool, shared: &Shared, tell: &Tell) -> Option<()> {
    if kind == Kind::Text {
        tell.say(match words(path) {
            Some((text, in_columns)) => Told::Opened(Opened {
                shape: Shape::Words,
                sheets: Vec::new(),
                words: Some(Arc::new(text)),
                in_columns,
                moves: false,
            }),
            None => Told::Failed(failed(path)),
        })?;
        let asked = shared.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let (asked, _) = shared
            .news
            .wait_timeout_while(asked, RESTS_AFTER, |asked| !asked.ends)
            .unwrap_or_else(PoisonError::into_inner);
        if !asked.ends {
            drop(asked);
            crate::dpi::settle_memory();
        }
        return None;
    }
    let Some(wic) = Wic::new() else {
        return tell.say(Told::Failed(failed(path)));
    };
    let (mut reads, opened) = match Reads::open(path, kind, wic) {
        Ok(open) => open,
        Err(failure) => return tell.say(Told::Failed(failure)),
    };
    // With nothing else to show, one that cannot be drawn did not open.
    let mut is_all = opened.sheets.len() == 1;
    tell.say(Told::Opened(opened))?;
    let mut folder = beside.then(|| path.parent()).flatten();
    let mut view: Option<Want> = None;
    let mut queue = VecDeque::new();
    let mut plays = false;
    let mut rests = Some(Instant::now() + RESTS_AFTER);
    loop {
        let due = match &reads.source {
            Source::Moves(moves) if plays && view.is_some() => Some(moves.due),
            _ => None,
        };
        // Before it rests, once: who else is in the folder.
        let looks_around = folder.is_some() && view.is_some();
        let now = (!queue.is_empty() || looks_around).then(Instant::now);
        let until = [now, due, rests].into_iter().flatten().min();
        let mut asked = shared.asked.lock().unwrap_or_else(PoisonError::into_inner);
        while asked.wants.is_none() && asked.plays == plays && !asked.ends {
            let Some(until) = until else {
                asked = shared
                    .news
                    .wait(asked)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                break;
            };
            asked = shared
                .news
                .wait_timeout(asked, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if asked.ends {
            return None;
        }
        if let Some(wants) = asked.wants.take() {
            queue = VecDeque::from(wants);
        }
        let starts = asked.plays && !plays;
        plays = asked.plays;
        drop(asked);
        if starts && let Source::Moves(moves) = &mut reads.source {
            moves.starts(&reads.wic, &reads.path);
        }

        let now = Instant::now();
        if let Some(want) = queue.pop_front() {
            view = Some(want);
            rests = Some(now + RESTS_AFTER);
            if let Some(tile) = reads.draw(want) {
                is_all = false;
                tell.say(Told::Drawn(tile))?;
            } else if is_all {
                return tell.say(Told::Failed(failed(path)));
            }
        } else if let Source::Moves(moves) = &mut reads.source
            && due.is_some_and(|due| now >= due)
        {
            if moves.has_ended() {
                plays = false;
                shared.ask(|asked| asked.plays = false);
                tell.say(Told::Ended)?;
                continue;
            }
            moves.next(&reads.wic, &reads.path);
            if let Some(tile) = view.and_then(|want| reads.draw(want)) {
                tell.say(Told::Drawn(tile))?;
            }
        } else if let Some(folder) = folder.take_if(|_| looks_around) {
            tell.say(Told::Beside(pictures_in(folder)))?;
        } else if rests.is_some_and(|rests| now >= rests) {
            rests = None;
            reads.whole = None;
            crate::dpi::settle_memory();
        }
    }
}

impl Reads {
    fn open(path: &Path, kind: Kind, wic: Wic) -> Result<(Self, Opened), Failure> {
        let is_locked = |why| match why {
            Shut::Locked => Failure::Locked,
            Shut::Broken => failed(path),
        };
        let (source, shape, sheets) = match kind {
            Kind::Pages => {
                let pages = reads::pages(path).map_err(is_locked)?;
                let sizes = reads::page_sizes(&pages);
                (Source::Paper(pages), Shape::Pages, sizes)
            }
            Kind::Comic => comic(path, &wic).ok_or_else(|| failed(path))?,
            _ => picture(path, &wic).ok_or_else(|| failed(path))?,
        };
        if sheets.is_empty() {
            return Err(failed(path));
        }
        let opened = Opened {
            shape,
            sheets,
            words: None,
            in_columns: false,
            moves: matches!(source, Source::Moves(_)),
        };
        let reads = Self {
            path: path.to_path_buf(),
            wic,
            source,
            whole: None,
        };
        Ok((reads, opened))
    }

    fn draw(&mut self, want: Want) -> Option<Tile> {
        let Want { sheet, whole, part } = want;
        let is_whole = part == Part::whole(whole);
        let picture = match &mut self.source {
            Source::Lines(drawing, draws) => self.wic.draw(draws, drawing, whole, part)?,
            Source::Calls(metafile) => metafile.draw(whole, part)?,
            Source::Paper(pages) => self.wic.page(pages, sheet as u32, whole, part)?,
            Source::Moves(moves) => pictures::scaled(&moves.stage.shows, whole, part)?,
            _ => {
                let ready = self.whole.as_ref().is_some_and(|(of, _)| *of == sheet);
                let small = (is_whole && !ready)
                    .then(|| self.read(sheet, Some(whole)))
                    .flatten();
                if let Some(small) = small {
                    small
                } else {
                    if !ready {
                        self.whole = None;
                        self.whole = Some((sheet, self.read(sheet, None)?));
                    }
                    let (_, picture) = self.whole.as_ref()?;
                    pictures::scaled(picture, whole, part)?
                }
            }
        };
        let through = if is_whole {
            pictures::seen_through(&picture)
        } else {
            Through::No
        };
        Some(Tile {
            want,
            bitmap: IconBitmap::new(picture.width, picture.height, picture.pixels),
            through,
        })
    }

    /// Reads a sheet that is a picture: as it is or, when Windows can on its way, as small as
    /// `fit`, for which `None` tells that it cannot.
    fn read(&mut self, sheet: usize, fit: Option<(u32, u32)>) -> Option<Picture> {
        let page;
        let (from, frame, told) = match &mut self.source {
            Source::System { kept, frame, held } => {
                let from = kept.as_deref().map_or(From::File(&self.path), From::Bytes);
                (from, *frame, Some(*held))
            }
            Source::Frames => (From::File(&self.path), sheet as u32, None),
            Source::Comic(pages, names) => {
                page = part_of(pages, names.get(sheet)?)?;
                (From::Bytes(&page), 0, None)
            }
            Source::Own => {
                return if fit.is_none() { own(&self.path) } else { None };
            }
            _ => return None,
        };
        let natural = self.wic.natural(from, frame)?;
        let held = told.unwrap_or(natural.held);
        let small = match fit {
            // Larger than it is: that is made from the whole of it.
            Some(fit) if fit.0 > natural.size.0 || fit.1 > natural.size.1 => return None,
            Some(fit) if pictures::lies(held) => Some((fit.1, fit.0)),
            fit => fit,
        };
        let picture = self.wic.read(from, frame, small)?;
        Some(pictures::upright(picture, held))
    }
}

fn own(path: &Path) -> Option<Picture> {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    match pictures::read(&bytes_of(path)?, &extension)? {
        Held::Picture(picture) => Some(picture),
        Held::File(_) => None,
    }
}

type Sheets = (Source, Shape, Vec<(f32, f32)>);

fn sheet((w, h): (u32, u32)) -> (f32, f32) {
    (w as f32, h as f32)
}

/// One picture of what Windows reads.
fn system(wic: &Wic, kept: Option<Vec<u8>>, path: &Path, frame: u32) -> Option<Sheets> {
    let from = kept.as_deref().map_or(From::File(path), From::Bytes);
    let Natural { size, held } = wic.natural(from, frame)?;
    let source = Source::System { kept, frame, held };
    Some((source, Shape::Picture, vec![sheet(size)]))
}

fn moving(wic: &Wic, path: &Path, film: Film, size: (u32, u32), rounds: u32) -> Option<Sheets> {
    let mut moves = Moves::new(film, size, rounds)?;
    moves.show(wic, path)?;
    Some((Source::Moves(moves), Shape::Picture, vec![sheet(size)]))
}

fn picture(path: &Path, wic: &Wic) -> Option<Sheets> {
    let extension = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(PAGE_HEAD)
        .read_to_end(&mut head)
        .ok()?;
    let begins = |with: &[u8]| head.starts_with(with);
    match extension.as_str() {
        "svg" | "svgz" => {
            let lines = pictures::drawing(&bytes_of(path)?)?;
            let size = (lines.width, lines.height);
            return Some((
                Source::Lines(lines, reads::draws()?),
                Shape::Drawing,
                vec![size],
            ));
        }
        "emf" | "wmf" => {
            let calls = Metafile::read(path, &bytes_of(path)?)?;
            let size = calls.size;
            return Some((Source::Calls(calls), Shape::Drawing, vec![size]));
        }
        // Paintings: their program keeps in them what they look like.
        "kra" | "ora" => {
            let mut parts = ZipArchive::new(File::open(path).ok()?).ok()?;
            let shown = ["mergedimage.png", "preview.png", "Thumbnails/thumbnail.png"]
                .iter()
                .find_map(|name| part_of(&mut parts, name))?;
            return system(wic, Some(shown), path, 0);
        }
        _ => {}
    }
    if begins(b"GIF8")
        && let Some(gif) = Gif::read(bytes_of(path)?)
        && gif.len() > 1
    {
        let (size, rounds) = ((gif.width, gif.height), gif.rounds);
        return moving(wic, path, Film::Gif(gif), size, rounds);
    }
    if begins(b"\x89PNG")
        && head.windows(4).any(|w| w == b"acTL")
        && let Some(png) = MovingPng::read(bytes_of(path)?)
    {
        let (size, rounds) = ((png.width, png.height), png.rounds);
        return moving(wic, path, Film::Png(png), size, rounds);
    }
    if let Some(holds) = wic.holds(From::File(path)) {
        let natural = |i| wic.natural(From::File(path), i).map(|n| n.size);
        match holds.kind {
            Of::Pages => {
                let sheets = (0..holds.frames).filter_map(natural).map(sheet).collect();
                return Some((Source::Frames, Shape::Comic, sheets));
            }
            Of::Moves => {
                let (paces, rounds) = wic.paces(From::File(path))?;
                return moving(wic, path, Film::Whole(paces), natural(0)?, rounds);
            }
            Of::Sizes => {
                let largest = (0..holds.frames).max_by_key(|&i| natural(i))?;
                return system(wic, None, path, largest);
            }
            Of::One => {
                if let Some(one) = system(wic, None, path, 0) {
                    return Some(one);
                }
            }
        }
    }
    match pictures::read(&bytes_of(path)?, &extension)? {
        Held::Picture(picture) => {
            let size = sheet((picture.width, picture.height));
            Some((Source::Own, Shape::Picture, vec![size]))
        }
        Held::File(bytes) => system(wic, Some(bytes), path, 0),
    }
}

fn part_of(parts: &mut ZipArchive<File>, name: &str) -> Option<Vec<u8>> {
    let part = parts.by_name(name).ok()?;
    let mut bytes = Vec::new();
    part.take(MOST_BYTES).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The pages of a comic, which are the pictures in an archive by their names.
fn comic(path: &Path, wic: &Wic) -> Option<Sheets> {
    let mut parts = ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut names: Vec<String> = parts
        .file_names()
        .flatten()
        .filter(|name| {
            let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
            // The Mac leaves notes of its own next to each file.
            PICTURES.contains(&extension.to_ascii_lowercase().as_str())
                && !name.starts_with("__MACOSX/")
        })
        .map(|name| name.into_owned())
        .collect();
    names.sort_by(|a, b| compare_natural(a, b));
    let mut sheets = Vec::with_capacity(names.len());
    names.retain(|name| {
        let mut head = Vec::new();
        if let Ok(part) = parts.by_name(name) {
            let _ = part.take(PAGE_HEAD).read_to_end(&mut head);
        }
        let size = pictures::size_of(&head).or_else(|| {
            let page = part_of(&mut parts, name)?;
            wic.natural(From::Bytes(&page), 0).map(|n| n.size)
        });
        sheets.extend(size.map(sheet));
        size.is_some()
    });
    Some((Source::Comic(Box::new(parts), names), Shape::Comic, sheets))
}

/// The pictures of a folder in the order of their names.
fn pictures_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(files) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = files
        .flatten()
        .filter(|file| {
            let name = PathBuf::from(file.file_name());
            let extension = name.extension().unwrap_or_default().to_string_lossy();
            PICTURES.contains(&extension.to_ascii_lowercase().as_str())
                && file.file_type().is_ok_and(|kind| !kind.is_dir())
        })
        .map(|file| (file.file_name().to_string_lossy().into_owned(), file.path()))
        .collect();
    found.sort_by(|a, b| compare_natural(&a.0, &b.0));
    found.into_iter().map(|(_, path)| path).collect()
}

/// The words of a file, and whether they stand in columns.
fn words(path: &Path) -> Option<(Text, bool)> {
    let extension = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let some = |file: File| {
        let mut bytes = Vec::new();
        file.take(MOST_WORDS).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    };
    let (body, in_columns) = match extension.as_str() {
        "docx" | "docm" | "odt" | "epub" | "pptx" | "pptm" | "odp" | "xlsx" | "xlsm" | "ods" => {
            let mut parts = ZipArchive::new(file).ok()?;
            let names: Vec<String> = parts
                .file_names()
                .flatten()
                .map(|name| name.into_owned())
                .collect();
            let words =
                documents::words_in(&extension, &names, &mut |name| part_of(&mut parts, name))?;
            return Some((Text::new(words, false), false));
        }
        "rtf" => (texts::rich(&some(file)?), false),
        "fb2" => (documents::fiction(&texts::words_of(&some(file)?)), false),
        "nfo" | "diz" => (texts::drawn_words(&some(file)?), true),
        _ => (texts::words_of(&some(file)?), true),
    };
    Some((Text::new(body, len > MOST_WORDS), in_columns))
}

#[cfg(test)]
mod tests;
