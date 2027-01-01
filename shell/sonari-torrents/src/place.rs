//! Where a torrent is on the disk. The engine asks for bytes of file 3; which file of the disk that is,
//! only this knows, by names made safe before ([`Layout`]), so that nothing a torrent says is ever a
//! path.
//!
//! While it comes, the file or the folder has [`UNFINISHED`] after its name, as any file that Sonari
//! brings. Its pieces do not end where files do: what comes of a file that was not chosen goes to a
//! file of its own among the notes (the edges), never to the person's folder.

use std::any::TypeId;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use librqbit::storage::filesystem::FilesystemStorageFactory;
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata};
use shell_core::sonari::downloads::Stopped;
use shell_core::sonari::torrents::{Layout, numbered};

use crate::Hands;
use crate::details::Details;

/// What is after the name of a file, or a folder, that is not whole yet.
pub(crate) const UNFINISHED: &str = ".sonaripart";
/// Files held open at once: a torrent may have thousands.
const MOST_OPEN: usize = 64;
/// Files past which one that is no program is only marked as from the internet, not looked at one by
/// one: Windows looks at it as it is opened.
const MOST_LOOKED_AT: usize = 40;

/// Why the disk said no, as the person is told.
pub(crate) fn why_of(error: &io::Error) -> Stopped {
    match error.raw_os_error() {
        // The handle's disk, or the disk, is full; or the file is more than its disk takes.
        Some(39 | 112 | 223) => Stopped::Space,
        // No such folder, denied, write-protected, in use.
        Some(3 | 5 | 19 | 32) => Stopped::Permission,
        _ => Stopped::Unknown,
    }
}

pub(crate) fn unfinished(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(UNFINISHED);
    name.into()
}

/// `path`, or the first like it that nothing has, nor anything still coming.
fn free(path: PathBuf, folder: bool) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let called = |n| if folder { format!("{name} ({n})") } else { numbered(&name, n) };
    (1..10_000).map(|n| path.with_file_name(called(n))).find(|path| !path.exists() && !unfinished(path).exists()).unwrap_or(path)
}

pub(crate) struct Place {
    hands: Hands,
    layout: Layout,
    sizes: Vec<u64>,
    starts: Vec<u64>,
    chosen: Vec<bool>,
    /// Where it is now: its own name comes last, when it is whole.
    root: RwLock<PathBuf>,
    /// Where it goes.
    to: PathBuf,
    /// The file of what comes of files that were not chosen; gone with its handle for a private
    /// window's.
    edges: PathBuf,
    private: bool,
    open: Mutex<Opened>,
    /// Why the disk last said no.
    broke: Mutex<Option<Stopped>>,
}

