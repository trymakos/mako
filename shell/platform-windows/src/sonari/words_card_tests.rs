use shell_core::Language;
use shell_core::i18n::sonari_strings_in;
use shell_ports::FontSourcePort;

use super::super::menu_marks::PanelMarks;
use super::*;

const ROOM: RectF = RectF { x: 0.0, y: 52.0, width: 1200.0, height: 748.0 };

fn texts() -> TextEngine {
    TextEngine::from_system_fonts(&crate::finder_fonts::Win32FontSource.load_ui_fonts())
}

/// A card at `stage`, for words in the middle of the page.
fn card(text: &str, editable: bool, stage: Stage) -> Card {
    let mut card = Card::new(1, text, editable, ROOM);
    (card.words, card.click) = (RectF::new(500.0, 400.0, 120.0, 18.0), (600.0, 408.0));
    (card.from, card.into) = ((stage != Stage::Unknown).then_some("en"), "pt");
    card.begin(if stage == Stage::Done { Stage::Working } else { stage });
    if stage == Stage::Done {
        while !card.next().is_empty() {
            let texts = card.next_numbers().into_iter().map(|number| (number, "O tempo hoje está bom, e amanhã também vai estar.".to_string())).collect();
            card.came(texts);
        }
    }
    card
}

impl Card {
    /// The numbers of what was asked last.
    fn next_numbers(&self) -> Vec<usize> {
        (self.read.len()..self.read.len() + self.asked).collect()
    }
}

/// All it may come to say, of words in `from`.
pub(in super::super) fn every(from: &'static str, into: &'static str) -> Vec<Card> {
    let text = "The weather is fine today, and so it will be tomorrow. Bring a hat with you.";
    let stages = [
        Stage::Unknown,
        Stage::Fetching(0.4),
        Stage::Stopped(128),
        Stage::Working,
        Stage::Done,
        Stage::Failed(Trouble::Page),
        Stage::Failed(Trouble::Fetching),
    ];
    let all = stages.into_iter().flat_map(|stage| [card(text, false, stage), card(text, true, stage)]);
    all.map(|mut card| {
        card.from = card.from.map(|_| from);
        card.into = into;
        card
    })
    .collect()
}

#[test]
fn it_goes_beside_the_words_on_the_side_they_were_clicked() {
    let size = (375.0, 260.0, 300.0);
    let words = RectF::new(500.0, 400.0, 120.0, 18.0);
    let at = |words, right| place(words, right, size, ROOM, 13.0);
    let right = at(words, true).unwrap();
    assert_eq!((right.x, right.center_y().round()), (633.0, 409.0));
    assert_eq!(at(words, false).unwrap().right(), 487.0);
    // No room there: on the other side.
    let near = RectF::new(1000.0, 400.0, 120.0, 18.0);
    assert_eq!(at(near, true).unwrap().right(), 987.0);
    // From one side to the other: under them, or over them where there is less.
    let wide = RectF::new(20.0, 200.0, 1160.0, 60.0);
    assert_eq!(at(wide, true).unwrap().y, 273.0);
    let low = RectF { y: 600.0, ..wide };
    assert_eq!(at(low, true).unwrap().bottom(), 587.0);
    assert_eq!(at(RectF { y: 60.0, height: 700.0, ..wide }, true), None);
    // By the edge it stays in the window, and its tail goes to the words by itself.
    assert_eq!(at(RectF { y: 60.0, ..words }, true).unwrap().y, ROOM.y);
}

#[test]
fn words_over_all_of_the_page_have_it_where_they_were_clicked() {
    let mut text = texts();
    let t = sonari_strings_in(Language::PtBr);
    let mut card = card("The weather is fine today.", false, Stage::Working);
    (card.words, card.click) = (RectF::new(10.0, 60.0, 1180.0, 730.0), (300.0, 300.0));
    let geom = geometry(&mut text, t, &mut card, ROOM, 1.0);
    assert_eq!(geom.hangs, Some(RectF::new(300.0, 300.0, 1.0, 1.0)));
    // In a window too small for it beside anything it is over them, and whole.
    let small = RectF { width: 420.0, height: 260.0, ..ROOM };
    card.click = (200.0, 150.0);
    let geom = geometry(&mut text, t, &mut card, small, 1.0);
    let at = geom.in_window();
    assert!(geom.hangs.is_none() && at.x >= small.x && at.right() <= small.right() && at.y >= small.y, "{at:?}");
}

