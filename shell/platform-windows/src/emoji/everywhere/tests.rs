//! In a folder and a registry of their own: the user's fonts and list are never touched.

use windows::Win32::System::Registry::{KEY_ALL_ACCESS, REG_MULTI_SZ, RegLoadAppKeyW};

use super::*;

/// A folder of fonts and a list of them, as Windows leaves both, gone at the end.
struct Pc {
    places: Places,
    folder: PathBuf,
}

/// The least that is a font with a name: the table of names, in a file of its own.
fn font_named(family: &str, mark: &str) -> Vec<u8> {
    let texts = [(1u16, family), (3, mark)].map(|(name, text)| {
        (name, text.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>())
    });
    let mut names: Vec<u8> = [0u16, 2, 6 + 2 * 12].into_iter().flat_map(u16::to_be_bytes).collect();
    let mut from = 0;
    for (name, text) in &texts {
        let record = [3, 1, 0x409, *name, text.len() as u16, from];
        names.extend(record.into_iter().flat_map(u16::to_be_bytes));
        from += text.len() as u16;
    }
    names.extend(texts.into_iter().flat_map(|(_, text)| text));
    let mut font = vec![0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0];
    font.extend(b"name");
    for number in [0, 28, names.len() as u32] {
        font.extend(number.to_be_bytes());
    }
    font.extend(names);
    font
}

fn windows_font() -> Vec<u8> {
    font_named("Segoe UI Emoji", "Microsoft")
}

fn our_font() -> Vec<u8> {
    font_named("Segoe UI Emoji", emoji_font::MARK)
}

impl Pc {
    fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("mako-everywhere-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let fonts = folder.join("Fonts");
        fs::create_dir_all(&fonts).unwrap();
        fs::write(fonts.join(WINDOWS_OWN), windows_font()).unwrap();
        let hive = to_wide_null(&folder.join("registry.dat").to_string_lossy());
        let mut root = HKEY::default();
        // SAFETY: A name that ends in NUL; the key is closed as this goes.
        let loaded = unsafe {
            RegLoadAppKeyW(PCWSTR(hive.as_ptr()), &raw mut root, KEY_ALL_ACCESS.0, 0, None)
        };
        assert_eq!(loaded, ERROR_SUCCESS);
        assert!(write(root, LIST, LINE, WINDOWS_OWN));
        assert!(write(root, LIST, "Arial (TrueType)", "arial.ttf"));
        Self { places: Places { root, fonts }, folder }
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.places.fonts)
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn restart(&self) {
        forget(self.places.root, RESTART);
    }

