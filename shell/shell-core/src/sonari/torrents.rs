//! Torrents: what a magnet link says, where the files of a torrent go on disk, whatever it calls
//! them, and what the windows and the engine that brings them say to each other. The engine runs in a
//! process of its own (`sonari-torrents`), there only while there is a torrent.
//!
//! All that comes from a torrent was written by a stranger: a name is only ever a name here, never a
//! way out of the folder the person chose.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::downloads::Stopped;

/// The most a torrent's own file may weigh, and the most files it may name.
pub const MOST_BYTES: u64 = 16 << 20;
pub const MOST_FILES: usize = 20_000;
/// The most folders one inside the other.
const MOST_DEEP: usize = 24;
/// The most of a name, in the units Windows counts it in: under its 255, with room for what is put
/// after it while it comes, or to tell it from another.
const MOST_NAME: usize = 180;
/// Trackers of a link that are heard, past which they are only noise.
const MOST_TRACKERS: usize = 40;

// ----- Magnet links -----

/// What a magnet link says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Magnet {
    /// Which torrent it is, in 40 small hexadecimal digits.
    pub hash: String,
    pub name: Option<String>,
    pub trackers: Vec<String>,
}

/// Why a torrent cannot come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refused {
    /// It is not one, or it is damaged.
    Broken,
    /// Only of the newer kind (version 2), which the engine does not bring.
    OnlyNew,
    /// It names too many files, or weighs too much itself.
    TooBig,
    /// The engine did not start, or broke.
    Engine,
}

/// Whether `text` is a magnet link, whatever it says.
pub fn is_magnet(text: &str) -> bool {
    text.trim_start().get(..7).is_some_and(|start| start.eq_ignore_ascii_case("magnet:"))
}

/// Whether `path` is of a torrent's file, by its name.
pub fn is_torrent_file(path: &str) -> bool {
    let name = path.split(['?', '#']).next().unwrap_or(path);
    name.len() > 8 && name.get(name.len() - 8..).is_some_and(|end| end.eq_ignore_ascii_case(".torrent"))
}

/// Whether a site gives a file of kind `mime`, called `name`, as a torrent's.
pub fn is_torrent(mime: &str, name: &str) -> bool {
    mime.split(';').next().is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/x-bittorrent")) || is_torrent_file(name)
}

impl Magnet {
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let query = text.trim().get(7..).filter(|_| is_magnet(text)).and_then(|rest| rest.strip_prefix('?')).ok_or(Refused::Broken)?;
        let (mut magnet, mut newer) = (Self::default(), false);
        for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
            // `xt.1` and `tr.2` are the same as `xt` and `tr`.
            let key = key.split('.').next().unwrap_or(key).to_ascii_lowercase();
            let value = decode(value);
            match key.as_str() {
                "xt" => match value.get(..9).map(str::to_ascii_lowercase).as_deref() {
                    Some("urn:btih:") if magnet.hash.is_empty() => magnet.hash = hash_of(&value[9..]).ok_or(Refused::Broken)?,
                    Some("urn:btmh:") => newer = true,
                    _ => {}
                },
                "dn" => magnet.name = Some(value).filter(|name| !name.trim().is_empty()),
                "tr" if magnet.trackers.len() < MOST_TRACKERS && is_tracker(&value) && !magnet.trackers.contains(&value) => magnet.trackers.push(value),
                _ => {}
            }
        }
        match (magnet.hash.is_empty(), newer) {
            (false, _) => Ok(magnet),
            (true, true) => Err(Refused::OnlyNew),
            (true, false) => Err(Refused::Broken),
        }
    }

    /// The link again, with nothing in it that was not understood.
    pub fn link(&self) -> String {
        let mut link = format!("magnet:?xt=urn:btih:{}", self.hash);
        if let Some(name) = &self.name {
            link.push_str(&format!("&dn={}", super::encode_query(name)));
        }
        for tracker in &self.trackers {
            link.push_str(&format!("&tr={}", super::encode_query(tracker)));
        }
        link
    }

    /// What it is called until its details come.
    pub fn title(&self) -> Option<String> {
        self.name.as_deref().map(safe_name)
    }
}

