//! What a misspelt word could be, for the menu of the field it is in. The engine underlines the word
//! and chooses it under the right button, but does not always hand its suggestions over: they come
//! from Windows' own spelling checker, asked on a thread of its own, and nothing leaves the PC.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IEnumString};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_MULTI_SZ, RegGetValueW};
use windows::core::{HSTRING, PWSTR, w};

use crate::app_window::AppWakeHandle;

/// How many suggestions there are, at most.
const MOST: usize = 5;
/// Longer than any word there is.
const LONGEST: usize = 48;

/// The word chosen, when it is one alone.
pub(super) fn lone_word(chosen: &str) -> Option<&str> {
    let word = chosen.trim();
    let fits = word.chars().count() <= LONGEST && word.chars().any(char::is_alphabetic);
    (fits && !word.contains(char::is_whitespace)).then_some(word)
}

/// Asks Windows about words, one at a time.
pub(super) struct Speller {
    ask: Sender<(u64, String)>,
    heard: Receiver<(u64, Option<Vec<String>>)>,
}

impl Speller {
    pub(super) fn new(wake: AppWakeHandle) -> Self {
        let (ask, asked) = channel::<(u64, String)>();
        let (tell, heard) = channel();
        // Ends with the window: nobody asks any more.
        let _ = std::thread::Builder::new().name("sonari-spelling".into()).spawn(move || {
            // SAFETY: This thread's own COM, which ends with it.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut windows = Windows::default();
            while let Ok((n, word)) = asked.recv() {
                if tell.send((n, windows.suggest(&word))).is_err() {
                    break;
                }
                wake.wake();
            }
        });
        Self { ask, heard }
    }

    /// Asks what `word` could be; [`heard`](Self::heard) tells, with the same `n`.
    pub(super) fn ask(&self, n: u64, word: &str) -> bool {
        self.ask.send((n, word.to_string())).is_ok()
    }

    /// What came since: the suggestions, or none when the word is right.
    pub(super) fn heard(&self) -> Option<(u64, Option<Vec<String>>)> {
        self.heard.try_iter().last()
    }
}

/// Windows' checkers, by language, made once each.
#[derive(Default)]
struct Windows {
    factory: Option<ISpellCheckerFactory>,
    checkers: HashMap<String, Option<ISpellChecker>>,
}

impl Windows {
    fn checker(&mut self, language: &str) -> Option<ISpellChecker> {
        if self.factory.is_none() {
            // SAFETY: COM is there on this thread.
            self.factory = unsafe { CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }.ok();
        }
        let factory = self.factory.as_ref()?;
        let made = self.checkers.entry(language.to_string()).or_insert_with(|| {
            let tag = HSTRING::from(language);
            // SAFETY: The factory is this thread's.
            unsafe { factory.IsSupported(&tag).ok().filter(|yes| yes.as_bool()).and_then(|_| factory.CreateSpellChecker(&tag).ok()) }
        });
        made.clone()
    }

    /// What `word` could be in the user's languages. None when it is right in one of them, or
    /// Windows checks none.
    fn suggest(&mut self, word: &str) -> Option<Vec<String>> {
        let checkers: Vec<ISpellChecker> = languages().iter().filter_map(|tag| self.checker(tag)).collect();
        if checkers.is_empty() || checkers.iter().any(|checker| is_right(checker, word)) {
            return None;
        }
        Some(gather(word, checkers.iter().map(|checker| suggestions(checker, word))))
    }
}

/// How much of `words` is written right in `language` (`pt`), from 0 to 1. None when Windows checks
/// it in none of the user's languages that are that one. For a thread with COM.
pub(super) fn right_in(language: &str, words: &[&str]) -> Option<f32> {
    let mut windows = Windows::default();
    let is_it = |tag: &String| tag.split('-').next().is_some_and(|first| first.eq_ignore_ascii_case(language));
    let checkers: Vec<ISpellChecker> = languages().iter().filter(|tag| is_it(tag)).filter_map(|tag| windows.checker(tag)).collect();
    if checkers.is_empty() || words.is_empty() {
        return None;
    }
    let right = words.iter().filter(|word| checkers.iter().any(|checker| is_right(checker, word))).count();
    Some(right as f32 / words.len() as f32)
}

