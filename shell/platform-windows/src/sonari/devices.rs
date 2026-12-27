//! Which microphone and which camera the pages get: those there are on this PC, by the names Windows
//! gives them, the choices made of them, and the script that has a page get the one chosen.
//!
//! The engine has no such setting: a page that does not say which one it wants gets Windows'. So the
//! page asks through `devices.js`, which asks for the one with the name chosen. A page with a list of
//! its own is left to it, and so is every page while nothing is chosen: it is given no script then.

use std::hash::{BuildHasher, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use shell_core::SonariStrings;
use shell_core::i18n::fill;
use shell_core::sonari::settings::{PermissionKind, SonariSettings};
use windows::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture};
use windows::Win32::System::Com::StructuredStorage::{IPropertyBag, PropVariantClear};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IEnumMoniker, IErrorLog, STGM_READ};
use windows::Win32::System::Variant::{VARIANT, VariantClear};
use windows::core::{GUID, HRESULT, w};

use crate::app_window::AppWakeHandle;
use crate::system_status::PKEY_DEVICE_FRIENDLY_NAME;
use crate::system_tray::ScopedComGuard;

const SCRIPT: &str = include_str!("devices.js");

/// The kinds of device a page asks for that there may be several of.
pub(super) const KINDS: [PermissionKind; 2] = [PermissionKind::Camera, PermissionKind::Microphone];

/// The microphones and the cameras there are, by their names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Devices {
    pub microphones: Vec<String>,
    pub cameras: Vec<String>,
}

impl Devices {
    fn of(&self, kind: PermissionKind) -> &[String] {
        if kind == PermissionKind::Camera { &self.cameras } else { &self.microphones }
    }
}

/// The names to choose from, Windows' own first, and which of them is had. The one chosen is there
/// while it is unplugged too, and said to be. `there` is none until they were looked for.
pub(super) fn choices(kind: PermissionKind, there: Option<&Devices>, set: &SonariSettings, t: &SonariStrings) -> (Vec<String>, usize) {
    let had = set.device(kind).unwrap_or_default();
    let names = there.map_or(&[][..], |there| there.of(kind));
    let mut all: Vec<String> = std::iter::once(t.device_usual.to_string()).chain(names.iter().cloned()).collect();
    if had.is_empty() {
        return (all, 0);
    }
    let at = names.iter().position(|name| name == had).unwrap_or_else(|| {
        all.push(if there.is_some() { fill(t.device_away, &[&had]) } else { had.to_string() });
        all.len() - 2
    });
    (all, at + 1)
}

/// The one of `kind` that is had, for a line where `fits` tells what does: that it is unplugged is
/// said whatever its name takes.
pub(super) fn shown(kind: PermissionKind, there: Option<&Devices>, set: &SonariSettings, t: &SonariStrings, fits: &mut dyn FnMut(&str) -> bool) -> String {
    let had = set.device(kind).unwrap_or_default();
    if had.is_empty() {
        return t.device_usual.to_string();
    }
    if there.is_none_or(|there| there.of(kind).iter().any(|name| name == had)) {
        return had.to_string();
    }
    let whole = fill(t.device_away, &[&had]);
    if fits(&whole) {
        return whole;
    }
    let mut name = had.to_string();
    while name.pop().is_some() {
        let cut = fill(t.device_away, &[&format!("{}\u{2026}", name.trim_end())]);
        if fits(&cut) {
            return cut;
        }
    }
    whole
}

/// What is kept of choice `index` of [`choices`]; none when it is the one had already.
pub(super) fn picked(kind: PermissionKind, there: Option<&Devices>, set: &SonariSettings, index: usize) -> Option<String> {
    let names = there.map_or(&[][..], |there| there.of(kind));
    let name = index.checked_sub(1).map_or(Some(String::new()), |n| names.get(n).cloned())?;
    (Some(name.as_str()) != set.device(kind)).then_some(name)
}

