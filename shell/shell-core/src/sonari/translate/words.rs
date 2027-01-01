//! Words chosen in a page, to be read in another language: the pieces they go to the translator in,
//! and what language they are read in.

use std::collections::BTreeSet;

use super::{HUB, alike, by_letters, common_words, page_tongue, route, tongue};

/// How many letters a piece has at most. The first of a long text is soon there, and what is asked
/// at a time does not hold the translator for long.
const PIECE: usize = 600;

/// Where a piece from the start of `text` ends: after the last sentence there is room for, or else
/// the last word.
fn end_of_piece(text: &str) -> usize {
    let Some((room, _)) = text.char_indices().nth(PIECE) else {
        return text.len();
    };
    let part = &text[..room];
    let ends = |&(at, letter): &(usize, char)| match letter {
        '。' | '！' | '？' => true,
        '.' | '!' | '?' | '…' => part[at + letter.len_utf8()..].starts_with(char::is_whitespace),
        _ => false,
    };
    let sentence = part.char_indices().rev().find(ends).map(|(at, letter)| at + letter.len_utf8());
    sentence.or_else(|| part.rfind(char::is_whitespace)).filter(|end| *end > 0).unwrap_or(room)
}

/// `text` in the pieces it is translated in, each with the line of it that it is from.
pub fn pieces(text: &str) -> Vec<(usize, String)> {
    let mut all = Vec::new();
    for (line, words) in text.trim().lines().enumerate() {
        let mut rest = words.trim();
        while !rest.is_empty() {
            let (piece, after) = rest.split_at(end_of_piece(rest));
            all.push((line, piece.trim_end().to_string()));
            rest = after.trim_start();
        }
    }
    all
}

/// Those pieces put together again, in lines as they were; `into` is the language they are in now.
pub fn joined<'a>(pieces: impl IntoIterator<Item = (usize, &'a str)>, into: &str) -> String {
    let spaced = !matches!(into, "zh" | "zh_hant" | "ja");
    let mut out = String::new();
    let mut last = None;
    for (line, words) in pieces {
        match last {
            // An empty line stays one, however many there were.
            Some(last) if last < line => out.push_str(if line - last > 1 { "\n\n" } else { "\n" }),
            Some(_) if spaced => out.push(' '),
            _ => {}
        }
        out.push_str(words);
        last = Some(line);
    }
    out
}

/// What the computer can say of a few words, which are too few to tell by themselves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hints {
    /// What they may be in, the likeliest first, by the names Windows has for it.
    pub likely: Vec<String>,
    /// How much of them is written right in the language that is read here, from 0 to 1; none where
    /// there is nothing to check it with.
    pub right: Option<f32>,
}

/// So much of them right is enough to be in a language, and so much where it is the likeliest too.
const RIGHT: f32 = 0.85;
const RIGHT_AND_LIKELY: f32 = 0.6;
/// Fewer words than this do not go against a page that says it is in another language.
const AGAINST: usize = 4;

/// The language of `text`, chosen in a page that is `said` to be in one, by who reads `reads`.
///
/// Nobody asks for words to be translated that they can read, so a page said to be in their own
/// language is not taken at its word: sentences in English are all over pages that say `pt-BR`. One
/// in another language is, but for more than a few words that are plainly of a third.
pub fn words_tongue(said: Option<&'static str>, text: &str, hints: &Hints, reads: &'static str) -> Option<&'static str> {
    if let Some(told) = by_letters(text).0 {
        return Some(said.filter(|said| alike(said, told)).unwrap_or(told));
    }
    let likely: Vec<&'static str> = hints.likely.iter().filter_map(|name| tongue(name)).collect();
    if likely.is_empty() && hints.right.is_none() {
        return page_tongue(said.unwrap_or_default(), text);
    }
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty()).collect();
    match said {
        Some(said) if !alike(said, reads) => {
            let plain = words.len() >= AGAINST && !likely.is_empty() && !likely.iter().any(|one| alike(one, said));
            plain.then(|| likeliest(&words, &likely, None)).flatten().or(Some(said))
        }
        _ => match hints.right {
            Some(right) if right >= RIGHT || (right >= RIGHT_AND_LIKELY && likely.first().is_some_and(|one| alike(one, reads))) => Some(said.unwrap_or(reads)),
            // Not in their own: what is left when nothing else tells is the language there is most of.
            Some(_) => likeliest(&words, &likely, Some(reads)).or_else(|| (reads != HUB).then_some(HUB)).or(said),
            None => likeliest(&words, &likely, None).or(said),
        },
    }
}

