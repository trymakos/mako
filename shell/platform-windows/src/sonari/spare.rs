//! A second copy of what a person keeps: the settings, the favorites and the history, the windows,
//! the apps.
//!
//! A file is in its place before Windows has it on the disk, and a power cut in between leaves it
//! blank, as long as it was. To wait for the disk at each save would hold the window where the disk
//! is slow, so a thread waits, with a copy: one of the two is whole at any time.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// What has a copy, besides the settings (`sonari.json`), and each profile's own of it.
const KEPT: [&str; 5] = ["sonari-library", "sonari-windows", "sonari-privacy", "sonari-groups", "sonari-apps"];
/// Files saved many times in a row are copied once in this long.
const APART: Duration = Duration::from_secs(1);
/// The most the end of Sonari waits for a disk.
const AT_MOST: Duration = Duration::from_secs(3);

/// What waits to be copied, the newest of each file.
#[derive(Default)]
struct Waiting {
    texts: Vec<(PathBuf, String)>,
    begun: bool,
    writing: bool,
    ending: bool,
}

struct Spares {
    waiting: Mutex<Waiting>,
    changed: Condvar,
}

static SPARES: Spares = Spares::new();

impl Spares {
    const fn new() -> Self {
        let waiting = Waiting { texts: Vec::new(), begun: false, writing: false, ending: false };
        Self { waiting: Mutex::new(waiting), changed: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&'static self) {
        let hired = std::thread::Builder::new().name("sonari-spare".into()).spawn(|| self.work());
        self.lock().begun = hired.is_ok();
    }

    fn keep(&self, path: &Path, text: &str) {
        let mut waiting = self.lock();
        if !waiting.begun || waiting.ending {
            return;
        }
        match waiting.texts.iter_mut().find(|(there, _)| there == path) {
            Some((_, old)) => text.clone_into(old),
            None => waiting.texts.push((path.to_path_buf(), text.to_string())),
        }
        self.changed.notify_all();
    }

    fn work(&self) {
        loop {
            let mut waiting = self.lock();
            while waiting.texts.is_empty() {
                if waiting.ending {
                    return;
                }
                waiting = self.changed.wait(waiting).unwrap_or_else(PoisonError::into_inner);
            }
            let texts = std::mem::take(&mut waiting.texts);
            waiting.writing = true;
            drop(waiting);
            for (path, text) in &texts {
                let _ = put(path, text);
            }
            let mut waiting = self.lock();
            waiting.writing = false;
            self.changed.notify_all();
            drop(self.changed.wait_timeout_while(waiting, APART, |waiting| !waiting.ending));
        }
    }

    fn end(&self) {
        let mut waiting = self.lock();
        waiting.ending = true;
        self.changed.notify_all();
        if waiting.begun {
            drop(self.changed.wait_timeout_while(waiting, AT_MOST, |waiting| waiting.writing || !waiting.texts.is_empty()));
        }
    }
}

/// From here on, what is saved is copied too.
pub(super) fn begin() {
    SPARES.begin();
}

/// `path` was just saved with `text`.
pub(super) fn keep(path: &Path, text: &str) {
    if has_one(path) {
        SPARES.keep(path, text);
    }
}

/// Waits for what is not copied yet. Nothing is from here on.
pub(super) fn end() {
    SPARES.end();
}

/// The name of the copy of the file at `path`.
fn name(path: &Path) -> PathBuf {
    path.with_extension("spare.json")
}

fn has_one(path: &Path) -> bool {
    let stem = path.extension().filter(|ext| *ext == "json").and_then(|_| path.file_stem()?.to_str());
    stem.is_some_and(|stem| {
        stem == "sonari" || KEPT.iter().any(|kept| stem.strip_prefix(kept).is_some_and(|rest| rest.is_empty() || rest.starts_with('-')))
    })
}

/// Writes the copy of the file at `path`. The one before goes only when this one is on the disk.
fn put(path: &Path, text: &str) -> std::io::Result<()> {
    let part = path.with_extension("spare.part");
    let mut file = std::fs::File::create(&part)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&part, name(path))
}