#[derive(Default)]
struct Opened {
    files: HashMap<usize, (Arc<File>, bool, u64)>,
    edges: Option<Arc<File>>,
    uses: u64,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Place {
    pub(crate) fn new(hands: Hands, details: &Details, to: PathBuf, chosen: Option<&[usize]>, edges: Option<PathBuf>) -> Self {
        let layout = details.found.layout.clone();
        let count = layout.files.len();
        let (private, own) = (edges.is_none(), std::env::temp_dir().join(format!("sonari-{}-{}.edges", std::process::id(), details.found.hash)));
        Self {
            hands,
            layout,
            sizes: details.found.sizes.clone(),
            starts: details.starts.clone(),
            chosen: (0..count).map(|n| chosen.is_none_or(|chosen| chosen.contains(&n))).collect(),
            root: RwLock::new(unfinished(&to)),
            to,
            edges: edges.unwrap_or(own),
            private,
            open: Mutex::default(),
            broke: Mutex::default(),
        }
    }

    /// How big what was chosen is.
    pub(crate) fn total(&self) -> u64 {
        self.of_chosen().map(|n| self.sizes[n]).sum()
    }

    /// How much of what was chosen is in, `each` being how much is of every file.
    pub(crate) fn received(&self, each: &[u64]) -> u64 {
        self.of_chosen().filter_map(|n| each.get(n)).sum()
    }

    fn of_chosen(&self) -> impl Iterator<Item = usize> {
        self.layout.files.iter().enumerate().filter(|(n, path)| path.is_some() && self.chosen[*n]).map(|(n, _)| n)
    }

    /// Whether anything of it is on the disk.
    pub(crate) fn is_there(&self) -> bool {
        self.root().exists()
    }

    fn root(&self) -> PathBuf {
        self.root.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn path_of(&self, n: usize) -> Option<PathBuf> {
        let inside = self.layout.files.get(n)?.as_deref()?;
        Some(if self.layout.single { self.root() } else { self.root().join(inside) })
    }

    pub(crate) fn take_broke(&self) -> Option<Stopped> {
        lock(&self.broke).take()
    }

    fn noted<T>(&self, done: io::Result<T>) -> io::Result<T> {
        if let Err(error) = &done {
            lock(&self.broke).get_or_insert(why_of(error));
        }
        done
    }

    fn file(&self, n: usize, write: bool) -> io::Result<Arc<File>> {
        let mut open = lock(&self.open);
        open.uses += 1;
        let now = open.uses;
        if !self.chosen[n] {
            if open.edges.is_none() {
                open.edges = Some(Arc::new(self.open_edges(write)?));
            }
            return open.edges.clone().ok_or_else(|| io::ErrorKind::NotFound.into());
        }
        if let Some((file, writes, used)) = open.files.get_mut(&n)
            && (*writes || !write)
        {
            *used = now;
            return Ok(file.clone());
        }
        let path = self.path_of(n).ok_or(io::ErrorKind::NotFound)?;
        if write && let Some(folder) = path.parent().filter(|_| !self.layout.single) {
            std::fs::create_dir_all(folder)?;
        }
        let file = OpenOptions::new().read(true).write(write).create(write).truncate(false).open(path)?;
        if write {
            (self.hands.sparse)(&file);
        }
        let file = Arc::new(file);
        if open.files.len() >= MOST_OPEN
            && let Some(oldest) = open.files.iter().min_by_key(|(_, (.., used))| *used).map(|(n, _)| *n)
        {
            open.files.remove(&oldest);
        }
        open.files.insert(n, (file.clone(), write, now));
        Ok(file)
    }

    fn open_edges(&self, write: bool) -> io::Result<File> {
        /// `FILE_FLAG_DELETE_ON_CLOSE`: of a private window's nothing stays, however it ends.
        const GOES: u32 = 0x0400_0000;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(write)
            .truncate(false)
            .custom_flags(if self.private { GOES } else { 0 })
            .open(&self.edges)?;
        (self.hands.sparse)(&file);
        Ok(file)
    }

    /// Where in the file that has them the bytes at `offset` of file `n` are.
    fn at(&self, n: usize, offset: u64) -> u64 {
        if self.chosen[n] { offset } else { self.starts[n] + offset }
    }

    fn write(&self, n: usize, offset: u64, mut bytes: &[u8]) -> io::Result<()> {
        if self.layout.files[n].is_none() {
            return Ok(());
        }
        let (file, mut at) = (self.file(n, true)?, self.at(n, offset));
        while !bytes.is_empty() {
            let wrote = file.seek_write(bytes, at)?;
            if wrote == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            (bytes, at) = (&bytes[wrote..], at + wrote as u64);
        }
        Ok(())
    }

    fn read(&self, n: usize, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
        if self.layout.files[n].is_none() {
            bytes.fill(0);
            return Ok(());
        }
        let (file, at, mut read) = (self.file(n, false)?, self.at(n, offset), 0);
        while read < bytes.len() {
            match file.seek_read(&mut bytes[read..], at + read as u64)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                more => read += more,
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn put(&self, n: usize, offset: u64, bytes: &[u8]) -> io::Result<()> {
        self.write(n, offset, bytes)
    }

    #[cfg(test)]
    pub(crate) fn get(&self, n: usize, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
        self.read(n, offset, bytes)
    }

    fn sized(&self, n: usize, size: u64) -> io::Result<()> {
        // One that was not chosen is not made.
        if !self.chosen[n] || self.layout.files[n].is_none() {
            return Ok(());
        }
        let file = self.file(n, true)?;
        if file.metadata()?.len() == size { Ok(()) } else { file.set_len(size) }
    }

    /// No file of it is held any more.
    pub(crate) fn shut(&self) {
        let mut open = lock(&self.open);
        open.files.clear();
        if !self.private {
            open.edges = None;
        }
    }

    /// It is whole: all of it is written, it takes its name, and Windows is told where it came from.
    /// Where it is then.
    pub(crate) fn finish(&self) -> Result<PathBuf, Stopped> {
        for n in self.of_chosen() {
            // One with nothing in it is asked for by nobody.
            self.noted(self.file(n, true).and_then(|file| file.sync_data())).map_err(|error| why_of(&error))?;
        }
        self.shut();
        // Marked before it has a name anyone would open.
        for path in self.of_chosen().filter_map(|n| self.path_of(n)) {
            (self.hands.vouch)(&path, true);
        }
        let to = free(self.to.clone(), !self.layout.single);
        renamed(&self.root(), &to).map_err(|error| why_of(&error))?;
        *self.root.write().unwrap_or_else(PoisonError::into_inner) = to.clone();
        let mut left = 0;
        for (at, n) in self.of_chosen().enumerate() {
            let Some(path) = self.path_of(n) else {
                continue;
            };
            let light = at >= MOST_LOOKED_AT && !may_run(&path);
            left += usize::from(light || (self.hands.vouch)(&path, false));
        }
        if left == 0 { Err(Stopped::Blocked) } else { Ok(to) }
    }

    /// What came of it goes, and only that: what somebody else put there stays, and its folder.
    pub(crate) fn erase(&self) {
        self.shut();
        let root = self.root();
        if self.layout.single {
            let _ = std::fs::remove_file(root);
            return;
        }
        let mut folders: Vec<PathBuf> = Vec::new();
        for n in 0..self.layout.files.len() {
            if let Some(path) = self.path_of(n) {
                let _ = std::fs::remove_file(&path);
                folders.extend(path.ancestors().skip(1).take_while(|folder| folder.starts_with(&root)).map(Path::to_path_buf));
            }
        }
        folders.sort_by_key(|folder| std::cmp::Reverse(folder.as_os_str().len()));
        folders.dedup();
        for folder in folders {
            // Only an empty one goes.
            let _ = std::fs::remove_dir(folder);
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if self.private {
            lock(&self.open).edges = None;
        }
    }
}

/// The antivirus, or the indexer, may hold for a moment what was just written.
fn renamed(from: &Path, to: &Path) -> io::Result<()> {
    let mut waits = [50, 100, 200, 400, 800, 1600, 3000].into_iter();
    loop {
        match std::fs::rename(from, to) {
            Err(error) if matches!(error.raw_os_error(), Some(5 | 32 | 33)) => match waits.next() {
                Some(wait) => std::thread::sleep(Duration::from_millis(wait)),
                None => return Err(error),
            },
            done => return done,
        }
    }
}

/// Whether a file of this name may do something once opened, or hold others that may.
fn may_run(path: &Path) -> bool {
    const KINDS: &[&str] = &[
        "exe", "msi", "msp", "msix", "appx", "com", "scr", "pif", "cpl", "dll", "sys", "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "jar", "lnk", "url", "reg", "inf", "chm", "iso", "img",
        "vhd", "vhdx", "zip", "rar", "7z", "cab", "tar", "gz", "docm", "xlsm", "pptm", "xll", "html", "htm", "svg",
    ];
    let end = path.extension().map(|end| end.to_string_lossy().to_ascii_lowercase());
    end.is_some_and(|end| KINDS.contains(&end.as_str()))
}

// ----- For the engine -----

/// Hands the engine the files of one torrent.
#[derive(Clone)]
pub(crate) struct Shelves(pub Arc<Place>);

impl Shelves {
    pub(crate) fn boxed_up(place: &Arc<Place>) -> BoxStorageFactory {
        Self(place.clone()).boxed()
    }
}

impl StorageFactory for Shelves {
    type Storage = Shelf;

    fn create(&self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<Shelf> {
        Ok(Shelf::new(&self.0))
    }

    fn is_type_id(&self, id: TypeId) -> bool {
        // The engine writes down only what is on a disk. This is, by names of its own.
        id == TypeId::of::<FilesystemStorageFactory>() || id == TypeId::of::<Self>()
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

pub(crate) struct Shelf {
    place: Arc<Place>,
    /// Another one took its place: this one writes nothing more.
    past: AtomicBool,
}

impl Shelf {
    fn new(place: &Arc<Place>) -> Self {
        Self { place: place.clone(), past: AtomicBool::new(false) }
    }

    fn place(&self) -> anyhow::Result<&Place> {
        if self.past.load(Ordering::Acquire) {
            anyhow::bail!("no longer in use");
        }
        Ok(&self.place)
    }
}

impl TorrentStorage for Shelf {
    fn init(&mut self, _: &ManagedTorrentShared, _: &TorrentMetadata) -> anyhow::Result<()> {
        Ok(())
    }

    fn pread_exact(&self, file: usize, offset: u64, bytes: &mut [u8]) -> anyhow::Result<()> {
        // What cannot be read is not there yet: nothing went wrong with the disk.
        Ok(self.place()?.read(file, offset, bytes)?)
    }

    fn pwrite_all(&self, file: usize, offset: u64, bytes: &[u8]) -> anyhow::Result<()> {
        let place = self.place()?;
        Ok(place.noted(place.write(file, offset, bytes))?)
    }

    fn remove_file(&self, _: usize, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("the engine removes nothing")
    }

    fn remove_directory_if_empty(&self, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("the engine removes nothing")
    }

    fn ensure_file_length(&self, file: usize, size: u64) -> anyhow::Result<()> {
        let place = self.place()?;
        Ok(place.noted(place.sized(file, size))?)
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        self.place()?;
        self.past.store(true, Ordering::Release);
        Ok(Box::new(Self::new(&self.place)))
    }
}
