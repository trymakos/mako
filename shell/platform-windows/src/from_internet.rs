//! Files from the internet. Windows marks them as they come down and, before it runs one that could
//! do harm, asks in a white box of its own. What Mako opens is asked about on Mako's glass instead,
//! as macOS does: where Windows would have asked, and only there. Where SmartScreen watches, which
//! knows more of a program than who signed it, the whole of it is left to Windows.
//!
//! The question is a process of its own, as Get Info is: the Dock may run as an administrator, and
//! what it opens may not; and a Finder that is closed meanwhile does not take the question along.

use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::thread::JoinHandle;
use std::time::SystemTime;

use finder_core::format::{format_macos_date_within, short_name, unix_secs_to_local_datetime};
use shell_core::i18n::format::format_bytes_compact;
use shell_core::i18n::{fill, finder_strings};
use shell_core::{DockTheme, ScreenRect};
use shell_ports::PortError;
use windows::Win32::Foundation::{CERT_E_REVOKED, HWND, RECT};
use windows::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_DATA_REVOCATION_CHECKS,
    WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOKE_NONE,
    WTD_REVOKE_WHOLECHAIN, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::Win32::System::Com::Urlmon::{
    CoInternetCreateSecurityManager, PUAF_ISFILE, PUAF_NOUI, URLPOLICY_QUERY,
};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::AssocIsDangerous;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::app_window::{allow_foreground_handoff, windows_apps_use_dark_theme};
use crate::dcomp::DCompContext;
use crate::desktop::shell_open;
use crate::file_info::{entry_of, rect_of, take_appearance};
use crate::finder_fs::local_utc_offset_secs;
use crate::finder_window::{start_menu_capture, wait_for_menu_capture};
use crate::glass_menu::GlassBackdropContext;
use crate::glass_panels::{DownloadQuestion, ask_about_download};
use crate::single_instance::SingleInstanceGuard;
use crate::tracker::ComStaGuard;

/// What the process that asks is started for.
pub(crate) const ARG: &str = "--open-from-internet";

/// The zone Windows marks what comes from the internet with.
const INTERNET: u32 = 3;
/// What Windows asks its policy before it opens a file of a kind that could do harm
/// (`URLACTION_SHELL_SHELLEXECUTE_HIGHRISK`).
const RUN_WHAT_COULD_HARM: u32 = 0x1806;
/// A mark is a few lines; more than this is not one.
const MARK_BYTES: u64 = 64 * 1024;

/// Takes over the opening of `path` when it is a file Windows would ask about first, for Mako to ask
/// in its place. `false` is to open it as ever, and then Windows asks what it has to.
pub(crate) fn opens(path: &Path) -> bool {
    !cfg!(test) && is_to_be_asked(path) && start(path)
}

/// The file that opening `path` runs, if it is one to ask about: itself, or what a shortcut opens. A
/// shortcut that came from the internet too is left to Windows, as it could open anything.
fn asked_of(path: &Path) -> Option<(PathBuf, Mark)> {
    let is = |end: &str| path.extension().is_some_and(|own| own.eq_ignore_ascii_case(end));
    let file = if is("lnk") {
        Mark::of(path).is_none().then(|| shell_open::original_of(path)).flatten()?
    } else {
        path.to_path_buf()
    };
    let end = file.extension()?;
    if !file.is_absolute() || end.eq_ignore_ascii_case("lnk") || end.eq_ignore_ascii_case("url") || !could_harm(end) {
        return None;
    }
    let mark = Mark::of(&file).filter(|mark| mark.zone == INTERNET)?;
    Some((file, mark))
}

fn is_to_be_asked(path: &Path) -> bool {
    let _com = ComStaGuard::init();
    asked_of(path).is_some_and(|(file, _)| !is_screened() && windows_would_ask(&file))
}

/// Whether files that end so are of a kind that runs.
fn could_harm(end: &OsStr) -> bool {
    let mut dotted = OsString::from(".");
    dotted.push(end);
    // SAFETY: Reads what the registry says of an extension; the string outlives the call.
    unsafe { AssocIsDangerous(&HSTRING::from(dotted)) }.as_bool()
}