    fn is_untouched(&self) {
        assert_eq!(fs::read(self.places.fonts.join(WINDOWS_OWN)).unwrap(), windows_font());
        assert_eq!(read(self.places.root, LIST, "Arial (TrueType)").as_deref(), Some("arial.ttf"));
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        // SAFETY: Opened in `new`, and used no more.
        let _ = unsafe { RegCloseKey(self.places.root) };
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn on_and_off_leave_windows_as_it_was() {
    let pc = Pc::new("on-off");
    assert_eq!(pc.places.state(), Everywhere::Off);
    pc.places.turn_on(&our_font()).unwrap();
    assert_eq!(pc.places.line().as_deref(), Some("mako-emoji.ttf"));
    assert_eq!(fs::read(pc.places.fonts.join("mako-emoji.ttf")).unwrap(), our_font());
    assert_eq!(pc.places.state(), Everywhere::RestartToShow);
    pc.is_untouched();
    pc.restart();
    assert_eq!(pc.places.state(), Everywhere::On);

    pc.places.turn_off().unwrap();
    assert_eq!(pc.places.line().as_deref(), Some(WINDOWS_OWN));
    assert_eq!(pc.places.state(), Everywhere::RestartToHide);
    assert_eq!(pc.files(), [WINDOWS_OWN]);
    pc.is_untouched();
    pc.restart();
    assert_eq!(pc.places.state(), Everywhere::Off);
}

#[test]
fn an_update_that_puts_windows_line_back_is_told_and_can_be_answered() {
    let pc = Pc::new("update");
    pc.places.turn_on(&our_font()).unwrap();
    pc.restart();
    write(pc.places.root, LIST, LINE, WINDOWS_OWN);
    assert_eq!(pc.places.state(), Everywhere::Undone);
    // Again: under a new name, as the old file may be in use, and the old one goes.
    pc.places.turn_on(&our_font()).unwrap();
    assert_eq!(pc.places.line().as_deref(), Some("mako-emoji-2.ttf"));
    assert_eq!(pc.files(), ["mako-emoji-2.ttf", WINDOWS_OWN]);
    // Or never again.
    write(pc.places.root, LIST, LINE, WINDOWS_OWN);
    pc.restart();
    pc.places.turn_off().unwrap();
    assert_eq!(pc.places.state(), Everywhere::Off, "the line was already Windows': no restart");
    assert_eq!(pc.files(), [WINDOWS_OWN]);
}

#[test]
fn a_name_that_windows_is_about_to_delete_is_not_used_again() {
    let pc = Pc::new("leaving");
    let first = pc.places.fonts.join("mako-emoji.ttf").to_string_lossy().to_uppercase();
    let files: Vec<u16> = format!("\\??\\{first}\0\0").encode_utf16().chain([0]).collect();
    let (key, name) = (to_wide_null(SESSION), to_wide_null(LEAVING));
    // SAFETY: The names end in NUL; the value is of the size given.
    let written = unsafe {
        RegSetKeyValueW(
            pc.places.root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            REG_MULTI_SZ.0,
            Some(files.as_ptr().cast::<c_void>()),
            (files.len() * 2) as u32,
        )
    };
    assert_eq!(written, ERROR_SUCCESS);
    pc.places.turn_on(&our_font()).unwrap();
    assert_eq!(pc.places.line().as_deref(), Some("mako-emoji-2.ttf"));
}

#[test]
fn a_font_that_is_gone_does_not_count_and_off_still_works() {
    let pc = Pc::new("gone");
    pc.places.turn_on(&our_font()).unwrap();
    fs::remove_file(pc.places.fonts.join("mako-emoji.ttf")).unwrap();
    assert_eq!(pc.places.state(), Everywhere::Undone);
    pc.places.turn_off().unwrap();
    assert_eq!(pc.places.line().as_deref(), Some(WINDOWS_OWN));
}

#[test]
fn what_the_user_had_put_there_before_comes_back() {
    let pc = Pc::new("before");
    fs::write(pc.places.fonts.join("other.ttf"), windows_font()).unwrap();
    write(pc.places.root, LIST, LINE, "other.ttf");
    pc.places.turn_on(&our_font()).unwrap();
    // Twice, and what was there before ours is still known.
    pc.places.turn_on(&our_font()).unwrap();
    pc.places.turn_off().unwrap();
    assert_eq!(pc.places.line().as_deref(), Some("other.ttf"));
    // Unless it is gone: then Windows' own.
    pc.places.turn_on(&our_font()).unwrap();
    fs::remove_file(pc.places.fonts.join("other.ttf")).unwrap();
    pc.places.turn_off().unwrap();
    assert_eq!(pc.places.line().as_deref(), Some(WINDOWS_OWN));
    // Another's, put there while ours was on, is not ours to change.
    pc.places.turn_on(&our_font()).unwrap();
    fs::write(pc.places.fonts.join("third.ttf"), windows_font()).unwrap();
    write(pc.places.root, LIST, LINE, "third.ttf");
    pc.places.turn_off().unwrap();
    assert_eq!(pc.places.line().as_deref(), Some("third.ttf"));
}

#[test]
fn nothing_changes_without_windows_own_font_or_with_a_wrong_one() {
    let pc = Pc::new("wrong");
    for wrong in [font_named("Arial", emoji_font::MARK), windows_font(), b"nothing".to_vec()] {
        assert!(pc.places.turn_on(&wrong).is_err());
    }
    fs::write(pc.places.fonts.join(WINDOWS_OWN), our_font()).unwrap();
    assert!(pc.places.turn_on(&our_font()).is_err(), "Windows' file is ours: there is no way back");
    fs::remove_file(pc.places.fonts.join(WINDOWS_OWN)).unwrap();
    assert!(pc.places.turn_on(&our_font()).is_err());
    assert_eq!(pc.places.line().as_deref(), Some(WINDOWS_OWN));
    assert_eq!(pc.places.state(), Everywhere::Off);
    assert!(pc.files().is_empty());
}

#[test]
fn the_list_never_names_a_file_that_is_not_there() {
    let pc = Pc::new("no-own");
    pc.places.turn_on(&our_font()).unwrap();
    fs::remove_file(pc.places.fonts.join(WINDOWS_OWN)).unwrap();
    assert!(pc.places.turn_off().is_err());
    assert_eq!(pc.places.line().as_deref(), Some("mako-emoji.ttf"));
    assert_eq!(pc.places.state(), Everywhere::RestartToShow);
}

#[test]
fn only_our_names_are_ours() {
    for ours in ["mako-emoji.ttf", "MAKO-EMOJI-2.TTF", "mako-emoji-99.ttf"] {
        assert!(is_ours(ours));
    }
    for other in ["seguiemj.ttf", "mako-emoji-old.ttf", "mako-emoji-100.ttf", r"C:\x\mako-emoji.ttf", ""] {
        assert!(!is_ours(other), "{other}");
    }
}

#[test]
fn the_helper_does_what_it_is_asked_and_no_more() {
    let words = |args: &[&str]| args.iter().map(|arg| (*arg).to_string()).collect::<Vec<_>>();
    assert_eq!(helper_args(None), words(&["--apply-emoji-font", "off"]));
    let pack = Path::new(r"C:\a b\noto.ttf");
    assert_eq!(
        helper_args(Some(pack)),
        words(&["--apply-emoji-font", "on", "--emoji-pack", r"C:\a b\noto.ttf"])
    );
    for other in [&["--focus"][..], &[], &["--apply-emoji-font"], &["--apply-emoji-font", "maybe"]] {
        assert_eq!(handle_cli(&words(other)), None);
    }
    // Neither of these gets as far as Windows' folder.
    assert!(handle_cli(&words(&["--apply-emoji-font", "on"])).unwrap().is_err());
    let wrong = std::env::temp_dir().join("mako-no-such-pack.ttf");
    assert!(handle_cli(&helper_args(Some(&wrong))).unwrap().is_err());
}

#[test]
fn the_way_back_is_a_file_that_needs_no_mako() {
    let folder = std::env::temp_dir().join(format!("mako-way-back-{}", std::process::id()));
    way_back(&folder, true);
    let file = folder.join("windows-emojis.reg");
    let says = fs::read_to_string(&file).unwrap();
    assert!(says.starts_with("Windows Registry Editor Version 5.00\r\n\r\n"));
    assert!(says.contains(
        "[HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts]\r\n\
         \"Segoe UI Emoji (TrueType)\"=\"seguiemj.ttf\"\r\n"
    ));
    way_back(&folder, false);
    assert!(!file.exists());
    let _ = fs::remove_dir(folder);
}