/// Which torrent `text` names: 40 hexadecimal digits, or 32 of base 32.
fn hash_of(text: &str) -> Option<String> {
    if text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(text.to_ascii_lowercase());
    }
    if text.len() != 32 {
        return None;
    }
    let (mut bits, mut held, mut hash) = (0u32, 0, String::with_capacity(40));
    for byte in text.bytes() {
        let digit = match byte.to_ascii_uppercase() {
            letter @ b'A'..=b'Z' => letter - b'A',
            digit @ b'2'..=b'7' => digit - b'2' + 26,
            _ => return None,
        };
        (bits, held) = (bits << 5 | u32::from(digit), held + 5);
        while held >= 4 {
            held -= 4;
            hash.push(char::from_digit(bits >> held & 15, 16)?);
        }
        bits &= (1 << held) - 1;
    }
    Some(hash)
}

fn decode(raw: &str) -> String {
    super::settings::decode_query(raw)
}

/// Whether `url` is where a tracker may be asked. One on this PC or its network is asked only for
/// what every tracker is, `/announce`, and with nothing of the link's own in the question: else any
/// link could have the router, or a program that listens here, asked for anything.
pub fn is_tracker(url: &str) -> bool {
    if url.len() > 2000 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "udp") {
        return false;
    }
    let (place, path) = rest.find(['/', '?', '#']).map_or((rest, ""), |at| rest.split_at(at));
    let host = place.rsplit_once('@').map_or(place, |(_, host)| host);
    if host.is_empty() {
        return false;
    }
    !is_near(host) || (host.len() == place.len() && (scheme == "udp" || path.eq_ignore_ascii_case("/announce")))
}

/// Whether `host`, with its port, is this PC or one of its own network's.
fn is_near(host: &str) -> bool {
    let name = if let Some(inside) = host.strip_prefix('[') {
        inside.split(']').next().unwrap_or(inside)
    } else {
        host.rsplit_once(':').map_or(host, |(name, _)| name)
    };
    let name = name.trim_end_matches('.');
    if let Ok(ip) = name.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified(),
            std::net::IpAddr::V6(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_unique_local() || ip.is_unicast_link_local() || ip.to_ipv4_mapped().is_some(),
        };
    }
    let lower = name.to_ascii_lowercase();
    // A name with no dot is of this network, and so is a number: an address written some other way.
    !lower.contains('.') || [".local", ".localhost", ".lan", ".home.arpa", ".internal"].iter().any(|end| lower.ends_with(end)) || lower.split('.').all(is_number)
}

/// Whether part of an address is a number, in any of the ways a program may read one.
fn is_number(part: &str) -> bool {
    match part.strip_prefix("0x") {
        Some(hex) => hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()),
    }
}

// ----- Names -----

/// Characters that turn what is read around, or are not seen at all: `gpj.exe` would read `exe.jpg`.
fn is_hidden(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{61c}' | '\u{ad}')
}

/// Whether Windows takes a file of this name for a device, whatever comes after its first point.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") {
        return true;
    }
    let numbered = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    numbered.is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"))
}

/// `raw` as the name of a file or a folder that Windows takes for just that: with nothing in it that
/// leads elsewhere, opens a stream of another file, is a device or is not seen.
pub fn safe_name(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|&c| !is_hidden(c))
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    let clean = short(clean.trim_start());
    // Windows drops these from the end: two names would be one.
    let clean = clean.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if clean.is_empty() {
        return "_".to_string();
    }
    if is_device(clean) { format!("_{clean}") } else { clean.to_string() }
}

