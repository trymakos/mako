use super::super::dialog::{self, Answer, Ask, AskKind};
use super::*;
use shell_core::Language;
use shell_core::i18n::sonari_strings_in;
use shell_core::sonari::torrents::lay_out;
use std::time::Duration;

const FOLDER: &str = r"D:\Trial\Downloads";
const LINK: &str = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Album";

fn found(name: &str, files: &[(&str, u64)]) -> Found {
    let paths: Vec<Option<Vec<String>>> = files.iter().map(|(path, _)| Some(path.split('/').map(str::to_string).collect())).collect();
    let layout = lay_out(name, files.len() == 1, &paths).unwrap();
    Found { hash: "0123456789abcdef0123456789abcdef01234567".into(), layout, sizes: files.iter().map(|(_, size)| *size).collect(), link: LINK.into() }
}

fn album() -> Contents {
    Contents::new(found(
        "Album",
        &[("10 - Last.flac", 30_000_000), ("2 - Second.flac", 28_400_000), ("Extras/Cover.png", 2_100_000), ("Extras/Booklet/page 2.pdf", 900_000), ("Extras/Booklet/page 1.pdf", 800_000)],
    ))
}

pub(in super::super) fn asked(stage: Stage, site: Option<&str>) -> NewTorrent {
    let mut new = NewTorrent::new(Source::Magnet(LINK.into()), site.map(str::to_string), false, false, FOLDER.into());
    new.stage = stage;
    new
}

fn sheet(new: NewTorrent) -> Sheet {
    let ask = Ask { request: 0, tab: 1, url: String::new(), origin: String::new(), kind: AskKind::Torrent(Box::new(new)), message: String::new() };
    Sheet::new(ask, Instant::now())
}

fn torrent(sheet: &mut Sheet) -> &mut NewTorrent {
    let AskKind::Torrent(new) = &mut sheet.ask.kind else { unreachable!() };
    new
}

fn names(contents: &Contents) -> Vec<(usize, &str)> {
    contents.rows.iter().map(|row| (row.deep, row.name.as_str())).collect()
}

#[test]
fn its_files_are_listed_by_folder_as_people_count() {
    let album = album();
    assert_eq!(names(&album), [(0, "Album"), (1, "2 - Second.flac"), (1, "10 - Last.flac"), (1, "Extras"), (2, "Booklet"), (3, "page 1.pdf"), (3, "page 2.pdf"), (2, "Cover.png")]);
    // One file has no list, and no folder round it.
    let one = Contents::new(found("film.mkv", &[("film.mkv", 5)]));
    assert_eq!((names(&one), one.files(), one.size()), (vec![(0, "film.mkv")], 1, 5));
}

#[test]
fn a_folder_ticks_all_it_has() {
    let mut album = album();
    let all = 62_200_000;
    assert_eq!((album.size(), album.numbers()), (all, None), "all of it comes unless less is asked for");
    album.toggle(4);
    assert_eq!([0, 3, 4, 5, 6, 7].map(|row| album.ticked(row)), [Ticked::Some, Ticked::Some, Ticked::No, Ticked::No, Ticked::No, Ticked::All]);
    assert_eq!((album.size(), album.numbers()), (all - 1_700_000, Some(vec![0, 1, 2])));
    // Partly ticked, the next click ticks the rest.
    album.toggle(0);
    assert_eq!((album.ticked(0), album.numbers()), (Ticked::All, None));
    album.toggle(0);
    assert_eq!((album.size(), album.numbers()), (0, Some(Vec::new())));
    // One there is not does nothing.
    album.toggle(99);
    assert_eq!(album.ticked(99), Ticked::No);
}

#[test]
fn it_downloads_only_what_is_known_chosen_and_fits() {
    let off = |stage| sheet(asked(stage, None)).is_off();
    assert!(!off(Stage::Waits) && off(Stage::Looking { slow: false }) && off(Stage::Looking { slow: true }) && !off(Stage::Ready(album())));
    let mut none = album();
    none.toggle(0);
    assert!(off(Stage::Ready(none)));
    let mut s = sheet(asked(Stage::Ready(album()), None));
    torrent(&mut s).room = Some(62_199_999);
    assert!(s.is_off() && torrent(&mut s).lacks() == Some(1));
    assert_eq!(s.enter(), None);
    // Less of it fits.
    if let Stage::Ready(contents) = &mut torrent(&mut s).stage {
        contents.toggle(4);
    }
    assert_eq!(s.enter(), Some(Answer::Allow));
}

#[test]
fn what_a_site_opened_takes_more_than_an_enter() {
    let mut s = sheet(asked(Stage::Ready(album()), Some("example.com")));
    assert_eq!(s.enter(), None);
    let own = sheet(asked(Stage::Ready(album()), None));
    assert_eq!(own.enter(), Some(Answer::Allow));
    // Why it does not come is only read, whoever opened it.
    torrent(&mut s).stage = Stage::Failed(Refused::Broken);
    assert_eq!(s.answer(Part::Primary), Some(Answer::Cancel));
}

