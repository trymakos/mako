//! Asks the sources: the Microsoft Store by the program Windows has for it, and pictures over the
//! internet. Everything here waits: never on the thread that draws.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use shell_core::{IconBitmap, Language, SpotlightItem, SpotlightItemKind};
use store_core::{App, AppId, Details, Local, Opens, Source, installed_here, items, one, tidy_name};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
    WICRect,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, STREAM_SEEK_SET};
use windows::core::Interface;

use super::page::{Ask, Picture};
use super::pictures::Want;
use crate::settings::default_dock_config_path;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long an answer is good for; an older one is still shown while a new one comes.
const FRESH: Duration = Duration::from_secs(6 * 3600);
const KEPT: Duration = Duration::from_secs(30 * 24 * 3600);
/// No picture of a page is larger.
const MOST: usize = 24 << 20;
const PATIENCE: Duration = Duration::from_secs(40);

/// What a question came to.
#[derive(Clone, Debug)]
pub(super) enum Answer {
    Apps(Vec<App>),
    Page(Box<(App, Details)>),
}

fn folder(name: &str) -> PathBuf {
    default_dock_config_path().with_file_name("store").join(name)
}

fn hash(what: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

fn age(file: &Path) -> Option<Duration> {
    let written = std::fs::metadata(file).and_then(|told| told.modified()).ok()?;
    Some(SystemTime::now().duration_since(written).unwrap_or_default())
}

/// Written beside its place first: half a file is never read.
fn keep(file: &Path, bytes: &[u8]) {
    let Some(parent) = file.parent() else { return };
    let half = file.with_extension(format!("{:?}.part", std::thread::current().id()).replace(['(', ')'], ""));
    if std::fs::create_dir_all(parent).and_then(|()| std::fs::write(&half, bytes)).is_ok() {
        let _ = std::fs::rename(&half, file);
    }
}

/// Lets go of what nobody looked at for a month.
pub(super) fn tidy_up() {
    for name in ["answers", "pictures"] {
        let files = std::fs::read_dir(folder(name)).into_iter().flatten().flatten();
        for file in files.filter(|file| age(&file.path()).is_some_and(|age| age > KEPT)) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

// ---- The Microsoft Store ----------------------------------------------------------------------

fn store_program() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let program = PathBuf::from(local).join("Microsoft").join("WindowsApps").join("store.exe");
    // A program of an app is a link that only opens: it has no size to look at.
    std::fs::symlink_metadata(&program).is_ok().then_some(program)
}

/// Starts the Store's program. Its answers come on the child's output, a line at a time.
pub(super) fn ask_store(args: &[&str]) -> Option<Child> {
    let mut command = Command::new(store_program()?);
    command.args(args).args(["--format", "jsonl"]);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    command.creation_flags(CREATE_NO_WINDOW).spawn().ok()
}

/// All that the Store's program answers, if it ends well and in time.
pub(super) fn store_says(args: &[&str]) -> Option<String> {
    let mut child = ask_store(args)?;
    let mut output = child.stdout.take()?;
    let reading = std::thread::spawn(move || {
        let mut text = Vec::new();
        output.read_to_end(&mut text).ok().map(|_| String::from_utf8_lossy(&text).into_owned())
    });
    let begun = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(ended)) => break ended,
            Ok(None) if begun.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let text = reading.join().ok()??;
    ended.success().then_some(text)
}

fn asked(ask: &Ask) -> Vec<String> {
    let words: Vec<&str> = match ask {
        Ask::Page(id) => vec!["show", &id.id],
        Ask::Alike(id) => vec!["similar", &id.id],
        Ask::Chart(key) => {
            let mut words = vec![if key.games { "browse-games" } else { "browse-apps" }, key.chart.asked()];
            if let Some(kind) = key.kind() {
                words.extend(["--category", kind]);
            }
            words
        }
    };
    words.into_iter().map(str::to_string).collect()
}

fn read(ask: &Ask, text: &str) -> Option<Answer> {
    match ask {
        Ask::Page(_) => one(text).map(|page| Answer::Page(Box::new(page))),
        Ask::Chart(_) | Ask::Alike(_) => Some(Answer::Apps(items(text))),
    }
}

fn answer_file(args: &[String], lang: Language) -> PathBuf {
    folder("answers").join(format!("{:016x}.jsonl", hash((args, lang.code()))))
}

/// What the Store said the last time it was asked, and whether that is still fresh.
pub(super) fn remembered(ask: &Ask, lang: Language) -> Option<(Answer, bool)> {
    let file = answer_file(&asked(ask), lang);
    let age = age(&file)?;
    Some((read(ask, &std::fs::read_to_string(file).ok()?)?, age < FRESH))
}

/// Asks the Store, and remembers what it says.
pub(super) fn fetched(ask: &Ask, lang: Language) -> Option<Answer> {
    let args = asked(ask);
    let mut words: Vec<&str> = args.iter().map(String::as_str).collect();
    words.extend(["--language", lang.code()]);
    let text = store_says(&words)?;
    let answer = read(ask, &text)?;
    keep(&answer_file(&args, lang), text.as_bytes());
    Some(answer)
}

pub(super) fn search_store(words: &str, lang: Language) -> Option<Vec<App>> {
    // What begins with a dash would be an option.
    let words = words.trim_start_matches('-');
    Some(items(&store_says(&["search", words, "--language", lang.code()])?))
}

/// This PC's packages, and with `newer` those alone that have something newer: slow to ask.
pub(super) fn store_here(newer: bool) -> Vec<Local> {
    store_says(&[if newer { "updates" } else { "installed" }]).map(|text| installed_here(&text)).unwrap_or_default()
}

/// What opens each app of this PC.
pub(super) fn opens(lang: Language) -> Vec<Opens> {
    let listed = crate::installed_apps::apps(&[], lang);
    let opens = |item: SpotlightItem| {
        let family = item.target.strip_prefix(r"shell:AppsFolder\").and_then(|id| id.split_once('!'));
        let family = family.map(|(family, _)| family.to_string());
        Opens { name: item.title, target: item.target, family }
    };
    listed.into_iter().filter(|item| item.kind == SpotlightItemKind::App).map(opens).collect()
}

// ---- Pictures ---------------------------------------------------------------------------------

/// The bytes at an address, from the disk if they came before.
fn bytes_at(url: &str) -> Option<Vec<u8>> {
    let file = folder("pictures").join(format!("{:016x}", hash(url)));
    if let Ok(bytes) = std::fs::read(&file) {
        return Some(bytes);
    }
    let (host, path) = parts(url)?;
    let bytes = crate::web::download(host, &path, MOST)?;
    keep(&file, &bytes);
    Some(bytes)
}

/// The server and the path of an `https` address.
pub(super) fn parts(url: &str) -> Option<(&str, String)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host_is_plain = !host.is_empty() && host.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-'));
    host_is_plain.then(|| (host, format!("/{}", path.split('#').next().unwrap_or_default())))
}

/// Where the pictures drawn for the store are: beside the program, or in the user's own folder.
fn ours(name: &str) -> Option<Vec<u8>> {
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("store")));
    let tests = std::env::var_os("MAKO_STORE_ART").map(PathBuf::from);
    let mut places = [tests, Some(folder("art")), beside].into_iter().flatten();
    places.find_map(|folder| ["jpg", "png"].into_iter().find_map(|kind| std::fs::read(folder.join(format!("{name}.{kind}"))).ok()))
}

