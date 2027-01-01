//! What Windows says a few words may be in: its own language detection, and its spelling checker in
//! the language that is read here. All of it on this computer, on a thread of its own.

use std::sync::mpsc::{Receiver, channel};

use shell_core::sonari::translate::Hints;
use windows::Win32::Globalization::{
    ELS_GUID_LANGUAGE_DETECTION, MAPPING_ENUM_OPTIONS, MAPPING_PROPERTY_BAG, MAPPING_SERVICE_INFO, MappingFreePropertyBag, MappingFreeServices, MappingGetServices,
    MappingRecognizeText,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

use super::spelling;

/// As much of the words as tells, in letters and in words.
const LETTERS: usize = 1000;
const WORDS: usize = 60;

/// Asks Windows about `text`, chosen by who reads `reads`; `heard` once it said. What it can say comes
/// in a fifth of a second: that is what reading its dictionary takes it.
pub(super) fn of(text: &str, reads: &'static str, heard: impl FnOnce() + Send + 'static) -> Receiver<Hints> {
    let (tell, told) = channel();
    let text: String = text.chars().take(LETTERS).collect();
    let _ = std::thread::Builder::new().name("sonari-tongue".into()).spawn(move || {
        // SAFETY: This thread's own COM, which ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let words: Vec<&str> = text.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty()).take(WORDS).collect();
        let _ = tell.send(Hints { likely: likely(&text), right: spelling::right_in(reads, &words) });
        heard();
    });
    told
}

/// The languages `text` may be in, the likeliest first; none when Windows cannot tell.
fn likely(text: &str) -> Vec<String> {
    let text: Vec<u16> = text.encode_utf16().collect();
    if text.is_empty() {
        return Vec::new();
    }
    let mut which = ELS_GUID_LANGUAGE_DETECTION;
    let ask = MAPPING_ENUM_OPTIONS { Size: size_of::<MAPPING_ENUM_OPTIONS>(), pGuid: &raw mut which, ..Default::default() };
    let (mut services, mut count) = (std::ptr::null_mut::<MAPPING_SERVICE_INFO>(), 0u32);
    // SAFETY: What is asked and what is answered outlive the call; the list is let go below.
    if unsafe { MappingGetServices(Some(&raw const ask), &raw mut services, &raw mut count) }.is_err() || services.is_null() {
        return Vec::new();
    }
    let mut names = Vec::new();
    let mut bag = MAPPING_PROPERTY_BAG { Size: size_of::<MAPPING_PROPERTY_BAG>(), ..Default::default() };
    // SAFETY: One service at least where the list is not empty; what it answers is read while the
    // bag has it, and let go once.
    unsafe {
        if count > 0 && MappingRecognizeText(services, &text, 0, None, &raw mut bag).is_ok() {
            if bag.dwRangesCount > 0 && !bag.prgResultRanges.is_null() {
                let range = &*bag.prgResultRanges;
                if !range.pData.is_null() {
                    let list = std::slice::from_raw_parts(range.pData.cast::<u16>(), range.dwDataSize as usize / 2);
                    names = list.split(|&c| c == 0).filter(|name| !name.is_empty()).map(String::from_utf16_lossy).collect();
                }
            }
            let _ = MappingFreePropertyBag(&raw const bag);
        }
        let _ = MappingFreeServices(services);
    }
    names
}

#[cfg(test)]
mod tests {
    use shell_core::sonari::translate::words_tongue;

    use super::*;

    /// Reads nothing of the user's: these are the languages that come with Windows.
    #[test]
    fn windows_tells_a_short_sentence() {
        let first = |text: &str| likely(text).into_iter().next().unwrap_or_default();
        assert_eq!(first("And just like that, she's back to square one."), "en");
        assert_eq!(first("E assim, ela voltou \u{e0} estaca zero."), "pt");
        assert_eq!(first("Et voil\u{e0}, elle est de retour \u{e0} la case d\u{e9}part."), "fr");
        assert!(likely("").is_empty() && likely("breathtaking").is_empty());
    }

    #[test]
    fn what_windows_says_comes_from_its_own_thread() {
        let hints = of("And just like that, she's back to square one.", "pt", || ()).recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(hints.likely.first().map(String::as_str), Some("en"));
        assert!(hints.right.is_none_or(|right| right < 0.6), "{hints:?}");
        assert_eq!(words_tongue(Some("pt"), "And just like that, she's back to square one.", &hints, "pt"), Some("en"));
    }

    /// In a page that says it is in Portuguese, by who reads Portuguese.
    #[test]
    fn a_page_is_not_taken_at_its_word_for_a_sentence_in_english() {
        for (text, tongue) in [
            ("Get it while it is hot", "en"),
            ("The keeper climbed the stairs every night to light the lamp", "en"),
            ("O faroleiro subia a escada toda noite para acender a lampada", "pt"),
            ("Este texto inteiro foi escrito em portugu\u{ea}s", "pt"),
        ] {
            let hints = of(text, "pt", || ()).recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            // Where Windows checks no Portuguese there is less to go by.
            if hints.right.is_some() {
                assert_eq!(words_tongue(Some("pt"), text, &hints, "pt"), Some(tongue), "{text}: {hints:?}");
            }
        }
    }
}
