//! SVG, made ready for a drawer that knows the shapes and not the style sheet: how the shapes look
//! is told on each of them.

use std::collections::HashMap;
use std::io::Read;

/// A drawing larger than this is refused.
const MOST_BYTES: u64 = 64 << 20;

#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub text: String,
    pub width: f32,
    pub height: f32,
}

/// Reads one, packed or not. `None` when it is not a drawing.
pub fn drawing(bytes: &[u8]) -> Option<Drawing> {
    let mut open = Vec::new();
    let bytes = if bytes.starts_with(&[0x1F, 0x8B]) {
        flate2::read::GzDecoder::new(bytes)
            .take(MOST_BYTES)
            .read_to_end(&mut open)
            .ok()?;
        &open
    } else {
        bytes
    };
    if bytes.len() as u64 >= MOST_BYTES {
        return None;
    }
    let text = crate::texts::words_of(bytes);
    let at = text.find("<svg")?;
    let root = &text[at..at + text[at..].find('>')?];
    let shape = attribute(root, "viewBox").map(|v| {
        v.split([' ', ','])
            .filter_map(|n| n.trim().parse::<f32>().ok())
            .collect::<Vec<_>>()
    });
    let shape = shape
        .filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0)
        .map(|v| (v[2], v[3]));
    let side = |name| attribute(root, name).and_then(length);
    let (width, height) = match (side("width"), side("height"), shape) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some((vw, vh))) => (w, w * vh / vw),
        (None, Some(h), Some((vw, vh))) => (h * vw / vh, h),
        (_, _, Some(shape)) => shape,
        _ => (300.0, 150.0),
    };
    let text = styled(&text);
    Some(Drawing {
        text,
        width: width.clamp(1.0, 32_768.0),
        height: height.clamp(1.0, 32_768.0),
    })
}

/// The value of `name` in a tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    loop {
        let at = from + tag[from..].find(name)?;
        from = at + name.len();
        let rest = tag[from..].trim_start();
        let apart = tag[..at].ends_with(|c: char| c.is_whitespace());
        if let (true, Some(rest)) = (apart, rest.strip_prefix('=')) {
            let rest = rest.trim_start();
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            return rest[1..].split(quote).next();
        }
    }
}

fn length(told: &str) -> Option<f32> {
    let told = told.trim();
    let end = told
        .find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+'))
        .unwrap_or(told.len());
    let by = match &told[end..] {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "mm" => 96.0 / 25.4,
        "cm" => 96.0 / 2.54,
        "in" => 96.0,
        _ => return None,
    };
    told[..end]
        .parse::<f32>()
        .ok()
        .map(|v| v * by)
        .filter(|v| *v > 0.0)
}

/// Puts on each shape what the style sheet inside says of its class, its name or its kind.
fn styled(text: &str) -> String {
    let mut rules: HashMap<String, String> = HashMap::new();
    let mut rest = text;
    while let Some(at) = rest.find("<style") {
        let body = &rest[at..];
        let Some(open) = body.find('>') else { break };
        let end = body.find("</style>").unwrap_or(body.len());
        let sheet = body.get(open + 1..end).unwrap_or("");
        let sheet = sheet.replace("<![CDATA[", "").replace("]]>", "");
        for rule in sheet.split('}') {
            let Some((names, how)) = rule.rsplit_once('{') else {
                continue;
            };
            let names = names.rsplit("*/").next().unwrap_or(names);
            for name in names.split(',') {
                let name = name.trim();
                let simple = !name.is_empty() && !name.contains([' ', ':', '>', '[', '@']);
                if simple {
                    let all = rules.entry(name.to_string()).or_default();
                    all.push_str(how.trim());
                    if !how.trim_end().ends_with(';') {
                        all.push(';');
                    }
                }
            }
        }
        rest = &body[end..];
    }
    if rules.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() * 5 / 4);
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        let (before, tag) = rest.split_at(at);
        out.push_str(before);
        let Some(end) = tag.find('>') else {
            rest = tag;
            break;
        };
        let (tag, after) = tag.split_at(end);
        rest = after;
        let kind = tag[1..]
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        if kind.is_empty() || kind.starts_with(['!', '?']) || tag.starts_with("</") {
            out.push_str(tag);
            continue;
        }
        // What is said last counts: the kind, then the classes, then the name, then its own.
        let mut how = rules.get(kind).cloned().unwrap_or_default();
        for class in attribute(tag, "class").unwrap_or("").split_whitespace() {
            how.push_str(rules.get(&format!(".{class}")).map_or("", String::as_str));
        }
        if let Some(name) = attribute(tag, "id") {
            how.push_str(rules.get(&format!("#{name}")).map_or("", String::as_str));
        }
        if how.is_empty() {
            out.push_str(tag);
            continue;
        }
        let how = how.replace('"', "'");
        if let Some(own) = attribute(tag, "style") {
            // A slice of the tag: where it stands is known.
            let from = own.as_ptr() as usize - tag.as_ptr() as usize;
            out.push_str(&tag[..from]);
            out.push_str(&how);
            out.push_str(&tag[from..]);
        } else {
            let from = 1 + kind.len();
            out.push_str(&tag[..from]);
            out.push_str(" style=\"");
            out.push_str(&how);
            out.push('"');
            out.push_str(&tag[from..]);
        }
    }
    out.push_str(rest);
    out
}