/// The first of each language in turn, the user's own first, none twice.
fn gather(word: &str, lists: impl Iterator<Item = Vec<String>>) -> Vec<String> {
    let lists: Vec<Vec<String>> = lists.collect();
    let mut out: Vec<String> = Vec::with_capacity(MOST);
    for n in 0..MOST {
        for said in lists.iter().filter_map(|list| list.get(n)) {
            if out.len() < MOST && said != word && !out.contains(said) {
                out.push(said.clone());
            }
        }
    }
    out
}

fn is_right(checker: &ISpellChecker, word: &str) -> bool {
    // SAFETY: A checker of this thread, and an error it hands over.
    unsafe {
        checker.Check(&HSTRING::from(word)).is_ok_and(|errors| {
            let mut error = None;
            let _ = errors.Next(&mut error);
            error.is_none()
        })
    }
}

fn suggestions(checker: &ISpellChecker, word: &str) -> Vec<String> {
    // SAFETY: A checker of this thread.
    unsafe { checker.Suggest(&HSTRING::from(word)) }.map(|list| strings(&list)).unwrap_or_default()
}

/// The first of what `list` has.
fn strings(list: &IEnumString) -> Vec<String> {
    let mut out = Vec::new();
    while out.len() < MOST {
        let mut one = [PWSTR::null()];
        let mut got = 0u32;
        // SAFETY: Room for the one asked for; what comes is this function's to free.
        let _ = unsafe { list.Next(&mut one, Some(&mut got)) };
        if got == 0 || one[0].is_null() {
            break;
        }
        // SAFETY: A string with a zero at its end, let go once it was read.
        unsafe {
            out.push(one[0].to_string().unwrap_or_default());
            CoTaskMemFree(Some(one[0].0 as *const _));
        }
    }
    out
}

/// The languages the user has in Windows, the first the one they prefer.
fn languages() -> Vec<String> {
    let mut buf = [0u16; 1024];
    let mut bytes = size_of_val(&buf) as u32;
    // SAFETY: `buf` has the `bytes` told and outlives the call.
    let said = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Control Panel\\International\\User Profile"),
            w!("Languages"),
            RRF_RT_REG_MULTI_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    let known = if said.is_ok() { tags(&buf[..(bytes as usize / 2).min(buf.len())]) } else { Vec::new() };
    if known.is_empty() { vec![crate::dpi::windows_display_language().to_string()] } else { known }
}

/// The names in a list of the registry's: each with a zero at its end.
fn tags(list: &[u16]) -> Vec<String> {
    list.split(|&c| c == 0).filter(|tag| !tag.is_empty()).map(String::from_utf16_lossy).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_word_alone_is_looked_at() {
        assert_eq!(lone_word(" incrivel "), Some("incrivel"));
        assert_eq!(lone_word("guarda-chuva"), Some("guarda-chuva"));
        for not in ["", "  ", "duas palavras", "2026", "\u{2022}\u{2022}\u{2022}", &"a".repeat(60)] {
            assert_eq!(lone_word(not), None, "{not:?}");
        }
    }

    #[test]
    fn suggestions_of_two_languages_take_turns_and_none_comes_twice() {
        let list = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let all = gather("incrivel", [list(&["incrível", "incrivel", "incriveis"]), list(&["incrível", "incredible", "drivel", "a", "b", "c"])].into_iter());
        assert_eq!(all, ["incrível", "incredible", "incriveis", "drivel", "a"]);
        assert!(gather("x", std::iter::empty()).is_empty());
    }

    #[test]
    fn the_languages_of_the_registry_are_read_one_by_one() {
        let list: Vec<u16> = "pt-BR\0en-US\0\0".encode_utf16().collect();
        assert_eq!(tags(&list), ["pt-BR", "en-US"]);
        assert!(tags(&[0, 0]).is_empty());
    }

    /// Asks Windows itself, and says how long it took: `cargo test ... spelling -- --ignored --nocapture`
    #[test]
    #[ignore = "asks the Windows of this PC"]
    fn windows_has_suggestions() {
        // SAFETY: This test's own thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut windows = Windows::default();
        for word in ["incrivel", "incrivel", "voce", "casa", "incredibel", "xqzkjw"] {
            let since = std::time::Instant::now();
            println!("{word}: {:?} in {:?}", windows.suggest(word), since.elapsed());
        }
    }
}