#[test]
fn a_click_meant_for_what_was_there_before_does_not_count() {
    let mut s = sheet(asked(Stage::Looking { slow: false }, None));
    let later = Instant::now() + Duration::from_secs(5);
    assert!(s.armed(later));
    s.pressed = Some(Part::Primary);
    s.asks_anew(later);
    assert!(!s.armed(later) && s.pressed.is_none() && s.armed(later + Duration::from_secs(1)));
}

#[test]
fn tab_goes_through_all_of_it_and_the_list_is_one_stop() {
    let mut s = sheet(asked(Stage::Ready(album()), None));
    torrent(&mut s).open = true;
    s.focus = Some(Part::Primary);
    let around = |s: &mut Sheet, n: usize| (0..n).map(|_| { s.cycle(false); s.focus.unwrap() }).collect::<Vec<_>>();
    assert_eq!(around(&mut s, 5), [Part::Folder, Part::Files, Part::File(0), Part::Secondary, Part::Primary]);
    s.focus = Some(Part::File(5));
    s.cycle(true);
    assert_eq!(s.focus, Some(Part::Files));
    torrent(&mut s).open = false;
    assert_eq!(around(&mut s, 3), [Part::Secondary, Part::Primary, Part::Folder]);
    // Nothing but the way out while nobody was asked anything, and one button once it failed.
    assert_eq!(asked(Stage::Waits, None).stops(None), []);
    torrent(&mut s).stage = Stage::Failed(Refused::Engine);
    s.focus = Some(Part::Primary);
    s.cycle(false);
    assert_eq!(s.focus, Some(Part::Primary));
}

#[test]
fn it_turns_only_while_somebody_may_still_answer_soon() {
    let new = asked(Stage::Looking { slow: false }, None);
    assert_eq!(new.turns(new.since), Some(0));
    assert_eq!(new.turns(new.since + Duration::from_millis(350)), Some(3));
    for still in [Stage::Waits, Stage::Looking { slow: true }, Stage::Ready(album()), Stage::Failed(Refused::Engine)] {
        assert_eq!(asked(still, None).turns(Instant::now()), None);
    }
}

#[test]
fn a_row_is_where_it_is_drawn() {
    for s in [1.0f32, 1.25, 1.5, 2.0] {
        for row in [0usize, 1, 7, 400] {
            let top = (4.0 * s).round() + line_h(s) * row as f32;
            assert_eq!((row_at(top + 1.0, s), row_at(top + line_h(s) - 1.0, s)), (row, row), "{s}");
        }
        assert_eq!(row_at(0.0, s), 0);
    }
}

/// What the sheet may look like, by name.
fn looks() -> Vec<(&'static str, NewTorrent)> {
    let ready = |contents: Contents| asked(Stage::Ready(contents), None);
    let mut waits = asked(Stage::Waits, Some("example.com"));
    (waits.tells, waits.proxied) = (true, true);
    let mut first = ready(album());
    first.tells = true;
    let mut open = ready(album());
    open.open = true;
    if let Stage::Ready(contents) = &mut open.stage {
        contents.toggle(4);
    }
    let mut full = asked(Stage::Ready(album()), Some("a-rather-long-name-of-a-site.example.com"));
    (full.open, full.room, full.folder) = (true, Some(50_000_000), r"D:\A folder with a name that is longer than its button could ever be made to show".into());
    let many: Vec<(String, u64)> = (0..400).map(|n| (format!("Season {}/An episode with a name that goes on for longer than the row has room for, number {n}.mkv", n / 20 + 1), 1_400_000_000 + n)).collect();
    let mut long = ready(Contents::new(found("A name no page could show whole, for it goes on, and on, and then further still, until nothing is left of it.Collection.2160p", &many.iter().map(|(name, size)| (name.as_str(), *size)).collect::<Vec<_>>())));
    (long.open, long.scroll) = (true, 300.0);
    vec![
        ("waits", waits),
        ("looks", asked(Stage::Looking { slow: false }, None)),
        ("slow", asked(Stage::Looking { slow: true }, None)),
        ("one", ready(Contents::new(found("film.mkv", &[("film.mkv", 1_400_000_000)])))),
        ("first", first),
        ("open", open),
        ("full", full),
        ("long", long),
        ("broken", asked(Stage::Failed(Refused::Broken), None)),
        ("new", asked(Stage::Failed(Refused::OnlyNew), Some("example.com"))),
        ("big", asked(Stage::Failed(Refused::TooBig), None)),
        ("engine", asked(Stage::Failed(Refused::Engine), None)),
    ]
}