/// What the pages are given for the devices chosen; none while none is. `live`, what the ones that
/// are open get, whatever they had.
pub(super) fn script(set: &SonariSettings, live: bool) -> Option<String> {
    let of = |kind| set.device(kind).unwrap_or_default();
    let (audio, video) = (of(PermissionKind::Microphone), of(PermissionKind::Camera));
    if !live && audio.is_empty() && video.is_empty() {
        return None;
    }
    let chosen = serde_json::json!({ "audio": audio, "video": video });
    Some(format!("(\n{}\n)(\"{}\", {chosen}, {live});", SCRIPT.trim_end(), secret()))
}

/// What no page can know, another one each time Sonari starts.
fn secret() -> &'static str {
    static SECRET: OnceLock<String> = OnceLock::new();
    SECRET.get_or_init(|| {
        let some = || std::collections::hash_map::RandomState::new().build_hasher().finish();
        format!("{:016x}{:016x}", some(), some())
    })
}

/// Where those found are left for the window.
#[derive(Clone, Default)]
pub(super) struct Found(Arc<Mutex<Option<Devices>>>);

impl Found {
    /// Looks for them, away from the window, which is woken once they are here. Nothing is turned on
    /// by it: only their names are read.
    pub(super) fn look(&self, wake: AppWakeHandle) {
        let found = self.0.clone();
        let _ = std::thread::Builder::new().name("sonari-devices".into()).spawn(move || {
            let _com = ScopedComGuard::init();
            let there = Devices { microphones: once(microphones()), cameras: once(cameras()) };
            if let Ok(mut found) = found.lock() {
                *found = Some(there);
                drop(found);
                wake.wake();
            }
        });
    }

    pub(super) fn take(&self) -> Option<Devices> {
        self.0.lock().ok()?.take()
    }
}

/// Each name once: two of a kind are told apart by nothing a page is told either.
fn once(names: Vec<String>) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for name in names {
        let name = name.trim();
        if !name.is_empty() && !all.iter().any(|old| old == name) {
            all.push(name.to_string());
        }
    }
    all
}

fn microphones() -> Vec<String> {
    let read = || -> windows::core::Result<Vec<String>> {
        // SAFETY: COM is on for this thread, and what is made here is let go here.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            let those = all.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            let name = |n| -> windows::core::Result<String> {
                let mut value = those.Item(n)?.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_DEVICE_FRIENDLY_NAME)?;
                let name = value.to_string();
                let _ = PropVariantClear(&mut value);
                Ok(name)
            };
            Ok((0..those.GetCount()?).filter_map(|n| name(n).ok()).collect())
        }
    };
    read().unwrap_or_default()
}

/// DirectShow's list of what there is of a category. Declared here: it is all that is used of it.
#[windows::core::interface("29840822-5B84-11D0-BD3B-00A0C911CE86")]
unsafe trait ICreateDevEnum: windows::core::IUnknown {
    fn create_class_enumerator(&self, category: *const GUID, all: *mut Option<IEnumMoniker>, flags: u32) -> HRESULT;
}

const SYSTEM_DEVICES: GUID = GUID::from_u128(0x62BE5D10_60EB_11D0_BD3B_00A0C911CE86);
const CAMERAS: GUID = GUID::from_u128(0x860BB310_5D01_11D0_BD3B_00A0C911CE86);

