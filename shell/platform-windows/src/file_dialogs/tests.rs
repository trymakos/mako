use std::path::{Path, PathBuf};
use std::time::Duration;

use finder_core::{PickerFilter, PickerMode, PickerRequest};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use super::{Glance, Known, News, Place, is_in_the_folder_of, place_of};
use super::places::{folder_of, shown_in};
use super::theirs::{Part, field_of, filter_of, lists_of, mode_of, typed};

fn part(hwnd: isize, class: &str, id: i32, parent: isize, parent_class: &str) -> Part {
    Part { hwnd, class: class.into(), parent, parent_class: parent_class.into(), id, shows: true }
}

/// What Windows 11 has in each, as read from its own.
fn to_open() -> Vec<Part> {
    vec![
        part(2, "ComboBoxEx32", 1148, 1, "#32770"),
        part(3, "ComboBox", 1148, 2, "ComboBoxEx32"),
        part(4, "Edit", 1148, 3, "ComboBox"),
        part(5, "ComboBox", 1136, 1, "#32770"),
        part(6, "Button", 1, 1, "#32770"),
        part(7, "Edit", 41477, 8, "ComboBoxEx32"),
    ]
}

fn to_save() -> Vec<Part> {
    vec![
        part(2, "FloatNotifySink", 0, 1, "DirectUIHWND"),
        part(3, "ComboBox", 0, 2, "FloatNotifySink"),
        part(4, "Edit", 1001, 3, "ComboBox"),
        part(5, "FloatNotifySink", 0, 1, "DirectUIHWND"),
        part(6, "ComboBox", 0, 5, "FloatNotifySink"),
    ]
}

#[test]
fn the_finder_is_over_the_app_that_asked_and_takes_no_focus_from_another() {
    let [finder, dialog, app, other] = [1_isize, 2, 3, 4].map(|raw| HWND(raw as *mut _));
    let nobody = HWND::default();
    // The app is in use: the Finder is what comes to the front, once.
    assert_eq!(place_of(finder, dialog, dialog, app, true), Place::Front);
    assert_eq!(place_of(finder, app, dialog, app, true), Place::Front);
    assert_eq!(place_of(finder, nobody, dialog, app, true), Place::Front);
    assert_eq!(place_of(finder, finder, dialog, app, false), Place::AsItIs);
    // Another one is: the Finder is over the app, and the other keeps the focus.
    assert_eq!(place_of(finder, other, dialog, app, true), Place::OverTheApp);
    assert_eq!(place_of(finder, other, dialog, nobody, true), Place::OverTheApp);
    assert_eq!(place_of(finder, other, dialog, app, false), Place::AsItIs);
    // The app is clicked later on.
    assert_eq!(place_of(finder, dialog, dialog, app, false), Place::Front);
}

#[test]
fn each_dialog_is_told_by_the_field_of_its_name() {
    assert_eq!(field_of(&to_open()), Some((PickerMode::OpenFile, 4)));
    assert_eq!(field_of(&to_save()), Some((PickerMode::SaveFile, 4)));
    let folder = [part(2, "Edit", 1152, 1, "#32770")];
    assert_eq!(field_of(&folder), Some((PickerMode::PickFolder, 2)));
}

/// The fields that every dialog is made with, and which of them it is left with.
fn being_made(folder: bool, open: bool, is_settled: bool) -> Vec<Part> {
    let mut parts = vec![
        Part { shows: folder, ..part(2, "Edit", 1152, 1, "#32770") },
        Part { shows: open, ..part(3, "ComboBoxEx32", 1148, 1, "#32770") },
        part(4, "ComboBox", 1148, 3, "ComboBoxEx32"),
    ];
    if is_settled {
        parts.push(part(5, "WorkerW", 0, 1, "#32770"));
    }
    parts
}

#[test]
fn what_a_dialog_asks_for_is_known_before_it_shows_and_not_guessed_before_that() {
    assert_eq!(mode_of(&being_made(false, true, true)), Some(PickerMode::OpenFile));
    assert_eq!(mode_of(&being_made(true, false, true)), Some(PickerMode::PickFolder));
    // The field of the name of one to save comes later, with the list of the files.
    assert_eq!(mode_of(&being_made(false, false, true)), Some(PickerMode::SaveFile));
    for (folder, open) in [(true, true), (false, true), (false, false)] {
        assert_eq!(mode_of(&being_made(folder, open, false)), None, "it still has all of them");
    }
    assert_eq!(mode_of(&[]), None);
}

