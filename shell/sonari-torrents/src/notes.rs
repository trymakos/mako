//! What is written down of a torrent, to go on with it another day: where it goes, what was chosen of
//! it and how far it was. Of a private window's nothing is.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::details::{self, Details};

/// Where a torrent goes and what of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Note {
    pub folder: String,
    pub name: String,
    pub chosen: Option<Vec<usize>>,
    pub received: u64,
    pub total: u64,
    /// It stood still when this was written: all that is said to be on the disk is. Left otherwise,
    /// by a power cut or so, it is all looked over before it goes on.
    pub rests: bool,
}

/// The folder of the notes.
#[derive(Clone, Debug)]
pub(crate) struct Notes(Option<PathBuf>);

impl Notes {
    pub(crate) fn new(folder: Option<PathBuf>) -> Self {
        if let Some(folder) = &folder {
            let _ = std::fs::create_dir_all(folder);
        }
        let notes = Self(folder);
        notes.tidy();
        notes
    }

    /// The engine's own list of what was coming goes: only what is asked for goes on.
    pub(crate) fn tidy(&self) {
        if let Some(folder) = &self.0 {
            let _ = std::fs::remove_file(folder.join("session.json"));
        }
    }

    pub(crate) fn folder(&self) -> Option<&Path> {
        self.0.as_deref()
    }

    /// Where `what` of torrent `hash` is written.
    pub(crate) fn at(&self, hash: &str, what: &str) -> Option<PathBuf> {
        // Made of nothing but digits: it is never a way out of the folder.
        let good = hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        self.0.as_ref().filter(|_| good).map(|folder| folder.join(format!("{hash}.{what}")))
    }

    pub(crate) fn note(&self, hash: &str) -> Option<Note> {
        serde_json::from_slice(&std::fs::read(self.at(hash, "json")?).ok()?).ok()
    }

    pub(crate) fn write(&self, hash: &str, note: &Note) {
        if let Some(at) = self.at(hash, "json")
            && let Ok(json) = serde_json::to_vec(note)
        {
            let _ = write_whole(&at, &json);
        }
    }

    pub(crate) fn details(&self, hash: &str) -> Option<Details> {
        let details = details::read(&std::fs::read(self.at(hash, "meta")?).ok()?).ok()?;
        (details.found.hash == hash).then_some(details)
    }

    pub(crate) fn keep(&self, details: &Details) {
        if let Some(at) = self.at(&details.found.hash, "meta") {
            let _ = write_whole(&at, &details.bytes);
        }
    }

    /// Nothing is said to be on the disk any more: it is all looked over.
    pub(crate) fn doubt(&self, hash: &str) {
        if let Some(at) = self.at(hash, "bitv") {
            let _ = std::fs::remove_file(at);
        }
    }

    /// It is whole, and others still get it from here: it is not gone on with another day.
    pub(crate) fn forget_but_edges(&self, hash: &str) {
        self.remove(hash, &["json", "meta"]);
    }

    pub(crate) fn forget(&self, hash: &str) {
        // `torrent` and `bitv` are the engine's own.
        self.remove(hash, &["json", "meta", "edges", "torrent", "bitv"]);
    }

    fn remove(&self, hash: &str, all: &[&str]) {
        for what in all {
            if let Some(at) = self.at(hash, what) {
                let _ = std::fs::remove_file(at);
            }
        }
    }
}

/// Writes `at` so that it is there whole or as it was.
fn write_whole(at: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut near = at.as_os_str().to_owned();
    near.push(".new");
    std::fs::write(&near, bytes)?;
    std::fs::rename(&near, at)
}
