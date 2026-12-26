//! None of these opens a window, and what they keep is in folders of their own.

use finder_core::{TagColor, TagStore};
use mako_ui::FontFace;
use shell_core::IconBitmap;
use shell_core::i18n::{Language, finder_strings, with_language};
use shell_ports::{DiskKind, DriveVolume, FsEntryRaw};
use shell_ui::GlassMenuEntry;

use super::facts::Size;
use super::layout::{SMALL, Section, What, labelled, letters, whole, wrap};
use super::paint::Marks;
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
    // The row of a person has a chooser in its other half.
    let (x, y) = (rect.x + rect.width * 0.25, rect.center_y());
    view.press(x, y, false);
    view.let_go(x, y, false);
}

/// Until nothing moves, or for two seconds of frames.
fn settle(view: &mut View) -> usize {
    let mut frames = 0;
    while view.step() && frames < 240 {
        view.now += Duration::from_micros(8333);
        view.scroller.step(1.0 / 120.0);
        view.buttons.step(view.now);
        frames += 1;
    }
    frames
}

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
    info.size = Some(Size { bytes: 1_234_567, on_disk: 1_236_992, items: 1, done: true });
    info.picture = Some(IconBitmap { width, height, bgra_premul: (0..width * height).map(shade).collect() });
    info.natural = Some((4032, 2688));
    info.more = vec![(t.info_resolution, "72 dpi".into()), (t.info_from, "https://example.com/photo.png".into())];
    info.programs = vec!["Fotos".into(), "Paint".into()];
    info.tags = vec![TagColor::Green, TagColor::Red];
    info.access = Some(access());
    info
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
fn it_is_measured_as_the_macs() {
    let room = Room::new("measures");
    let mut info = picture();
    info.tags.clear();
    let mut view = room.view_of(info, painter(false, 1.0), 900);
    let part = |view: &View, section| {
        view.sheet.parts.iter().find(|part| part.section == section).map(|part| part.body)
    };
    // The head with its tags, then what each section has under a title of 20.
    assert_eq!(part(&view, None), Some(89.0));
    assert_eq!(part(&view, Some(Section::Name)), Some(39.0));
    assert_eq!(part(&view, Some(Section::Comments)), Some(56.0));
    view.open = [false; 7];
    view.lay_out(true);
    assert_eq!(view.content(), 89.0 + 7.0 * 20.0 + 1.0, "closed, each is only its title, over a line");
    let of_disk = room.view_of(disk(), painter(false, 1.0), 900);
    assert_eq!(part(&of_disk, None), Some(52.0), "a disk has no tags");
}

#[test]
fn everything_fits_and_nothing_lies_on_another_in_every_language() {
    let room = Room::new("fits");
    for lang in Language::ALL {
        with_language(lang, || {
            for scale in [1.0f32, 1.25, 1.5, 2.0] {
                let mut view = room.view_of(picture(), painter(true, scale), 900);
                view.open = [true; 7];
                view.hear(Found::Access(Some(access())));
                view.lay_out(true);
                let (width, px) = (view.size.0 as f32, letters(SMALL, scale));
                for part in &view.sheet.parts {
                    let name = part.section.map(Section::title);
                    let bottoms = part.items.iter().map(|item| item.rect.bottom());
                    assert!(part.items.windows(2).all(|two| two[0].rect.bottom() <= two[1].rect.y + 0.51), "{name:?}");
                    assert!(bottoms.fold(0.0, f32::max) <= part.body + whole(20.0, scale) + 0.01, "{name:?}");
                    for item in &part.items {
                        assert!(item.rect.x >= 0.0 && item.rect.right() <= width + 0.01, "{name:?}: {:?}", item.what);
                        let text = &mut view.painter.text;
                        let mut wide = |words: &str| text.measure_width(words, FontFace::Regular, px);
                        let (words, room) = match &item.what {
                            What::Fact(label, x, _) => (labelled(label), x - whole(5.0, scale)),
                            What::Check(_, label, _) => ((*label).to_owned(), item.rect.width - 18.5 * scale),
                            What::ChangeAll => (finder_strings().info_change_all.to_owned(), width - 50.0 * scale),
                            _ => continue,
                        };
                        assert!(wide(&words) <= room + 0.5, "{lang:?} at {scale}: {words} is {}", wide(&words));
                    }
                }
                let t = finder_strings();
                for section in Section::ALL {
                    let title = labelled(section.title());
                    let wide = view.painter.text.measure_width(&title, FontFace::Regular, px);
                    assert!(wide <= width - 30.0 * scale, "{lang:?}: {title}");
                }
                // Privileges are told whole, and names still have room.
                let tables = view.sheet.parts.iter().flat_map(|part| &part.items);
                let column = tables.filter_map(|item| match item.what {
                    What::Table(column) => Some(column / scale),
                    _ => None,
                });
                assert!(column.clone().count() == 1 && column.max_by(f32::total_cmp) < Some(140.0), "{lang:?}");
                for mine in [t.info_you_can_both, t.info_you_can_read, t.info_you_custom, t.info_you_can_nothing] {
                    let wide = view.painter.text.measure_width(mine, FontFace::Regular, px);
                    assert!(wide <= width - 30.0 * scale, "{lang:?}: {mine}");
                }
            }
        });
    }
}

