//! Writings whose letters join, stack or run from right to left (Arabic, Hebrew, Hindi, Thai…).
//! Set one letter after another from the left, as the interface's own text is, they are no writing
//! at all: a line that has any of them is set by the system.

/// Whether `ch` runs from right to left.
pub const fn from_right(ch: char) -> bool {
    matches!(ch as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC | 0x1_0800..=0x1_0FFF | 0x1_E800..=0x1_EFFF)
}

/// Whether a line with `ch` is for the system to set.
pub const fn is_set(ch: char) -> bool {
    from_right(ch) || matches!(ch as u32, 0x0900..=0x109F | 0x1780..=0x18AF | 0x1A00..=0x1AAF | 0xA840..=0xABFF)
}

/// Marks that only say how the letters beside them are to be: never drawn.
pub const fn is_hidden(ch: char) -> bool {
    matches!(ch as u32, 0x061C | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x2069 | 0xFE00..=0xFE0F | 0xFEFF)
}

/// Marks that turn the letters after them around whatever these are. They are not obeyed: a name
/// could pass for another with them (`photo\u{202E}gpj.exe`).
pub const fn turns(ch: char) -> bool {
    matches!(ch as u32, 0x202A..=0x202E | 0x2066..=0x2069)
}

/// What is inside a word without being a letter: the marks over and under the letters of Hindi,
/// Thai and those near them, and what joins two letters or keeps them apart.
pub const fn is_inside(ch: char) -> bool {
    matches!(ch as u32, 0x200C | 0x200D | 0x093C | 0x094D | 0x09BC | 0x09CD | 0x0A3C | 0x0A4D | 0x0ABC | 0x0ACD | 0x0B3C | 0x0B4D
        | 0x0BCD | 0x0C4D | 0x0CBC | 0x0CCD | 0x0D4D | 0x0DCA | 0x0E47..=0x0E4E | 0x0EC8..=0x0ECD | 0x0F39 | 0x0F84
        | 0x1037 | 0x1039 | 0x103A | 0x17C9..=0x17D3)
}

/// Whether `text` reads from right to left: as its first letter does.
pub fn reads_from_right(text: &str) -> bool {
    text.chars().find(|ch| ch.is_alphabetic()).is_some_and(from_right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_letter_says_which_way_a_line_reads() {
        assert!(reads_from_right("مرحبا Sonari") && reads_from_right("(3) שלום Sonari"));
        assert!(!reads_from_right("Sonari مرحبا") && !reads_from_right("123") && !reads_from_right("नमस्ते"));
    }

    #[test]
    fn only_what_joins_stacks_or_runs_backwards_is_the_systems() {
        assert!("مרनสक္".chars().all(is_set));
        assert!(!"Configurações, 日本語, Привет, 한국어 ✓ ქართული".chars().any(is_set));
        assert!(!is_set('\u{200F}') && is_hidden('\u{200F}') && !turns('\u{200F}') && turns('\u{202E}'));
    }
}