/// `name` no longer than Windows takes, its extension kept.
fn short(name: &str) -> String {
    let long = |text: &str| text.encode_utf16().count();
    if long(name) <= MOST_NAME {
        return name.to_string();
    }
    let end = name.rfind('.').map(|at| &name[at..]).filter(|end| long(end) <= 16).unwrap_or("");
    let mut room = MOST_NAME - long(end);
    let mut start = String::new();
    for c in name[..name.len() - end.len()].chars() {
        let Some(left) = room.checked_sub(c.len_utf16()) else {
            break;
        };
        start.push(c);
        room = left;
    }
    format!("{}{end}", start.trim_end())
}

/// What a torrent puts on the disk.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// The file, or the folder with all of its files.
    pub top: String,
    /// Whether [`Self::top`] is the only file.
    pub single: bool,
    /// Every file, under [`Self::top`], with `\` between folders: none for one that only fills room.
    pub files: Vec<Option<String>>,
}

/// Where the files of a torrent called `name` go. Each is the folders it is in and its own name, or
/// `None` when it only fills room (its padding). Two never go to one place: Windows makes no
/// difference between `A` and `a`, nor may a file be where another has its folder.
pub fn lay_out(name: &str, single: bool, files: &[Option<Vec<String>>]) -> Result<Layout, Refused> {
    if files.is_empty() {
        return Err(Refused::Broken);
    }
    if files.len() > MOST_FILES || files.iter().flatten().any(|path| path.len() > MOST_DEEP) {
        return Err(Refused::TooBig);
    }
    let top = safe_name(name);
    if single {
        return Ok(Layout { files: vec![Some(top.clone())], top, single });
    }
    // Every folder first, so that no file takes the name of one that comes later.
    let safe: Vec<Option<Vec<String>>> = files.iter().map(|path| path.as_ref().map(|path| path.iter().map(|part| safe_name(part)).collect())).collect();
    let mut folders = HashSet::new();
    for path in safe.iter().flatten() {
        for deep in 1..path.len() {
            folders.insert(path[..deep].join("\\").to_lowercase());
        }
    }
    let (mut taken, mut next) = (HashSet::new(), HashMap::<String, u32>::new());
    let mut placed = Vec::with_capacity(files.len());
    for path in safe {
        let Some(path) = path else {
            placed.push(None);
            continue;
        };
        let Some((own, inside)) = path.split_last() else {
            return Err(Refused::Broken);
        };
        let at = |own: &str| if inside.is_empty() { own.to_string() } else { format!("{}\\{own}", inside.join("\\")) };
        let mut whole = at(own);
        let count = next.entry(whole.to_lowercase()).or_default();
        while folders.contains(&whole.to_lowercase()) || !taken.insert(whole.to_lowercase()) {
            *count += 1;
            whole = at(&numbered(own, *count));
        }
        placed.push(Some(whole));
    }
    Ok(Layout { top, single, files: placed })
}

/// `name` as Windows numbers names: `song (2).mp3`.
pub fn numbered(name: &str, n: u32) -> String {
    match name.rfind('.').filter(|&at| at > 0) {
        Some(at) => format!("{} ({n}){}", &name[..at], &name[at..]),
        None => format!("{name} ({n})"),
    }
}

// ----- What the windows and the engine say to each other -----

/// Where a torrent is to be read from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Magnet(String),
    /// Its own file, on this PC.
    File(String),
    /// One looked at or brought before: its details are in the notes, if they are still there, else
    /// they are asked for by the link again.
    Known { hash: String, link: String },
}

/// What a torrent has, as the sheet shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub hash: String,
    pub layout: Layout,
    /// How big each file of the layout is.
    pub sizes: Vec<u64>,
    /// The link to it, for its line of the list.
    pub link: String,
}

impl Found {
    /// How big the files `chosen` are together.
    pub fn size_of(&self, chosen: impl Fn(usize) -> bool) -> u64 {
        self.shown().filter(|(n, ..)| chosen(*n)).map(|(.., size)| size).sum()
    }

