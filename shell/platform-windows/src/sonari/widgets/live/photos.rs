//! The pictures of the photo widgets and the folders of slides, read away from the window.

use super::*;

/// What the photos' thread is asked for, and what it says.
pub(super) enum Ask {
    Picture(Wanted),
    Folder(String),
}

pub(super) enum Said {
    /// None when the file is no picture.
    Picture(Wanted, Option<IconBitmap>),
    Folder(String, Vec<PathBuf>),
}

/// The files of a slide show's folder, in order.
#[derive(Default)]
pub(super) struct Listing {
    pub(super) files: Vec<PathBuf>,
    /// It was read, once at least, and it is not to be read again now.
    pub(super) known: bool,
    pub(super) fresh: bool,
}

/// The photo widgets' pictures, decoded on a thread of their own.
pub(super) struct Photos {
    /// What each file came to: its number, or none when it is no picture.
    known: HashMap<Wanted, Option<u64>>,
    pub(super) asked: HashSet<Wanted>,
    pub(super) folders: HashMap<String, Listing>,
    pub(super) pictures: HashMap<u64, IconBitmap>,
    next: u64,
    pub(super) ask: Option<Sender<Ask>>,
    said: (Sender<Said>, Receiver<Said>),
    wake: AppWakeHandle,
}

impl Photos {
    pub(super) fn new(wake: AppWakeHandle) -> Self {
        Self {
            known: HashMap::new(),
            asked: HashSet::new(),
            folders: HashMap::new(),
            pictures: HashMap::new(),
            next: 0,
            ask: None,
            said: channel(),
            wake,
        }
    }

    /// Wakes another window from now on. What did not come yet is asked for again.
    pub(super) fn wakes(&mut self, wake: AppWakeHandle) {
        self.wake = wake;
        self.ask = None;
        self.asked.clear();
        for listing in self.folders.values_mut().filter(|l| !l.known) {
            listing.fresh = false;
        }
    }

    pub(super) fn want(&mut self, wanted: Wanted) {
        if !self.known.contains_key(&wanted) && self.asked.insert(wanted.clone()) {
            self.ask(Ask::Picture(wanted));
        }
    }

    pub(super) fn ask(&mut self, what: Ask) {
        let ask = self.ask.get_or_insert_with(|| {
            let (ask, asked) = channel::<Ask>();
            let (say, wake) = (self.said.0.clone(), self.wake);
            let _ = std::thread::Builder::new().name("sonari-photos".into()).spawn(move || {
                for what in asked {
                    let said = match what {
                        Ask::Picture((path, most)) => {
                            let picture = std::fs::read(&path).ok().and_then(|bytes| crate::sonari::image::decode_away(&bytes, most));
                            Said::Picture((path, most), picture)
                        }
                        Ask::Folder(folder) => {
                            let files = pictures_in(Path::new(&folder));
                            Said::Folder(folder, files)
                        }
                    };
                    if say.send(said).is_err() {
                        return;
                    }
                    wake.wake();
                }
            });
            ask
        });
        let _ = ask.send(what);
    }

    /// Whether any came.
    pub(super) fn take(&mut self) -> bool {
        let mut any = false;
        while let Ok(said) = self.said.1.try_recv() {
            any = true;
            match said {
                Said::Picture(wanted, picture) => {
                    self.asked.remove(&wanted);
                    let number = picture.map(|p| {
                        self.next += 1;
                        self.pictures.insert(self.next, p);
                        self.next
                    });
                    self.known.insert(wanted, number);
                }
                Said::Folder(folder, files) => {
                    if let Some(listing) = self.folders.get_mut(&folder) {
                        (listing.files, listing.known) = (files, true);
                    }
                }
            }
        }
        any
    }

    /// Lets go of all but `used`.
    pub(super) fn keep(&mut self, used: &HashSet<Wanted>) {
        self.known.retain(|wanted, _| used.contains(wanted));
        let numbers: HashSet<u64> = self.known.values().flatten().copied().collect();
        self.pictures.retain(|n, _| numbers.contains(n));
    }