#[test]
fn each_part_answers_where_it_is_and_only_when_it_can() {
    let mut text = texts();
    let t = sonari_strings_in(Language::PtBr);
    for s in [1.0f32, 1.25, 1.5, 2.0] {
        let room = RectF::new(0.0, 52.0 * s, 1200.0 * s, 748.0 * s);
        for mut card in every("en", "pt") {
            (card.words, card.click) = (RectF::new(500.0 * s, 400.0 * s, 120.0 * s, 18.0 * s), (600.0 * s, 408.0 * s));
            let geom = geometry(&mut text, t, &mut card, room, s);
            for part in PARTS.into_iter().filter(|part| card.answers(*part)) {
                let at = geom.part(part).unwrap_or_else(|| panic!("{part:?} is nowhere at {:?}", card.stage));
                let (x, y) = (geom.layer.x + at.center_x(), geom.layer.y + at.center_y());
                assert_eq!(geom.part_at(&card, x, y), Some(part), "{part:?} at {:?}", card.stage);
                assert!(at.x >= geom.panel.x && at.right() <= geom.panel.right() && at.bottom() < geom.panel.bottom(), "{part:?}");
            }
            assert!(card.lit().is_none_or(|part| card.answers(part)));
        }
    }
    let which = |card: &Card| PARTS.into_iter().filter(|part| card.answers(*part)).collect::<Vec<_>>();
    assert_eq!(which(&card("Hello", false, Stage::Done)), [Part::From, Part::Into, Part::Copy]);
    assert_eq!(which(&card("Hello", true, Stage::Done)), [Part::From, Part::Into, Part::Copy, Part::Replace]);
    assert_eq!(which(&card("Hello", true, Stage::Fetching(0.1))), [Part::From, Part::Into, Part::Cancel]);
    assert_eq!(which(&card("Hello", true, Stage::Stopped(20))), [Part::From, Part::Into, Part::Again]);
    assert_eq!(which(&card("Hello", true, Stage::Unknown)), [Part::From, Part::Into]);
}

#[test]
fn a_long_text_comes_a_little_first_and_then_faster() {
    let text = "It rains. ".repeat(2000);
    let mut card = card(&text, false, Stage::Working);
    let mut asked = Vec::new();
    while card.stage == Stage::Working {
        let next: Vec<(usize, String)> = card.next().into_iter().map(|(number, words)| (number, words.to_uppercase())).collect();
        asked.push(next.len());
        // The last of each is not told of: it is left as it was written.
        card.came(next.into_iter().rev().skip(1).collect());
    }
    assert_eq!(asked[..5], [1, 2, 4, 8, 16]);
    assert!(asked.iter().all(|count| (1..=MOST_AT_A_TIME).contains(count)));
    let read = card.translation();
    assert_eq!(read.to_lowercase(), text.trim().to_lowercase());
    assert!(read.contains("IT RAINS.") && read.contains("It rains."));
}

#[test]
fn it_stays_as_tall_while_the_translation_comes_and_the_rest_scrolls() {
    let mut text = texts();
    let t = sonari_strings_in(Language::PtBr);
    let long = "The weather is fine today, and so it will be tomorrow and the day after that. ".repeat(20);
    let mut working = card(&long, false, Stage::Working);
    let before = geometry(&mut text, t, &mut working, ROOM, 1.0);
    let mut done = card(&long, false, Stage::Done);
    let after = geometry(&mut text, t, &mut done, ROOM, 1.0);
    assert_eq!((before.panel.height, before.read), (after.panel.height, after.read));
    assert_eq!(after.read.height, LINE.1 * READ as f32);
    assert_eq!((before.most_scroll, after.original.height), (0.0, LINE.1 * ORIGINAL as f32));
    // A word has a line and is no taller than that.
    let mut word = card("weather", false, Stage::Working);
    let small = geometry(&mut text, t, &mut word, ROOM, 1.0);
    assert_eq!((small.read.height, small.most_scroll), (LINE.1, 0.0));
}