    /// The files a person knows of, by number, with their place and size.
    pub fn shown(&self) -> impl Iterator<Item = (usize, &str, u64)> {
        let files = self.layout.files.iter().zip(&self.sizes).enumerate();
        files.filter_map(|(n, (path, size))| path.as_deref().map(|path| (n, path, *size)))
    }
}

/// How fast torrents may go, in bytes a second, and whether one that is whole goes on being shared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    pub down: Option<u32>,
    pub up: Option<u32>,
    pub share: bool,
}

/// What the engine is told, a line of JSON each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    /// The first of all: the folder where what is known of the torrents is written, nowhere for a
    /// private window's; and whether nobody past this PC is to be spoken to, for a trial.
    Begin { notes: Option<String>, near: bool },
    Rules(Rules),
    /// What is in it? The answer goes by `look`.
    Look { look: u64, source: Source },
    /// The person no longer wants to know.
    LookNoMore { look: u64 },
    /// Brings the files `chosen` (every one when `None`) into `folder`, where the whole of it is
    /// called `name`. What is there of it already is gone on with.
    Bring { hash: String, source: Source, folder: String, name: String, chosen: Option<Vec<usize>> },
    Pause { hash: String },
    GoOn { hash: String },
    /// It is no longer wanted, with all that came of it unless it is whole.
    Drop { hash: String },
    /// All of them stand still, to go on another day, and the engine ends.
    Leave,
}

/// How a torrent that comes is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Now {
    pub received: u64,
    /// How much of what was chosen there is in all.
    pub total: u64,
    /// All that came since it started, what is not looked over yet included: how fast it goes.
    pub moved: u64,
    /// What is on the disk is being looked over, to go on from there.
    pub checking: bool,
    /// Nobody who has it was found for a while.
    pub alone: bool,
}

/// What the engine says, a line of JSON each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Said {
    Found { look: u64, found: Found },
    NotFound { look: u64, why: Refused },
    /// Nobody who has it answered yet; it is still asked for.
    Slow { look: u64 },
    Is { hash: String, now: Now },
    Paused { hash: String },
    /// It is whole, here; `shared` while others still get it from this PC.
    Whole { hash: String, path: String, shared: bool },
    /// It can go on from where it is.
    Stopped { hash: String, why: Stopped },
    /// It cannot come.
    Refused { hash: String, why: Refused },
}

