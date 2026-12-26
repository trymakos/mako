//! The words of a document that is an archive of pages in tags, without how they look.

use std::fmt::Write as _;

use crate::texts::{tagged, words_of};

/// Reads one part of the archive.
pub type Part<'a> = dyn FnMut(&str) -> Option<Vec<u8>> + 'a;

/// `names` are the parts there are. `None` when it is not what its extension says.
pub fn words_in(extension: &str, names: &[String], part: &mut Part<'_>) -> Option<String> {
    let mut read = |name: &str| part(name).map(|bytes| words_of(&bytes));
    let words = match extension {
        "docx" | "docm" => tagged(
            &read("word/document.xml")?,
            &["w:p", "w:br", "w:cr"],
            &["w:tab"],
        ),
        "odt" | "odp" => {
            let xml = read("content.xml")?.replace("<text:s/>", " ");
            tagged(
                &xml,
                &["text:p", "text:h", "text:line-break", "draw:page"],
                &["text:tab"],
            )
        }
        "ods" => tagged(
            &read("content.xml")?,
            &["table:table-row", "table:table"],
            &["table:table-cell"],
        ),
        "pptx" | "pptm" => {
            let mut slides: Vec<(u32, &String)> = names
                .iter()
                .filter_map(|name| {
                    let number = name
                        .strip_prefix("ppt/slides/slide")?
                        .strip_suffix(".xml")?;
                    Some((number.parse().ok()?, name))
                })
                .collect();
            slides.sort_unstable();
            let mut words = String::new();
            for (_, name) in slides {
                words.push_str(&tagged(&read(name)?, &["a:p", "a:br", "p:sld"], &[]));
            }
            words
        }
        "xlsx" | "xlsm" => sheets(names, &mut read)?,
        "epub" => book(names, &mut read)?,
        _ => return None,
    };
    Some(tidy(&words))
}

/// The words of a page of the web, or of a book in the same tags.
pub fn page(html: &str) -> String {
    // A line there ends where its tags say, and not where the file does.
    let flat = html.replace(['\r', '\n'], " ");
    tidy(&tagged(
        &flat,
        &[
            "p",
            "br",
            "div",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "li",
            "tr",
            "blockquote",
            "title",
            "subtitle",
            "v",
            "section",
            "empty-line",
        ],
        &["td", "th"],
    ))
}

/// A FictionBook, which is one page and its pictures at the end.
pub fn fiction(xml: &str) -> String {
    let xml = xml.split("<binary").next().unwrap_or(xml);
    let body = xml.find("<body").map_or(xml, |at| &xml[at..]);
    page(body)
}

/// No spaces at the end of a line, and no more than one empty line at once.
fn tidy(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    let mut empty = 2;
    for line in words.lines() {
        let line = line.trim_end();
        let line = line
            .strip_prefix(' ')
            .map_or(line, |l| l.trim_start_matches(' '));
        if line.is_empty() {
            empty += 1;
            if empty > 1 {
                continue;
            }
        } else {
            empty = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.truncate(out.trim_end().len());
    out
}

/// What `name` is said to be in a tag.
fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(at) = rest.find(name) {
        let apart = rest[..at].ends_with(|c: char| c.is_whitespace());
        rest = &rest[at + name.len()..];
        if let (true, Some(after)) = (apart, rest.strip_prefix('=')) {
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            return after[1..].split(quote).next();
        }
    }
    None
}

/// The tags called `name`, whatever comes before their colon.
fn tags<'a>(xml: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    xml.split('<').skip(1).filter_map(move |tag| {
        let inside = tag.split('>').next()?;
        let called = inside
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()?;
        (called.rsplit(':').next()? == name).then_some(inside)
    })
}

fn book(names: &[String], read: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let container = read("META-INF/container.xml")?;
    let list = tags(&container, "rootfile").find_map(|tag| value(tag, "full-path"))?;
    let folder = list.rsplit_once('/').map_or("", |(folder, _)| folder);
    let package = read(list)?;
    let mut words = String::new();
    for chapter in tags(&package, "itemref").filter_map(|tag| value(tag, "idref")) {
        let Some(file) = tags(&package, "item")
            .find(|tag| value(tag, "id") == Some(chapter))
            .and_then(|tag| value(tag, "href"))
        else {
            continue;
        };
        let file = file.replace("%20", " ");
        let name = if folder.is_empty() {
            file
        } else {
            format!("{folder}/{file}")
        };
        if !names.contains(&name) {
            continue;
        }
        if let Some(html) = read(&name) {
            words.push_str(&page(&html));
            words.push_str("\n\n");
        }
    }
    Some(words)
}