#[test]
fn a_section_opens_in_steps_with_the_window_and_then_nothing_moves() {
    let room = Room::new("folds");
    let file = room.file("a.txt");
    let mut view = room.view(&[&file], 600);
    let before = view.wanted();
    click(&mut view, Deed::Fold(Section::Comments));
    assert_eq!(view.wanted(), before, "it starts from where it was");
    let (mut last, mut frames) = (before, 0);
    while view.step() && frames < 240 {
        view.now += Duration::from_micros(8333);
        view.buttons.step(view.now);
        assert!(view.wanted() >= last && view.wanted() - last < 12.0, "{last} to {}", view.wanted());
        last = view.wanted();
        frames += 1;
    }
    assert_eq!(view.wanted(), before + 56.0);
    assert!((15..120).contains(&frames), "{frames} frames");
    assert!(!view.step(), "at rest it asks for no more frames");
}

#[test]
fn sections_stay_as_they_were_left() {
    let room = Room::new("left");
    let file = room.file("a.txt");
    let mut view = room.view(&[&file], 600);
    assert!(!view.open[Section::Comments as usize] && view.open[Section::General as usize]);
    click(&mut view, Deed::Fold(Section::General));
    click(&mut view, Deed::Fold(Section::Comments));
    let again = room.view(&[&file], 600);
    assert!(again.open[Section::Comments as usize] && !again.open[Section::General as usize]);
    // With Alt, all of them.
    view.act(Deed::Fold(Section::General), true);
    assert_eq!(room.view(&[&file], 600).open, [true; 7]);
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
        assert!(matches!(view.trouble, Some((Section::Name, _))), "{name}");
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
    let mut view = room.view(&[&file], 600);
    click(&mut view, Deed::Lock);
    assert_eq!(view.info.locked, Some(true));
    click(&mut view, Deed::Name);
    assert_eq!(view.marks.focused, None);
    click(&mut view, Deed::Lock);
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
    // What is only read is only copied.
    let value = Deed::Value(finder_strings().kind);
    let rect = view.rect_of(value).unwrap();
    view.press_for_menu(rect.x + 4.0, rect.center_y());
    let Some(ask @ Ask::Words { of, .. }) = view.ask.take() else { panic!("no menu") };
    assert_eq!(of, value);
    assert_eq!(can(&view, &ask), [(2, true), (4, true)]);
    // Where there is no text there is no menu.
    view.press_for_menu(4.0, view.bar() + 4.0);
    assert!(view.ask.is_none());
}