/// What is kept of a torrent in the list of downloads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Torrent {
    pub hash: String,
    /// The files chosen, by number: every one when `None`.
    pub chosen: Option<Vec<usize>>,
    /// It has several files: what there is of it is a folder.
    pub folder: bool,
    /// How it is now: not kept between runs.
    #[serde(skip)]
    pub checking: bool,
    #[serde(skip)]
    pub alone: bool,
    /// Whole, and others still get it from this PC.
    #[serde(skip)]
    pub shared: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "023688db3e17676b3bdeaac0bf55502d533304a9";

    #[test]
    fn a_magnet_link_says_which_torrent_it_is() {
        let link = format!("magnet:?xt=urn:btih:{}&dn=Um+filme%20%26%20tal&tr=udp%3A%2F%2Ftracker.example.org%3A1337%2Fannounce&tr.2=https://t.example.com/announce&ws=x", HEX.to_uppercase());
        let magnet = Magnet::parse(&link).unwrap();
        assert_eq!((magnet.hash.as_str(), magnet.name.as_deref()), (HEX, Some("Um filme & tal")));
        assert_eq!(magnet.trackers, ["udp://tracker.example.org:1337/announce", "https://t.example.com/announce"]);
        assert_eq!(Magnet::parse(&magnet.link()), Ok(magnet), "said again, it is the same one");
        assert!(is_magnet(" MAGNET:?xt=1") && !is_magnet("magnetic") && !is_magnet("m\u{e1}gnet:?"));
    }

    #[test]
    fn a_link_in_base_32_is_the_same_torrent() {
        // The bytes 0 to 19.
        let magnet = Magnet::parse("magnet:?xt=urn:btih:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT").unwrap();
        assert_eq!(magnet.hash, "000102030405060708090a0b0c0d0e0f10111213");
    }

    #[test]
    fn a_link_that_names_no_torrent_is_told_from_one_too_new() {
        for broken in ["magnet:", "magnet:?dn=a", "magnet:?xt=urn:btih:123", "magnet:?xt=urn:sha1:AAAQEAYEAUDAOCAJBIFQYDIOB4IBCEQT", "https://a.com/", "magnet:?xt=urn:btih:zz3688db3e17676b3bdeaac0bf55502d533304a9"] {
            assert_eq!(Magnet::parse(broken), Err(Refused::Broken), "{broken}");
        }
        let newer = "magnet:?xt=urn:btmh:1220caf1e1c30e81cb361b9ee167c4aa64228a7fa4fa9f6105232b28ad099f3a302e";
        assert_eq!(Magnet::parse(newer), Err(Refused::OnlyNew));
        assert_eq!(Magnet::parse(&format!("{newer}&xt=urn:btih:{HEX}")).unwrap().hash, HEX, "of both kinds");
    }

    #[test]
    fn a_link_cannot_have_the_router_asked_for_anything() {
        for good in ["udp://tracker.example.org:80", "http://1.2.3.4:6969/announce", "https://a.b/announce.php?passkey=1", "https://bad.cafe/x", "http://127.0.0.1:8080/announce", "udp://127.0.0.1:8080/announce"] {
            assert!(is_tracker(good), "{good}");
        }
        let bad = [
            "http://192.168.0.1/reboot", "http://router/reboot", "http://127.0.0.1:631/announce?x=1", "http://localhost:3000/", "http://[::1]/a", "http://[::ffff:127.0.0.1]/a",
            "http://a@127.0.0.1/announce", "http://2130706433/x", "http://0x7f.1/x", "http://127.1/x", "http://nas.local/x", "file:///C:/a", "wss://a.b/announce", "http:///announce", "http://a.b/\r\nX: 1", "nothing",
        ];
        for bad in bad {
            assert!(!is_tracker(bad), "{bad}");
        }
    }

    #[test]
    fn a_torrents_file_is_known_by_its_name_or_its_kind() {
        assert!(is_torrent_file(r"C:\D\a.torrent") && is_torrent_file("https://a.com/b.TORRENT?x=1") && !is_torrent_file(".torrent") && !is_torrent_file("a.torrent.zip"));
        assert!(is_torrent("application/x-bittorrent; charset=x", "download.php") && is_torrent("", "a.torrent") && !is_torrent("application/zip", "a.zip"));
        assert!(!is_torrent_file("ção.torre"), "cut inside no letter");
    }

    #[test]
    fn a_name_never_leads_anywhere() {
        let same = [
            ("..", "_"), (".", "_"), ("", "_"), ("...", "_"), ("a/../../b", "a_.._.._b"), (r"..\..\Windows", r".._.._Windows"), (r"C:\Windows\x.dll", "C__Windows_x.dll"),
            ("song.mp3:evil.exe", "song.mp3_evil.exe"), ("CON", "_CON"), ("nul.txt", "_nul.txt"), ("com1.tar.gz", "_com1.tar.gz"), ("COM\u{b9}", "_COM\u{b9}"), ("aux .txt", "_aux .txt"), ("console.log", "console.log"),
            ("photo.jpg. . ", "photo.jpg"), ("  a.txt", "a.txt"), ("a\0b\n.txt", "a_b_.txt"), ("fotos\u{202e}gpj.exe", "fotosgpj.exe"), ("a\u{200b}.txt", "a.txt"), ("Olá, 世界 🎬.mkv", "Olá, 世界 🎬.mkv"),
        ];
        for (raw, safe) in same {
            assert_eq!(safe_name(raw), safe, "{raw:?}");
        }
        let long = format!("{}.mkv", "ã🎬".repeat(200));
        let cut = safe_name(&long);
        assert!(cut.ends_with(".mkv") && cut.encode_utf16().count() <= MOST_NAME && cut.starts_with("ã🎬"), "{cut}");
        assert!(safe_name(&"x".repeat(999)).len() == MOST_NAME);
        assert_eq!(safe_name(&format!("{}{}", " .".repeat(300), "a")), safe_name(&format!("{}{}", " .".repeat(300), "a")).trim_end_matches(['.', ' ']), "cut at a point, it does not end in one");
    }

    #[test]
    fn no_two_files_go_to_one_place() {
        let path = |text: &str| Some(text.split('/').map(str::to_string).collect::<Vec<_>>());
        let files = [path("a/b.txt"), path("A/B.TXT"), path("a"), path("a/b.txt/c"), None, path("x:y"), path("x_y"), path("x?y"), path("../../up.txt")];
        let laid = lay_out("../Meu/torrent", false, &files).unwrap();
        assert_eq!(laid.top, ".._Meu_torrent");
        let places: Vec<&str> = laid.files.iter().map(|f| f.as_deref().unwrap_or("-")).collect();
        assert_eq!(places, [r"a\b (1).txt", r"A\B (2).TXT", "a (1)", r"a\b.txt\c", "-", "x_y", "x_y (1)", "x_y (2)", r"_\_\up.txt"]);
        let lower: HashSet<String> = places.iter().map(|p| p.to_lowercase()).collect();
        assert_eq!(lower.len(), places.len());
        for place in places {
            assert!(!place.contains("..") && !place.contains([':', '/']) && !place.starts_with('\\'), "{place}");
        }
    }

    #[test]
    fn a_torrent_with_too_much_in_it_is_refused() {
        assert_eq!(lay_out("a", false, &[]), Err(Refused::Broken));
        assert_eq!(lay_out("a", false, &[Some(Vec::new())]), Err(Refused::Broken));
        assert_eq!(lay_out("a", false, &vec![Some(vec!["b".into()]); MOST_FILES + 1]), Err(Refused::TooBig));
        assert_eq!(lay_out("a", false, &[Some(vec!["b".into(); MOST_DEEP + 1])]), Err(Refused::TooBig));
        // As many of one name as it takes, and in no time.
        let laid = lay_out("a", false, &vec![Some(vec!["b".into()]); MOST_FILES]).unwrap();
        assert_eq!(laid.files.last().unwrap().as_deref(), Some(format!("b ({})", MOST_FILES - 1).as_str()));
        let one = lay_out("CON", true, &[Some(vec!["CON".into()])]).unwrap();
        assert_eq!((one.top.as_str(), one.files), ("_CON", vec![Some("_CON".to_string())]));
    }

    #[test]
    fn what_is_chosen_has_a_size() {
        let layout = lay_out("a", false, &[Some(vec!["b".into()]), None, Some(vec!["c".into()])]).unwrap();
        let found = Found { layout, sizes: vec![10, 5, 7], ..Found::default() };
        assert_eq!((found.size_of(|_| true), found.size_of(|n| n == 2), found.size_of(|n| n == 1)), (17, 7, 0));
        assert_eq!(found.shown().map(|(n, path, _)| (n, path)).collect::<Vec<_>>(), [(0, "b"), (2, "c")]);
    }

    #[test]
    fn what_is_said_goes_in_one_line() {
        let order = Order::Bring { hash: HEX.into(), source: Source::File("C:\\a\nb".into()), folder: "C:\\D".into(), name: "a\nb".into(), chosen: Some(vec![0, 2]) };
        let line = serde_json::to_string(&order).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(serde_json::from_str::<Order>(&line).unwrap(), order);
    }
}