#[test]
fn the_finder_is_told_what_is_new_and_nothing_twice() {
    let glance = |address: Option<&str>| Glance {
        mode: PickerMode::OpenFile,
        title: Some("Abrir".into()),
        address: address.map(str::to_string),
        kinds: None,
    };
    let told = |known: &mut Known| std::mem::take(&mut known.is_news);
    let mut known = Known::default();
    assert!(!known.is_enough && !known.is_news);
    assert_eq!(known.see(&glance(None)), None);
    assert!(known.is_enough && told(&mut known), "the Finder opens with no more than this");
    assert_eq!(known.see(&glance(None)), None);
    assert!(!told(&mut known));

    assert_eq!(known.see(&glance(Some("Endereço: Imagens"))).as_deref(), Some("Endereço: Imagens"));
    assert_eq!(known.see(&glance(Some("Endereço: Imagens"))), None, "it is looked for once");
    assert!(!told(&mut known), "an address is no place yet");
    let images = PathBuf::from(r"C:\Images");
    assert!(known.hear(News::Place(images.clone())).is_none());
    assert!(told(&mut known));
    assert_eq!(known.asks.initial_dir, Some(images.clone()));

    let filters = vec![PickerFilter::new("Images", "*.png")];
    known.hear(News::Kinds(filters.clone(), 0));
    known.hear(News::Several);
    assert!(told(&mut known));

    // All of it, but for the place, which was there before.
    let over = Some(shell_core::ScreenRect::new(1, 2, 3, 4));
    known.asks.over = over;
    let all = PickerRequest { mode: PickerMode::OpenFile, filters: filters.clone(), ..Default::default() };
    known.learn_all(&all);
    assert!(told(&mut known) && known.is_all);
    assert_eq!((known.asks.over, known.asks.initial_dir.as_ref()), (over, Some(&images)));
    assert!(known.asks.multiple);
    // What comes late says no more than the dialog itself did.
    known.hear(News::Kinds(Vec::new(), 0));
    known.hear(News::Place(PathBuf::from(r"D:\")));
    assert!(!told(&mut known));
    assert_eq!((known.asks.filters, known.asks.initial_dir), (filters, Some(images)));
}

#[test]
fn a_dialog_that_asks_for_something_else_is_left_to_windows() {
    assert_eq!(field_of(&[]), None);
    // An app's own dialog may have a field with the number of one of these.
    assert_eq!(field_of(&[part(2, "Edit", 1001, 1, "#32770")]), None);
    assert_eq!(field_of(&[part(2, "Static", 1152, 1, "#32770")]), None);
}

#[test]
fn the_list_of_names_is_not_taken_for_the_one_of_kinds() {
    let handles = |parts: &[Part], mode, field| -> Vec<isize> {
        lists_of(parts, mode, field).iter().map(|part| part.hwnd).collect()
    };
    assert_eq!(handles(&to_open(), PickerMode::OpenFile, 4), [5]);
    assert_eq!(handles(&to_save(), PickerMode::SaveFile, 4), [6]);
    assert!(handles(&to_open(), PickerMode::PickFolder, 4).is_empty());
}

#[test]
fn a_row_of_the_list_is_the_filter_it_stands_for() {
    assert_eq!(filter_of("Imagens (*.png;*.jpg)"), PickerFilter::new("Imagens", "*.png;*.jpg"));
    // Only the last brackets are Windows' own.
    let named = filter_of("Projeto (antigo) (*.psd)");
    assert_eq!(named, PickerFilter::new("Projeto (antigo)", "*.psd"));
    assert!(filter_of("Todos os arquivos (*.*)").is_wildcard_all());
    // With the extensions hidden nothing says which they are: none is kept from being seen.
    let hidden = filter_of("Documento (antigo)");
    assert_eq!(hidden.label, "Documento (antigo)");
    assert!(hidden.is_wildcard_all());
}

#[test]
fn several_files_are_typed_each_in_quotes() {
    let paths = [PathBuf::from(r"C:\a b\1.txt"), PathBuf::from(r"D:\2.txt")];
    assert_eq!(typed(&paths[..1]), r"C:\a b\1.txt");
    assert_eq!(typed(&paths), r#""C:\a b\1.txt" "D:\2.txt""#);
}

#[test]
fn the_address_says_the_folder_in_any_language() {
    assert_eq!(shown_in(r"Endereço: C:\Work"), r"C:\Work");
    assert_eq!(shown_in("Address: Downloads"), "Downloads");
    assert_eq!(shown_in("Adresse\u{a0}: Images"), "Images");
    assert_eq!(shown_in(r"C:\Work"), r"C:\Work");

    let here = env!("CARGO_MANIFEST_DIR");
    assert_eq!(folder_of(&format!("Endereço: {here}")), Some(PathBuf::from(here)));
    assert_eq!(folder_of(&format!(r"Endereço: {here}\not-there")), None);
    assert_eq!(folder_of("Endereço: Este Computador, ou outro lugar sem pasta"), None);
}

#[test]
fn only_makos_own_programs_are_left_alone() {
    let ours = Path::new(r"D:\Mako\dist\mako-shell.exe");
    assert!(is_in_the_folder_of(Path::new(r"d:\mako\DIST\mako-notes.exe"), ours));
    assert!(!is_in_the_folder_of(Path::new(r"D:\Mako\dist\sub\app.exe"), ours));
    assert!(!is_in_the_folder_of(Path::new(r"C:\Apps\Discord.exe"), ours));
}

#[test]
fn a_window_is_none_to_mako_only_while_the_finder_answers_it() {
    // No window has this handle, so nothing is changed in any.
    let nobody = HWND(3 as *mut _);
    assert!(!super::is_answered(nobody));
    let hwnd = nobody.0 as isize;
    super::lock(&super::CLEAR).push(super::Clear { hwnd, is_done: false, over: None, saves_over: false });
    assert!(super::is_answered(nobody));
    drop(super::Unseen(hwnd));
    assert!(!super::is_answered(nobody));
    // One that cannot be made clear is left to Windows, and to Mako as any other.
    assert!(!super::make_clear(nobody));
    assert!(!super::is_answered(nobody));
}

#[test]
fn what_was_in_sight_is_told_with_how_long_and_nothing_when_nothing_was() {
    let begins = std::time::Instant::now();
    let after = |ms: u64| begins + Duration::from_millis(ms);
    let mut in_sight = super::InSight::default();
    in_sight.note(None, begins);
    assert_eq!(in_sight.told(), "");
    in_sight.note(Some("#32770".into()), after(10));
    in_sight.note(Some("#32770".into()), after(14));
    in_sight.note(None, after(18));
    in_sight.note(None, after(90));
    assert_eq!(in_sight.told(), ", #32770 in sight for 8 ms");
}

/// With `MAKO_DIALOG_ASKS`, a command that opens one of Windows' dialogs and says what came of it;
/// the Finder has to be next to this test. For a desktop nobody sees: `scripts` has none to open it.
#[test]
#[ignore = "opens windows: only on a desktop of its own"]
fn a_dialog_of_another_program_is_answered_by_the_finder() {
    let asks = std::env::var("MAKO_DIALOG_ASKS").expect("the command that opens a dialog");
    // With the Marbles, which go on every window they take for one of an app.
    let (actions, _asked) = std::sync::mpsc::channel();
    let marbles = crate::title_strip::TitleStripService::start(
        shell_core::WindowButtonsPreferences { on_the_left: true, left_out: Default::default() },
        crate::title_strip::TitleStripLook { dark: true, accent: shell_core::AccentColor::Blue },
        actions,
        crate::DockWakeHandle(0),
    );
    super::follow(true);
    let ended = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watch = {
        let ended = ended.clone();
        std::thread::spawn(move || watch_the_dialogs(&ended))
    };
    let said = std::process::Command::new("cmd").args(["/c", &asks]).output().expect("it runs");
    ended.store(true, std::sync::atomic::Ordering::Release);
    let seen = watch.join().expect("it looks to the end");
    super::end();
    drop(marbles);
    println!("{}", String::from_utf8_lossy(&said.stdout));
    println!("{seen:?}");
    assert!(seen.looks > 0, "the dialog was there to be seen");
    assert_eq!((seen.with_marbles, seen.animated), (0, 0), "to the rest of Mako it is no window");
}

#[derive(Debug, Default)]
struct Seen {
    looks: u32,
    with_marbles: u32,
    animated: u32,
}

/// Looks at the dialogs of other programs until `ended`: what the rest of Mako makes of them.
fn watch_the_dialogs(ended: &std::sync::atomic::AtomicBool) -> Seen {
    use crate::window_query::{class_name, frame_rect, is_own_window};
    let mut seen = Seen::default();
    let me = std::process::id();
    while !ended.load(std::sync::atomic::Ordering::Acquire) {
        let shown: Vec<HWND> = crate::title_strip::top_level_windows()
            .into_iter()
            // SAFETY: A plain query; a stale HWND is not visible.
            .filter(|hwnd| unsafe { IsWindowVisible(*hwnd) }.as_bool())
            .collect();
        for dialog in shown.iter().filter(|hwnd| !is_own_window(**hwnd) && class_name(**hwnd) == "#32770") {
            let Some(place) = frame_rect(*dialog) else { continue };
            seen.looks += 1;
            seen.with_marbles += u32::from(shown.iter().any(|hwnd| {
                class_name(*hwnd) == "MakoTitleStrip"
                    && frame_rect(*hwnd).is_some_and(|strip| place.contains(strip.x + 2, strip.y + 2))
            }));
            seen.animated += u32::from(crate::win_anim::is_eligible_anim_window(*dialog, me));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    seen
}
