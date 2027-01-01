//! What the Smart Search field offers while someone types: the Top Hit, then Favorites and
//! History that match, then the search itself, as Safari lists them.

use super::library::Library;
use crate::calendar::cities::plain;
use crate::i18n::{SonariStrings, fill};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestionKind {
    /// The page most likely meant; its address can be completed in the field.
    TopHit,
    Favorite,
    History,
    /// Search for what was typed.
    Search,
    /// Go to what was typed, as an address.
    Address,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub kind: SuggestionKind,
    pub title: String,
    /// The page to open; for `Search`, the words to search for.
    pub target: String,
}

/// How many lines the list shows at most.
pub const MOST_SUGGESTIONS: usize = 8;

/// The address without its scheme and `www.`, for matching what is typed.
fn bare(url: &str) -> &str {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    rest.strip_prefix("www.").unwrap_or(rest)
}

/// The rest of the address after what was typed, when the address starts with it: what the
/// field completes inline (`git` → `hub.com`).
pub fn completion(typed: &str, url: &str) -> Option<String> {
    // A space after it as well: what comes next is another word, and no address has one.
    let typed = typed.trim_start();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        return None;
    }
    let bare = bare(url).trim_end_matches('/');
    let lower = bare.to_lowercase();
    let start = typed.to_lowercase();
    let start = start
        .strip_prefix("https://")
        .or_else(|| start.strip_prefix("http://"))
        .unwrap_or(&start);
    let start = start.strip_prefix("www.").unwrap_or(start);
    (lower.starts_with(start) && lower.len() > start.len()).then(|| bare[start.len()..].to_string())
}


/// The list for `typed`. `looks_like_address` is whether it would open as a site, and `visited`
/// whether what is only in the history is told.
pub fn suggest(typed: &str, library: &Library, looks_like_address: bool, visited: bool) -> Vec<Suggestion> {
    suggest_at(typed, library, looks_like_address, now_secs(), visited)
}

/// Seconds since 1970.
pub(super) fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The lines for `typed` at `now`, ranked as Chrome's omnibox ranks them ([`super::omnibox`]):
/// the first is the Top Hit when Chrome would complete it in the field.
pub fn suggest_at(typed: &str, library: &Library, looks_like_address: bool, now: i64, visited: bool) -> Vec<Suggestion> {
    use super::omnibox::{Source, rank_of};
    rank_of(typed, library, looks_like_address, now, visited)
        .into_iter()
        .enumerate()
        .map(|(n, m)| Suggestion {
            kind: match m.source {
                _ if n == 0 && m.inline => SuggestionKind::TopHit,
                Source::History => SuggestionKind::History,
                Source::Favorite => SuggestionKind::Favorite,
                Source::WhatYouTyped => SuggestionKind::Address,
                Source::Search => SuggestionKind::Search,
            },
            title: m.title,
            target: m.target,
        })
        .take(MOST_SUGGESTIONS)
        .collect()
}

/// The most searches taken from an engine's answer: as many as Safari lists when it has nothing of
/// its own to show with them.
pub const MOST_SEARCHES: usize = 10;

/// A search an engine suggests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EngineLine {
    pub words: String,
    /// What the words are of, in a few others ("German physicist"). Google alone says it.
    pub about: String,
    /// The address of a small picture of it.
    pub picture: Option<String>,
}

impl EngineLine {
    pub fn of(words: &str) -> Self {
        Self { words: words.to_string(), ..Self::default() }
    }
}

/// The address of a suggestion's picture, when it is where Google keeps its small ones: the
/// answer does not get to say who else is asked for something.
fn picture_of(url: &str) -> Option<String> {
    let (host, _) = split_https(url)?;
    host.ends_with(".gstatic.com").then(|| url.to_string())
}

/// The searches an engine suggests, from its OpenSearch answer: `["typed", ["one", "two"]]`. The
/// one Google gives Safari has each as `["one", "", […], {"zi": what it is, "zs": a picture}]`.
pub fn parse_engine_suggestions(json: &str) -> Vec<EngineLine> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    value
        .get(1)
        .and_then(|list| list.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| {
                    let words = item.as_str().or_else(|| item.get("phrase")?.as_str()).or_else(|| item.get(0)?.as_str())?.trim();
                    let more = |name: &str| item.get(3).and_then(|more| more.get(name)).and_then(|said| said.as_str()).unwrap_or_default().trim();
                    (!words.is_empty()).then(|| EngineLine { words: words.to_string(), about: more("zi").to_string(), picture: picture_of(more("zs")) })
                })
                .take(MOST_SEARCHES)
                .collect()
        })
        .unwrap_or_default()
}