    /// What `folder` has, as last read; none before that. It is read again when it was forgotten.
    pub(super) fn folder(&mut self, folder: &str) -> Option<&[PathBuf]> {
        if !self.folders.get(folder).is_some_and(|l| l.fresh) {
            self.folders.entry(folder.to_string()).or_default().fresh = true;
            self.ask(Ask::Folder(folder.to_string()));
        }
        self.folders.get(folder).filter(|l| l.known).map(|l| l.files.as_slice())
    }
}

/// The pictures in `folder`, by name.
pub(super) fn pictures_in(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| PICTURES.contains(&e.to_lowercase().as_str())))
        .take(5000)
        .collect();
    files.sort();
    files
}

/// Which of `count` pictures a slide show is at, `skipped` further by hand.
pub(super) fn slide_at(secs: u64, every: u32, skipped: usize, count: usize) -> usize {
    ((secs / u64::from(every.max(FASTEST_SLIDES))) as usize).wrapping_add(skipped) % count.max(1)
}

/// The `n`th of `count` pictures in no order of names or days: each once before any comes again.
pub(super) fn shuffled_at(n: usize, count: usize) -> usize {
    fn common(a: usize, b: usize) -> usize {
        if b == 0 { a } else { common(b, a % b) }
    }
    let count = count.max(1);
    // About as far from the one before as it can be, and from that one's neighbours.
    let step = (count * 618 / 1000).max(1);
    let step = (step..step + count).find(|&step| common(step, count) == 1).unwrap_or(1);
    (n % count * step + count / 3) % count
}

/// Which of `count` pictures a slide show is on.
pub(super) fn slide_of(secs: u64, every: u32, skipped: usize, count: usize, shuffled: bool) -> usize {
    let n = slide_at(secs, every, skipped, count);
    if shuffled { shuffled_at(n, count) } else { n }
}

impl SonariApp {
    /// The picture of `path` as it was last decoded.
    pub(super) fn photo(&self, path: &Path) -> Option<u64> {
        // The one of the size asked for now, else another still kept.
        let of = |(at, _): &(&Wanted, &Option<u64>)| at.0 == path;
        self.live.photos.known.iter().filter(of).filter_map(|(_, n)| *n).max()
    }

    pub(super) fn sync_photos(&mut self, widgets: &[(WidgetId, WidgetKind, Place)], shuffled: &HashSet<WidgetId>, seen: bool) {
        let scale = self.scale;
        let side = |place: Place| {
            // By steps, so that one being made larger is not decoded anew all along.
            let longest = place.w.max(place.h) as f32 * scale * 1.35;
            ((longest / 256.0).ceil() as u32 * 256).clamp(256, MOST_PHOTO)
        };
        let secs = unix_ms() / 1000;
        let mut used = HashSet::new();
        let mut waiting = false;
        for (id, kind, place) in widgets {
            let path = match kind {
                WidgetKind::Photo { path } if !path.is_empty() => PathBuf::from(path),
                WidgetKind::Slides { folder, every } if !folder.is_empty() => {
                    let skipped = self.live.skipped.get(id).copied().unwrap_or(0);
                    let Some(files) = self.live.photos.folder(folder) else {
                        waiting = true;
                        continue;
                    };
                    let Some(path) = files.get(slide_of(secs, *every, skipped, files.len(), shuffled.contains(id))) else {
                        continue;
                    };
                    path.clone()
                }
                _ => continue,
            };
            let wanted = (path, side(*place));
            self.live.photos.want(wanted.clone());
            used.insert(wanted);
        }
        // What one shows until the next is there is kept until then.
        waiting |= used.iter().any(|w| !self.live.photos.known.contains_key(w));
        if !waiting && (seen || !self.live.photos.pictures.is_empty()) {
            self.live.photos.keep(&used);
        }
        if !seen && !self.live.photos.folders.is_empty() {
            self.live.forget_folders();
        }
    }
}