/// The sheet in every state, in both looks and at the other scales:
/// `MAKO_SETTINGS_SNAPSHOT_DIR=<dir> cargo test -p platform-windows --lib sonari_torrent_snapshot -- --ignored`
#[test]
#[ignore = "writes PNGs to look at"]
fn sonari_torrent_snapshot() {
    use crate::finder_fonts::Win32FontSource;
    use shell_ports::FontSourcePort;
    let dir = std::env::var_os("MAKO_SETTINGS_SNAPSHOT_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    for (look, lang, dark, s) in [("dark", Language::PtBr, true, 1.0f32), ("light", Language::PtBr, false, 1.0), ("de-150", Language::DeDe, false, 1.5), ("fr-200", Language::FrFr, true, 2.0)] {
        let t = sonari_strings_in(lang);
        for (name, mut new) in looks() {
            if name == "one" {
                new.icon = Some(Rc::new(IconBitmap::new(64, 64, vec![0xFF_34C759; 64 * 64])));
            }
            new.spoke = new.turns(new.since + Duration::from_millis(250));
            let mut sheet = sheet(new);
            if name == "open" {
                (sheet.focus, sheet.hover) = (Some(Part::File(2)), Some(Part::File(3)));
            }
            let (w, h) = ((720.0 * s) as usize, (520.0 * s) as usize);
            let palette = super::super::material::dress(Palette::from_appearance(&shell_core::Appearance::default(), dark));
            let mut px = vec![palette.background | 0xFF00_0000; w * h];
            let words = dialog::words(t, &sheet.ask);
            let AskKind::Torrent(new) = &sheet.ask.kind else { unreachable!() };
            let geom = geometry(&mut scene.text, &words, new, t, (w as f32, h as f32), s);
            let mut canvas = Canvas::new(&mut px, w, h);
            canvas.fill_rect(RectF::new(0.0, 0.0, w as f32, h as f32), dialog::veil(&sheet));
            canvas.fill_rounded_rect(geom.panel, dialog::panel_radius(&sheet, s), if dark { palette.background } else { 0xFF_F4F4F6 });
            scene.draw_torrent(&mut canvas, &words, &sheet, new, &geom, t, &palette, s);
            let rgb: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            std::fs::write(dir.join(format!("torrent-{look}-{name}.png")), crate::test_png::encode_png(w as u32, h as u32, &rgb)).unwrap();
        }
    }
}

#[test]
fn nothing_on_it_is_cut_or_over_another_in_any_language() {
    use crate::finder_fonts::Win32FontSource;
    use shell_ports::FontSourcePort;
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let palette = super::super::material::dress(Palette::from_appearance(&shell_core::Appearance::default(), false));
    for lang in Language::ALL {
        let t = sonari_strings_in(lang);
        for (name, new) in looks() {
            for s in [1.0f32, 1.25, 1.5, 2.0] {
                let sheet = sheet(new.clone());
                let words = dialog::words(t, &sheet.ask);
                let (w, h) = (900.0 * s, 560.0 * s);
                let g = geometry(&mut scene.text, &words, &new, t, (w, h), s);
                let (wide, high) = (w as usize, h as usize);
                scene.text.watch_cut();
                scene.draw_torrent(&mut Canvas::new(&mut vec![0; wide * high], wide, high), &words, &sheet, &new, &g, t, &palette, s);
                // Names that are not ours may be any length: of those only the end goes.
                let theirs = |cut: &String| matches!(name, "long" | "full") && (cut.ends_with('\u{2026}') || ["A folder with a name", "An episode with a name"].iter().any(|own| cut.starts_with(own)));
                let cut: Vec<String> = scene.text.take_cut().into_iter().filter(|cut| !theirs(cut)).collect();
                assert_eq!(cut, Vec::<String>::new(), "{lang:?} {name} {s}");
                assert!(g.panel.y >= 0.0 && g.panel.bottom() <= h && g.panel.x > 0.0, "{lang:?} {name} {s} {:?}", g.panel);
                let mut all: Vec<(Part, RectF)> = g.parts.iter().copied().chain([(Part::Primary, g.primary)]).chain(g.secondary.map(|r| (Part::Secondary, r))).collect();
                let lines = g.message.iter().chain(&g.title).map(|(_, rect)| *rect).chain(g.notes.iter().map(|(_, rect, _)| *rect)).chain(g.labels.iter().copied());
                all.extend(lines.map(|rect| (Part::Check, rect)));
                for (n, &(part, a)) in all.iter().enumerate() {
                    assert!(a.x > g.panel.x && a.right() <= g.panel.right() - 12.0 * s && a.y > g.panel.y && a.bottom() < g.panel.bottom(), "{lang:?} {name} {s} {part:?} {a:?} in {:?}", g.panel);
                    for &(other, b) in &all[n + 1..] {
                        let apart = a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                        assert!(apart, "{lang:?} {name} {s} {part:?} over {other:?}");
                    }
                }
                assert_eq!(g.list.is_some(), new.open);
            }
        }
    }
}

#[test]
fn a_small_window_still_has_its_buttons() {
    use crate::finder_fonts::Win32FontSource;
    use shell_ports::FontSourcePort;
    let mut scene = Scene::new(&Win32FontSource.load_ui_fonts());
    let t = sonari_strings_in(Language::DeDe);
    for (name, new) in looks() {
        let ask = sheet(new.clone()).ask;
        let words = dialog::words(t, &ask);
        let g = geometry(&mut scene.text, &words, &new, t, (480.0, 420.0), 1.0);
        assert!(g.primary.bottom() <= 420.0 && g.panel.x >= 0.0 && g.panel.right() <= 480.0, "{name} {:?}", g.panel);
    }
}