/// How much of `words`, in bytes, is what was typed: whole, from its start, whatever the case and
/// the accents. 0 when they start otherwise.
pub fn typed_part(typed: &str, words: &str) -> usize {
    let small = |ch: char| ch.to_lowercase().next().map_or(ch, plain);
    let mut left = words.char_indices();
    for ch in typed.trim_start().chars() {
        if left.next().is_none_or(|(_, there)| small(there) != small(ch)) {
            return 0;
        }
    }
    left.next().map_or(words.len(), |(at, _)| at)
}

/// "5 days ago", for `seconds` ago, in the largest measure there was one of.
pub fn ago(t: &SonariStrings, seconds: i64) -> String {
    const MINUTE: i64 = 60;
    const HOUR: i64 = MINUTE * 60;
    const DAY: i64 = HOUR * 24;
    let (one, more, of) = match seconds.max(0) {
        s if s < HOUR => (t.ago_minute, t.ago_minutes, MINUTE),
        s if s < DAY => (t.ago_hour, t.ago_hours, HOUR),
        s if s < DAY * 7 => (t.ago_day, t.ago_days, DAY),
        s if s < DAY * 30 => (t.ago_week, t.ago_weeks, DAY * 7),
        s if s < DAY * 365 => (t.ago_month, t.ago_months, DAY * 30),
        _ => (t.ago_year, t.ago_years, DAY * 365),
    };
    match (seconds / of).max(1) {
        1 => one.to_string(),
        n => fill(more, &[&n]),
    }
}