#[test]
fn a_comment_of_several_lines_is_kept_with_the_file() {
    let room = Room::new("comment");
    let file = room.file("a.txt");
    let mut view = room.view(&[&file], 600);
    view.act(Deed::Fold(Section::Comments), false);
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
    let red = TagColor::ALL.iter().position(|tag| *tag == TagColor::Red).unwrap() as u32 + 1;
    view.act(Deed::Tags, false);
    let ask = view.ask.take().unwrap();
    assert_eq!(view.menu(&ask).len(), 7);
    view.answered(&ask, Answer::Row(red));
    assert_eq!(view.info.tags, [TagColor::Red]);
    assert_eq!(room.store().tags_for(&b), [TagColor::Red]);
    view.act(Deed::Lock, false);
    assert_eq!(view.info.locked, Some(true), "one that is mixed is locked first");
    view.act(Deed::Lock, false);
    assert_eq!(view.info.locked, Some(false));
    view.answered(&ask, Answer::Row(red));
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
    view.info.programs = vec!["Usual".into(), "Other".into()];
    view.answered(&Ask::Programs, Answer::Row(2));
    assert!(view.info.opens_apart());
    assert_eq!((room.store().program_for(&a), room.store().program_for(&b)), (Some("Other"), None));
    view.answered(&Ask::Programs, Answer::Row(1));
    assert!(!view.info.opens_apart());
    assert_eq!(room.store().program_for(&a), None, "the usual one needs no note");
}

#[test]
fn a_chooser_opens_when_it_is_pressed_and_a_button_when_it_is_let_go() {
    let room = Room::new("choosers");
    let mut view = room.view_of(picture(), painter(true, 1.0), 900);
    view.open = [true; 7];
    view.hear(Found::Access(Some(access())));
    view.lay_out(true);
    settle(&mut view);
    let middle = |view: &View, deed| view.rect_of(deed).map(|rect| (rect.center_x(), rect.center_y())).unwrap();
    for deed in [Deed::Programs, Deed::Choose(1), Deed::Rights] {
        let (x, y) = middle(&view, deed);
        view.press(x, y, false);
        assert!(view.ask.take().is_some(), "{deed:?}");
        view.let_go(x, y, false);
        assert!(view.ask.is_none(), "{deed:?} opens once");
    }
    assert_eq!(view.marks.person, Some(1), "whose privilege it is, is chosen too");
    let (x, y) = middle(&view, Deed::Tags);
    view.press(x, y, false);
    assert!(view.ask.is_none());
    view.let_go(x, y + 200.0, false);
    assert!(view.ask.is_none(), "let go elsewhere, it does nothing");
    view.press(x, y, false);
    view.let_go(x, y, false);
    assert_eq!(view.ask.take(), Some(Ask::Tags));
}

#[test]
fn tab_goes_through_what_can_be_used_and_comes_around() {
    let room = Room::new("tab");
    let mut view = room.view_of(picture(), painter(true, 1.0), 400);
    view.hear(Found::Access(Some(access())));
    view.lay_out(true);
    let mut seen = Vec::new();
    loop {
        view.key(vk::TAB, plain());
        let deed = view.marks.focused.unwrap();
        let rect = view.rect_of(deed).unwrap();
        settle(&mut view);
        assert!(view.marks.ring && rect.width > 0.0);
        let rect = view.rect_of(deed).unwrap();
        assert!(rect.y >= view.bar() - 1.0 && rect.bottom() <= view.size.1 as f32 + 1.0, "{deed:?} is in sight");
        if seen.contains(&deed) {
            assert_eq!(Some(&deed), seen.first());
            break;
        }
        seen.push(deed);
    }
    assert!(seen.contains(&Deed::Tags) && seen.contains(&Deed::Fold(Section::Sharing)));
    assert!(!seen.contains(&Deed::Add), "what a closed section has is passed over");
    assert!(!seen.contains(&Deed::ChangeAll), "and so is what cannot be done");
    view.key(vk::TAB, WinModifiers { shift: true, ..plain() });
    assert_eq!(view.marks.focused.as_ref(), seen.last());
}

#[test]
fn a_fact_is_chosen_with_the_pointer() {
    let room = Room::new("words");
    let mut view = room.view_of(picture(), painter(true, 1.0), 700);
    let kind = finder_strings().kind;
    let rect = view.rect_of(Deed::Value(kind)).unwrap();
    view.press(rect.x, rect.center_y(), false);
    view.point(Some((rect.right(), rect.center_y())));
    view.mark_words();
    let (label, from, to) = view.marks.words.unwrap();
    assert_eq!((label, from), (kind, 0));
    assert_eq!(to, view.info.general()[0].1.chars().count());
    view.let_go(rect.right(), rect.center_y(), false);
    // A press elsewhere lets it go.
    click(&mut view, Deed::Fold(Section::More));
    view.mark_words();
    assert_eq!(view.marks.words, None);
    assert_eq!(view.key(0x43, ctrl()), Step::Ignored, "with nothing chosen nothing is copied");
}

