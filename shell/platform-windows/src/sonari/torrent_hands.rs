//! What the program that brings torrents (`sonari-torrents`) has done by Windows: it knows of files and
//! of torrents, and the rest is as for any file Sonari brings itself (`in_parts.rs`).

use std::fs::File;
use std::path::Path;

use super::in_parts;

pub use super::web::TORRENTS_FLAG;

/// Tells Windows that `file` came from the internet, and has the antivirus look at it unless it is
/// `light`. False when it is not to be kept.
pub fn vouch(file: &Path, light: bool) -> bool {
    if light {
        in_parts::mark(file);
        return true;
    }
    // No address is told: it came from people, and which torrent it was is nobody else's business.
    in_parts::vouch(file, &in_parts::Ask::default(), true)
}

/// `file` takes up only what is written in it.
pub fn make_sparse(file: &File) {
    in_parts::make_sparse(file);
}

/// How many bytes are free where `folder` is.
pub fn room(folder: &Path) -> Option<u64> {
    in_parts::room(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_a_torrent_is_marked_as_from_the_internet() {
        let folder = std::env::temp_dir().join(format!("sonari-torrent-hands-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, light) in [("a.txt", true), ("b.txt", false)] {
            let file = folder.join(name);
            std::fs::write(&file, "x").unwrap();
            assert!(vouch(&file, light) && file.exists());
            let mark = std::fs::read_to_string(format!("{}:Zone.Identifier", file.display())).unwrap();
            assert!(mark.contains("ZoneId=3") && !mark.contains("magnet"), "{name}: {mark}");
        }
        let _ = std::fs::remove_dir_all(folder);
    }
}