/// The host and the path of an `https://` address, for asking it over HTTPS.
pub fn split_https(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let at = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    Some((host, if path.is_empty() { "/" } else { path }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Library {
        let mut lib = Library::default();
        lib.toggle_favorite("https://www.github.com/", "GitHub");
        for n in 0..3 {
            // Typed once, as Chrome counts it: then it is completed.
            lib.record_visit_typed("https://docs.rs/serde", "serde - Rust", NOW - 3600 * n, n == 0);
        }
        lib.record_visit("https://doc.rust-lang.org/book", "The Rust Book", NOW - 60);
        lib
    }

    const NOW: i64 = 1_800_000_000;
    fn suggest(typed: &str, library: &Library, address: bool) -> Vec<Suggestion> {
        suggest_at(typed, library, address, NOW, true)
    }

    #[test]
    fn engine_answers_are_read_and_odd_ones_give_nothing() {
        let google = r#"["rust",["rust","rust lang","rustdesk"],[],{"google:suggesttype":[]}]"#;
        let words = |json: &str| parse_engine_suggestions(json).into_iter().map(|line| line.words).collect::<Vec<_>>();
        assert_eq!(words(google), ["rust", "rust lang", "rustdesk"]);
        let ddg = r#"["pão",["pão de queijo","pão de mel"]]"#;
        assert_eq!(words(ddg), ["pão de queijo", "pão de mel"]);
        let phrases = r#"["a",[{"phrase":"apple"}]]"#;
        assert_eq!(words(phrases), ["apple"]);
        let safari = r#"["ein",[["einstein","",[512],{"zi":"Físico","zs":"https://encrypted-tbn0.gstatic.com/images?q=a&s=10","zh":"Albert"}],["einstein serie","",[512]],["ein","",[1],{"zi":"","zs":"https://elsewhere.example/a.png"}]],{"k":1}]"#;
        let lines = parse_engine_suggestions(safari);
        assert_eq!(lines[0], EngineLine { words: "einstein".into(), about: "Físico".into(), picture: Some("https://encrypted-tbn0.gstatic.com/images?q=a&s=10".into()) });
        assert_eq!(lines[1], EngineLine::of("einstein serie"));
        assert_eq!(lines[2].picture, None, "a picture is only asked of Google");
        assert!(parse_engine_suggestions("<html>").is_empty());
        assert!(parse_engine_suggestions("[]").is_empty());
        assert_eq!(split_https("https://a.com/x?q=1"), Some(("a.com", "/x?q=1")));
        assert_eq!(split_https("https://a.com"), Some(("a.com", "/")));
        assert_eq!(split_https("http://a.com"), None);
    }

    #[test]
    fn what_was_typed_is_told_from_the_rest_of_the_words() {
        assert_eq!(typed_part("ein", "einstein serie"), 3);
        assert_eq!(typed_part("clima sao", "Clima São Paulo"), "Clima São".len(), "whatever the case and the accents");
        assert_eq!(typed_part("tube", "tube"), 4);
        assert_eq!(typed_part("2+2", "4"), 0);
        assert_eq!(typed_part("tubes", "tube"), 0);
        assert_eq!(typed_part("apple ", "apple watch"), 6);
    }

    #[test]
    fn how_long_ago_is_told_in_the_largest_measure() {
        let t = crate::i18n::sonari_strings_in(crate::Language::EnUs);
        let day = 86_400;
        let said = [(-5, "1 minute ago"), (20, "1 minute ago"), (300, "5 minutes ago"), (4000, "1 hour ago"), (day * 5, "5 days ago"), (day * 8, "1 week ago"), (day * 29, "4 weeks ago"), (day * 31, "1 month ago"), (day * 800, "2 years ago")];
        for (seconds, words) in said {
            assert_eq!(ago(t, seconds), words, "{seconds}");
        }
    }

    #[test]
    fn the_field_completes_the_address_as_typed() {
        assert_eq!(completion("git", "https://www.github.com/").as_deref(), Some("hub.com"));
        assert_eq!(completion("www.git", "https://www.github.com").as_deref(), Some("hub.com"));
        assert_eq!(completion("https://gi", "https://github.com").as_deref(), Some("thub.com"));
        assert_eq!(completion("github.com", "https://github.com/"), None, "nothing left");
        assert_eq!(completion("hub", "https://github.com"), None, "only from the start");
        assert_eq!(completion("git hub", "https://github.com"), None);
        assert_eq!(completion("git ", "https://github.com"), None, "a space after it: words, not an address");
        assert_eq!(completion(" git", "https://github.com").as_deref(), Some("hub.com"));
    }

    #[test]
    fn the_top_hit_comes_first_then_the_search_then_matches() {
        let list = suggest("git", &library(), false);
        assert_eq!(list[0].kind, SuggestionKind::TopHit);
        assert_eq!(list[0].target, "https://www.github.com/");
        assert_eq!(list[1].kind, SuggestionKind::Search);
        assert_eq!(list[1].target, "git");
        assert!(
            list.iter().filter(|s| s.target == "https://www.github.com/").count() == 1,
            "a page is listed once"
        );
    }

    #[test]
    fn history_is_a_top_hit_by_how_often_and_words_match_titles() {
        let list = suggest("docs", &library(), false);
        assert_eq!(list[0].kind, SuggestionKind::TopHit);
        // Chrome offers the site's root while what is typed has not passed its name.
        assert_eq!(list[0].target, "https://docs.rs/");
        let list = suggest("docs.rs/se", &library(), true);
        assert_eq!(list[0].target, "https://docs.rs/serde", "past the name: the page itself");
        let list = suggest("rust book", &library(), false);
        assert!(list.iter().any(|s| s.kind == SuggestionKind::History
            && s.target == "https://doc.rust-lang.org/book"));
        assert!(list.iter().all(|s| s.kind != SuggestionKind::TopHit));
        let list = suggest("example.org", &library(), true);
        assert_eq!(list[0].kind, SuggestionKind::Address);
        assert!(suggest("  ", &library(), false).is_empty());
        // With the history kept to oneself, only the Favorites are left of what is one's own.
        let own = |typed: &str| suggest_at(typed, &library(), false, NOW, false);
        assert_eq!(own("git")[0].kind, SuggestionKind::TopHit);
        assert!(own("docs").iter().chain(&own("rust book")).all(|s| s.kind == SuggestionKind::Search));
        assert!(suggest("a", &library(), false).len() <= MOST_SUGGESTIONS);
    }
}