/// The picture, at the size it is wanted. COM is to be started on this thread.
pub(super) fn picture(want: &Want, app: Option<&App>, details: Option<&Details>, opens: Option<&str>) -> Option<IconBitmap> {
    match want {
        Want::Logo(id, side) => logo(id, *side, app, details, opens),
        Want::Shot { of, wide, high, whole } => {
            let bytes = match of {
                Picture::Web(url) => bytes_at(url),
                Picture::Ours(name, _) => ours(name).or_else(|| bytes_at(details?.shots.first()?)),
            }?;
            let mut picture = decode(&bytes, *wide, *high, whole.then_some(NEARLY))?;
            if matches!(of, Picture::Ours(name, _) if name == STAGE) {
                shade(&mut picture);
            }
            Some(picture)
        }
    }
}

/// The picture behind the words of the free games' page.
pub(super) const STAGE: &str = "palco";

/// Darkens a picture towards its foot, for the words that lie there.
fn shade(picture: &mut IconBitmap) {
    let (wide, high) = (picture.width as usize, picture.height as f32);
    let from = high * 0.42;
    for (row, line) in picture.bgra_premul.chunks_exact_mut(wide.max(1)).enumerate() {
        let t = (row as f32 + 0.5 - from) / (high - from);
        if t <= 0.0 {
            continue;
        }
        let left = ((1.0 - 0.92 * (t * 1.35).min(1.0).powf(1.5)) * 256.0) as u32;
        for pixel in line {
            let [b, g, r, a] = pixel.to_le_bytes();
            let [b, g, r] = [b, g, r].map(|one| ((u32::from(one) * left) >> 8) as u8);
            *pixel = u32::from_le_bytes([b, g, r, a]);
        }
    }
}