#[test]
fn what_is_measured_again_says_what_it_was_until_it_is_done() {
    let room = Room::new("size");
    let mut view = room.view_of(picture(), painter(true, 1.0), 700);
    let before = view.info.size;
    view.hear(Found::Size(Size { bytes: 5, ..Size::default() }));
    assert_eq!(view.info.size, before);
    let after = Size { bytes: 9, on_disk: 4096, items: 1, done: true };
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
    let shoot = |view: &mut View, name: &str| {
        settle(view);
        view.size.1 = view.wanted().round() as usize;
        view.set_bounds();
        view.mark_words();
        let size = view.size;
        let mut pixels = vec![0u32; size.0 * size.1];
        let state = WindowChromeState::new(CAPABILITIES);
        let frame = Frame {
            info: &view.info,
            sheet: &view.sheet,
            folds: &view.folds,
            now: view.now,
            scroll: (0.0, view.content(), 0.0),
            marks: &view.marks,
            buttons: &view.buttons,
            name: &view.name,
            comment: &view.comment,
            rules: &view.rules,
            unlocked: false,
            focused: true,
            chrome: (&marbles(size, view.painter.scale), &state, &ChromeAnimation::from_state(&state)),
        };
        view.painter.paint(&mut pixels, size, &frame);
        let rgb: Vec<u8> = pixels.iter().flat_map(|px| [(px >> 16) as u8, (px >> 8) as u8, *px as u8]).collect();
        let png = crate::test_png::encode_png(size.0 as u32, size.1 as u32, &rgb);
        std::fs::write(dir.join(format!("info-{name}.png")), png).unwrap();
    };
    let folder = || {
        let mut info = Info::new(vec![entry("Projects", 0)], None);
        info.place = vec!["Windows (C:)".into(), "Users".into(), "Someone".into()];
        info.size = Some(Size { bytes: 9_876_543_210, on_disk: 9_900_000_000, items: 4321, done: false });
        info
    };
    let many = || {
        let many = ["photo.png", "notes.md", "movie.mp4"].map(|name| entry(name, 5_000_000));
        let mut info = Info::new(many.to_vec(), None);
        info.size = Some(Size { bytes: 15_000_000, on_disk: 15_100_000, items: 3, done: true });
        info
    };
    let makes: [(&str, &dyn Fn() -> Info); 4] =
        [("file", &picture), ("folder", &folder), ("disk", &disk), ("many", &many)];
    with_language(Language::PtBr, || {
        for (theme, dark) in [("dark", true), ("light", false)] {
            for (name, make) in makes {
                for scale in if name == "file" { vec![1.0, 1.25, 1.5, 2.0] } else { vec![2.0] } {
                    let mut view = room.view_of(make(), painter(dark, scale), 900);
                    view.open = [true; 7];
                    view.comment.set_text("Fotos da viagem de julho.");
                    let access = Some(access());
                    view.hear(Found::Access(access));
                    view.info.programs = if name == "file" { vec!["Fotos".into(), "Paint".into()] } else { Vec::new() };
                    view.lay_out(true);
                    shoot(&mut view, &format!("{name}-{theme}-{}", (scale * 100.0) as u32));
                    if name == "file" && scale == 2.0 {
                        view.marks = Marks { focused: Some(Deed::Name), ring: true, person: Some(1), ..Marks::default() };
                        view.info.program = Some("Paint".into());
                        view.info.locked = None;
                        view.trouble = Some((Section::Name, "O nome “foto.png” já está em uso. Escolha outro.".into()));
                        view.open[Section::Preview as usize] = false;
                        view.lay_out(true);
                        shoot(&mut view, &format!("{name}-{theme}-states"));
                    }
                }
            }
        }
        // Halfway through a section that opens.
        let mut view = room.view_of(picture(), painter(true, 2.0), 900);
        view.act(Deed::Fold(Section::More), false);
        view.now += Duration::from_millis(80);
        let height = view.wanted().round() as usize;
        view.size.1 = height;
        view.lay_out(false);
        assert!(view.step());
    });
}
