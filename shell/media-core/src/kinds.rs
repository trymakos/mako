//! What a file is, by its extension and, where that is not enough, by how it begins.

/// How a file is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Film,
    Sound,
    /// One picture, still or moving.
    Picture,
    /// Pages told by a printer's language.
    Pages,
    /// Pages that are pictures in an archive.
    Comic,
    /// Words, whatever they say.
    Text,
    /// Names of other files, to be played one after the other.
    List,
}

impl Kind {
    /// It is looked at, and does not go by itself.
    pub const fn is_still(self) -> bool {
        matches!(self, Self::Picture | Self::Pages | Self::Comic | Self::Text)
    }
}

pub const FILMS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "f4v", "ts", "m2ts", "mts", "m2t",
    "mpg", "mpeg", "mpe", "m1v", "m2v", "mpv", "vob", "ogv", "ogm", "3gp", "3g2", "asf", "qt",
    "mk3d", "divx", "dv", "dif", "mod", "tod", "trp", "tp", "wtv", "dvr-ms", "ivf", "obu", "h264",
    "264", "avc", "h265", "265", "hevc", "mjpeg", "mjpg", "mxf", "rm", "rmvb", "amv", "nut", "y4m",
    "swf",
];

pub const SOUNDS: &[&str] = &[
    "mp3", "flac", "wav", "ogg", "oga", "opus", "m4a", "m4b", "m4r", "aac", "adts", "wma", "alac",
    "aiff", "aif", "aifc", "au", "snd", "caf", "w64", "rf64", "bwf", "wave", "voc", "ircam", "sf",
    "mp2", "mpa", "mp1", "mka", "weba", "amr", "ac3", "eac3", "ec3", "dts", "ape", "wv", "tta",
    "spx", "gsm", "thd", "mpc", "ra", "mid", "midi", "kar", "rmi", "3ga", "fla",
];

pub const PICTURES: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "webp", "bmp", "dib", "tif", "tiff", "ico",
    "cur", "heic", "heif", "hif", "avif", "jxl", "jxr", "wdp", "hdp", "svg", "svgz", "tga", "vda",
    "icb", "vst", "psd", "psb", "dds", "exr", "hdr", "pic", "qoi", "pcx", "ppm", "pgm", "pbm",
    "pnm", "pam", "pfm", "ff", "sgi", "rgb", "rgba", "bw", "ras", "sun", "xbm", "xpm", "xwd",
    "dpx", "wbmp", "icns", "emf", "wmf", "mpo", "jps", "kra", "ora", // Cameras' own
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "sr2", "srf", "orf", "rw2", "raf", "pef",
    "srw", "erf", "kdc", "dcr", "mrw", "3fr", "iiq", "x3f",
];

pub const PAGES: &[&str] = &["pdf", "ai"];

pub const COMICS: &[&str] = &["cbz"];

pub const LISTS: &[&str] = &[
    "m3u", "m3u8", "pls", "cue", "xspf", "wpl", "asx", "wax", "wvx",
];

/// Documents that are an archive or a language of their own, of which the words are shown.
pub const DOCUMENTS: &[&str] = &[
    "rtf", "docx", "docm", "odt", "epub", "pptx", "pptm", "odp", "xlsx", "xlsm", "ods", "fb2",
];

/// Plain words. Any other file that reads as words is shown as they are too.
pub const TEXTS: &[&str] = &[
    "txt", "md", "markdown", "log", "nfo", "diz", "json", "jsonl", "xml", "yaml", "yml", "toml",
    "ini", "cfg", "conf", "csv", "tsv", "html", "htm", "css", "js", "mjs", "ts", "tsx", "jsx",
    "rs", "py", "c", "h", "cpp", "hpp", "cs", "java", "kt", "go", "rb", "php", "lua", "sh", "bat",
    "cmd", "ps1", "sql", "tex", "bib", "reg", "inf", "srt", "vtt", "ass", "ssa", "lrc", "sub",
    "diff", "patch",
];

/// What the file with this `extension` is, which begins with `head`: its first few thousand bytes,
/// or fewer when it is shorter. `None` is for one nobody knows, which may still be a film.
pub fn kind_of(extension: &str, head: &[u8]) -> Option<Kind> {
    let extension = extension.to_ascii_lowercase();
    let is = |all: &[&str]| all.contains(&extension.as_str());
    // The code of a web page and what a tuner records are both called this.
    if matches!(extension.as_str(), "ts" | "mts" | "mod") && reads_as_words(head) {
        return Some(Kind::Text);
    }
    // A picture that is told as a program, and one that is a drawing, read as words too.
    if is(FILMS) {
        Some(Kind::Film)
    } else if is(SOUNDS) {
        Some(Kind::Sound)
    } else if is(PICTURES) {
        Some(Kind::Picture)
    } else if is(PAGES) {
        Some(Kind::Pages)
    } else if is(COMICS) {
        Some(Kind::Comic)
    } else if is(LISTS) {
        Some(Kind::List)
    } else if is(DOCUMENTS) || is(TEXTS) {
        Some(Kind::Text)
    } else {
        begins(head)
    }
}