/// An app's icon on Mako's square: Mako's own for it, its source's, the one it has on this PC, the
/// one people gathered for winget's apps, or its site's.
fn logo(id: &AppId, side: u32, app: Option<&App>, details: Option<&Details>, opens: Option<&str>) -> Option<IconBitmap> {
    let family = app.and_then(|app| app.families.first()).map_or("", String::as_str);
    let own = match id.source {
        Source::Winget => crate::app_icons::icon_of("", &id.id, side.max(64)),
        Source::Store => crate::app_icons::icon_of("", family, side.max(64)),
    };
    let named = || crate::app_icons::icon_of(&format!("{}.exe", tidy_name(&app?.name)), "", side.max(64));
    if let Some(own) = own.or_else(named) {
        return Some(crate::icons::downscale_area_premul(own, side));
    }
    let large = (side * 2).max(256);
    let from = |url: &str| decode(&bytes_at(url)?, large, large, Some(1.0)).filter(|icon| icon.width >= 24);
    let found = app
        .and_then(|app| app.logo.as_deref())
        .and_then(from)
        .or_else(|| {
            let file = Path::new(opens?);
            Some(crate::icons::extract_path_icon_bitmap(file, false, large)).filter(IconBitmap::is_valid)
        })
        .or_else(|| (id.source == Source::Winget).then(|| from(gathered().get(&gathered_name(&id.id))?)).flatten())
        .or_else(|| from(&site_icon(&details?.site)?))?;
    Some(crate::icons::downscale_area_premul(crate::icon_square::on_a_square(found), side))
}

/// Where the icons of winget's apps are, as the people of UniGetUI gathered them (MIT licence).
fn gathered() -> &'static HashMap<String, String> {
    const HOST: &str = "raw.githubusercontent.com";
    const PATH: &str = "/marticliment/UniGetUI/main/WebBasedData/screenshot-database-v2.json";
    static ALL: OnceLock<HashMap<String, String>> = OnceLock::new();
    ALL.get_or_init(|| {
        let file = folder("answers").join("icons.json");
        let old = || std::fs::read(&file).ok();
        let fresh = age(&file).is_some_and(|age| age < FRESH * 28);
        let bytes = if fresh { old() } else { None }.or_else(|| {
            let bytes = crate::web::download(HOST, PATH, MOST)?;
            keep(&file, &bytes);
            Some(bytes)
        });
        bytes.or_else(old).map(|bytes| read_gathered(&bytes)).unwrap_or_default()
    })
}

fn read_gathered(bytes: &[u8]) -> HashMap<String, String> {
    let Ok(mut all) = serde_json::from_slice::<serde_json::Value>(bytes) else { return HashMap::new() };
    let Some(serde_json::Value::Object(all)) = all.get_mut("icons_and_screenshots").map(serde_json::Value::take) else {
        return HashMap::new();
    };
    let icon = |one: &serde_json::Value| one["icon"].as_str().filter(|url| url.starts_with("https://")).map(str::to_string);
    all.into_iter().filter_map(|(name, one)| Some((name, icon(&one)?))).collect()
}

/// By what name that list has one of winget's apps: without its maker.
fn gathered_name(id: &str) -> String {
    let name = id.split_once('.').map_or(id, |(_, name)| name);
    name.to_lowercase().replace(['_', '.', ' ', '/', ','], "-")
}

/// The icon a site has for being put among apps.
fn site_icon(site: &str) -> Option<String> {
    let (host, path) = parts(site)?;
    let page = match crate::web::get(host, &path) {
        crate::web::Answer::Text(page) => page,
        _ => String::new(),
    };
    let found = page.split("<link").skip(1).filter_map(|rest| rest.split_once('>').map(|(tag, _)| tag)).find_map(|tag| {
        let value = |name: &str| {
            let rest = &tag[tag.find(&format!("{name}="))? + name.len() + 1..];
            let quote = rest.chars().next().filter(|ch| matches!(ch, '"' | '\''))?;
            rest[1..].split(quote).next()
        };
        value("rel")?.contains("apple-touch-icon").then(|| value("href")).flatten().map(str::to_string)
    });
    Some(match found.as_deref() {
        Some(url) if url.starts_with("https://") => url.to_string(),
        Some(url) if url.starts_with("//") => format!("https:{url}"),
        Some(url) if url.starts_with('/') => format!("https://{host}{url}"),
        Some(url) => format!("https://{host}/{url}"),
        None => format!("https://{host}/apple-touch-icon.png"),
    })
}

