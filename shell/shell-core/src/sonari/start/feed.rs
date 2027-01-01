//! The news a site tells of itself: what is read of an RSS or an Atom file, each piece's name, where it
//! is and when it was. A file from anywhere: whatever is wrong in it is only left out.

/// The most pieces kept of one.
pub const MOST: usize = 30;
const LONGEST: usize = 300;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News {
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    pub name: String,
    pub news: Vec<News>,
}

/// Where `url` is asked for: its host and the rest. Only over HTTPS, so nobody between hears of it.
pub fn asked(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let rest = match url.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("feed") => rest,
        Some(_) => return None,
        None => url,
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = (&rest[..end], rest[end..].split('#').next().unwrap_or_default());
    let right = host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && host.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-'));
    let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    (right && !path.contains(char::is_whitespace)).then(|| (host.to_lowercase(), path))
}

/// Reads one; `None` when it is something else, a page of a site for one.
pub fn read_feed(raw: &str) -> Option<Feed> {
    let atom = raw.contains("<feed") && raw.contains("<entry");
    if !atom && !raw.contains("<rss") && !raw.contains("<rdf:RDF") {
        return None;
    }
    let piece = if atom { "entry" } else { "item" };
    let mut pieces = elements(raw, piece);
    let first = raw.find(&format!("<{piece}")).unwrap_or(raw.len());
    let name = elements(&raw[..first], "title").next().map(|(_, inside)| words(inside)).unwrap_or_default();
    let news = pieces
        .by_ref()
        .filter_map(|(_, inside)| {
            let title = elements(inside, "title").next().map(|(_, t)| words(t))?;
            let url = if atom { linked(inside)? } else { elements(inside, "link").next().map(|(_, t)| words(t))? };
            let right = (url.starts_with("https://") || url.starts_with("http://")) && !title.is_empty();
            right.then_some(News { title, url })
        })
        .take(MOST)
        .collect();
    Some(Feed { name, news })
}

/// The page an Atom entry is of: its link that is not of another kind.
fn linked(entry: &str) -> Option<String> {
    elements(entry, "link").find(|(head, _)| told(head, "rel").is_none_or(|rel| rel == "alternate")).and_then(|(head, _)| told(head, "href"))
}

fn told(head: &str, name: &str) -> Option<String> {
    let at = head.find(&format!("{name}="))? + name.len() + 1;
    let mark = head[at..].chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let rest = &head[at + 1..];
    rest.find(mark).map(|end| plain(&rest[..end]))
}

/// Each `<name …>…</name>` of `raw`: what is in its tag, and what is inside it.
fn elements<'a>(raw: &'a str, name: &str) -> impl Iterator<Item = (&'a str, &'a str)> + use<'a> {
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    let mut rest = raw;
    std::iter::from_fn(move || {
        loop {
            let at = rest.find(&open)? + open.len();
            let after = &rest[at..];
            // `<item` and not `<items`.
            if !after.starts_with(|c: char| c.is_whitespace() || matches!(c, '>' | '/')) {
                rest = after;
                continue;
            }
            let end = after.find('>')?;
            let head = &after[..end];
            if head.ends_with('/') {
                rest = &after[end + 1..];
                return Some((head, ""));
            }
            let inside = &after[end + 1..];
            let Some(to) = inside.find(&close) else {
                rest = "";
                return None;
            };
            rest = &inside[to + close.len()..];
            return Some((head, &inside[..to]));
        }
    })
}

/// The words in what is inside an element: without its marks, its spaces made one.
fn words(inside: &str) -> String {
    let inside = inside.trim();
    let whole = match inside.strip_prefix("<![CDATA[").and_then(|r| r.split("]]>").next()) {
        Some(data) => plain(data),
        None => plain(&plain(inside)),
    };
    let mut out = String::new();
    let mut tag = false;
    for c in whole.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if tag => {}
            c if c.is_whitespace() || c.is_control() => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => out.push(c),
        }
        if out.chars().count() >= LONGEST {
            break;
        }
    }
    out.trim_end().to_string()
}

/// `&amp;` and the others as what they stand for.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(n, _)| n);
        let stands = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            number => {
                let number = number.strip_prefix('#')?;
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => number.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (stands, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_kinds_are_read() {
        let rss = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>The &amp; Paper</title><link>https://a.example/</link>
            <items/><item><title><![CDATA[One <b>bold</b> thing]]></title><link>https://a.example/1</link></item>
            <item><title>Two &#8212; &quot;two&quot;</title><link> https://a.example/2 </link></item>
            <item><title></title><link>https://a.example/3</link></item><item><title>No way</title><link>javascript:alert(1)</link></item></channel></rss>"#;
        let feed = read_feed(rss).unwrap();
        assert_eq!(feed.name, "The & Paper");
        let of = |title: &str, url: &str| News { title: title.into(), url: url.into() };
        assert_eq!(feed.news, [of("One bold thing", "https://a.example/1"), of("Two \u{2014} \"two\"", "https://a.example/2")]);
        let atom = r#"<feed xmlns="x"><title type="text">Notes</title><entry><title>First</title><link rel="self" href="https://b.example/x"/><link href='https://b.example/1?a=1&amp;b=2'/></entry></feed>"#;
        assert_eq!(read_feed(atom).unwrap(), Feed { name: "Notes".into(), news: vec![of("First", "https://b.example/1?a=1&b=2")] });
    }

    #[test]
    fn what_is_no_feed_or_is_broken_tells_nothing() {
        assert_eq!(read_feed("<html><title>x</title></html>"), None);
        for raw in ["<rss><item", "<rss><item><title>x", "<rss><item><title>a</title></item>", "<feed><entry><title>é&", "<rss>&#xFFFFFFFF;<item></item>"] {
            assert!(read_feed(raw).is_none_or(|f| f.news.is_empty()), "{raw}");
        }
    }

    #[test]
    fn it_is_asked_for_only_where_it_is() {
        let of = |host: &str, path: &str| Some((host.to_string(), path.to_string()));
        assert_eq!(asked("https://News.example/rss.xml?x=1#top"), of("news.example", "/rss.xml?x=1"));
        assert_eq!((asked("news.example"), asked(" http://a.example?q ")), (of("news.example", "/"), of("a.example", "/?q")));
        for wrong in ["", "localhost", "file:///c:/x", "https://a.example/a b", "https://user@a.example/", "https://a.example:99/"] {
            assert_eq!(asked(wrong), None, "{wrong}");
        }
    }
}