/// The likeliest of `likely`, by their order and the common words of each among `words`; of all
/// languages when there are none. Not the one that it is `not`.
fn likeliest(words: &[&str], likely: &[&'static str], not: Option<&str>) -> Option<&'static str> {
    // As much as a common word weighs beside the order, and a language that much more is written in.
    const WORDS: f32 = 2.5;
    const OFTEN: f32 = 2.0;
    let (names, common) = common_words();
    let score = |name: &'static str| {
        let at = names.iter().position(|known| *known == name);
        let met: Vec<&&str> = words.iter().filter(|word| at.is_some_and(|at| common.get(**word).is_some_and(|of| of.contains(&at)))).collect();
        let kinds = met.iter().collect::<BTreeSet<_>>().len();
        let order = likely.iter().position(|one| *one == name).map_or(0.0, |n| 1.0 / (n + 1) as f32);
        let often = if matches!(name, "en" | "es" | "fr" | "de" | "pt" | "it") { OFTEN } else { 1.0 };
        (order + WORDS * met.len() as f32 / words.len().max(1) as f32 * (kinds as f32).sqrt()) * often
    };
    let all = if likely.is_empty() { names.as_slice() } else { likely };
    let scored = all.iter().filter(|name| !not.is_some_and(|not| alike(name, not))).map(|name| (score(name), *name));
    scored.filter(|(score, _)| *score > 0.0).max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, name)| name)
}

