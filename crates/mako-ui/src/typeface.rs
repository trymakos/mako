//! Mako iPanema, the typeface of everything Mako draws, in the program itself: it is there on every
//! PC, whatever fonts are installed. `assets/ipanema/interface.py` makes these files from the
//! font's own; its licence is beside them.

use shell_ports::FontFaceSlot;

/// The bytes of the face for `slot`. None for the monospaced one, which Mako iPanema does not have.
pub fn ipanema(slot: FontFaceSlot) -> Option<&'static [u8]> {
    macro_rules! face {
        ($name:literal) => {
            include_bytes!(concat!("../assets/ipanema/MakoiPanema-", $name, ".ttf")).as_slice()
        };
    }
    Some(match slot {
        FontFaceSlot::Regular => face!("Regular"),
        FontFaceSlot::Semibold => face!("SemiBold"),
        FontFaceSlot::Bold => face!("Bold"),
        FontFaceSlot::Italic => face!("Italic"),
        FontFaceSlot::BoldItalic => face!("BoldItalic"),
        FontFaceSlot::Mono => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{FontFace, TextEngine};
    use shell_ports::SystemFonts;
    use std::borrow::Cow;

    fn engine() -> TextEngine {
        TextEngine::from_system_fonts(&SystemFonts {
            load_face: Some(|slot| Cow::Borrowed(ipanema(slot).unwrap_or_default())),
            ..SystemFonts::default()
        })
    }

    #[test]
    fn a_clock_is_as_wide_at_every_hour() {
        let mut text = engine();
        for face in [
            FontFace::Regular,
            FontFace::Semibold,
            FontFace::Bold,
            FontFace::Italic,
            FontFace::BoldItalic,
        ] {
            let wide = text.measure_width("20:48:50", face, 13.0);
            for time in ["11:11:11", "09:37:26"] {
                let other = text.measure_width(time, face, 13.0);
                assert!((other - wide).abs() < 0.01, "{face:?} {time}: {other} and {wide}");
            }
        }
    }

    /// The usual letters are read first and the others when one is asked for: a text comes out as
    /// it does from the whole font, whichever it has.
    #[test]
    fn an_unusual_letter_is_drawn_as_the_whole_font_has_it() {
        let whole = fontdue::Font::from_bytes(ipanema(FontFaceSlot::Regular).unwrap(), Default::default()).unwrap();
        let mut text = engine();
        for ch in ['a', 'ã', '€', '…', 'Ж', 'λ', 'ệ', 'ɐ'] {
            assert!(text.can_draw(ch, FontFace::Regular), "{ch}");
            let wide = whole.metrics(ch, 13.0).advance_width;
            assert_eq!(text.measure_width(&ch.to_string(), FontFace::Regular, 13.0), wide, "{ch}");
        }
        for ch in ['日', '😀', '\u{E000}'] {
            assert_eq!(text.can_draw(ch, FontFace::Regular), whole.lookup_glyph_index(ch) != 0, "{ch}");
        }
    }

    /// The Mac's ink for "Arquivo" at 13 pixels, by the colour of the letters. The greys are the
    /// themes' own, for its black at 50% and its white at 55%.
    #[test]
    fn letters_have_the_ink_they_have_on_a_mac() {
        let mut text = engine();
        let mut ink = |argb: u32| {
            let mut pixels = vec![0u32; 80 * 24];
            let mut canvas = crate::Canvas::new(&mut pixels, 80, 24);
            text.draw_text_in_rect(&mut canvas, "Arquivo", crate::RectF::new(4.0, 0.0, 74.0, 24.0), FontFace::Regular, 13.0, argb);
            pixels.iter().map(|px| (px >> 24) as f32 / (argb >> 24) as f32).sum::<f32>()
        };
        for (argb, mac) in [
            (0xFF_000000, 136.5),
            (0x80_000000, 135.7),
            (0xFF_60636D, 135.7),
            (0xFF_9B9BA6, 166.7),
            (0x8C_FFFFFF, 166.7),
            (0xFF_FFFFFF, 167.5),
            (0xFF_0A84FF, 143.9),
            (0xFF_FF4599, 143.5),
            (0xFF_FFE64D, 158.6),
        ] {
            let ours = ink(argb);
            assert!((ours - mac).abs() < 4.0, "{argb:08X}: {ours} and {mac} on the Mac");
        }
    }

    /// Where the letters of `text` have their ink across it, and how much there is, drawn from `x`.
    fn across(text: &mut TextEngine, words: &str, x: f32) -> (f32, f32) {
        let mut pixels = vec![0u32; 160 * 24];
        let mut canvas = crate::Canvas::new(&mut pixels, 160, 24);
        text.draw_text_in_rect(&mut canvas, words, crate::RectF::new(x, 0.0, 130.0, 24.0), FontFace::Regular, 13.0, 0xFF_000000);
        let ink = pixels.iter().enumerate().map(|(n, px)| ((n % 160) as f32 + 0.5, (px >> 24) as f32 / 255.0));
        let (moment, all) = ink.fold((0.0, 0.0), |(moment, all), (x, ink)| (moment + x * ink, all + ink));
        (moment / all, all)
    }

    #[test]
    fn letters_between_the_pixels_move_by_quarters_and_keep_their_ink() {
        let mut whole = engine();
        let mut between = engine().like_the_macs();
        for word in ["l", "nomedosite", "ação"] {
            let (from, ink) = across(&mut between, word, 20.0);
            for quarter in 1..8 {
                let by = quarter as f32 * 0.25;
                let (at, there) = across(&mut between, word, 20.0 + by);
                // What covers a part of a pixel counts as in its middle: less than a tenth of one off,
                // and nothing at whole ones.
                let near = if quarter % 4 == 0 { 0.001 } else { 0.1 };
                assert!((at - from - by).abs() < near, "{word} by {by}: {}", at - from);
                assert!((there - ink).abs() < ink * 0.06, "{word} by {by}: {there} and {ink}");
            }
        }
        // The first letter of a line that starts on a pixel is the one there was.
        let (at, ink) = across(&mut whole, "l", 20.0);
        let (there, same) = across(&mut between, "l", 20.0);
        assert!((at - there).abs() < 0.03 && (ink - same).abs() < 0.2);
        assert_eq!(across(&mut whole, "l", 20.25), (at, ink), "and only for who asks for it");
    }

    /// The six languages Mako speaks, and the signs its own texts use.
    #[test]
    fn it_has_every_letter_mako_writes() {
        let text = engine();
        let written = "AÁÀÂÃÄBCÇDEÉÈÊËFGHIÍÌÎÏJKLMNÑOÓÒÔÕÖŒPQRSTUÚÙÛÜVWXYŸZ\
                       aáàâãäbcçdeéèêëfghiíìîïjklmnñoóòôõöœpqrsßtuúùûüvwxyÿz\
                       0123456789.,;:!¡?¿…-–—'‘’\"“”„«»()[]{}/\\|@#$%&*+=<>~^`´°ºª•·×€£©®™→←↑↓";
        for face in [FontFace::Regular, FontFace::Semibold, FontFace::Bold, FontFace::Italic] {
            let missing: String = written.chars().filter(|&ch| !text.can_draw(ch, face)).collect();
            assert_eq!(missing, "", "{face:?}");
        }
    }
}
