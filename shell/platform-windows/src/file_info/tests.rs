//! None of these opens a window, and what they keep is in folders of their own.

use finder_core::{FileEntry, Programs, TagColor, TagStore};
use mako_ui::glass_pane::{GlassPane, PaneLook};
use mako_ui::scroll::Travel;
use mako_ui::{Canvas, ClipRect, FontFace};
use shell_core::IconBitmap;
use shell_core::i18n::{Language, finder_strings, with_language};
use shell_ports::{DiskKind, DriveVolume, FsEntryRaw};
use shell_ui::GlassMenuEntry;

use super::facts::Size;
use super::layout::{BODY, FOLDER_PAD, LABEL, PAD, Tab, What, letters, wrap};
use super::permissions::{Access, Privilege, Rule, people};
use super::view::Held;
use super::*;
use crate::app_window::{WinModifiers, vk};

/// A folder that goes when the test ends.
struct Room(PathBuf);

impl Room {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("mako-info-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, "x").unwrap();
        path
    }

    fn tags(&self) -> PathBuf {
        self.0.join("kept").join("tags.json")
    }

    fn store(&self) -> TagStore {
        TagStore::load_or_default(&self.tags())
    }

    /// The window's insides for these files, `tall` DIPs tall.
    fn view(&self, paths: &[&Path], tall: usize) -> View {
        let mut info = Info::new(paths.iter().map(|path| entry_of(path)).collect(), None);
        info.refresh(&self.tags());
        View::measure_files(&mut info);
        self.view_of(info, painter(true, 1.0), tall)
    }