/// What Windows would do with this file from where it came: ask, and neither let it go by nor refuse.
fn windows_would_ask(file: &Path) -> bool {
    let mut policy = [0u8; 4];
    // SAFETY: COM is on in this thread, and what is read into outlives the calls.
    let known = unsafe {
        let mut manager = None;
        let _ = CoInternetCreateSecurityManager(None, &raw mut manager, 0);
        manager.is_some_and(|manager| {
            let quietly = (PUAF_NOUI.0 | PUAF_ISFILE.0) as u32;
            let file = HSTRING::from(file.as_os_str());
            manager
                .ProcessUrlAction(&file, RUN_WHAT_COULD_HARM, &mut policy, std::ptr::null(), 0, quietly, 0)
                .is_ok()
        })
    };
    known && u32::from_le_bytes(policy) & 0xF == URLPOLICY_QUERY
}

/// Whether SmartScreen, or Smart App Control, looks at what comes from the internet.
fn is_screened() -> bool {
    let policy = number(w!(r"SOFTWARE\Policies\Microsoft\Windows\System"), w!("EnableSmartScreen"));
    let set = words(w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer"), w!("SmartScreenEnabled"));
    let control = number(w!(r"SYSTEM\CurrentControlSet\Control\CI\Policy"), w!("VerifiedAndReputablePolicyState"));
    screening(policy, set.as_deref(), control)
}

/// The policy goes before what is set, and nothing said means on.
fn screening(policy: Option<u32>, set: Option<&str>, control: Option<u32>) -> bool {
    let smart_screen = match policy {
        Some(on) => on != 0,
        None => !set.is_some_and(|set| set.eq_ignore_ascii_case("off")),
    };
    smart_screen || control.is_some_and(|state| state != 0)
}

fn number(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let (mut data, mut length) = (0u32, 4u32);
    // SAFETY: Reads at most the four bytes of `data`.
    let read = unsafe {
        let into = Some((&raw mut data).cast());
        RegGetValueW(HKEY_LOCAL_MACHINE, key, value, RRF_RT_REG_DWORD, None, into, Some(&raw mut length))
    };
    read.is_ok().then_some(data)
}

fn words(key: PCWSTR, value: PCWSTR) -> Option<String> {
    let mut data = [0u16; 64];
    let mut length = size_of_val(&data) as u32;
    // SAFETY: Reads at most `length` bytes into `data`, and ends them with a zero.
    let read = unsafe {
        let into = Some(data.as_mut_ptr().cast());
        RegGetValueW(HKEY_LOCAL_MACHINE, key, value, RRF_RT_REG_SZ, None, into, Some(&raw mut length))
    };
    let end = data.iter().position(|&unit| unit == 0)?;
    read.is_ok().then(|| String::from_utf16_lossy(&data[..end]))
}

/// What Windows keeps with a file of where it came from.
#[derive(Debug, PartialEq, Eq)]
struct Mark {
    zone: u32,
    /// The site it came down from, when that is told.
    host: Option<String>,
}

impl Mark {
    fn of(file: &Path) -> Option<Self> {
        let mut stream = file.as_os_str().to_os_string();
        stream.push(":Zone.Identifier");
        let mut told = Vec::new();
        std::fs::File::open(stream).ok()?.take(MARK_BYTES).read_to_end(&mut told).ok()?;
        Self::read(&String::from_utf8_lossy(&told))
    }

    fn read(told: &str) -> Option<Self> {
        let value = |name: &str| {
            let mut lines = told.lines().filter_map(|line| line.split_once('='));
            lines.find(|(own, _)| own.trim().eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
        };
        Some(Self { zone: value("ZoneId")?.parse().ok()?, host: value("HostUrl").and_then(host_of) })
    }
}

/// The site of an address. Only letters that cannot pass for others: a name in another script stays
/// as addresses write it.
fn host_of(address: &str) -> Option<String> {
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    let place = rest.split(['/', '?', '#', '\\']).next()?;
    let host = place.rsplit('@').next()?.split(':').next()?.to_ascii_lowercase();
    let plain = host.chars().all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '.'));
    let host = host.strip_prefix("www.").unwrap_or(&host);
    (plain && host.contains('.') && host.len() <= 60).then(|| host.to_string())
}

