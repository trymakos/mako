//! Names and numbers, made short enough for a page.

/// The name of an app without what its maker wrote after it ("Name - The Best for Drawing").
pub fn tidy_name(name: &str) -> &str {
    let name = name.trim();
    let cut = [" - ", " – ", " — ", ": ", " | ", " \u{2011} ", " • "]
        .iter()
        .filter_map(|mark| name.find(mark))
        .filter(|&at| at >= 3)
        .min();
    let name = cut.map_or(name, |at| name[..at].trim_end());
    // "(x64)", "(en-US)", "(Legacy)": how it is packed, not how it is called.
    match name.rfind(" (") {
        Some(at) if name.ends_with(')') && at >= 2 => name[..at].trim_end(),
        _ => name,
    }
}

/// What a maker wrote about a version, without the marks of Markdown.
pub fn plain_notes(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim) {
        let line = line.trim_start_matches(['#', '>']).trim_start();
        let (dot, line) = match line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("• ")) {
            Some(rest) => ("• ", rest.trim_start()),
            None => ("", line),
        };
        // A line drawn across, or the fence of a piece of code.
        if line.is_empty() || line.chars().all(|ch| matches!(ch, '-' | '=' | '*' | '_' | '`')) {
            continue;
        }
        let mut plain = String::from(dot);
        let mut rest = line;
        // A link is its words: `[words](address)`.
        while let Some(at) = rest.find('[') {
            let whole = rest[at + 1..].split_once("](").and_then(|(words, after)| Some((words, after.split_once(')')?.1)));
            let Some((words, after)) = whole.filter(|(words, _)| !words.contains('[')) else {
                plain.push_str(&rest[..=at]);
                rest = &rest[at + 1..];
                continue;
            };
            plain.push_str(rest[..at].strip_suffix('!').unwrap_or(&rest[..at]));
            plain.push_str(words);
            rest = after;
        }
        plain.push_str(rest);
        lines.push(plain.replace("**", "").replace("__", "").replace('`', ""));
    }
    lines.join("\n")
}

/// A count as a page has it: `948`, `1,2 k`, `34 k`, `1,2 M`, with the language's decimal mark and
/// its words for a thousand and a million.
pub fn counted_short(count: u32, decimal: &str, thousand: &str, million: &str) -> String {
    let short = |value: f64, word: &str| {
        let tenths = (value * 10.0).floor() as u64;
        if value < 10.0 && !tenths.is_multiple_of(10) {
            format!("{}{decimal}{}{word}", tenths / 10, tenths % 10)
        } else {
            format!("{}{word}", tenths / 10)
        }
    };
    match count {
        0..1_000 => count.to_string(),
        1_000..1_000_000 => short(f64::from(count) / 1e3, thousand),
        _ => short(f64::from(count) / 1e6, million),
    }
}

/// How full each of five stars is, from 0 to 1.
pub fn stars_of(average: f32) -> [f32; 5] {
    std::array::from_fn(|at| (average - at as f32).clamp(0.0, 1.0))
}

/// The first sentence of a text, for a line under a name.
pub fn first_line(text: &str) -> &str {
    let line = text.lines().map(str::trim).find(|line| line.chars().count() > 3).unwrap_or("");
    let end = line.char_indices().zip(line.chars().skip(1).chain([' '])).find_map(|((at, ch), next)| {
        (matches!(ch, '.' | '!' | '?') && next.is_whitespace() && at > 12).then_some(at)
    });
    end.map_or(line, |at| &line[..at])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_lose_their_marks_and_keep_their_words() {
        let notes = "## Fixes\n\n* Fixed **texture** in [the editor](https://a.b/c)\n- `x` [y]\n---\n> said";
        assert_eq!(plain_notes(notes), "Fixes\n• Fixed texture in the editor\n• x [y]\nsaid");
        assert_eq!(plain_notes("a_b [1] 2*3"), "a_b [1] 2*3");
    }

    #[test]
    fn a_name_loses_what_was_written_after_it() {
        assert_eq!(tidy_name("Ink Studio - The best for drawing"), "Ink Studio");
        assert_eq!(tidy_name("Ink Studio: Draw"), "Ink Studio");
        assert_eq!(tidy_name("Seven-Zip"), "Seven-Zip");
        assert_eq!(tidy_name("X - Y"), "X - Y");
        assert_eq!(tidy_name("Ink (en-US)"), "Ink");
        assert_eq!(tidy_name("(Ink)"), "(Ink)");
        assert_eq!(tidy_name("  Ink  "), "Ink");
    }

    #[test]
    fn counts_are_short() {
        let said = |count| counted_short(count, ",", " mil", " mi");
        assert_eq!(said(948), "948");
        assert_eq!(said(1_000), "1 mil");
        assert_eq!(said(1_250), "1,2 mil");
        assert_eq!(said(34_900), "34 mil");
        assert_eq!(said(999_999), "999 mil");
        assert_eq!(said(1_290_000), "1,2 mi");
    }

    #[test]
    fn the_last_star_is_partly_full() {
        let stars = stars_of(3.4);
        assert_eq!(stars[2], 1.0);
        assert!((stars[3] - 0.4).abs() < 1e-3);
        assert_eq!(stars[4], 0.0);
    }

    #[test]
    fn the_first_sentence_is_the_line() {
        assert_eq!(first_line("\n\nDraw what you want. And more."), "Draw what you want");
        assert_eq!(first_line("Version 1.2 is out now, look"), "Version 1.2 is out now, look");
        assert_eq!(first_line(""), "");
    }
}
