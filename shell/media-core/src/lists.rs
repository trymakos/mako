//! Lists of films and songs, in the ways other players write them.

use std::path::{Path, PathBuf};

/// The files a list names, where they are. Those of the web are left out: nothing here goes online.
pub fn files_of(bytes: &[u8], extension: &str, folder: &Path) -> Vec<PathBuf> {
    let text = crate::texts::words_of(bytes);
    let extension = extension.to_ascii_lowercase();
    let names: Vec<String> = match extension.as_str() {
        "pls" => text
            .lines()
            .filter_map(|line| line.trim().split_once('='))
            .filter(|(name, _)| name.to_ascii_lowercase().starts_with("file"))
            .map(|(_, file)| file.trim().to_string())
            .collect(),
        "cue" => text
            .lines()
            .filter_map(|line| {
                let rest = line.trim().strip_prefix("FILE")?.trim();
                Some(match rest.strip_prefix('"') {
                    Some(rest) => rest.split('"').next()?.to_string(),
                    None => rest
                        .rsplit_once(' ')
                        .map_or(rest, |(name, _)| name)
                        .to_string(),
                })
            })
            .collect(),
        "xspf" => between(&text, "<location>", "</location>"),
        "wpl" | "zpl" => quoted(&text, "src="),
        "asx" | "wax" | "wvx" => quoted(&text, "href="),
        _ => text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(ToString::to_string)
            .collect(),
    };
    let mut files = Vec::new();
    for name in names {
        let Some(file) = place(&name, folder) else {
            continue;
        };
        // A cue names the same file once, whatever it says of the songs in it.
        if files.last() != Some(&file) {
            files.push(file);
        }
    }
    files
}

fn between(text: &str, open: &str, close: &str) -> Vec<String> {
    text.split(open)
        .skip(1)
        .filter_map(|rest| rest.split(close).next())
        .map(unnamed)
        .collect()
}

fn quoted(text: &str, name: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    lower
        .match_indices(name)
        .filter_map(|(at, _)| {
            let rest = text.get(at + name.len()..)?.trim_start();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            rest[1..].split(quote).next().map(unnamed)
        })
        .collect()
}

fn unnamed(name: &str) -> String {
    name.trim()
        .replace("&amp;", "&")
        .replace("&apos;", "'")
        .replace("&quot;", "\"")
}

fn place(name: &str, folder: &Path) -> Option<PathBuf> {
    let name = match name.split_once("://") {
        Some((kind, rest)) if kind.eq_ignore_ascii_case("file") => {
            let rest = rest.strip_prefix("localhost").unwrap_or(rest);
            // `/C:/song.mp3`: the first bar belongs to the address.
            let path = match rest.as_bytes() {
                [b'/', _, b':', ..] => &rest[1..],
                _ => rest,
            };
            unescaped(path)
        }
        Some(_) => return None,
        None => name.to_string(),
    };
    // Lists made on other systems part their folders with a bar.
    let path = PathBuf::from(if cfg!(windows) {
        name.replace('/', "\\")
    } else {
        name
    });
    Some(if path.is_absolute() {
        path
    } else {
        folder.join(path)
    })
}

fn unescaped(name: &str) -> String {
    let mut out = Vec::with_capacity(name.len());
    let mut bytes = name.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next(), bytes.next()].map(Option::unwrap_or_default);
            let v = std::str::from_utf8(&hex)
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            out.push(v.unwrap_or(b'%'));
        } else {
            out.push(b);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str, extension: &str) -> Vec<String> {
        files_of(text.as_bytes(), extension, Path::new("m"))
            .iter()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    #[test]
    fn every_way_to_write_a_list_gives_its_files() {
        let plain = "#EXTM3U\r\n#EXTINF:1,Um\r\na/um.mp3\r\n\r\nhttp://x/y.mp3\ndois.mp3\n";
        assert_eq!(names(plain, "m3u8"), ["m/a/um.mp3", "m/dois.mp3"]);
        assert_eq!(
            names("[playlist]\nFile1=um.mp3\nTitle1=Um\nFile2=b.ogg", "pls"),
            ["m/um.mp3", "m/b.ogg"]
        );
        let cue =
            "PERFORMER \"X\"\nFILE \"disco 1.flac\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00";
        assert_eq!(names(cue, "cue"), ["m/disco 1.flac"]);
        let xspf =
            "<track><location>um%20b.mp3</location></track><location>a &amp; b.mp3</location>";
        assert_eq!(names(xspf, "xspf"), ["m/um%20b.mp3", "m/a & b.mp3"]);
        assert_eq!(
            names("<media src=\"um.mp3\"/><media src='b.mp3'/>", "wpl"),
            ["m/um.mp3", "m/b.mp3"]
        );
        assert_eq!(
            names("<ASX><Ref HREF=\"um.wmv\"/></ASX>", "asx"),
            ["m/um.wmv"]
        );
    }

    #[test]
    fn an_address_of_this_computer_is_a_file() {
        assert_eq!(
            names("file:///m/com%20espa%C3%A7o.mp3", "m3u"),
            ["/m/com espaço.mp3"]
        );
        assert_eq!(names("https://x/y.mp3", "m3u"), Vec::<String>::new());
    }
}