/// The file at `path` was read, and says `text`: one that has no copy, or an older one, gets it.
pub(super) fn catch_up(path: &Path, text: &str) {
    if super::file_stamp(&name(path)) < super::file_stamp(path) {
        keep(path, text);
    }
}

/// What `parse` makes of the copy of the file at `path`, which says nothing to it, and its text.
pub(super) fn read<T>(path: &Path, parse: impl Fn(&str) -> Option<T>) -> Option<(T, String)> {
    let text = std::fs::read_to_string(name(path)).ok()?;
    Some((parse(&text)?, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sonari::{read_or_keep, read_whole};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sonari-spare-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    fn whole(text: &str) -> Option<String> {
        text.strip_prefix('{')?.strip_suffix('}').map(str::to_string)
    }

    #[test]
    fn a_file_a_power_cut_left_blank_comes_back() {
        let dir = folder("blank");
        let path = dir.join("sonari-library.json");
        put(&path, "{favorites}").unwrap();
        for blank in [&[0u8; 11][..], &[]] {
            std::fs::write(&path, blank).unwrap();
            assert_eq!(read_or_keep(&path, whole).as_deref(), Some("favorites"));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "{favorites}", "what reads it next finds it whole");
        }
        std::fs::write(&path, [0u8; 11]).unwrap();
        assert_eq!(read_whole(&path, whole).as_deref(), Some("favorites"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{favorites}");
        // There was nothing in the blank one to keep.
        assert_eq!(names(&dir), ["sonari-library.json", "sonari-library.spare.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_file_is_still_kept_beside() {
        let dir = folder("damaged");
        let path = dir.join("sonari-library.json");
        put(&path, "{favorites}").unwrap();
        std::fs::write(&path, "{favor").unwrap();
        assert_eq!(read_or_keep(&path, whole).as_deref(), Some("favorites"));
        assert_eq!(names(&dir).len(), 3, "{:?}", names(&dir));
        // One that says nothing either changes nothing.
        std::fs::write(name(&path), [0u8; 4]).unwrap();
        std::fs::write(&path, [0u8; 4]).unwrap();
        assert!(read_or_keep(&path, whole).is_none());
        assert_eq!(std::fs::read(&path).unwrap(), [0u8; 4]);
        // Nor does the copy of a file that was deleted bring it back.
        put(&path, "{favorites}").unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(read_or_keep(&path, whole).is_none() && read_whole(&path, whole).is_none() && !path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_is_saved_last_is_copied_before_the_end() {
        static OWN: Spares = Spares::new();
        let dir = folder("end");
        let (library, windows) = (dir.join("sonari-library.json"), dir.join("sonari-windows.json"));
        OWN.keep(&library, "before it begins");
        OWN.begin();
        for n in 0..50 {
            OWN.keep(&library, &format!("{{{n}}}"));
            OWN.keep(&windows, &format!("{{w{n}}}"));
        }
        OWN.end();
        assert_eq!(std::fs::read_to_string(name(&library)).unwrap(), "{49}");
        assert_eq!(std::fs::read_to_string(name(&windows)).unwrap(), "{w49}");
        OWN.keep(&library, "after the end");
        assert!(OWN.lock().texts.is_empty());
        assert_eq!(names(&dir), ["sonari-library.spare.json", "sonari-windows.spare.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_what_a_person_keeps_has_a_copy() {
        for kept in ["sonari.json", "sonari-library.json", "sonari-library-p2.json", "sonari-windows.json", "sonari-privacy-p12.json", "sonari-groups.json", "sonari-apps.json"] {
            assert!(has_one(Path::new(kept)), "{kept}");
        }
        for other in ["sonari-library.spare.json", "sonari-library.unreadable-2000.json", "sonari-reopen.json", "dock.json", "asked.json", "easylist.txt", "sonari"] {
            assert!(!has_one(Path::new(other)), "{other}");
        }
    }
}