/// Starts the process that asks. `false` when there is none to start.
fn start(path: &Path) -> bool {
    let Some(finder) = crate::default_apps::finder_exe_path().filter(|_| path.to_str().is_some()) else {
        return false;
    };
    let mut args = vec![OsString::from(ARG), path.into()];
    args.extend(asked_in().map(|at| format!("{},{},{},{}", at.x, at.y, at.width, at.height).into()));
    allow_foreground_handoff();
    if crate::elevation::is_elevated() {
        return crate::elevation::spawn_as_user(&finder, &args).is_some();
    }
    std::process::Command::new(finder).args(args).spawn().is_ok()
}

/// The window of this program it was opened from, for the question to come up on the same monitor.
/// With none in front it is where the pointer is, as from the Dock.
fn asked_in() -> Option<ScreenRect> {
    let (mut owner, mut at) = (0, RECT::default());
    // SAFETY: Window queries into locals.
    unsafe {
        let front = GetForegroundWindow();
        GetWindowThreadProcessId(front, Some(&raw mut owner));
        if owner != GetCurrentProcessId() || GetWindowRect(front, &raw mut at).is_err() {
            return None;
        }
    }
    Some(ScreenRect::new(at.left, at.top, at.right - at.left, at.bottom - at.top))
}

/// The whole life of the process that asks, and opens the file on a yes.
pub(crate) fn run(args: &[OsString]) {
    let Some(path) = args.get(1).map(PathBuf::from) else {
        return;
    };
    crate::dpi::enable_per_monitor_v2();
    // Opened again while it is being asked about: the question is there already.
    let only = SingleInstanceGuard::acquire_named(&name_of_question(&path));
    if matches!(only, Err(PortError::AlreadyRunning)) {
        return;
    }
    let _com = ComStaGuard::init();
    let Some((file, mark)) = asked_of(&path) else {
        // It has changed since: Windows asks what it has to.
        shell_open::run_verb(&path, PCWSTR::null());
        return;
    };
    let appearance = take_appearance();
    let os_dark = windows_apps_use_dark_theme();
    let theme = DockTheme::from_mode(appearance.glass_mode(os_dark)).with_appearance(appearance, os_dark);
    let near = args.get(2).and_then(|told| rect_of(told.to_str()?));
    let monitor = crate::dpi::monitor_metrics_near(near);

    let dcomp = DCompContext::new();
    let capture = dcomp.as_ref().map(start_menu_capture);
    let question = question_about(&file, &mark);
    let capture = capture.as_ref().and_then(wait_for_menu_capture);
    let backdrop = GlassBackdropContext {
        dcomp_ctx: dcomp.as_ref(),
        capture_source: capture.as_ref(),
        dock_material: true,
        ..Default::default()
    };
    let opening: Rc<Cell<Option<JoinHandle<()>>>> = Rc::default();
    let opens = {
        let (opening, path) = (Rc::clone(&opening), path.clone());
        Box::new(move || {
            let deed = move || {
                let _com = ComStaGuard::init();
                shell_open::open_asked(&path);
            };
            opening.set(std::thread::Builder::new().name("mako-open".into()).spawn(deed).ok());
        })
    };
    let answer = ask_about_download(question, opens, monitor.screen_rect, &theme, monitor.dpi_scale, backdrop);
    if answer.is_none() {
        // It could not be asked here, so Windows does.
        shell_open::run_verb(&path, PCWSTR::null());
    }
    if let Some(opening) = opening.take() {
        let _ = opening.join();
    }
}

/// The name of the lock that keeps a file from being asked about twice at once.
fn name_of_question(path: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().to_lowercase().hash(&mut hasher);
    format!("Local\\MakoOpenFromInternet_{:016x}", hasher.finish())
}