    fn view_of(&self, info: Info, painter: Painter, tall: usize) -> View {
        std::fs::create_dir_all(self.0.join("kept")).unwrap();
        let shelf = Shelf { tags: self.tags(), state: self.0.join("kept").join("info.json"), tell_finder: || {} };
        // What is told on the side is told to nobody.
        let teller = Teller { tell: channel().0, window: Arc::default() };
        let size = ((WIDTH * painter.scale).round() as usize, (tall as f32 * painter.scale) as usize);
        View::new(info, painter, size, teller, shelf)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn painter(dark: bool, scale: f32) -> Painter {
    let appearance = Appearance::default();
    let text = TextEngine::from_system_fonts(&Win32FontSource.load_ui_fonts());
    Painter::new(text, ThemeTokens::from_appearance(&appearance, dark), appearance, scale)
}

fn plain() -> WinModifiers {
    WinModifiers::default()
}

fn ctrl() -> WinModifiers {
    WinModifiers { ctrl: true, ..plain() }
}

fn write(view: &mut View, text: &str) {
    for letter in text.chars() {
        view.letter(letter);
    }
}

/// A press in the middle of `deed`, and letting go.
fn click(view: &mut View, deed: Deed) {
    let rect = view.rect_of(deed).unwrap();
    view.press(rect.center_x(), rect.center_y(), false);
    view.let_go(rect.center_x(), rect.center_y());
}

/// The window's Marbles as they are at rest.
fn paint(view: &mut View, pixels: &mut Vec<u32>) -> Vec<ClipRect> {
    let state = WindowChromeState::new(CAPABILITIES);
    let layout = marbles(view.size, view.painter.scale);
    view.paint(pixels, (&layout, &state, &ChromeAnimation::from_state(&state)))
}

/// The window as tall as what it says, once nothing moves.
fn shown(view: &mut View) -> Vec<u32> {
    settle(view);
    view.size.1 = view.wanted().round() as usize;
    view.lay_out(true);
    settle(view);
    let mut pixels = Vec::new();
    paint(view, &mut pixels);
    pixels
}

/// Until nothing moves, or for two seconds of frames.
fn settle(view: &mut View) -> usize {
    let mut frames = 0;
    while view.step() && frames < 240 {
        view.now += FRAME;
        view.tick(view.now, FRAME.as_secs_f32());
        frames += 1;
    }
    frames
}

const FRAME: Duration = Duration::from_micros(8333);

fn entry(name: &str, bytes: u64) -> FileEntry {
    let raw = FsEntryRaw {
        name: name.into(),
        path: PathBuf::from(r"C:\Users\Someone\Pictures\A holiday with a rather long name\Day 1").join(name),
        is_dir: !name.contains('.'),
        is_hidden: false,
        is_system: false,
        is_symlink: false,
        size_bytes: bytes,
        modified_unix_secs: 1_798_100_000,
        created_unix_secs: 1_797_000_000,
        accessed_unix_secs: 1_798_110_000,
        extension: name.rsplit_once('.').map(|(_, ext)| ext.into()).unwrap_or_default(),
    };
    FileEntry::from_raw(raw, Vec::new())
}

fn access() -> Access {
    let mut rules = people();
    rules.truncate(3);
    let privileges = [Privilege::Both, Privilege::Read, Privilege::Nothing];
    let rules = rules.into_iter().zip(privileges).map(|(rule, privilege)| Rule { privilege, ..rule }).collect();
    Access { rules, mine: Privilege::Both, may_change: true }
}

fn picture() -> Info {
    let mut info = Info::new(vec![entry("photo.png", 1_234_567)], None);
    let t = finder_strings();
    let (width, height) = (420u32, 280u32);
    let shade = |n: u32| 0xFF20_4060 + (n % width / 3) * 0x01_0000 + (n / width / 2) * 0x0100;
    info.place = ["Windows (C:)", "Users", "Someone", "Pictures", "A holiday with a rather long name"].map(String::from).to_vec();
    info.size = Some(Size { bytes: 1_234_567, on_disk: 1_236_992, items: 1, folders: 0, done: true });
    info.picture = Some(IconBitmap { width, height, bgra_premul: (0..width * height).map(shade).collect() });
    info.natural = Some((4032, 2688));
    info.more = vec![(t.info_resolution, "72 dpi".into()), (t.info_from, "https://example.com/photo.png".into())];
    info.programs = Programs::new(Some("Fotos".into()), ["Paint".into()]);
    info.reading = false;
    info.tags = vec![TagColor::Green, TagColor::Red];
    info.access = Some(access());
    info
}

/// A picture of a beach: a sky, a sea and sand, for what is looked at.
fn photo() -> Info {
    let (width, height) = (960u32, 640u32);
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
        let part = |n: usize| (a[n] + (b[n] - a[n]) * t.clamp(0.0, 1.0)) as u32;
        0xFF00_0000 | part(0) << 16 | part(1) << 8 | part(2)
    };
    let dot = |n: u32| {
        let (x, y) = ((n % width) as f32 / width as f32, (n / width) as f32 / height as f32);
        let sun = (1.0 - ((x - 0.72) * 1.5).hypot(y - 0.34) * 2.6).clamp(0.0, 1.0);
        if y < 0.5 + 0.02 * (x * 9.0).sin() {
            let sky = [52.0 + 160.0 * y, 96.0 + 130.0 * y, 190.0 + 20.0 * y];
            mix(sky, [255.0, 214.0, 140.0], sun * sun)
        } else if y < 0.72 + 0.04 * (x * 5.0).sin() {
            mix([20.0, 110.0, 140.0], [70.0, 190.0, 190.0], (y - 0.5) * 4.0 + 0.1 * (x * 60.0 + y * 200.0).sin())
        } else {
            mix([214.0, 178.0, 128.0], [150.0, 112.0, 74.0], (y - 0.7) * 3.0)
        }
    };
    let picture = IconBitmap { width, height, bgra_premul: (0..width * height).map(dot).collect() };
    Info { picture: Some(picture), ..self::picture() }
}

fn disk() -> Info {
    let disk = DriveVolume {
        root_path: PathBuf::from(r"D:\"),
        label: "Jogos".into(),
        display_name: "Jogos (D:)".into(),
        total_bytes: 1_000_000_000_000,
        free_bytes: 82_000_000_000,
        kind: DiskKind::Hard,
        format: "NTFS".into(),
        ..DriveVolume::default()
    };
    Info::new(vec![FileEntry::from_drive(&disk)], Some(disk))
}

#[test]
fn a_place_is_read_as_it_was_told() {
    assert_eq!(rect_of("-1300,50,1100,640"), Some(ScreenRect::new(-1300, 50, 1100, 640)));
    assert_eq!((rect_of("1,2,3"), rect_of("1,2,3,x")), (None, None));
}

#[test]
fn a_long_text_is_told_whole_and_each_letter_stays_where_it_was() {
    let mut text = painter(true, 1.0).text;
    for told in [
        r"C:\Users\Someone\Pictures\A holiday with a rather long name\Day 1",
        "First line\n\nand a third one, which goes on for longer than one line may",
        "Onewordthatiswiderthanthewholefieldanditgoesonandonandon",
        "",
    ] {
        let lines = wrap(&mut text, told, 120.0, 11.0);
        assert!(!lines.is_empty());
        let letters: Vec<char> = told.chars().collect();
        for (start, line) in &lines {
            let there: String = letters[*start..].iter().take(line.chars().count()).collect();
            assert_eq!(*line, there);
            assert!(text.measure_width(line.trim_end(), FontFace::Regular, 11.0) <= 120.0, "{line}");
        }
        let kept: usize = lines.iter().map(|(_, line)| line.chars().count()).sum();
        assert_eq!(kept, letters.iter().filter(|letter| **letter != '\n').count());
    }
}

#[test]
fn it_opens_on_the_tab_that_showed_the_last_time() {
    let room = Room::new("first");
    let mut view = room.view_of(picture(), painter(true, 1.0), 900);
    assert_eq!((view.tab, view.tabs.as_slice()), (Tab::General, Tab::ALL.as_slice()));
    click(&mut view, Deed::Tab(Tab::Programs));
    assert_eq!(view.tab, Tab::Programs);
    assert_eq!(room.view_of(picture(), painter(true, 1.0), 900).tab, Tab::Programs);
    // A disk is opened by no program.
    let disk = room.view_of(disk(), painter(true, 1.0), 900);
    assert_eq!((disk.tab, disk.tabs.len()), (Tab::General, 3));
}

#[test]
fn it_says_what_is_waited_for_and_moves_only_until_it_comes() {
    let room = Room::new("waits");
    let info = Info { picture: None, reading: true, ..picture() };
    let mut view = room.view_of(info, painter(true, 1.0), 900);
    let waits = |view: &View| view.page.items.iter().any(|item| item.what == What::Getting);
    settle(&mut view);
    assert!(!view.step(), "what nobody sees does not turn");
    view.go_to(Tab::Details);
    settle(&mut view);
    assert!(waits(&view) && view.step(), "it turns while it waits");
    view.set_reduced_motion(true);
    assert!(!view.step(), "or stands still for whoever wants that");
    view.set_reduced_motion(false);
    view.hear(Found::More(vec![(finder_strings().info_resolution, "72 dpi".into())]));
    view.lay_out(true);
    assert!(!waits(&view) && !view.step(), "and then it rests");
    view.go_to(Tab::Access);
    settle(&mut view);
    assert!(waits(&view));
    view.hear(Found::Access(None));
    view.lay_out(true);
    assert!(!waits(&view), "that nobody knows is an answer");
}

#[test]
fn everything_fits_and_nothing_lies_on_another_in_every_language() {
    let room = Room::new("fits");
    // One font for all of them: it is what takes time to read.
    let mut kept = Some(painter(true, 1.0));
    for lang in Language::ALL {
        with_language(lang, || {
            for scale in [1.0f32, 1.25, 1.5, 2.0] {
                for width in [NARROW, WIDTH] {
                    let mut painter = kept.take().unwrap();
                    painter.scale = scale;
                    let mut view = room.view_of(picture(), painter, 900);
                    view.size.0 = (width * scale).round() as usize;
                    view.hear(Found::Access(Some(access())));
                    for tab in Tab::ALL {
                        view.tab = tab;
                        view.lay_out(true);
                        fits(&mut view, &format!("{lang:?} at {scale}, {width} wide, {tab:?}"));
                    }
                    kept = Some(view.painter);
                }
            }
        });
    }
}

fn fits(view: &mut View, told: &str) {
    let (s, width) = (view.painter.scale, view.size.0 as f32);
    // Each card under the last or beside it, and what is in one is not on what is in another.
    let cards: Vec<_> = view.page.items.iter().filter(|item| matches!(item.what, What::Card | What::Flag(..) | What::Always(_))).collect();
    for (n, card) in cards.iter().enumerate() {
        assert!(card.rect.x >= 0.0 && card.rect.right() <= width && card.rect.bottom() <= view.page.height + 0.5, "{told}: {card:?}");
        for other in &cards[n + 1..] {
            let apart = card.rect.right() <= other.rect.x || card.rect.bottom() <= other.rect.y + 0.01;
            assert!(apart, "{told}: {card:?} and {other:?}");
        }
    }
    for item in view.page.items.iter().filter(|item| item.what != What::Card) {
        let (rect, text) = (item.rect, &mut view.painter.text);
        let holds = |card: &&&layout::Item| card.rect.y <= rect.y + 0.01 && card.rect.bottom() >= rect.bottom() - 0.01;
        assert!(cards.iter().any(|card| holds(&card)), "{told}: {item:?} is in a card");
        let mut wide = |words: &str, face, size: f32| text.measure_width(words, face, letters(size, s));
        let room = rect.width - PAD * 2.0 * s;
        let (words, room) = match &item.what {
            What::Tile(tile) => (vec![(tile.label.to_owned(), FontFace::Regular, LABEL)], room),
            What::Fact(label, _) => (vec![((*label).to_owned(), FontFace::Regular, BODY)], room),
            What::Flag(_, label, _) => (vec![((*label).to_owned(), FontFace::Semibold, BODY)], rect.width - 67.0 * s),
            What::Always(label) => (vec![(label.clone(), FontFace::Semibold, BODY)], rect.width - 28.0 * s),
            What::Mine => {
                let t = finder_strings();
                let notes = [t.info_may_change, t.info_may_not_change].map(|note| (note.to_owned(), FontFace::Regular, LABEL));
                let titles = Privilege::CHOICES.map(|one| (one.mine().to_owned(), FontFace::Semibold, BODY));
                (notes.into_iter().chain(titles).chain([(t.info_no_rules.to_owned(), FontFace::Semibold, BODY)]).collect(), rect.width - 74.0 * s)
            }
            What::Add => {
                let t = finder_strings();
                let titles = [t.info_add_person, t.info_windows].map(|title| (title.to_owned(), FontFace::Semibold, BODY));
                (titles.to_vec(), rect.width - (59.0 + 34.0 + 14.0 + 8.0) * s)
            }
            What::Place(folders) => {
                for (name, place) in folders {
                    assert!(place.right() <= rect.right() - 6.0 * s && place.bottom() <= rect.bottom(), "{told}: {name}");
                }
                continue;
            }
            _ => continue,
        };
        // What is longer is cut, which is for the names people give, not for our own words. The
        // narrowest window may cut those of a few languages.
        let slack = if width < WIDTH * s { 1.25 } else { 1.0 };
        for (words, face, size) in words {
            let wide = wide(&words, face, size);
            assert!(wide <= room * slack + 0.5, "{told}: {words} is {wide} in {room}");
        }
    }
    let (_, places) = view.tab_places();
    for (tab, place) in view.tabs.iter().zip(places) {
        let wide = view.painter.text.measure_width(tab.title(), FontFace::Semibold, 12.0 * s);
        assert!(wide <= place.width - 4.0 * s, "{told}: {} is {wide} in {}", tab.title(), place.width);
    }
}

#[test]
fn another_tab_takes_the_window_to_its_height_and_then_nothing_moves() {
    let room = Room::new("turns");
    let mut view = room.view_of(picture(), painter(true, 1.0), 600);
    let mut pixels = shown(&mut view);
    assert!(paint(&mut view, &mut pixels).is_empty(), "at rest there is nothing to paint");
    let before = view.wanted();
    view.go_to(Tab::Programs);
    let after = view.all();
    assert!(view.is_turning() && after < before - 40.0, "{before} to {after}");
    assert_eq!(view.wanted(), before, "it starts from where it was");
    let (mut last, mut frames) = (before, 0);
    while view.step() && frames < 240 {
        assert!(view.wanted() <= last && last - view.wanted() < 40.0, "{last} to {}", view.wanted());
        last = view.wanted();
        view.size.1 = last.round() as usize;
        view.set_bounds();
        paint(&mut view, &mut pixels);
        view.now += FRAME;
        view.tick(view.now, FRAME.as_secs_f32());
        frames += 1;
    }
    assert_eq!(view.wanted(), after);
    assert!((30..100).contains(&frames) && !view.is_turning(), "{frames} frames");
    paint(&mut view, &mut pixels);
    assert!(!view.step(), "at rest it asks for no more frames");
    assert!(paint(&mut view, &mut pixels).is_empty());
    // It ends as it is when it opens there.
    let mut there = room.view_of(picture(), painter(true, 1.0), 600);
    assert!(shown(&mut there) == pixels);
    // Whoever wants no motion has none.
    view.set_reduced_motion(true);
    view.go_to(Tab::General);
    assert_eq!((view.wanted(), view.is_turning(), view.step()), (before, false, false));
}

#[test]
fn only_what_changes_is_painted_and_it_is_as_if_all_of_it_was() {
    let room = Room::new("parts");
    for (dark, tall) in [(true, None), (false, Some(420))] {
        let mut view = room.view_of(picture(), painter(dark, 1.0), 900);
        view.hear(Found::Access(Some(access())));
        for tab in Tab::ALL {
            view.go_to(tab);
            let mut pixels = shown(&mut view);
            if let Some(tall) = tall {
                // In a short window some of the page is under the tabs.
                view.size.1 = tall;
                view.held_at(tall as f32);
                view.lay_out(true);
                view.scroller.jump_to(120.0);
                paint(&mut view, &mut pixels);
            }
            let all = view.size.0 * view.size.1;
            for (deed, rect) in view.deeds() {
                let (x, y) = (rect.center_x(), rect.center_y());
                if view.deed_at(x, y) != Some(deed) || deed == Deed::Icon {
                    continue;
                }
                // Alone: what the pointer was on before is at rest again.
                view.point(None);
                settle(&mut view);
                paint(&mut view, &mut pixels);
                view.point(Some((x, y)));
                for _ in 0..4 {
                    view.now += FRAME;
                    view.tick(view.now, FRAME.as_secs_f32());
                    view.step();
                    let parts = paint(&mut view, &mut pixels);
                    let painted: i32 = parts.iter().map(|part| (part.x1 - part.x0) * (part.y1 - part.y0)).sum();
                    assert!(painted as usize <= all / 2, "{deed:?} paints {painted} of {all}");
                }
                let mut whole = pixels.clone();
                view.touch_all();
                assert_eq!(paint(&mut view, &mut whole).len(), 1);
                let first = (0..all).find(|at| pixels[*at] != whole[*at]);
                assert_eq!(first.map(|at| (at % view.size.0, at / view.size.0)), None, "{tab:?}: {deed:?}, dark: {dark}");
            }
            view.point(None);
        }
    }
}

#[test]
fn a_page_on_its_way_is_the_one_that_is_there_at_the_end() {
    let room = Room::new("layers");
    for dark in [true, false] {
        let mut view = room.view_of(picture(), painter(dark, 1.0), 900);
        let still = shown(&mut view);
        // Gone and back, and stopped just before it rests.
        view.go_to(Tab::Details);
        view.go_to(Tab::General);
        view.size.1 = view.wanted().round() as usize;
        let mut last = Vec::new();
        while view.is_turning() {
            view.step();
            if view.is_turning() {
                paint(&mut view, &mut last);
            }
            view.now += FRAME;
        }
        let far = |a: u32, b: u32| (0..3).map(|n| ((a >> (n * 8)) & 0xFF).abs_diff((b >> (n * 8)) & 0xFF)).max().unwrap();
        // Over the tabs: under them what goes by is veiled until it rests.
        let over = view.size.0 * (view.tab_places().0.y as usize - 40);
        let worst = still[..over].iter().zip(&last).map(|(a, b)| far(*a, *b)).max().unwrap();
        assert!(worst <= 6, "{worst} apart, dark: {dark}");
    }
}

#[test]
fn a_page_on_its_way_leaves_what_is_over_it_as_it_was() {
    let room = Room::new("below");
    for scrolled in [0.0, 90.0] {
        let mut view = room.view_of(picture(), painter(true, 1.0), 900);
        let mut pixels = shown(&mut view);
        view.go_to(Tab::Details);
        settle(&mut view);
        view.size.1 = if scrolled > 0.0 { 420 } else { view.wanted().round() as usize };
        view.set_bounds();
        view.scroller.jump_to(scrolled);
        paint(&mut view, &mut pixels);
        view.go_to(Tab::General);
        paint(&mut view, &mut pixels);
        let mut frames = 0;
        while view.is_turning() {
            view.now += FRAME * 5;
            view.step();
            if scrolled == 0.0 {
                view.size.1 = view.wanted().round() as usize;
                view.set_bounds();
            }
            let parts = paint(&mut view, &mut pixels);
            assert!(parts.len() == 1 && parts[0].y0 > 90, "{parts:?}");
            let mut whole = pixels.clone();
            view.touch_all();
            paint(&mut view, &mut whole);
            let first = (0..whole.len()).find(|at| pixels[*at] != whole[*at]);
            assert_eq!(first.map(|at| (at % view.size.0, at / view.size.0)), None, "frame {frames}, scrolled by {scrolled}");
            frames += 1;
        }
        assert!(frames > 5);
    }
}

#[test]
fn the_green_marble_goes_from_the_persons_size_to_that_of_the_text_and_back() {
    let room = Room::new("zoom");
    let file = room.file("a.txt");
    let mut view = room.view(&[&file], 600);
    let all = view.wanted();
    view.held_at(300.0);
    assert_eq!((view.held, view.wanted()), (Held::AtMost(300.0), 300.0));
    view.zoom_window();
    assert_eq!(view.wanted(), 300.0, "it goes from where it was");
    settle(&mut view);
    assert_eq!(view.wanted(), all);
    view.zoom_window();
    settle(&mut view);
    assert_eq!(view.wanted(), 300.0);
}

#[test]
fn a_file_is_renamed_and_what_was_kept_of_it_goes_along() {
    let room = Room::new("rename");
    let file = room.file("a.txt");
    let mut store = TagStore::default();
    store.toggle_tag(&file, TagColor::Blue);
    std::fs::create_dir_all(room.0.join("kept")).unwrap();
    store.save(&room.tags()).unwrap();
    let mut view = room.view(&[&file], 600);
    assert_eq!(view.info.tags, [TagColor::Blue]);
    view.focus(Some(Deed::Name), true);
    assert_eq!(view.name.selected_text(), "a", "how it ends is left out");
    write(&mut view, "new name");
    assert_eq!(view.key(vk::ENTER, plain()), Step::Done);
    let new = room.0.join("new name.txt");
    assert!(new.exists() && !file.exists());
    assert_eq!((view.info.name(), view.info.tags.clone()), ("new name.txt".to_owned(), vec![TagColor::Blue]));
    assert_eq!(room.store().tags_for(&new), [TagColor::Blue]);
}

#[test]
fn a_name_that_cannot_be_is_refused_and_the_old_one_stays() {
    let room = Room::new("refuse");
    let (file, _other) = (room.file("a.txt"), room.file("b.txt"));
    let mut view = room.view(&[&file], 600);
    for name in ["b", "a?"] {
        view.focus(Some(Deed::Name), true);
        write(&mut view, name);
        view.key(vk::ENTER, plain());
        assert!(view.trouble.is_some(), "{name}");
        assert_eq!((view.name.text(), file.exists()), ("a.txt", true));
    }
    // Escape writes nothing.
    view.focus(Some(Deed::Name), true);
    write(&mut view, "c");
    assert_eq!(view.key(vk::ESCAPE, plain()), Step::Done);
    assert_eq!((view.name.text(), file.exists()), ("a.txt", true));
    assert_eq!(view.key(vk::ESCAPE, plain()), Step::Close, "and once nothing is written it closes");
}

#[test]
fn another_extension_is_asked_about_first() {
    let room = Room::new("extension");
    let file = room.file("a.txt");
    let mut view = room.view(&[&file], 600);
    let to = |view: &mut View, name: &str| {
        view.focus(Some(Deed::Name), true);
        view.name.select_all();
        write(view, name);
        view.key(vk::ENTER, plain());
        view.ask.take().expect("it asks")
    };
    let ask = to(&mut view, "b.md");
    assert!(file.exists(), "nothing is done before the answer");
    let [title, _, yes, no] = view.question(&ask).unwrap();
    assert!(title.contains(".txt") && title.contains(".md") && yes.contains(".md") && no.contains(".txt"));
    view.answered(&ask, Answer::Yes(false));
    assert!(room.0.join("b.txt").exists(), "the rest of the new name stays");
    let ask = to(&mut view, "b.md");
    view.answered(&ask, Answer::Yes(true));
    assert!(room.0.join("b.md").exists());
    let ask = to(&mut view, "b");
    view.answered(&ask, Answer::Yes(true));
    assert!(room.0.join("b").exists());
    // One without any may be given one.
    view.focus(Some(Deed::Name), true);
    view.name.select_all();
    write(&mut view, "b.txt");
    view.key(vk::ENTER, plain());
    assert!(view.ask.is_none() && room.0.join("b.txt").exists());
}

#[test]
fn a_locked_file_keeps_its_name() {
    let room = Room::new("locked");
    let file = room.file("a.txt");
    let mut view = room.view(&[&file], 900);
    let name = view.rect_of(Deed::Name).unwrap();
    view.act(Deed::Lock);
    assert_eq!((view.info.locked, view.rect_of(Deed::Name)), (Some(true), None));
    view.press(name.center_x(), name.center_y(), false);
    assert_eq!(view.marks.focused, None);
    view.act(Deed::Lock);
    assert_eq!(view.info.locked, Some(false));
}

#[test]
fn a_texts_menu_is_for_what_is_chosen_or_the_word_there() {
    let room = Room::new("words");
    let file = room.file("two words.txt");
    let mut view = room.view(&[&file], 600);
    let can = |view: &View, ask: &Ask| -> Vec<(u32, bool)> {
        let of = |entry: GlassMenuEntry| match entry {
            GlassMenuEntry::Item { id, enabled, .. } => Some((id, enabled)),
            _ => None,
        };
        view.menu(ask).into_iter().filter_map(of).collect()
    };
    let rect = view.rect_of(Deed::Name).unwrap();
    let (x, y) = (rect.x + 14.0, rect.center_y());
    view.press_for_menu(x, y);
    let Some(Ask::Words { of, at, .. }) = view.ask.take() else { panic!("no menu") };
    assert_eq!((of, at), (Deed::Name, (x, y)));
    assert_eq!(view.name.selected_text(), "two");
    let ask = Ask::Words { of, at, paste: false };
    assert_eq!(can(&view, &ask), [(1, true), (2, true), (3, false), (4, true)]);
    // The row that chooses all of it, and another press inside of that leaves it so.
    view.answered(&ask, Answer::Row(4));
    assert_eq!(view.name.selected_text(), "two words.txt");
    view.press_for_menu(x, y);
    assert_eq!(view.name.selected_text(), "two words.txt");
    // What is only told is only copied, and whole.
    let (rect, says) = view.page.texts[0].clone();
    let top = layout::page_top(1.0);
    view.press_for_menu(rect.x + 20.0, rect.y + top + 20.0);
    let Some(ask @ Ask::Told { .. }) = view.ask.take() else { panic!("no menu") };
    assert!(matches!(&ask, Ask::Told { says: told, .. } if *told == says));
    assert_eq!(can(&view, &ask), [(1, true)]);
    // Where there is no text there is no menu.
    view.press_for_menu(4.0, view.bar() + 4.0);
    assert!(view.ask.is_none());
}

#[test]
fn a_comment_of_several_lines_is_kept_with_the_file() {
    let room = Room::new("comment");
    let file = room.file("a.txt");
    let mut view = room.view(&[&file], 900);
    view.go_to(Tab::Details);
    settle(&mut view);
    click(&mut view, Deed::Comments);
    write(&mut view, "one");
    view.key(vk::ENTER, plain());
    write(&mut view, "two");
    view.key(vk::UP, plain());
    write(&mut view, "!");
    assert_eq!(view.comment.text(), "one!\ntwo");
    assert_eq!(room.store().comment_for(&file), "", "not at each letter");
    view.key(vk::TAB, plain());
    assert_eq!(room.store().comment_for(&file), "one!\ntwo");
    assert_eq!(room.view(&[&file], 600).comment.text(), "one!\ntwo");
}

#[test]
fn tags_and_flags_go_on_all_of_several() {
    let room = Room::new("several");
    let (a, b) = (room.file("a.txt"), room.file("b.txt"));
    let mut store = TagStore::default();
    store.toggle_tag(&a, TagColor::Red);
    std::fs::create_dir_all(room.0.join("kept")).unwrap();
    store.save(&room.tags()).unwrap();
    assert!(facts::set_flag(&a, windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_READONLY, true));
    let mut view = room.view(&[&a, &b], 600);
    assert_eq!((view.info.tags.clone(), view.info.locked), (vec![], None), "only one of them has each");
    view.act(Deed::Tag(TagColor::Red));
    assert_eq!(view.info.tags, [TagColor::Red]);
    assert_eq!(room.store().tags_for(&b), [TagColor::Red]);
    view.act(Deed::Lock);
    assert_eq!(view.info.locked, Some(true), "one that is mixed is locked first");
    view.act(Deed::Lock);
    assert_eq!(view.info.locked, Some(false));
    view.act(Deed::Tag(TagColor::Red));
    assert!(room.store().tags_for(&a).is_empty() && room.store().tags_for(&b).is_empty());
}

#[test]
fn the_window_follows_its_file_and_closes_when_it_is_gone() {
    let room = Room::new("follow");
    let file = room.file("a.txt");
    let mut view = room.view(&[&file], 600);
    let there = room.0.join("elsewhere");
    std::fs::create_dir_all(&there).unwrap();
    std::fs::rename(&file, there.join("z.txt")).unwrap();
    view.hear(Found::Around);
    assert_eq!((view.info.name(), view.gone), ("z.txt".to_owned(), false));
    assert_eq!(view.name.text(), "z.txt");
    std::fs::remove_file(there.join("z.txt")).unwrap();
    view.hear(Found::Around);
    assert!(view.gone);
}

#[test]
fn one_of_several_that_goes_is_left_out() {
    let room = Room::new("fewer");
    let (a, b) = (room.file("a.txt"), room.file("b.txt"));
    let mut view = room.view(&[&a, &b], 600);
    std::fs::remove_file(&a).unwrap();
    view.hear(Found::Around);
    assert_eq!((view.info.paths(), view.gone), (vec![b], false));
}

#[test]
fn a_program_chosen_for_one_file_is_kept_for_it_alone() {
    let room = Room::new("program");
    let (a, b) = (room.file("a.txt"), room.file("b.txt"));
    let mut view = room.view(&[&a], 600);
    view.info.programs = Programs::new(Some("Usual".into()), ["Other".into()]);
    view.act(Deed::Program(1));
    assert_eq!(view.info.opens_with().map(String::as_str), Some("Other"));
    assert_eq!((room.store().program_for(&a), room.store().program_for(&b)), (Some("Other"), None));
    view.act(Deed::Program(0));
    assert_eq!(view.info.opens_with().map(String::as_str), Some("Usual"));
    assert_eq!(room.store().program_for(&a), None, "the usual one needs no note");
    // Of a kind with no usual one, the first is a choice like the others, and can be taken back.
    view.info.programs = Programs::new(None, ["First".into(), "Other".into()]);
    assert_eq!(view.info.opens_with(), None);
    view.act(Deed::Program(0));
    assert_eq!(room.store().program_for(&a), Some("First"));
    view.act(Deed::Program(0));
    assert_eq!((room.store().program_for(&a), view.info.opens_with()), (None, None));
}

#[test]
fn a_chooser_opens_when_it_is_pressed_and_a_button_when_it_is_let_go() {
    let room = Room::new("choosers");
    let mut view = room.view_of(picture(), painter(true, 1.0), 900);
    view.hear(Found::Access(Some(access())));
    view.go_to(Tab::Access);
    settle(&mut view);
    let middle = |view: &View, deed| view.rect_of(deed).map(|rect| (rect.center_x(), rect.center_y())).unwrap();
    for deed in [Deed::Person(1), Deed::Rights] {
        let (x, y) = middle(&view, deed);
        view.press(x, y, false);
        assert!(view.ask.take().is_some(), "{deed:?}");
        view.let_go(x, y);
        assert!(view.ask.is_none(), "{deed:?} opens once");
    }
    let (x, y) = middle(&view, Deed::Add);
    view.press(x, y, false);
    assert!(view.ask.is_none());
    view.let_go(x, y - 200.0);
    assert!(view.ask.is_none(), "let go elsewhere, it does nothing");
    view.press(x, y, false);
    view.let_go(x, y);
    assert_eq!(view.ask.take(), Some(Ask::People));
    // Whoever is chosen a privilege for can be taken off there too.
    let last = view.menu(&Ask::Privilege(1)).pop();
    assert!(matches!(last, Some(GlassMenuEntry::Item { destructive: true, id: 5, .. })));
}

#[test]
fn held_down_on_the_tabs_the_lens_goes_along() {
    let room = Room::new("lens");
    let mut view = room.view_of(picture(), painter(true, 1.0), 900);
    view.hear(Found::Access(Some(access())));
    let (track, places) = view.tab_places();
    view.press(places[0].center_x(), places[0].center_y(), false);
    for (place, tab) in places.iter().zip(Tab::ALL) {
        // However far from them it is, up or down.
        view.point(Some((place.center_x(), track.y - 300.0)));
        assert_eq!(view.tab, tab);
    }
    view.let_go(places[3].center_x(), track.y - 300.0);
    view.point(Some((places[1].center_x(), places[1].center_y())));
    assert_eq!(view.tab, Tab::Access);
    settle(&mut view);
    assert!(!view.step());
}

#[test]
fn tab_goes_through_what_can_be_used_and_comes_around() {
    let room = Room::new("tab");
    let mut view = room.view_of(picture(), painter(true, 1.0), 420);
    view.hear(Found::Access(Some(access())));
    view.held_at(420.0);
    for tab in Tab::ALL {
        view.focus(None, false);
        view.go_to(tab);
        settle(&mut view);
        let mut seen: Vec<Deed> = Vec::new();
        loop {
            view.key(vk::TAB, plain());
            let deed = view.marks.focused.unwrap();
            settle(&mut view);
            assert!(view.marks.ring);
            let (rect, end) = (view.rect_of(deed).unwrap(), view.tab_places().0.y);
            let in_sight = rect.y >= view.bar() - 1.0 && rect.bottom() <= end + 1.0;
            assert!(in_sight || matches!(deed, Deed::Tab(_)), "{deed:?} is in sight at {rect:?}");
            if seen.contains(&deed) {
                assert_eq!(Some(&deed), seen.first());
                break;
            }
            seen.push(deed);
        }
        assert_eq!((seen.first(), seen.last()), (Some(&Deed::Name), Some(&Deed::Tab(tab))), "from the top to the tabs");
        assert!(seen.windows(2).all(|two| !two[0].is_kin(two[1])), "once at those of a kind: {seen:?}");
        view.key(vk::TAB, WinModifiers { shift: true, ..plain() });
        assert_eq!(view.marks.focused.as_ref(), seen.last());
    }
}

#[test]
fn the_arrows_go_among_choices_and_keys_among_the_tabs() {
    let room = Room::new("arrows");
    let mut view = room.view_of(picture(), painter(true, 1.0), 900);
    // With nothing in focus they are the tabs'.
    for (key, mods, tab) in [
        (vk::RIGHT, plain(), Tab::Details),
        (vk::LEFT, plain(), Tab::General),
        (vk::LEFT, plain(), Tab::General),
        (0x34, ctrl(), Tab::Access),
        (vk::TAB, ctrl(), Tab::General),
        (vk::TAB, WinModifiers { shift: true, ..ctrl() }, Tab::Access),
        (0x31, ctrl(), Tab::General),
    ] {
        assert_eq!((view.key(key, mods), view.tab), (Step::Done, tab));
    }
    assert_eq!(view.key(0x39, ctrl()), Step::Ignored);
    view.focus(Some(Deed::Tag(TagColor::ALL[0])), true);
    view.key(vk::RIGHT, plain());
    assert_eq!((view.marks.focused, view.tab), (Some(Deed::Tag(TagColor::ALL[1])), Tab::General));
    view.go_to(Tab::Programs);
    view.focus(Some(Deed::Program(0)), true);
    view.key(vk::DOWN, plain());
    view.key(vk::DOWN, plain());
    assert_eq!(view.marks.focused, Some(Deed::OtherProgram));
    view.key(vk::UP, plain());
    assert_eq!(view.marks.focused, Some(Deed::Program(1)));
}

#[test]
fn the_window_is_moved_by_its_picture_but_not_by_its_name() {
    let room = Room::new("handle");
    let mut view = room.view_of(picture(), painter(true, 1.0), 900);
    let (hero, ours) = view.handle();
    assert_eq!((hero.width, hero.height, ours.len()), (WIDTH, layout::HERO, 1));
    assert_eq!(ours[0], view.rect_of(Deed::Name).unwrap());
    // One of a folder is an icon, which can be changed.
    view.info.picture = None;
    assert_eq!(view.handle().1.len(), 2);
    // What is scrolled out of sight is no handle.
    view.held_at(420.0);
    view.size.1 = 420;
    view.lay_out(true);
    view.scroller.jump_to(1000.0);
    assert!(view.handle().0.height < layout::HERO - 100.0);
}

#[test]
fn a_short_window_scrolls_by_its_bar_and_its_picture_stays_at_the_top() {
    let room = Room::new("bar");
    let mut view = room.view_of(picture(), painter(true, 1.0), 900);
    view.go_to(Tab::Details);
    settle(&mut view);
    let whole = view.wanted();
    // Seen whole, there is no bar to hold.
    let beside = (view.size.0 as f32 - 6.0, 200.0);
    assert!(view.handle().0.contains(beside.0, beside.1) && !view.handle().1.iter().any(|one| one.contains(beside.0, beside.1)));
    view.press(beside.0, beside.1, false);
    assert!(!view.scroller.bar_is_held());
    view.let_go(beside.0, beside.1);

    view.held_at(420.0);
    view.size.1 = 420;
    view.lay_out(true);
    let mut pixels = shown(&mut view);
    assert_eq!(view.scroller.max_offset, whole - 420.0);
    // The window is not moved by the strip of the bar, which shows and goes along with the pointer.
    assert!(view.handle().1.iter().any(|one| one.contains(beside.0, 100.0)));
    assert!(view.point(Some((beside.0, 100.0))));
    let seen = layout::seen_rect((view.size.0 as f32, 420.0), 1.0);
    let thumb = view.scroller.thumb(seen, 1.0).unwrap();
    let grab = thumb.y + 4.0;
    view.press(beside.0, grab, false);
    assert!(view.scroller.bar_is_held());
    view.point(Some((beside.0, 5000.0)));
    settle(&mut view);
    assert_eq!(view.scroller.offset(), view.scroller.max_offset);
    paint(&mut view, &mut pixels);
    view.let_go(beside.0, 5000.0);
    assert!(!view.scroller.bar_is_held());
    // When only the bar changes, only it is painted, and as if all of it was.
    view.scroller.jump_to(60.0);
    paint(&mut view, &mut pixels);
    view.point(Some((100.0, 100.0)));
    let mut bars = 0;
    for _ in 0..400 {
        view.now += FRAME;
        view.tick(view.now, FRAME.as_secs_f32());
        let moves = view.step();
        let parts = paint(&mut view, &mut pixels);
        bars += usize::from(parts.len() == 1 && parts[0].x0 > 380);
        if !moves {
            break;
        }
    }
    assert!(bars > 3, "{bars}");
    let mut anew = pixels.clone();
    view.touch_all();
    paint(&mut view, &mut anew);
    assert!(anew == pixels);
    // Nor does the wheel take away what is held down.
    view.scroller.jump_to(f32::MAX);
    let (x, y) = view.rect_of(Deed::Hide).map(|rect| (rect.center_x(), rect.y + 2.0)).unwrap();
    view.press(x, y, false);
    view.wheel(Travel::Lines(-3.0));
    assert!(!view.scroller.is_moving());
    view.lose_pointer();
    view.wheel(Travel::Lines(-3.0));
    assert!(view.scroller.is_moving());
    // A finger that pulls it past its top does not take the picture off it.
    view.scroller.jump_to(0.0);
    view.wheel(Travel::Dips(-90.0));
    for _ in 0..6 {
        view.now += FRAME;
        view.tick(view.now, FRAME.as_secs_f32());
        assert_eq!((view.rect_of(Deed::Name), view.handle().0.height), (Some(layout::name_rect(WIDTH, 1.0)), layout::HERO));
    }
}

#[test]
fn a_folder_of_the_place_is_where_its_name_says() {
    let room = Room::new("folders");
    let view = room.view_of(picture(), painter(true, 1.0), 900);
    let folders: Vec<_> = view.page.deeds.iter().filter(|(deed, _)| matches!(deed, Deed::Folder(_))).collect();
    assert_eq!(folders.len(), 5);
    assert_eq!(view.folder(0), Some(PathBuf::from("C:\\")));
    assert_eq!(view.folder(3), Some(PathBuf::from(r"C:\Users\Someone\Pictures")));
    // The letters of a card start where those of the others do.
    let first = folders[0].1.x + FOLDER_PAD;
    assert_eq!(first, view.page.items[0].rect.x + PAD);
}

#[test]
fn what_is_measured_again_says_what_it_was_until_it_is_done() {
    let room = Room::new("size");
    let mut view = room.view_of(picture(), painter(true, 1.0), 700);
    let before = view.info.size;
    view.hear(Found::Size(Size { bytes: 5, ..Size::default() }));
    assert_eq!(view.info.size, before);
    let after = Size { bytes: 9, on_disk: 4096, items: 1, folders: 0, done: true };
    view.hear(Found::Size(after));
    assert_eq!(view.info.size, Some(after));
}

#[test]
fn someone_left_with_no_access_stays_in_the_table() {
    let room = Room::new("access");
    let mut view = room.view_of(picture(), painter(true, 1.0), 700);
    let mut all = access();
    view.hear(Found::Access(Some(all.clone())));
    let last = all.rules.pop().unwrap();
    view.leave_empty(last.clone());
    view.hear(Found::Access(Some(all)));
    assert_eq!(view.rules.last().map(|rule| rule.who.clone()), Some(last.who));
}

/// Draws the window in each of its states, to look at.
#[test]
#[ignore = "writes pictures"]
fn file_info_snapshot() {
    let dir = PathBuf::from(std::env::var_os("MAKO_FINDER_SNAPSHOT_DIR").expect("where to"));
    let room = Room::new("snapshot");
    let write = |size: (usize, usize), pixels: &[u32], name: &str| {
        let rgb: Vec<u8> = pixels.iter().flat_map(|px| [(px >> 16) as u8, (px >> 8) as u8, *px as u8]).collect();
        let png = crate::test_png::encode_png(size.0 as u32, size.1 as u32, &rgb);
        std::fs::write(dir.join(format!("info-{name}.png")), png).unwrap();
    };
    let shoot = |view: &mut View, name: &str| {
        let pixels = shown(view);
        write(view.size, &pixels, name);
    };
    let folder = || {
        let mut info = Info::new(vec![entry("Projects", 0)], None);
        info.place = vec!["Windows (C:)".into(), "Users".into(), "Someone".into()];
        info.size = Some(Size { bytes: 9_876_543_210, on_disk: 9_900_000_000, items: 4321, folders: 214, done: false });
        info
    };
    let many = || {
        let many = ["photo.png", "notes.md", "movie.mp4"].map(|name| entry(name, 5_000_000));
        let mut info = Info::new(many.to_vec(), None);
        info.size = Some(Size { bytes: 15_000_000, on_disk: 15_100_000, items: 3, folders: 0, done: true });
        info
    };
    let makes: [(&str, &dyn Fn() -> Info); 4] =
        [("file", &photo), ("folder", &folder), ("disk", &disk), ("many", &many)];
    with_language(Language::PtBr, || {
        for (theme, dark) in [("dark", true), ("light", false)] {
            for (name, make) in makes {
                let mut view = room.view_of(make(), painter(dark, 2.0), 900);
                view.hear(Found::Access(Some(access())));
                for tab in view.tabs.clone() {
                    view.go_to(tab);
                    shoot(&mut view, &format!("{name}-{theme}-{}", tab.key()));
                }
            }
            for scale in [1.0, 1.25, 1.5] {
                let mut view = room.view_of(photo(), painter(dark, scale), 900);
                view.go_to(Tab::General);
                shoot(&mut view, &format!("file-{theme}-{}", (scale * 100.0) as u32));
            }
            // One that can be seen through, as an app's icon is, and a page, which is taller than wide.
            let (side, far) = (512u32, 60.0f32);
            let badge = |n: u32| {
                let (x, y) = ((n % side) as f32 - 256.0, (n / side) as f32 - 256.0);
                let out = |at: f32| (at.abs() - 220.0 + far).max(0.0);
                let ink = (far - out(x).hypot(out(y)) + 0.5).clamp(0.0, 1.0);
                let part = |value: f32| (value * ink) as u32;
                part(255.0) << 24 | part(240.0) << 16 | part(110.0 + 0.2 * y) << 8 | part(70.0 - 0.1 * x)
            };
            let page = |n: u32| if (n / 420).is_multiple_of(30) && n % 420 > 40 { 0xFF9A_9A9E } else { 0xFFFF_FFFF };
            let badge = IconBitmap { width: side, height: side, bgra_premul: (0..side * side).map(badge).collect() };
            let page = IconBitmap { width: 420, height: 594, bgra_premul: (0..420 * 594).map(page).collect() };
            for (name, art) in [("through", badge), ("page", page)] {
                let info = Info { natural: Some((art.width, art.height)), picture: Some(art), ..photo() };
                let mut view = room.view_of(info, painter(dark, 2.0), 900);
                view.go_to(Tab::General);
                shoot(&mut view, &format!("states-{theme}-{name}"));
            }
            // What went wrong, what is written, what the pointer is on and what is locked.
            let mut view = room.view_of(photo(), painter(dark, 2.0), 900);
            view.focus(Some(Deed::Name), true);
            view.trouble = Some("O nome \u{201C}foto.png\u{201D} já está em uso. Escolha outro.".into());
            view.info.reading = true;
            shoot(&mut view, &format!("states-{theme}-name"));
            view.trouble = None;
            view.go_to(Tab::Details);
            view.comment.set_text("Fotos da viagem de julho.");
            view.info.locked = Some(true);
            view.focus(Some(Deed::Hide), true);
            shoot(&mut view, &format!("states-{theme}-details"));
            // The pointer on a program, a tab and a place, and the button of all held down.
            view.go_to(Tab::Programs);
            settle(&mut view);
            view.focus(None, false);
            let on = |view: &View, deed: Deed| view.rect_of(deed).map(|rect| (rect.center_x(), rect.center_y())).unwrap();
            let (program, always) = (on(&view, Deed::Program(1)), on(&view, Deed::Always));
            view.point(Some(program));
            shoot(&mut view, &format!("states-{theme}-over"));
            view.point(Some(always));
            view.press(always.0, always.1, false);
            shoot(&mut view, &format!("states-{theme}-held"));
            view.lose_pointer();
            view.go_to(Tab::Details);
            // Scrolled, in a short window.
            view.size.1 = 900;
            view.held_at(900.0);
            view.focus(None, false);
            view.lay_out(true);
            view.scroller.jump_to(300.0);
            settle(&mut view);
            let mut pixels = Vec::new();
            paint(&mut view, &mut pixels);
            write(view.size, &pixels, &format!("states-{theme}-scrolled"));
            // Halfway from a tab to another.
            let mut view = room.view_of(photo(), painter(dark, 2.0), 900);
            view.go_to(Tab::General);
            shown(&mut view);
            view.go_to(Tab::Details);
            for frame in 1..=20 {
                view.now += FRAME;
                view.tick(view.now, FRAME.as_secs_f32());
                view.step();
                view.size.1 = view.wanted().round() as usize;
                paint(&mut view, &mut pixels);
                if frame % 5 == 0 {
                    write(view.size, &pixels, &format!("turn-{theme}-{frame:02}"));
                }
            }
        }
    });
}

/// How long a frame of each kind takes, to compare.
#[test]
#[ignore = "takes its time"]
fn file_info_speed() {
    let room = Room::new("speed");
    for scale in [1.0, 2.0] {
        let mut view = room.view_of(photo(), painter(true, scale), 900);
        let mut pixels = shown(&mut view);
        let mut time = |what: &str, change: &mut dyn FnMut(&mut View)| {
            let (mut took, mut most) = (Duration::ZERO, Duration::ZERO);
            for _ in 0..60 {
                change(&mut view);
                let start = Instant::now();
                view.step();
                paint(&mut view, &mut pixels);
                took += start.elapsed();
                most = most.max(start.elapsed());
            }
            println!("{scale}: {what}: {:?} a frame, {most:?} at most", took / 60);
        };
        time("all of it", &mut |view| view.touch_all());
        time("a card", &mut |view| view.touch_rect(view.rect_of(Deed::Folder(1)).unwrap()));
        time("inside the tabs", &mut |view| view.touch_rect(mako_ui::widgets::segmented::glass_tabs_inside(view.tab_places().0)));
        time("nothing", &mut |_| {});
        time("from a tab to another", &mut |view| {
            let next = if view.tab == Tab::General { Tab::Details } else { Tab::General };
            if !view.is_turning() {
                view.go_to(next);
            }
            view.now += FRAME;
        });
        time("another picture", &mut |view| view.dress_anew());
        // The parts of a frame.
        let (w, h) = view.size;
        let (track, tokens) = (view.tab_places().0, view.painter.tokens);
        let mut pane = GlassPane::default();
        let mut part = |what: &str, paint: &mut dyn FnMut(&mut Canvas<'_>, &mut View, usize)| {
            let start = Instant::now();
            for n in 0..60 {
                paint(&mut Canvas::new(&mut pixels, w, h), &mut view, n);
            }
            println!("{scale}: ... {what}: {:?}", start.elapsed() / 60);
        };
        part("the backdrop", &mut |canvas, view, _| view.painter.wash.show(canvas, 0, 1.0));
        part("the glass of the tabs", &mut |canvas, _, _| {
            let (radius, tint) = (track.height * 0.5, tokens.glass_tint);
            let look = PaneLook { radius, scale, glass: Default::default(), tint, shadows: (0x5600_0000, 0x3000_0000), rim: (0x50FF_FFFF, 0) };
            pane.draw(canvas, track, look);
        });
        part("a page by itself", &mut |_, view, _| drop(view.layer()));
    }
}