/// How much longer than its frame a picture may be and still fill it: a 16:9 one loses a sliver at
/// each side of a 16:10 frame.
const NEARLY: f64 = 1.12;

/// Decodes a picture to fill `wide` by `high` pixels, or to be `whole` inside them unless its shape
/// is that near theirs.
fn decode(bytes: &[u8], wide: u32, high: u32, whole: Option<f64>) -> Option<IconBitmap> {
    // SAFETY: Imaging objects made, used and let go here; the buffers are as large as is said.
    unsafe {
        let stream = CreateStreamOnHGlobal(Default::default(), true).ok()?;
        stream.Write(bytes.as_ptr().cast(), bytes.len() as u32, None).ok().ok()?;
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let frame = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?
            .GetFrame(0)
            .ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w > 16_384 || h > 16_384 {
            return None;
        }
        let mut source: IWICBitmapSource = frame.cast().ok()?;
        let by = [wide as f64 / f64::from(w), high as f64 / f64::from(h)];
        let (out_w, out_h) = if whole.is_some_and(|near| by[0].max(by[1]) / by[0].min(by[1]) > near) || by[0] == by[1] {
            let by = by[0].min(by[1]);
            (((f64::from(w) * by).round() as u32).clamp(1, wide), ((f64::from(h) * by).round() as u32).clamp(1, high))
        } else {
            let by = by[0].max(by[1]);
            let cut_w = ((wide as f64 / by).round() as u32).clamp(1, w);
            let cut_h = ((high as f64 / by).round() as u32).clamp(1, h);
            let cut = WICRect {
                X: ((w - cut_w) / 2) as i32,
                Y: ((h - cut_h) / 2) as i32,
                Width: cut_w as i32,
                Height: cut_h as i32,
            };
            let clipper = factory.CreateBitmapClipper().ok()?;
            clipper.Initialize(&source, &cut).ok()?;
            source = clipper.cast().ok()?;
            (wide, high)
        };
        // Premultiplied before it is made smaller: clear pixels lend no colour to their neighbours.
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)
            .ok()?;
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler.Initialize(&converter, out_w, out_h, WICBitmapInterpolationModeFant).ok()?;
        let mut pixels = vec![0u8; (out_w * out_h * 4) as usize];
        scaler.CopyPixels(std::ptr::null(), out_w * 4, &mut pixels).ok()?;
        let pixels = pixels.as_chunks::<4>().0.iter().map(|pixel| u32::from_le_bytes(*pixel)).collect();
        Some(IconBitmap::new(out_w, out_h, pixels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use store_core::{Chart, ChartKey};

    #[test]
    fn a_question_is_asked_in_the_stores_words() {
        assert_eq!(asked(&Ask::Page(AppId::store("9AAA"))), ["show", "9AAA"]);
        let chart = |games, of| Ask::Chart(ChartKey { chart: Chart::TopFree, games, of });
        assert_eq!(asked(&chart(false, None)), ["browse-apps", "top-free"]);
        assert_eq!(asked(&chart(true, Some(1))), ["browse-games", "top-free", "--category", "Action & adventure"]);
        assert_eq!(asked(&chart(true, Some(0))), ["browse-games", "top-free"]);
    }

    #[test]
    fn only_https_is_asked_for() {
        assert_eq!(parts("https://a.b/c?d#e"), Some(("a.b", "/c?d".into())));
        assert_eq!(parts("https://a.b"), Some(("a.b", "/".into())));
        for bad in ["http://a.b/", "file:///c", "https://", "https://user@a.b/", "https://a.b:81/"] {
            assert_eq!(parts(bad), None, "{bad}");
        }
    }

    #[test]
    fn gathered_icons_are_found_by_the_names_that_list_has() {
        assert_eq!(gathered_name("Valve.Steam"), "steam");
        assert_eq!(gathered_name("JetBrains.IntelliJIDEA.Community"), "intellijidea-community");
        let all = read_gathered(br#"{"icons_and_screenshots":{"steam":{"icon":"https://a/b","images":[]},"x":{"icon":""}}}"#);
        assert_eq!(all.len(), 1);
        assert!(read_gathered(b"nothing").is_empty());
    }
}
