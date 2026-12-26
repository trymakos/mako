//! Words out of a file, whatever wrote them: plain ones in any of the old alphabets of the West or
//! in Unicode, and those inside a document.

use std::ops::Range;

/// A text to be read, and where each of its lines is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Text {
    pub body: String,
    lines: Vec<u32>,
    /// The file went on, and is not shown to its end.
    pub is_cut: bool,
}

impl Text {
    pub fn new(body: String, is_cut: bool) -> Self {
        let mut lines = vec![0];
        lines.extend(
            body.bytes()
                .enumerate()
                .filter(|(_, b)| *b == b'\n')
                .map(|(i, _)| i as u32 + 1),
        );
        Self {
            body,
            lines,
            is_cut,
        }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.body.is_empty()
    }

    /// Where line `i` is, without what ends it.
    pub fn line(&self, i: usize) -> Range<usize> {
        let from = self.lines.get(i).map_or(self.body.len(), |&at| at as usize);
        let end = self
            .lines
            .get(i + 1)
            .map_or(self.body.len(), |&at| at as usize - 1);
        let end = if self.body[from..end].ends_with('\r') {
            end - 1
        } else {
            end
        };
        from..end
    }
}

/// The letters the first 32 places of the upper half are in Windows' alphabet of the West.
const WEST: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

fn west(b: u8) -> char {
    match b {
        0x80..=0x9F => WEST[usize::from(b) - 0x80],
        _ => b.into(),
    }
}

/// The upper half of the alphabet of the first PCs, which drawings in letters are made of.
const PC: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐\
                  └┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{A0}";

/// The words of a note that comes with a film or a program, drawn in the letters of the first PCs.
pub fn drawn_words(bytes: &[u8]) -> String {
    if bytes.is_ascii() || std::str::from_utf8(bytes).is_ok() || bytes.starts_with(b"\xFF\xFE") {
        return words_of(bytes);
    }
    let upper: Vec<char> = PC.chars().collect();
    bytes
        .iter()
        .map(|&b| match b {
            0x80.. => upper.get(usize::from(b) - 0x80).copied().unwrap_or(' '),
            _ => b.into(),
        })
        .collect()
}

/// The words in `bytes`, by the mark they begin with or by whether they read as Unicode.
pub fn words_of(bytes: &[u8]) -> String {
    let wide = |bytes: &[u8], order: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|b| order(*b)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        // Two bytes a letter with no mark: every other one of a western text is nothing.
        [_, 0, _, 0, ..] => wide(bytes, u16::from_le_bytes),
        [0, _, 0, _, ..] => wide(bytes, u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_string(),
            // Cut in the middle of its last letter.
            Err(e) if e.error_len().is_none() => {
                String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()
            }
            Err(_) => bytes.iter().map(|&b| west(b)).collect(),
        },
    }
}

/// The words of a rich text, without how they look.
pub fn rich(bytes: &[u8]) -> String {
    let mut out = String::new();
    // For each group that is open, whether what is in it is not for reading, and how many letters
    // stand in for one that old readers do not know.
    let mut groups: Vec<(bool, usize)> = Vec::new();
    let (mut quiet, mut stand_in) = (false, 1usize);
    let mut skip = 0;
    let mut i = 0;
    let mut half: Option<u16> = None;
    while let Some(&b) = bytes.get(i) {
        i += 1;
        match b {
            b'{' => groups.push((quiet, stand_in)),
            b'}' => (quiet, stand_in) = groups.pop().unwrap_or((false, 1)),
            b'\\' => {
                let Some(&next) = bytes.get(i) else { break };
                if !next.is_ascii_alphabetic() {
                    i += 1;
                    match next {
                        b'\'' => {
                            let hex = bytes
                                .get(i..i + 2)
                                .and_then(|h| std::str::from_utf8(h).ok());
                            i += 2;
                            if skip > 0 {
                                skip -= 1;
                            } else if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok())
                                && !quiet
                            {
                                out.push(west(v));
                            }
                        }
                        b'*' => quiet = true,
                        b'~' if !quiet => out.push('\u{A0}'),
                        b'\\' | b'{' | b'}' if !quiet => out.push(next.into()),
                        b'\n' | b'\r' if !quiet => out.push('\n'),
                        _ => {}
                    }
                    continue;
                }
                let from = i;
                while bytes.get(i).is_some_and(u8::is_ascii_alphabetic) {
                    i += 1;
                }
                let word = &bytes[from..i];
                let from = i;
                if bytes.get(i) == Some(&b'-') {
                    i += 1;
                }
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                }
                let number: Option<i32> = std::str::from_utf8(&bytes[from..i])
                    .ok()
                    .and_then(|n| n.parse().ok());
                if bytes.get(i) == Some(&b' ') {
                    i += 1;
                }
                match word {
                    b"fonttbl" | b"colortbl" | b"stylesheet" | b"info" | b"pict" | b"object"
                    | b"header" | b"footer" | b"headerl" | b"headerr" | b"footerl" | b"footerr" => {
                        quiet = true;
                    }
                    b"uc" => stand_in = number.unwrap_or(1).clamp(0, 8) as usize,
                    b"bin" => i = i.saturating_add(number.unwrap_or(0).max(0) as usize),
                    _ if quiet => {}
                    b"par" | b"line" | b"sect" | b"page" | b"row" => out.push('\n'),
                    b"tab" | b"cell" => out.push('\t'),
                    b"emdash" => out.push('—'),
                    b"endash" => out.push('–'),
                    b"lquote" => out.push('‘'),
                    b"rquote" => out.push('’'),
                    b"ldblquote" => out.push('“'),
                    b"rdblquote" => out.push('”'),
                    b"bullet" => out.push('•'),
                    b"u" => {
                        let unit = number.unwrap_or(0) as u16;
                        skip = stand_in;
                        // The rarer letters come in two halves.
                        match (half.take(), unit) {
                            (_, 0xD800..=0xDBFF) => half = Some(unit),
                            (Some(first), _) => {
                                out.push_str(&String::from_utf16_lossy(&[first, unit]))
                            }
                            (None, _) => out.extend(char::from_u32(unit.into())),
                        }
                    }
                    _ => {}
                }
            }
            b'\r' | b'\n' => {}
            _ if skip > 0 => skip -= 1,
            _ if quiet => {}
            _ => out.push(west(b)),
        }
    }
    out
}