/// The cameras, and what passes for one, as a program that makes a picture of its own does: that is
/// in no other list of Windows'.
fn cameras() -> Vec<String> {
    let mut names = Vec::new();
    // SAFETY: COM is on for this thread, every pointer is to a local that outlives its call, and what
    // is made here is let go here.
    unsafe {
        let Ok(devices) = CoCreateInstance::<_, ICreateDevEnum>(&SYSTEM_DEVICES, None, CLSCTX_INPROC_SERVER) else {
            return names;
        };
        let mut all = None;
        // It answers with none, and no error, when there is not one.
        let _ = devices.create_class_enumerator(&CAMERAS, &mut all, 0);
        let Some(all) = all else {
            return names;
        };
        let mut next = [None];
        while all.Next(&mut next, None).is_ok() {
            let Some(one) = next[0].take() else {
                break;
            };
            let Ok(bag) = one.BindToStorage::<_, _, IPropertyBag>(None, None) else {
                continue;
            };
            let mut value = VARIANT::default();
            if bag.Read(w!("FriendlyName"), &mut value, None::<&IErrorLog>).is_ok() {
                names.push(value.to_string());
            }
            let _ = VariantClear(&mut value);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::Language;
    use shell_core::i18n::sonari_strings_in;

    const MIC: PermissionKind = PermissionKind::Microphone;

    fn there() -> Devices {
        Devices { microphones: vec!["Mic (A)".into(), "Mic (B)".into()], cameras: Vec::new() }
    }

    #[test]
    fn the_one_chosen_is_the_one_shown_and_stays_while_it_is_unplugged() {
        let t = sonari_strings_in(Language::EnUs);
        let mut set = SonariSettings::default();
        assert_eq!(choices(MIC, Some(&there()), &set, t), (vec!["Windows default".into(), "Mic (A)".into(), "Mic (B)".into()], 0));
        let second = picked(MIC, Some(&there()), &set, 2).unwrap();
        set.set_device(MIC, second);
        assert_eq!(set.device(MIC), Some("Mic (B)"));
        assert_eq!(choices(MIC, Some(&there()), &set, t).1, 2);
        assert_eq!(picked(MIC, Some(&there()), &set, 2), None, "it is had already");
        // Not looked for yet, it is only named; looked for and gone, it says so.
        assert_eq!(choices(MIC, None, &set, t), (vec!["Windows default".into(), "Mic (B)".into()], 1));
        let gone = Devices::default();
        assert_eq!(choices(MIC, Some(&gone), &set, t), (vec!["Windows default".into(), "Mic (B) (not connected)".into()], 1));
        assert_eq!(picked(MIC, Some(&gone), &set, 1), None);
        assert_eq!(picked(MIC, Some(&gone), &set, 0), Some(String::new()));
        // The camera is another matter, and nothing else has devices.
        assert_eq!(set.device(PermissionKind::Camera), Some(""));
        assert_eq!(set.device(PermissionKind::Location), None);
    }

    #[test]
    fn one_that_is_unplugged_is_said_to_be_however_long_its_name() {
        let t = sonari_strings_in(Language::EnUs);
        let mut set = SonariSettings::default();
        let mut in_30 = |words: &str| words.chars().count() <= 30;
        assert_eq!(shown(MIC, Some(&there()), &set, t, &mut in_30), "Windows default");
        set.set_device(MIC, "Mic (B)".into());
        assert_eq!(shown(MIC, None, &set, t, &mut in_30), "Mic (B)");
        assert_eq!(shown(MIC, Some(&there()), &set, t, &mut in_30), "Mic (B)");
        assert_eq!(shown(MIC, Some(&Devices::default()), &set, t, &mut in_30), "Mic (B) (not connected)");
        set.set_device(MIC, "A microphone with a very long name".into());
        assert_eq!(shown(MIC, Some(&there()), &set, t, &mut in_30), "A microphone\u{2026} (not connected)");
        assert!(shown(MIC, Some(&there()), &set, t, &mut |_| false).ends_with("(not connected)"));
    }

    #[test]
    fn a_page_is_given_a_script_only_once_something_is_chosen() {
        let mut set = SonariSettings::default();
        assert_eq!(script(&set, false), None);
        // An open page may have had one, which is to be told that nothing is.
        assert!(script(&set, true).unwrap().ends_with(r#"{"audio":"","video":""}, true);"#));
        set.set_device(PermissionKind::Camera, r#"A "camera""#.into());
        let said = script(&set, false).unwrap();
        assert!(said.ends_with(r#"{"audio":"","video":"A \"camera\""}, false);"#), "{said}");
        assert_eq!(secret().len(), 32);
    }

    #[test]
    fn a_name_is_listed_once_and_an_empty_one_never() {
        assert_eq!(once(vec!["A".into(), " ".into(), "B ".into(), "A".into()]), ["A", "B"]);
    }

    /// The names of what is on this PC, looked for without turning anything on.
    #[test]
    #[ignore = "looks at this PC"]
    fn devices_on_this_pc() {
        let _com = ScopedComGuard::init();
        println!("{} microphones, {} cameras", once(microphones()).len(), once(cameras()).len());
    }
}
