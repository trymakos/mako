use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use shell_core::sonari::downloads::Stopped;
use shell_core::sonari::torrents::{MOST_BYTES, Refused, Source};

use super::*;
use crate::details::Details;
use crate::notes::{Note, Notes};
use crate::place::{Place, unfinished, why_of};

/// A folder of the test's own, gone with it.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("sonari-torrents-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    /// Every file and folder under it.
    fn has(&self) -> Vec<String> {
        fn walk(folder: &Path, root: &Path, all: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                all.push(entry.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
                if entry.path().is_dir() {
                    walk(&entry.path(), root, all);
                }
            }
        }
        let mut all = Vec::new();
        walk(&self.0, &self.0, &mut all);
        all.sort();
        all
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An antivirus that takes away what is called a virus.
fn hands() -> Hands {
    let vouch = |file: &Path, light: bool| light || !file.to_string_lossy().contains("virus") || std::fs::remove_file(file).is_err();
    Hands { vouch, sparse: |_| {}, room: |_| None }
}

fn text(text: &str) -> Vec<u8> {
    [format!("{}:", text.len()).as_bytes(), text.as_bytes()].concat()
}

/// What a torrent's file says of its files: each its path and how big it is.
fn info(name: &str, files: &[(&str, u64)]) -> Vec<u8> {
    let whole: u64 = files.iter().map(|(_, size)| size).sum();
    let mut out = b"d5:filesl".to_vec();
    for (path, size) in files {
        out.extend(format!("d6:lengthi{size}e4:pathl").bytes());
        path.split('/').for_each(|part| out.extend(text(part)));
        out.extend(b"ee");
    }
    out.push(b'e');
    out.extend([text("name"), text(name)].concat());
    let pieces = whole.div_ceil(16384) as usize * 20;
    out.extend(format!("12:piece lengthi16384e6:pieces{pieces}:").bytes());
    out.extend(std::iter::repeat_n(7, pieces));
    out.push(b'e');
    out
}

fn file(trackers: &[&str], info: &[u8]) -> Vec<u8> {
    let mut out = b"d13:announce-listl".to_vec();
    for tracker in trackers {
        out.extend([b"l".to_vec(), text(tracker), b"e".to_vec()].concat());
    }
    out.push(b'e');
    // What it says of who made it goes no further.
    out.extend([text("comment"), text("made by somebody")].concat());
    out.extend([text("info"), info.to_vec(), b"e".to_vec()].concat());
    out
}

fn read(files: &[(&str, u64)]) -> Details {
    details::read(&file(&[], &info("Album", files))).unwrap()
}

#[test]
fn a_torrents_file_is_read_and_only_what_is_needed_of_it_goes_on() {
    let bytes = file(&["udp://tracker.example:6969/announce", "http://127.0.0.1:631/", "file:///c:/x", "udp://tracker.example:6969/announce"], &info("Album", &[("a.txt", 10), ("In/b.txt", 20_000)]));
    let read = details::read(&bytes).unwrap();
    assert_eq!((read.found.layout.top.as_str(), &read.found.sizes, &read.starts), ("Album", &vec![10, 20_000], &vec![0, 10]));
    assert_eq!(read.found.layout.files, [Some("a.txt".to_string()), Some(r"In\b.txt".to_string())]);
    let kept = String::from_utf8_lossy(&read.bytes).into_owned();
    assert!(kept.contains("udp://tracker.example:6969/announce") && !kept.contains("somebody") && !kept.contains("file:"), "{kept}");
    // Read again it is the same one.
    let again = details::read(&read.bytes).unwrap();
    assert_eq!((again.found.hash, again.found.link), (read.found.hash.clone(), read.found.link.clone()));
    assert!(read.found.link.starts_with(&format!("magnet:?xt=urn:btih:{}", read.found.hash)));
}

#[test]
fn what_is_no_torrent_is_said_not_to_be() {
    let why = |bytes: &[u8]| details::read(bytes).map(|_| ()).unwrap_err();
    for bytes in [b"".as_slice(), b"<html>", b"d4:infodee", b"d4:infoi9999999999999999999999ee"] {
        assert_eq!(why(bytes), Refused::Broken);
    }
    assert_eq!(why(b"d4:infod9:file treede12:meta versioni2e4:name1:aee"), Refused::OnlyNew);
    assert_eq!(why(&vec![b'd'; MOST_BYTES as usize + 1]), Refused::TooBig);
    let good = file(&[], &info("Album", &[("a.txt", 10)]));
    assert_eq!(why(&good[..good.len() - 9]), Refused::Broken);
    // Nested without an end, it is not followed to the bottom.
    assert_eq!(why(&[b"d4:info".as_slice(), &vec![b'l'; 4_000_000]].concat()), Refused::Broken);
}

#[test]
fn too_many_files_are_too_many() {
    let names: Vec<String> = (0..20_001).map(|n| n.to_string()).collect();
    let files: Vec<(&str, u64)> = names.iter().map(|name| (name.as_str(), 1)).collect();
    assert_eq!(details::read(&file(&[], &info("Album", &files))).map(|_| ()).unwrap_err(), Refused::TooBig);
    assert!(details::read(&file(&[], &info("Album", &files[1..]))).is_ok());
}

/// Names that would leave the folder, or reach something else than a file of it.
#[test]
fn no_name_leads_out_of_the_folder() {
    let dir = Dir::new();
    std::fs::create_dir_all(dir.at("Downloads")).unwrap();
    let hostile = [
        "../../out.txt", "..", "C:/Windows/out.txt", "C:out.txt", "a.txt:hidden", "a.txt::$DATA", "CON", "nul.txt", "COM1.log", "trailing. ", r"..\..\back.txt", r"\\server\share\x", "a\0b", "In/../../up.txt",
        "\u{202e}gpj.exe", " ", ".", "same", "SAME", "same/inside",
    ];
    let files: Vec<(&str, u64)> = hostile.iter().map(|name| (*name, 3)).collect();
    // The engine itself takes some for hostile, and then none of it comes; what it lets by is ours to see to.
    for one in files.chunks(1) {
        for name in ["Album", "..", r"..\up", "C:", "CON", ""] {
            let Ok(details) = details::read(&file(&[], &info(name, &[one[0], ("ok.txt", 3)]))) else {
                continue;
            };
            let top = &details.found.layout.top;
            assert!(!top.is_empty() && !top.contains(['\\', '/', ':']) && !top.ends_with('.'), "{top:?}");
            let to = dir.at("Downloads").join(top);
            let place = Place::new(hands(), &details, to.clone(), None, Some(dir.at("edges")));
            for n in 0..details.found.sizes.len() {
                let _ = std::fs::create_dir_all(dir.at("Downloads"));
                place.put(n, 0, b"abc").unwrap_or_else(|error| panic!("{name:?} {:?}: {error}", one[0].0));
            }
            let at = place.finish().unwrap_or_else(|why| panic!("{name:?} {:?}: {why:?}", one[0].0));
            assert!(at.starts_with(dir.at("Downloads")) && at.is_dir());
            assert!(dir.has().iter().all(|path| path == "Downloads" || path == "edges" || path.starts_with("Downloads/")), "{:?}", dir.has());
            std::fs::remove_dir_all(at).unwrap();
        }
    }
}

#[test]
fn it_has_its_name_only_once_it_is_whole() {
    let dir = Dir::new();
    let details = read(&[("a.txt", 3), ("In/b.txt", 4), ("empty.txt", 0)]);
    let place = Place::new(hands(), &details, dir.at("Album"), None, Some(dir.at("x.edges")));
    assert!(!place.is_there());
    place.put(0, 0, b"abc").unwrap();
    place.put(1, 2, b"lo").unwrap();
    assert_eq!(dir.has(), ["Album.sonaripart", "Album.sonaripart/In", "Album.sonaripart/In/b.txt", "Album.sonaripart/a.txt"]);
    place.put(1, 0, b"he").unwrap();
    // Somebody else's came to be there meanwhile: it stays as it is.
    std::fs::create_dir(dir.at("Album")).unwrap();
    std::fs::write(dir.at("Album/mine.txt"), "mine").unwrap();
    assert_eq!(place.finish(), Ok(dir.at("Album (1)")));
    assert_eq!(dir.has(), ["Album", "Album (1)", "Album (1)/In", "Album (1)/In/b.txt", "Album (1)/a.txt", "Album (1)/empty.txt", "Album/mine.txt"]);
    assert_eq!((std::fs::read(dir.at("Album (1)/In/b.txt")).unwrap(), place.total(), place.received(&[3, 2, 0])), (b"helo".to_vec(), 7, 5));
}

#[test]
fn what_was_not_chosen_is_not_in_the_folder() {
    let dir = Dir::new();
    let details = read(&[("a.txt", 3), ("skip.bin", 5), ("c.txt", 3)]);
    let place = Place::new(hands(), &details, dir.at("Album"), Some(&[0, 2]), Some(dir.at("x.edges")));
    // A piece has the end of one file, all of the next and the beginning of the third.
    for (n, bytes) in [(0, b"abc".as_slice()), (1, b"12345"), (2, b"xyz")] {
        place.put(n, 0, bytes).unwrap();
    }
    let mut read = [0; 5];
    place.get(1, 0, &mut read).unwrap();
    assert_eq!((&read, place.total(), place.received(&[3, 5, 3])), (b"12345", 6, 6));
    place.finish().unwrap();
    assert_eq!(dir.has(), ["Album", "Album/a.txt", "Album/c.txt", "x.edges"]);
}

#[test]
fn erased_it_takes_only_what_is_its_own() {
    let dir = Dir::new();
    let details = read(&[("a.txt", 3), ("In/Deep/b.txt", 3)]);
    let place = Place::new(hands(), &details, dir.at("Album"), None, Some(dir.at("x.edges")));
    place.put(0, 0, b"abc").unwrap();
    place.put(1, 0, b"abc").unwrap();
    std::fs::write(unfinished(&dir.at("Album")).join("In/mine.txt"), "mine").unwrap();
    place.erase();
    assert_eq!(dir.has(), ["Album.sonaripart", "Album.sonaripart/In", "Album.sonaripart/In/mine.txt"]);
}

#[test]
fn a_disk_that_says_no_is_told_from_a_full_one() {
    let why = |code| why_of(&std::io::Error::from_raw_os_error(code));
    for full in [39, 112, 223] {
        assert_eq!(why(full), Stopped::Space, "{full}");
    }
    for refused in [3, 5, 19, 32] {
        assert_eq!(why(refused), Stopped::Permission, "{refused}");
    }
    assert_eq!(why(87), Stopped::Unknown);
}

#[test]
fn what_the_antivirus_takes_is_not_said_to_be_there() {
    let dir = Dir::new();
    let bad = read(&[("virus.exe", 3)]);
    let place = Place::new(hands(), &bad, dir.at("Album"), None, Some(dir.at("x.edges")));
    place.put(0, 0, b"abc").unwrap();
    assert_eq!(place.finish(), Err(Stopped::Blocked));
    // One of several is only that one.
    let some = read(&[("virus.exe", 3), ("ok.txt", 3)]);
    let place = Place::new(hands(), &some, dir.at("Other"), None, Some(dir.at("y.edges")));
    place.put(0, 0, b"abc").unwrap();
    place.put(1, 0, b"abc").unwrap();
    assert_eq!(place.finish(), Ok(dir.at("Other")));
    assert!(dir.at("Other/ok.txt").exists() && !dir.at("Other/virus.exe").exists());
}

#[test]
fn a_private_windows_edges_go_with_it() {
    let dir = Dir::new();
    let details = read(&[("a.txt", 3), ("skip.bin", 5)]);
    let place = Place::new(hands(), &details, dir.at("Album"), Some(&[0]), None);
    place.put(1, 0, b"12345").unwrap();
    let edges = std::env::temp_dir().join(format!("sonari-{}-{}.edges", std::process::id(), details.found.hash));
    assert!(edges.exists());
    drop(place);
    assert!(!edges.exists());
}

#[test]
fn notes_are_read_back_and_never_written_elsewhere() {
    let dir = Dir::new();
    let notes = Notes::new(Some(dir.at("notes")));
    let details = read(&[("a.txt", 3)]);
    let hash = details.found.hash.clone();
    let note = Note { folder: r"D:\x".into(), name: "Album".into(), chosen: Some(vec![0]), received: 1, total: 3, rests: true };
    notes.write(&hash, &note);
    notes.keep(&details);
    assert_eq!((notes.note(&hash), notes.details(&hash).map(|known| known.found.hash)), (Some(note.clone()), Some(hash.clone())));
    for hash in ["", "../../x", "zz", &"g".repeat(40)] {
        assert_eq!(notes.at(hash, "json"), None, "{hash}");
        notes.write(hash, &note);
    }
    assert_eq!(dir.has(), ["notes".to_string(), format!("notes/{hash}.json"), format!("notes/{hash}.meta")]);
    notes.forget(&hash);
    assert_eq!(dir.has(), ["notes"]);
    // A private window's writes nothing at all.
    let none = Notes::new(None);
    none.write(&hash, &note);
    none.keep(&details);
    assert!(none.note(&hash).is_none() && none.details(&hash).is_none());
}

/// Some of them are whole on the disk already, so that nobody has to be asked for anything.
#[test]
fn many_begun_at_once_are_not_taken_for_one_another() {
    /// Of `abc`.
    const SHA: &[u8] = b"\xa9\x99\x3e\x36\x47\x06\x81\x6a\xba\x3e\x25\x71\x78\x50\xc2\x6c\x9c\xd0\xd8\x9d";
    let dir = Dir::new();
    let folder = dir.0.to_string_lossy().into_owned();
    let (tell, hear) = unbounded_channel();
    let (say, said) = std::sync::mpsc::channel();
    let own = tell.clone();
    let engine = std::thread::spawn(move || runtime().unwrap().block_on(engine::Engine::new(hands(), own, say).work(hear)));
    let order = |order| tell.send(Heard::Order(order)).unwrap();
    order(Order::Begin { notes: Some(dir.at("notes").to_string_lossy().into_owned()), near: true });
    let mut whole = Vec::new();
    for n in 0..8 {
        let name = format!("{n}.txt");
        let info = [b"d6:lengthi3e".to_vec(), text("name"), text(&name), b"12:piece lengthi16384e6:pieces20:".to_vec(), SHA.to_vec(), b"e".to_vec()].concat();
        let bytes = [b"d4:info".to_vec(), info, b"e".to_vec()].concat();
        let file = dir.at(&format!("{n}.torrent"));
        std::fs::write(&file, &bytes).unwrap();
        let hash = details::read(&bytes).unwrap().found.hash;
        if n % 2 == 0 {
            std::fs::write(unfinished(&dir.at(&name)), "abc").unwrap();
            whole.push((hash.clone(), dir.at(&name).to_string_lossy().into_owned()));
        }
        order(Order::Bring { hash, source: Source::File(file.to_string_lossy().into_owned()), folder: folder.clone(), name, chosen: None });
    }
    let mut came = Vec::new();
    while let Ok(word) = said.recv_timeout(Duration::from_millis(if came.len() < whole.len() { 10_000 } else { 600 })) {
        if let Said::Whole { hash, path, .. } = word {
            came.push((hash, path));
        }
    }
    came.sort();
    whole.sort();
    assert_eq!(came, whole);
    order(Order::Leave);
    engine.join().unwrap();
    assert!(!dir.at("notes/session.json").exists());
}

#[test]
fn notes_that_were_damaged_are_none() {
    let dir = Dir::new();
    let notes = Notes::new(Some(dir.0.clone()));
    let hash = "0123456789abcdef0123456789abcdef01234567";
    std::fs::write(notes.at(hash, "json").unwrap(), "{\"folder\":").unwrap();
    // The details of another torrent under this one's name.
    std::fs::write(notes.at(hash, "meta").unwrap(), read(&[("a.txt", 3)]).bytes).unwrap();
    assert!(notes.note(hash).is_none() && notes.details(hash).is_none());
}