/// The cells of a workbook, a tab between two of them.
fn sheets(names: &[String], read: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let shared: Vec<String> = read("xl/sharedStrings.xml").map_or_else(Vec::new, |xml| {
        xml.split("<si")
            .skip(1)
            .map(|one| tagged(&format!("<si{one}"), &[], &[]).trim().to_string())
            .collect()
    });
    let mut files: Vec<(u32, &String)> = names
        .iter()
        .filter_map(|name| {
            let number = name
                .strip_prefix("xl/worksheets/sheet")?
                .strip_suffix(".xml")?;
            Some((number.parse().ok()?, name))
        })
        .collect();
    files.sort_unstable();
    let mut out = String::new();
    for (_, name) in &files {
        let xml = read(name)?;
        for row in xml.split("<row").skip(1) {
            let row = row.split("</row>").next().unwrap_or(row);
            let mut column = 0;
            for cell in row.split("<c ").skip(1) {
                let tag = cell.split('>').next().unwrap_or("");
                let tag = format!(" {tag}");
                let at = value(&tag, "r").map_or(column, column_of);
                // An empty cell is not in the file.
                for _ in column..at.min(column + 256) {
                    out.push('\t');
                }
                column = at;
                let shown = cell
                    .split("<v>")
                    .nth(1)
                    .and_then(|v| v.split("</v>").next());
                match (value(&tag, "t"), shown) {
                    (Some("s"), Some(v)) => {
                        let text = v.parse().ok().and_then(|i: usize| shared.get(i));
                        out.push_str(text.map_or("", String::as_str));
                    }
                    (Some("inlineStr"), _) => {
                        out.push_str(tagged(&format!("<c {cell}"), &[], &[]).trim());
                    }
                    (_, Some(v)) => {
                        let _ = write!(out, "{}", tagged(&format!("<v>{v}</v>"), &[], &[]));
                    }
                    _ => {}
                }
            }
            out.push('\n');
        }
        out.push('\n');
    }
    (!files.is_empty()).then_some(out)
}

/// Which column `AB12` is in, from zero.
fn column_of(cell: &str) -> usize {
    cell.bytes()
        .take_while(u8::is_ascii_uppercase)
        .take(3)
        .fold(0, |all, b| all * 26 + usize::from(b - b'A') + 1)
        .saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(extension: &str, parts: &[(&str, &str)]) -> Option<String> {
        let names: Vec<String> = parts.iter().map(|(name, _)| (*name).to_string()).collect();
        words_in(extension, &names, &mut |name| {
            let (_, text) = parts.iter().find(|(one, _)| *one == name)?;
            Some(text.as_bytes().to_vec())
        })
    }

    #[test]
    fn letters_and_slides_give_their_words() {
        let xml = "<w:p><w:r><w:t>Olá</w:t><w:tab/><w:t>mundo</w:t></w:r></w:p><w:p/><w:p/><w:p/><w:p>x</w:p>";
        assert_eq!(
            read("docx", &[("word/document.xml", xml)]).unwrap(),
            "Olá\tmundo\n\nx"
        );
        let odt = "<text:p>a<text:s/>b</text:p><text:h>c</text:h>";
        assert_eq!(read("odt", &[("content.xml", odt)]).unwrap(), "a b\nc");
        let slides = [
            ("ppt/slides/slide10.xml", "<p:sld><a:p>dez</a:p></p:sld>"),
            ("ppt/slides/slide2.xml", "<p:sld><a:p>dois</a:p></p:sld>"),
        ];
        assert_eq!(read("pptx", &slides).unwrap(), "dois\n\ndez");
        assert_eq!(read("docx", &[]), None);
    }

    #[test]
    fn cells_stand_in_their_columns() {
        let parts = [
            (
                "xl/sharedStrings.xml",
                "<sst><si><t>nome</t></si><si><r><t>va</t></r><r><t>lor</t></r></si></sst>",
            ),
            (
                "xl/worksheets/sheet1.xml",
                "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"C1\" t=\"s\"><v>1</v></c></row>\
                 <row r=\"2\"><c r=\"B2\"><v>1.5</v></c></row>",
            ),
        ];
        assert_eq!(read("xlsx", &parts).unwrap(), "nome\t\tvalor\n\t1.5");
        assert_eq!((column_of("A1"), column_of("AB12")), (0, 27));
    }

    #[test]
    fn a_book_is_read_in_its_order() {
        let parts = [
            (
                "META-INF/container.xml",
                "<c:rootfile full-path=\"O/a.opf\"/>",
            ),
            (
                "O/a.opf",
                "<item id=\"b\" href=\"2.html\"/><item id=\"a\" href=\"1.html\"/>\
                 <itemref idref=\"a\"/><itemref idref=\"b\"/><itemref idref=\"z\"/>",
            ),
            (
                "O/1.html",
                "<head><title>x</title></head><h1>Um</h1>\n<p>linha\nlonga</p>",
            ),
            ("O/2.html", "<p>Dois</p>"),
        ];
        assert_eq!(read("epub", &parts).unwrap(), "Um\nlinha longa\n\nDois");
        assert_eq!(
            fiction("<description>d</description><body><p>a</p></body><binary>AAA"),
            "a"
        );
    }
}