fn question_about(file: &Path, mark: &Mark) -> DownloadQuestion {
    let t = finder_strings();
    let entry = entry_of(file);
    let name = short_name(&plain(&entry.name));
    let offset = local_utc_offset_secs();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64);
    let when =
        format_macos_date_within(entry.created_unix_secs, offset, unix_secs_to_local_datetime(now, offset));
    let origin = match &mark.host {
        Some(host) => fill(t.from_web_where, &[host, &when]),
        None => fill(t.from_web_when, &[&when]),
    };
    let fact = |name: &str, value: &str| format!("{name}: {value}");
    let folder = file.parent().map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default();
    let mut details = vec![
        fact(t.kind, &entry.kind_label),
        fact(t.size, &format_bytes_compact(entry.size_bytes)),
        fact(t.preview_where, &plain(&folder)),
    ];
    let maker = maker_of(file).map(|maker| plain(&maker));
    let unknown = maker.is_none();
    let (title, text) = match maker {
        Some(maker) => {
            let signed = fill(t.from_web_maker, &[&maker]);
            (fill(t.from_web_title, &[&name]), format!("{origin} {signed}"))
        }
        None => {
            details.insert(0, origin);
            (fill(t.from_web_unknown_title, &[&name]), t.from_web_unknown_text.to_string())
        }
    };
    let open = if unknown { t.from_web_open_anyway } else { t.open };
    DownloadQuestion { title, text, details, cancel: t.cancel.into(), open: open.into(), unknown }
}