#[test]
fn the_keyboard_goes_round_and_what_no_longer_answers_is_let_go() {
    let mut card = card("Hello", true, Stage::Done);
    let mut met = Vec::new();
    for _ in 0..5 {
        card.focus = card.beside(1);
        met.extend(card.focus);
    }
    assert_eq!(met, [Part::From, Part::Into, Part::Copy, Part::Replace, Part::From]);
    assert_eq!(card.beside(-1), Some(Part::Replace));
    assert_eq!(card.lit(), Some(Part::Replace));
    (card.focus, card.hover, card.pressed) = (Some(Part::Into), Some(Part::Copy), Some(Part::Copy));
    card.begin(Stage::Working);
    assert_eq!((card.focus, card.hover, card.pressed, card.lit()), (Some(Part::Into), None, None, None));
}

#[test]
fn nothing_moves_once_it_is_read_nor_for_ever_before() {
    let mut working = card("Hello", false, Stage::Working);
    assert!(working.moving() && working.step(0.01, MotionPreference::Full));
    for _ in 0..40 {
        working.step(1.0, MotionPreference::Full);
    }
    assert!(!working.moving(), "one that never answers does not keep it turning");
    assert!(!card("Hello", false, Stage::Done).moving());
    let mut quiet = card("Hello", false, Stage::Working);
    assert!(!quiet.step(0.01, MotionPreference::Reduced) && !quiet.moving());
    let mut fetching = card("Hello", false, Stage::Fetching(0.5));
    let mut frames = 0;
    while fetching.moving() {
        fetching.step(1.0 / 120.0, MotionPreference::Full);
        frames += 1;
        assert!(frames < 480, "it does not settle");
    }
}

/// Pictures of it, for the eye. Run by hand with `MAKO_SETTINGS_SNAPSHOT_DIR` set.
#[test]
#[ignore = "writes pictures"]
fn words_card_snapshot() {
    let Some(dir) = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let (mut text, mut symbols) = (texts(), PanelMarks::default());
    let t = sonari_strings_in(Language::PtBr);
    let mut cards: Vec<(String, Card)> = every("en", "pt").into_iter().enumerate().map(|(n, card)| (format!("{n:02}"), card)).collect();
    let mut long = card(&"The weather is fine today, and so it will be tomorrow. ".repeat(14), true, Stage::Done);
    (long.scroll, long.focus) = (30.0, Some(Part::Copy));
    cards.push(("long".into(), long));
    let mut arabic = card("weather", false, Stage::Working);
    arabic.into = "ar";
    arabic.next();
    arabic.came(vec![(0, "الطقس جميل اليوم".into())]);
    arabic.hover = Some(Part::Into);
    cards.push(("arabic".into(), arabic));
    for (dark, s) in [(false, 1.0), (true, 1.0), (true, 2.0)] {
        let palette = super::super::glass_layer::inks(super::super::tokens(&shell_core::Appearance::default(), dark));
        for (name, card) in &mut cards {
            let (room, words) = (RectF::new(0.0, 52.0 * s, 1200.0 * s, 748.0 * s), RectF::new(500.0 * s, 400.0 * s, 120.0 * s, 18.0 * s));
            (card.words, card.click, card.lines.of) = (words, (600.0 * s, 408.0 * s), None);
            let geom = geometry(&mut text, t, card, room, s);
            let (w, h) = (geom.layer.width as usize, geom.layer.height as usize);
            let mut layer = vec![0u32; w * h];
            let mut canvas = Canvas::new(&mut layer, w, h);
            super::super::glass::panel_body(&mut canvas, geom.panel, crate::mac_popover::RADIUS * s, dark, s);
            let mut pens = Pens { text: &mut text, symbols: &mut symbols, palette: &palette, glass: Default::default() };
            draw(&mut canvas, &mut pens, t, card, &geom, s);
            let behind = if dark { 0xFF_303034u32 } else { 0xFF_DCE6E4 };
            let rgb: Vec<u8> = layer
                .iter()
                .map(|p| mako_ui::color::blend_premul_over(behind, *p))
                .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
                .collect();
            let file = format!("words-{name}-{}-{}.png", if dark { "dark" } else { "light" }, (s * 100.0) as i32);
            std::fs::write(dir.join(file), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }
}