/// What it is by how it begins alone.
fn begins(head: &[u8]) -> Option<Kind> {
    const STARTS: &[(&[u8], Kind)] = &[
        (b"%PDF", Kind::Pages),
        (b"\x89PNG", Kind::Picture),
        (b"\xFF\xD8\xFF", Kind::Picture),
        (b"GIF8", Kind::Picture),
        (b"BM", Kind::Picture),
        (b"II*\0", Kind::Picture),
        (b"MM\0*", Kind::Picture),
        (b"8BPS", Kind::Picture),
        (b"qoif", Kind::Picture),
        (b"DDS ", Kind::Picture),
        (b"icns", Kind::Picture),
        (b"farbfeld", Kind::Picture),
        (b"\x76\x2F\x31\x01", Kind::Picture),
        (b"ID3", Kind::Sound),
        (b"fLaC", Kind::Sound),
        (b"#EXTM3U", Kind::List),
    ];
    if let Some(&(_, kind)) = STARTS.iter().find(|(start, _)| head.starts_with(start)) {
        return Some(kind);
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        return Some(Kind::Picture);
    }
    if head.get(4..8) == Some(b"ftyp") {
        return Some(match head.get(8..12)? {
            b"heic" | b"heix" | b"mif1" | b"msf1" | b"avif" | b"avis" => Kind::Picture,
            b"M4A " | b"M4B " => Kind::Sound,
            _ => Kind::Film,
        });
    }
    reads_as_words(head).then_some(Kind::Text)
}

/// Nothing in it that words do not have.
fn reads_as_words(head: &[u8]) -> bool {
    if head.is_empty() {
        return false;
    }
    if head.starts_with(b"\xFF\xFE") || head.starts_with(b"\xFE\xFF") {
        return true;
    }
    let odd = head
        .iter()
        .filter(|&&b| b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B))
        .count();
    if odd > 0 {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // Cut in the middle of a letter, or of before everybody wrote alike: mostly plain letters.
        Err(e) => {
            e.valid_up_to() + 4 > head.len()
                || head.iter().filter(|b| b.is_ascii()).count() * 10 >= head.len() * 7
        }
    }
}

/// A pattern of the file dialogs: `*.a;*.b`.
pub fn pattern(groups: &[&[&str]]) -> String {
    let mut out = String::new();
    for extension in groups.iter().copied().flatten() {
        if !out.is_empty() {
            out.push(';');
        }
        out.push_str("*.");
        out.push_str(extension);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_tells_and_where_it_does_not_the_start_does() {
        assert_eq!(kind_of("MKV", b""), Some(Kind::Film));
        assert_eq!(kind_of("svg", b"<svg"), Some(Kind::Picture));
        assert_eq!(kind_of("srt", b"1\n"), Some(Kind::Text));
        assert_eq!(kind_of("", b"%PDF-1.7"), Some(Kind::Pages));
        assert_eq!(kind_of("bin", b"\0\0\0\x20ftypavif"), Some(Kind::Picture));
        assert_eq!(kind_of("gitignore", b"target/\n"), Some(Kind::Text));
        assert_eq!(kind_of("exe", b"MZ\x90\0\x03"), None);
        assert_eq!(kind_of("", b""), None);
    }

    #[test]
    fn a_program_and_a_recording_of_the_same_name_are_told_apart() {
        assert_eq!(kind_of("ts", b"export const a = 1;"), Some(Kind::Text));
        assert_eq!(kind_of("ts", b"\x47\x40\0\x10\0"), Some(Kind::Film));
    }

    #[test]
    fn old_letters_still_read_as_words() {
        assert_eq!(kind_of("x", b"cora\xE7\xE3o e mais nada"), Some(Kind::Text));
        assert_eq!(kind_of("x", b"\xE7\xE3\xE1\xE9\xED"), None);
        // Cut in the middle of a letter.
        assert_eq!(
            kind_of("x", "ação".as_bytes().split_last().unwrap().1),
            Some(Kind::Text)
        );
    }

    #[test]
    fn no_extension_is_two_things() {
        let groups = [FILMS, SOUNDS, PICTURES, PAGES, COMICS, LISTS, DOCUMENTS];
        for (i, group) in groups.iter().enumerate() {
            for one in *group {
                assert!(
                    groups[i + 1..].iter().all(|other| !other.contains(one)),
                    "{one}"
                );
                assert!(!TEXTS.contains(one) || *one == "ts", "{one}");
            }
        }
        assert_eq!(pattern(&[PAGES, COMICS]), "*.pdf;*.ai;*.cbz");
    }
}