/// The words of a page or of a document written in tags. `ends` are the tags a line ends with, and
/// `tabs` those that stand between two cells.
pub fn tagged(xml: &str, ends: &[&str], tabs: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = xml;
    let mut quiet: Option<&str> = None;
    while let Some(at) = rest.find('<') {
        if quiet.is_none() {
            plain(&rest[..at], &mut out);
        }
        let tag = &rest[at + 1..];
        if let Some(note) = tag.strip_prefix("!--") {
            rest = note.split_once("-->").map_or("", |(_, rest)| rest);
            continue;
        }
        let Some(end) = tag.find('>') else {
            return out;
        };
        let (inside, after) = (&tag[..end], &tag[end + 1..]);
        rest = after;
        let (closes, name) = match inside.strip_prefix('/') {
            Some(name) => (true, name),
            None => (inside.ends_with('/'), inside),
        };
        let name = name
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        if let Some(of) = quiet {
            if closes && name.eq_ignore_ascii_case(of) {
                quiet = None;
            }
            continue;
        }
        if let (false, Some(of)) = (
            closes,
            ["script", "style", "head"]
                .into_iter()
                .find(|of| name.eq_ignore_ascii_case(of)),
        ) {
            quiet = Some(of);
            continue;
        }
        if closes && ends.contains(&name) {
            out.push('\n');
        } else if closes && tabs.contains(&name) {
            out.push('\t');
        }
    }
    out
}

/// Words between two tags, with the letters that stand for others put back.
fn plain(words: &str, out: &mut String) {
    // Spaces that are only there to lay out the file are one.
    let words = if words.trim().is_empty() && words.contains('\n') {
        ""
    } else {
        words
    };
    let mut rest = words;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|&end| end <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let letter = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{A0}'),
            _ => name
                .strip_prefix('#')
                .and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => n.parse().ok(),
                })
                .and_then(char::from_u32),
        };
        match letter {
            Some(letter) => out.push(letter),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_read_in_the_alphabet_they_were_written_in() {
        assert_eq!(words_of("ação".as_bytes()), "ação");
        assert_eq!(words_of(b"a\xE7\xE3o \x93sim\x94"), "ação “sim”");
        assert_eq!(words_of(b"\xFF\xFEa\0\xE7\0"), "aç");
        assert_eq!(words_of(b"\0a\0b"), "ab");
        assert_eq!(words_of(b"\xEF\xBB\xBFa"), "a");
        assert_eq!(words_of(&"aé".as_bytes()[..2]), "a");
    }

    #[test]
    fn a_note_drawn_in_letters_keeps_its_drawing() {
        assert_eq!(PC.chars().count(), 128);
        assert_eq!(drawn_words(b"\xDB\xB2 a \xC4\xBF\x80\xFE"), "█▓ a ─┐Ç■");
        assert_eq!(drawn_words("ação".as_bytes()), "ação");
    }

    #[test]
    fn lines_end_as_any_system_ends_them() {
        let text = Text::new("um\r\ndois\n\ntrês".into(), false);
        let lines: Vec<&str> = (0..text.len()).map(|i| &text.body[text.line(i)]).collect();
        assert_eq!(lines, ["um", "dois", "", "três"]);
        assert_eq!(text.line(9), text.body.len()..text.body.len());
    }

    #[test]
    fn a_rich_text_gives_its_words_and_not_its_fonts() {
        let rtf = br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\*\generator X;}\b Ol\'e1\b0 , \u8364?5\par {\i dois}\tab \\}";
        assert_eq!(rich(rtf), "Olá, €5\ndois\t\\");
    }

    #[test]
    fn a_document_in_tags_gives_its_words() {
        let xml = "<w:p><w:t>a &amp; b</w:t></w:p>\n<w:p>c<w:tab/>&#233;</w:p>";
        assert_eq!(tagged(xml, &["w:p"], &["w:tab"]), "a & b\nc\té\n");
        let page =
            "<html><head><title>x</title></head><p>um<!-- > --> dois</p><script>a<b</script>";
        assert_eq!(tagged(page, &["p"], &[]), "um dois\n");
        assert_eq!(tagged("a & b &nada", &[], &[]), "");
    }
}
