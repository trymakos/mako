//! What a torrent's file says, read with care: a stranger wrote it. Only what is needed of it goes on,
//! in a file made anew: which files there are, and the trackers that may be asked.

use librqbit::torrent_from_bytes;
use shell_core::sonari::torrents::{Found, MOST_BYTES, MOST_FILES, Magnet, Refused, is_tracker, lay_out};

/// Trackers one torrent may have asked.
const MOST_TRACKERS: usize = 60;

/// A torrent whose details are known.
#[derive(Clone, Debug)]
pub(crate) struct Details {
    pub found: Found,
    /// Its file, with only what goes on.
    pub bytes: Vec<u8>,
    /// Where each file begins, were they one after another.
    pub starts: Vec<u64>,
}

/// Reads a torrent's own file.
pub(crate) fn read(bytes: &[u8]) -> Result<Details, Refused> {
    if bytes.len() as u64 > MOST_BYTES {
        return Err(Refused::TooBig);
    }
    let Ok(torrent) = torrent_from_bytes(bytes) else {
        // The newer kind says so, and has none of what the older one needs.
        let newer = bytes.windows(15).any(|at| at == b"12:meta version") && !bytes.windows(8).any(|at| at == b"6:pieces");
        return Err(if newer { Refused::OnlyNew } else { Refused::Broken });
    };
    let mut trackers: Vec<String> = Vec::new();
    for tracker in torrent.iter_announce() {
        if let Ok(tracker) = std::str::from_utf8(tracker.as_ref())
            && is_tracker(tracker)
            && !trackers.iter().any(|known| known == tracker)
            && trackers.len() < MOST_TRACKERS
        {
            trackers.push(tracker.to_string());
        }
    }
    let raw = torrent.info.raw_bytes.as_ref();
    let hash = torrent.info_hash.as_string();
    if torrent.info.data.files.as_ref().is_some_and(|files| files.len() > MOST_FILES) {
        return Err(Refused::TooBig);
    }
    let single = torrent.info.data.files.is_none();
    // What the engine itself takes for damaged or hostile.
    let info = torrent.info.data.clone().validate().map_err(|_| Refused::Broken)?;
    let name = info.name().map(|name| name.into_owned()).unwrap_or_else(|| hash.clone());
    let (mut files, mut sizes, mut starts, mut at) = (Vec::new(), Vec::new(), Vec::new(), 0u64);
    for file in info.iter_file_details() {
        files.push((!file.attrs().padding).then(|| file.filename.to_vec()));
        sizes.push(file.len);
        starts.push(at);
        at = at.checked_add(file.len).ok_or(Refused::Broken)?;
    }
    let layout = lay_out(&name, single, &files)?;
    if layout.files.iter().all(Option::is_none) {
        return Err(Refused::Broken);
    }
    let link = Magnet { hash: hash.clone(), name: Some(layout.top.clone()), trackers: trackers.clone() }.link();
    let bytes = file_of(raw, &trackers);
    Ok(Details { found: Found { hash, layout, sizes, link }, bytes, starts })
}

/// A torrent's file with this and no more: its files (`info`, as they were written) and its trackers.
fn file_of(info: &[u8], trackers: &[String]) -> Vec<u8> {
    let text = |text: &str| format!("{}:{text}", text.len()).into_bytes();
    let mut out = vec![b'd'];
    if let Some(first) = trackers.first() {
        out.extend(text("announce"));
        out.extend(text(first));
        out.extend(text("announce-list"));
        let tiers = trackers.iter().flat_map(|tracker| [b"l".to_vec(), text(tracker), b"e".to_vec()].concat());
        out.push(b'l');
        out.extend(tiers);
        out.push(b'e');
    }
    out.extend(text("info"));
    out.extend_from_slice(info);
    out.push(b'e');
    out
}