/// What words in `from` are read in by who reads `into`: that, or the language most people write to
/// others in, where the words are in their own already.
pub fn words_into(from: Option<&str>, into: &'static str) -> &'static str {
    match from {
        Some(from) if alike(from, into) || route(from, into).is_none() => {
            [HUB, "es"].into_iter().find(|other| route(from, other).is_some()).unwrap_or(into)
        }
        _ => into,
    }
}

/// Whether the language `code` is written from right to left.
pub fn right_to_left(code: &str) -> bool {
    matches!(code, "ar" | "fa" | "he" | "ur")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_goes_in_pieces_and_comes_back_in_its_lines() {
        let text = "  One line.\r\nAnother one.\n\n\n  And after a gap.  \n";
        let all = pieces(text);
        assert_eq!(all, [(0, "One line.".into()), (1, "Another one.".into()), (4, "And after a gap.".into())]);
        let back = |into| joined(all.iter().map(|(line, words)| (*line, words.as_str())), into);
        assert_eq!(back("pt"), "One line.\nAnother one.\n\nAnd after a gap.");
        assert_eq!((pieces(" \n\t "), joined([], "pt")), (vec![], String::new()));
    }

    fn hints(likely: &str, right: f32) -> Hints {
        Hints { likely: likely.split(' ').filter(|one| !one.is_empty()).map(String::from).collect(), right: Some(right) }
    }

    /// As the user's: an English sentence, in a page that says it is in Portuguese. The hints are
    /// those Windows gives.
    #[test]
    fn a_sentence_in_english_is_not_portuguese_because_its_page_says_so() {
        let square = "And just like that, she's back to square one.";
        let told = |text, likely, right| words_tongue(Some("pt"), text, &hints(likely, right), "pt");
        assert_eq!(told(square, "en nb yo da hr", 0.2), Some("en"));
        assert_eq!(words_into(told(square, "en nb yo da hr", 0.2), "pt"), "pt", "and it is read in Portuguese");
        assert_eq!(told("breathtaking", "", 0.0), Some("en"), "a word alone, that is not Portuguese");
        assert_eq!(told("Et voil\u{e0}, elle est de retour \u{e0} la case d\u{e9}part.", "fr pt ca da es", 0.3), Some("fr"));
        assert_eq!(told("bom dia", "pt id it ms sl", 1.0), Some("pt"));
        assert_eq!(told("Entrar no Spotify", "pt", 0.67), Some("pt"), "with a name in it");
        assert_eq!(told("vc t\u{e1} a\u{ed}", "", 0.9), Some("pt"));
        assert_eq!(words_into(told("bom dia", "pt", 1.0), "pt"), "en");
    }

    #[test]
    fn a_page_in_another_language_is_taken_at_its_word_but_for_plain_ones_of_a_third() {
        let told = |said, text, likely, right| words_tongue(Some(said), text, &hints(likely, right), "pt");
        assert_eq!(told("pl", "I tak wr\u{f3}ci\u{142}a do punktu wyj\u{15b}cia.", "cs en pl sk pt", 0.1), Some("pl"));
        assert_eq!(told("es", "gracias", "", 0.0), Some("es"));
        assert_eq!(told("es", "More about it", "en", 0.0), Some("es"), "too few to go against it");
        assert_eq!(told("es", "And just like that, she's back to square one.", "en nb yo da hr", 0.2), Some("en"));
    }

    #[test]
    fn words_are_told_with_no_help_too() {
        let none = Hints::default();
        assert_eq!(words_tongue(Some("fr"), "OK", &none, "pt"), Some("fr"));
        assert_eq!(words_tongue(None, "OK", &none, "pt"), None);
        let like = |likely: &str| Hints { likely: vec![likely.into()], right: None };
        assert_eq!(words_tongue(Some("pt"), "Good morning", &like("en"), "pt"), Some("en"), "Windows checks no Portuguese");
        assert_eq!(words_tongue(None, "\u{3053}\u{3093}\u{306b}\u{3061}\u{306f}", &like("ja"), "pt"), Some("ja"));
        assert_eq!(words_tongue(Some("en"), "breathtaking", &hints("", 0.0), "en"), Some("en"), "nothing better to say");
        let snow = "\u{421}\u{43f}\u{430}\u{441}\u{438}\u{431}\u{43e}";
        assert_eq!(words_tongue(Some("ru"), snow, &hints("", 0.0), "pt"), Some("ru"));
    }

    #[test]
    fn a_long_line_is_cut_after_a_sentence_and_nothing_of_it_is_lost() {
        let sentence = "Version 2.5 of it is out, and it is as good as the last. ";
        let long = sentence.repeat(40);
        let all = pieces(&long);
        assert!(all.len() > 3 && all.iter().all(|(line, words)| *line == 0 && words.chars().count() <= PIECE));
        assert!(all.iter().all(|(_, words)| words.ends_with("last.")), "a point inside a number ends nothing");
        assert_eq!(joined(all.iter().map(|(line, words)| (*line, words.as_str())), "pt"), long.trim());
        // With no sentence, after a word; with no word either, where there is no more room.
        let words = "word ".repeat(300);
        assert!(pieces(&words).iter().all(|(_, piece)| piece.starts_with("word") && piece.ends_with("word")));
        let solid = "é".repeat(PIECE * 2 + 5);
        assert_eq!(pieces(&solid).iter().map(|(_, piece)| piece.chars().count()).collect::<Vec<_>>(), [PIECE, PIECE, 5]);
        // Chinese and Japanese have no spaces between sentences.
        let han = "今天天气很好。".repeat(120);
        let all = pieces(&han);
        assert!(all.len() > 1 && all.iter().all(|(_, piece)| piece.ends_with('。')));
        assert_eq!(joined(all.iter().map(|(line, words)| (*line, words.as_str())), "zh"), han);
    }

    #[test]
    fn words_in_ones_own_language_go_into_another() {
        assert_eq!((words_into(Some("en"), "pt"), words_into(None, "pt")), ("pt", "pt"));
        assert_eq!((words_into(Some("pt"), "pt"), words_into(Some("en"), "en")), ("en", "es"));
        assert_eq!(words_into(Some("hbs"), "hr"), "en", "Croatian is read from what the three share");
    }
}