/// `text` without what only turns or hides what is read: a name may be written to seem to end in
/// another extension.
fn plain(text: &str) -> String {
    let hides = |letter: char| {
        letter.is_control()
            || matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let seen: String = text.chars().filter(|&letter| !hides(letter)).collect();
    seen.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Who signed the file, as their certificate has it, if Windows trusts the signature and does not
/// know the certificate for one taken back.
fn maker_of(file: &Path) -> Option<String> {
    let maker = signature_of(file, WTD_REVOKE_NONE).ok()?;
    (signature_of(file, WTD_REVOKE_WHOLECHAIN) != Err(CERT_E_REVOKED.0)).then_some(maker).filter(|name| !name.is_empty())
}

/// Checks the signature of a file by what is on this computer. Returns the signer's name, or what is
/// wrong with it.
fn signature_of(file: &Path, revocation: WINTRUST_DATA_REVOCATION_CHECKS) -> Result<String, i32> {
    let name = HSTRING::from(file.as_os_str());
    let mut about = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(name.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: revocation,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &raw mut about },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut check = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: Every structure outlives the calls, and the signer is read before the state it is part
    // of is closed.
    unsafe {
        let wrong = WinVerifyTrust(HWND::default(), &raw mut check, (&raw mut data).cast());
        let signer = if wrong == 0 { signer_in(&data) } else { None };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND::default(), &raw mut check, (&raw mut data).cast());
        if wrong == 0 { Ok(signer.unwrap_or_default()) } else { Err(wrong) }
    }
}

/// The name on the certificate that signed what was just checked.
///
/// # Safety
/// `data` is that of a check whose state is still open.
unsafe fn signer_in(data: &WINTRUST_DATA) -> Option<String> {
    // SAFETY: Windows' own structures, which last as long as the state; each is looked at only if it
    // is there.
    unsafe {
        let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0).as_ref()?;
        let certificate = signer.pasCertChain.as_ref().filter(|_| signer.csCertChain > 0)?;
        let mut name = [0u16; 256];
        let length =
            CertGetNameStringW(certificate.pCert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut name));
        Some(String::from_utf16_lossy(&name[..(length as usize).saturating_sub(1)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_tells_the_zone_and_the_site() {
        let read = |told: &str| Mark::read(told);
        let whole = "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://a.com/\r\nHostUrl=https://dl.example.com/x/y.exe\r\n";
        assert_eq!(read(whole), Some(Mark { zone: 3, host: Some("dl.example.com".into()) }));
        assert_eq!(read("[ZoneTransfer]\nZoneId=3\nHostUrl=about:internet"), Some(Mark { zone: 3, host: None }));
        assert_eq!(read("[ZoneTransfer]\r\nZoneId=4"), Some(Mark { zone: 4, host: None }));
        assert_eq!(read("[ZoneTransfer]"), None);
        assert_eq!(read("ZoneId=tres"), None);
    }

    #[test]
    fn the_site_is_the_one_it_came_from_and_no_look_alike() {
        let host = |address| host_of(address);
        assert_eq!(host("https://www.Example.com:8443/a?b").as_deref(), Some("example.com"));
        assert_eq!(host("https://example.com@evil.net/a").as_deref(), Some("evil.net"));
        assert_eq!(host("https://evil.net\\example.com/a").as_deref(), Some("evil.net"));
        assert_eq!(host("https://xn--pypal-4ve.com/").as_deref(), Some("xn--pypal-4ve.com"));
        for none in ["https://p\u{430}ypal.com/", "file:///C:/a.exe", "https://localhost/a", "https:///", ""] {
            assert_eq!(host(none), None, "{none}");
        }
        assert_eq!(host(&format!("https://{}.com/", "a".repeat(80))), None);
    }

    #[test]
    fn it_is_left_to_windows_where_anything_watches() {
        assert!(!screening(None, Some("Off"), None));
        assert!(!screening(None, Some("off"), Some(0)));
        assert!(!screening(Some(0), Some("Warn"), None));
        for (policy, set, control) in [
            (None, None, None),
            (None, Some("Warn"), None),
            (None, Some("RequireAdmin"), None),
            (Some(1), Some("Off"), None),
            (None, Some("Off"), Some(1)),
            (None, Some("Off"), Some(2)),
        ] {
            assert!(screening(policy, set, control), "{policy:?} {set:?} {control:?}");
        }
    }

    #[test]
    fn a_name_cannot_hide_how_it_ends() {
        assert_eq!(plain("fatura\u{202e}fdp.exe"), "faturafdp.exe");
        assert_eq!(plain("fatura.pdf                      .exe"), "fatura.pdf .exe");
        assert_eq!(plain("foto\u{200b}\u{2066}.jpg\n.scr"), "foto.jpg.scr");
        let long = short_name(&plain(&format!("fatura{}.pdf.exe", "_".repeat(90))));
        assert!(long.ends_with(".pdf.exe"), "{long}");
    }

    /// Files of this test's own: one that could run and one that could not, from the internet and not.
    #[test]
    fn only_what_could_run_and_came_from_the_internet_is_asked_about() {
        let folder = std::env::temp_dir().join(format!("mako-from-internet-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = |name: &str, zone: Option<u32>| {
            let path = folder.join(name);
            std::fs::write(&path, b"rem\r\n").unwrap();
            if let Some(zone) = zone {
                let mark = format!("[ZoneTransfer]\r\nZoneId={zone}\r\n");
                std::fs::write(format!("{}:Zone.Identifier", path.display()), mark).unwrap();
            }
            path
        };
        let asked = |path: &Path| asked_of(path).map(|(file, _)| file);
        let marked = file("a.bat", Some(3));
        assert_eq!(asked(&marked), Some(marked.clone()));
        for (name, zone) in [
            ("b.bat", None),
            ("c.bat", Some(0)),
            ("d.bat", Some(4)),
            ("e.txt", Some(3)),
            ("f.png", Some(3)),
            ("g.url", Some(3)),
            ("h.lnk", Some(3)),
            ("sem_fim", Some(3)),
        ] {
            assert_eq!(asked(&file(name, zone)), None, "{name}");
        }
        let _com = ComStaGuard::init();
        assert!(windows_would_ask(&marked));
        assert!(!windows_would_ask(&folder.join("b.bat")));

        // A shortcut is what it opens; one from the internet itself is left to Windows.
        let link = folder.join("i.lnk");
        shell_open::make_shortcut(&marked, &link).unwrap();
        // A shortcut gives its target's long name, and the temporary folder may be written short.
        let real = |path: PathBuf| std::fs::canonicalize(path).unwrap();
        assert_eq!(asked(&link).map(real), Some(real(marked)));
        std::fs::write(format!("{}:Zone.Identifier", link.display()), "ZoneId=3").unwrap();
        assert_eq!(asked(&link), None);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn who_made_a_file_is_told_only_by_a_signature_that_holds() {
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert_eq!(maker_of(&windows.join("explorer.exe")).as_deref(), Some("Microsoft Windows"));
        assert_eq!(maker_of(&std::env::current_exe().unwrap()), None);
    }

    #[test]
    fn one_question_for_each_file_however_its_path_is_written() {
        let name = |path: &str| name_of_question(Path::new(path));
        assert_eq!(name(r"C:\A\Setup.exe"), name(r"c:\a\setup.EXE"));
        assert_ne!(name(r"C:\A\Setup.exe"), name(r"C:\B\Setup.exe"));
    }
}
