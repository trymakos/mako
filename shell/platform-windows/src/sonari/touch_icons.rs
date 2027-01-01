//! Sites' large icons, the ones they make for the home screen of a phone: Safari has them for the
//! tiles of its Start Page, where the small one of a tab would be lost. A page that is there is asked
//! for its own, when its site may be on the Start Page. For one that is on it already and has none
//! kept, the site's first page is read for it, as Safari does, without cookies and as a phone would:
//! once in a month, and never from a private window. No other site is told of anything.

use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use mako_ui::geom::RectF;
use shell_core::IconBitmap;
use shell_core::sonari::autofill::origin_of;
use shell_core::sonari::settings::site_key;

use super::{Damage, SonariApp, Surface, image};
use crate::app_window::AppWakeHandle;

/// Which one a page has, asked of it: the largest of those for a phone, one of its own large ones, or
/// where such a one is by custom.
pub(super) const SCRIPT: &str = include_str!("touch_icon.js");

/// The side they are kept at: a tile's, in a display at twice its size.
const SIDE: u32 = 144;
/// The largest file taken.
const MOST_BYTES: usize = 2 * 1024 * 1024;
/// How many visits make a site one that may be among the Suggestions.
const OFTEN: u32 = 3;
/// After so many days one is asked for again: sites change theirs.
const KEPT_DAYS: u64 = 30;

/// The smallest one kept: a tile's side.
const LEAST: u32 = 72;
/// The longest first page read for one.
const MOST_PAGE: usize = 6 * 1024 * 1024;
/// How many sites are asked at a time.
const AT_ONCE: usize = 6;
/// The side the small one is kept at, a tab's in a display at twice its size, and the least of it.
const SMALL: u32 = 32;
const LEAST_SMALL: u32 = 16;
/// Where a site's large icon is by custom, asked for even when its first page does not come, in
/// Safari's order.
const BY_CUSTOM: [&str; 2] = ["/apple-touch-icon-precomposed.png", "/apple-touch-icon.png"];
/// Sites name the large one to a phone, and many to nobody else.
const PHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.0 Mobile/15E148 Safari/604.1";

/// Whether `icon` fills a tile of `side` without being drawn larger than it is. One made for a phone
/// may be, a little: a display at twice its size has more points in a tile than it.
pub(super) fn fills(icon: &IconBitmap, side: f32) -> bool {
    let own = icon.width.min(icon.height);
    own as f32 >= side.floor() || own >= 120
}

/// `icon` in the middle of `rect`, as large as it is, where it is no less than half of that.
pub(super) fn in_the_middle(icon: &IconBitmap, rect: RectF) -> Option<(&IconBitmap, RectF)> {
    let own = icon.width.max(icon.height).max(1) as f32;
    if own * 2.0 < rect.height {
        return None;
    }
    let side = own.min(rect.height);
    let of = |points: u32| (points as f32 * side / own).round();
    let (w, h) = (of(icon.width), of(icon.height));
    Some((icon, RectF::new((rect.center_x() - w * 0.5).round(), (rect.center_y() - h * 0.5).round(), w, h)))
}

/// What a site's large icon is kept under, beside its small one.
pub(super) fn key(site: &str) -> String {
    format!("{site}+touch")
}

/// That a site has none is kept under this, for it not to be asked again and again.
fn none_key(site: &str) -> String {
    format!("{site}+none")
}

/// Whether `site` is one that Safari has the letter of, though it has a large icon for who asks as a
/// phone: Google's, in each country.
fn has_its_letter(site: &str) -> bool {
    site.starts_with("google.")
}

/// The colour that the letter of `site` has in Safari, for those of its first Favorites that have one:
/// it is there before the site answered, and when it does not.
pub(super) fn letter_colour(site: &str) -> Option<u32> {
    match site {
        "bing.com" => Some(0xFF_2390F6),
        "linkedin.com" => Some(0xFF_0A66C2),
        _ => has_its_letter(site).then_some(0xFF_4385F4),
    }
}

/// What a site gave: its large icon, and the small one, which its letter has the colour of.
#[derive(Default)]
struct Icons {
    large: Option<IconBitmap>,
    small: Option<IconBitmap>,
}

/// What came, and the site it is of.
type Came = (String, Icons);

/// Sites to be asked, with where their first page is, and how many threads are at it.
#[derive(Default)]
struct Queue {
    waiting: VecDeque<(String, String)>,
    at_it: usize,
}

/// Those on their way, by the site they are of.
pub(super) struct TouchIcons {
    asked: HashSet<String>,
    came: (Sender<Came>, Receiver<Came>),
    queue: Arc<Mutex<Queue>>,
    wake: AppWakeHandle,
}

impl TouchIcons {
    pub(super) fn new(wake: AppWakeHandle) -> Self {
        Self { asked: HashSet::new(), came: channel(), queue: Arc::default(), wake }
    }

    /// Has `site` asked for its icon, at its first page's address.
    fn ask(&mut self, site: String, origin: String) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.waiting.push_back((site, origin));
        if queue.at_it >= AT_ONCE {
            return;
        }
        let (all, tell, wake) = (Arc::clone(&self.queue), self.came.0.clone(), self.wake);
        let asks = std::thread::Builder::new().name("sonari-site-icons".into()).spawn(move || {
            loop {
                let next = {
                    let mut queue = all.lock().unwrap_or_else(PoisonError::into_inner);
                    let next = queue.waiting.pop_front();
                    if next.is_none() {
                        queue.at_it -= 1;
                    }
                    next
                };
                let Some((site, origin)) = next else {
                    return;
                };
                if let Some(found) = fetched(&origin) {
                    let _ = tell.send((site, found));
                    wake.wake();
                }
            }
        });
        if asks.is_ok() {
            queue.at_it += 1;
        }
    }

    /// The window is another one now.
    pub(super) fn wakes(&mut self, wake: AppWakeHandle) {
        self.wake = wake;
    }
}

/// The icons of the site whose first page is at `origin`, those that it has. `None` when that could
/// not be known: it did not answer, or refused its page and has none by custom.
fn fetched(origin: &str) -> Option<Icons> {
    let (at, page) = super::signin::get_page(&format!("{origin}/"), PHONE, MOST_PAGE)?;
    let refused = page.is_none();
    let page = page.unwrap_or_default();
    let html = String::from_utf8_lossy(&page);
    let base = base_in(&html).and_then(|href| address_of(&at, &href)).unwrap_or(at);
    let file = |url: &str| super::signin::get(url, PHONE, MOST_BYTES);
    let named = |href: Option<String>| href.and_then(|href| address_of(&base, &href)).and_then(|url| file(&url));
    let large = (!site_key(origin).is_some_and(|site| has_its_letter(&site)))
        .then(|| named(icon_in(&html)).and_then(|bytes| usable(&bytes)).or_else(|| BY_CUSTOM.iter().find_map(|path| usable(&file(&format!("{origin}{path}"))?))))
        .flatten();
    let small = named(small_in(&html)).and_then(|bytes| usable_small(&bytes)).or_else(|| usable_small(&file(&format!("{origin}/favicon.ico"))?));
    (!refused || large.is_some() || small.is_some()).then_some(Icons { large, small })
}

/// The icon in a file, when it is one for a tile.
fn usable(bytes: &[u8]) -> Option<IconBitmap> {
    image::decode_away(bytes, SIDE).filter(|icon| icon.width == icon.height && icon.width >= LEAST)
}

/// The same for a tab, or a line of a list.
fn usable_small(bytes: &[u8]) -> Option<IconBitmap> {
    image::decode_away(&largest_in(bytes), SMALL).filter(|icon| icon.width.min(icon.height) >= LEAST_SMALL)
}

/// An `.ico` with nothing but the largest of its pictures, for the first one is often the smallest;
/// any other file as it is.
fn largest_in(bytes: &[u8]) -> Cow<'_, [u8]> {
    let number = |at: usize| bytes.get(at..at + 4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]) as usize);
    let alone = || {
        let count = bytes.strip_prefix(&[0, 0, 1, 0])?.get(..2).map(|two| usize::from(u16::from_le_bytes([two[0], two[1]])))?;
        // A side of 256 is written as none.
        let side = |entry: usize| bytes.get(6 + entry * 16).map(|&side| if side == 0 { 256 } else { u32::from(side) });
        let entry = 6 + 16 * (0..count).filter(|&entry| side(entry).is_some()).max_by_key(|&entry| side(entry))?;
        let (long, from) = (number(entry + 8)?, number(entry + 12)?);
        let picture = bytes.get(from..from.checked_add(long)?)?;
        let mut one = vec![0, 0, 1, 0, 1, 0];
        one.extend_from_slice(bytes.get(entry..entry + 12)?);
        one.extend_from_slice(&22u32.to_le_bytes());
        one.extend_from_slice(picture);
        Some(one)
    };
    alone().map_or(Cow::Borrowed(bytes), Cow::Owned)
}

/// The tags called `name` in a page's `html`, each with what is in it.
fn tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    // Letters only change their case: every place in one is that in the other.
    let lower = html.to_ascii_lowercase();
    let opens = format!("<{name}");
    let (mut found, mut from) = (Vec::new(), 0);
    while let Some(at) = lower[from..].find(&opens) {
        let start = from + at + opens.len();
        let end = lower[start..].find('>').map_or(html.len(), |end| start + end);
        from = end;
        if html[start..end].starts_with(|c: char| c.is_ascii_whitespace() || c == '/') {
            found.push(&html[start..end]);
        }
    }
    found
}

/// What the addresses in a page's `html` start from, when it says so.
fn base_in(html: &str) -> Option<String> {
    tags(html, "base").into_iter().find_map(|tag| attribute(tag, "href")).map(|href| href.replace("&amp;", "&"))
}

/// The address of the small icon that a page's `html` names: the least one that is large enough for a
/// tab, else one whose size it does not say, else its largest.
fn small_in(html: &str) -> Option<String> {
    let mut best: Option<((u32, u32), String)> = None;
    for tag in tags(html, "link") {
        let (Some(rel), Some(href)) = (attribute(tag, "rel"), attribute(tag, "href")) else {
            continue;
        };
        if !rel.split_ascii_whitespace().any(|one| one.eq_ignore_ascii_case("icon")) || is_drawn(href) {
            continue;
        }
        let good = match largest_size(tag) {
            0 => (1, 0),
            side if side >= SMALL => (2, u32::MAX - side),
            side => (0, side),
        };
        if best.as_ref().is_none_or(|(most, _)| good > *most) {
            best = Some((good, href.replace("&amp;", "&")));
        }
    }
    best.map(|(_, href)| href)
}

/// The largest side that a tag's `sizes` names, or none.
fn largest_size(tag: &str) -> u32 {
    let sizes = attribute(tag, "sizes").unwrap_or_default();
    sizes.split_ascii_whitespace().filter_map(|size| size.split(['x', 'X']).next()?.parse().ok()).max().unwrap_or(0)
}

/// Whether what is at `href` is a drawing, which Windows does not read.
fn is_drawn(href: &str) -> bool {
    href.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase().ends_with(".svg")
}

/// The address of the large icon that a page's `html` names: the largest for a phone's home screen,
/// else a large one of its own (`touch_icon.js` asks the same of a page that is there).
fn icon_in(html: &str) -> Option<String> {
    let mut best: Option<((bool, u32), String)> = None;
    for tag in tags(html, "link") {
        let (Some(rel), Some(href)) = (attribute(tag, "rel"), attribute(tag, "href")) else {
            continue;
        };
        let rel = rel.to_ascii_lowercase();
        let phones = rel.split_ascii_whitespace().any(|one| matches!(one, "apple-touch-icon" | "apple-touch-icon-precomposed"));
        let side = largest_size(tag);
        let own = side >= 96 && rel.split_ascii_whitespace().any(|one| one == "icon");
        if (phones || own) && !is_drawn(href) && best.as_ref().is_none_or(|(most, _)| (phones, side) > *most) {
            best = Some(((phones, side), href.replace("&amp;", "&")));
        }
    }
    best.map(|(_, href)| href)
}

/// What the tag's inside `tag` has for `name`.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        let long = rest.find(|c: char| c == '=' || c.is_ascii_whitespace()).unwrap_or(rest.len());
        if long == 0 {
            return None;
        }
        let (this, after) = rest.split_at(long);
        let after = after.trim_start();
        let Some(value) = after.strip_prefix('=').map(str::trim_start) else {
            rest = after;
            continue;
        };
        let (value, left) = match value.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            Some(quote) => value[1..].split_once(quote).unwrap_or((&value[1..], "")),
            None => value.split_at(value.find(|c: char| c.is_ascii_whitespace()).unwrap_or(value.len())),
        };
        if this.eq_ignore_ascii_case(name) {
            return Some(value.trim());
        }
        rest = left;
    }
}

/// Where `href` in the page at `page` leads; only as safely as the page itself came.
fn address_of(page: &str, href: &str) -> Option<String> {
    let (scheme, rest) = page.split_once("://")?;
    if let Some(rest) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    match href.split_once(':') {
        Some((of, _)) if !of.contains(['/', '?', '#']) => (of.eq_ignore_ascii_case("https") || of == scheme).then(|| href.to_string()),
        _ if href.is_empty() => None,
        _ => {
            let rest = rest.split(['?', '#']).next()?;
            let (host, folders) = rest.split_once('/').unwrap_or((rest, ""));
            let (path, asked) = href.split_at(href.find(['?', '#']).unwrap_or(href.len()));
            // From the page's folder, or from the site's first one.
            let mut way: Vec<&str> = if path.starts_with('/') { Vec::new() } else { folders.split('/').collect() };
            way.pop();
            for step in path.strip_prefix('/').unwrap_or(path).split('/') {
                match step {
                    "." => {}
                    ".." => {
                        way.pop();
                    }
                    _ => way.push(step),
                }
            }
            Some(format!("{scheme}://{host}/{}{asked}", way.join("/")))
        }
    }
}

impl SonariApp {
    /// Page `id` is there: its site's large icon is looked for, when it may be shown and is not kept.
    pub(super) fn seek_touch_icon(&mut self, id: u64) {
        if self.private || self.is_app() {
            return;
        }
        let Some(url) = self.tabs.get(id).map(|tab| tab.url.clone()).filter(|url| url.starts_with("https://")) else {
            return;
        };
        let Some(site) = site_key(&url).filter(|site| !self.touch_icons.asked.contains(site)) else {
            return;
        };
        if self.favicons.kept_for(&key(&site), KEPT_DAYS) || has_its_letter(&site) || !self.may_be_on_start(&site) {
            return;
        }
        self.touch_icons.asked.insert(site.clone());
        self.web.get_touch_icon(id, site);
    }

    /// Whether a page of `site` is a favorite, is kept to be read, or was visited often.
    fn may_be_on_start(&self, site: &str) -> bool {
        let is = |url: &str| url.contains(site) && site_key(url).as_deref() == Some(site);
        self.library.reading_list.iter().any(|page| is(&page.url))
            || self.library.favorites.iter().any(|item| is(&item.url) || item.pages().iter().any(|page| is(&page.url)))
            || self.library.history.iter().any(|visit| visit.count >= OFTEN && is(&visit.url))
    }

    /// The file of `site`'s came: it is read on a thread of its own.
    pub(super) fn touch_icon_came(&mut self, site: String, bytes: Vec<u8>) {
        if bytes.len() > MOST_BYTES {
            return;
        }
        let (tx, wake) = (self.touch_icons.came.0.clone(), self.touch_icons.wake);
        let _ = std::thread::Builder::new().name("sonari-touch-icon".into()).spawn(move || {
            // One smaller than a tile is no better than the tab's.
            if let Some(icon) = usable(&bytes) {
                let _ = tx.send((site, Icons { large: Some(icon), small: None }));
                wake.wake();
            }
        });
    }

    /// Takes those that were read since.
    pub(super) fn take_touch_icons(&mut self) {
        while let Ok((site, Icons { large, small })) = self.touch_icons.came.1.try_recv() {
            if large.is_none() {
                self.favicons.save(&none_key(&site), &IconBitmap { width: 1, height: 1, bgra_premul: vec![0] });
            }
            // The one a visit gave is the page's own: it stays.
            let small = small.filter(|_| !self.site_icons.contains_key(&site)).map(|icon| (site.clone(), icon));
            for (key, icon) in large.map(|icon| (key(&site), icon)).into_iter().chain(small) {
                self.favicons.save(&key, &icon);
                self.site_icons.insert(key, icon);
                self.icons_seen += 1;
            }
            self.start_due = true;
            // The card and the lines under the address field show it too.
            self.list_dirty = true;
            if self.surface() == Surface::Start {
                self.damage.mark(Damage::Full);
            }
        }
    }

    /// Reads from disk what is kept for the site of `url`: its large icon, and the small one.
    pub(super) fn seek_kept_icon(&mut self, url: &str) {
        self.seek_icon(url);
        if let Some(key) = site_key(url).filter(|site| !has_its_letter(site)).map(|site| key(&site))
            && !self.site_icons.contains_key(&key)
            && self.icons_sought.insert(key.clone())
            && let Some(icon) = self.favicons.load(&key)
        {
            self.site_icons.insert(key, icon);
            self.icons_seen += 1;
        }
    }

    /// The same for the tile of `url`, whose site is asked for a large one when there is none.
    pub(super) fn seek_start_icon(&mut self, url: &str) {
        self.seek_kept_icon(url);
        if self.private || self.is_app() {
            return;
        }
        let Some((site, origin)) = site_key(url).zip(origin_of(url)).filter(|(_, origin)| origin.starts_with("https://")) else {
            return;
        };
        if self.site_icons.contains_key(&key(&site)) || self.touch_icons.asked.contains(&site) {
            return;
        }
        self.touch_icons.asked.insert(site.clone());
        if !self.favicons.kept_for(&none_key(&site), KEPT_DAYS) {
            self.touch_icons.ask(site, origin);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    fn icon(side: u32) -> IconBitmap {
        IconBitmap { width: side, height: side, bgra_premul: vec![0xFF_2050C0; (side * side) as usize] }
    }

    /// What the sites of a new Sonari's Favorites answer, each of them once. `MAKO_ICONS_DIR` is where
    /// the pictures go.
    #[test]
    #[ignore = "asks the sites themselves"]
    fn the_first_favorites_have_their_icons() {
        use shell_core::i18n::{Language, sonari_strings_in};
        // SAFETY: Balanced by the thread's own end; the pictures are written through it.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let folder = std::env::var_os("MAKO_ICONS_DIR").map(std::path::PathBuf::from);
        for (lang, said) in [(Language::PtBr, "pt"), (Language::EnUs, "en")] {
            let t = sonari_strings_in(lang);
            let asked: Vec<_> = t.first_sites.into_iter().zip(t.first_addresses).map(|(name, url)| (name, std::thread::spawn(move || fetched(&origin_of(url)?)))).collect();
            for (name, icon) in asked {
                let icon = icon.join().expect("asked");
                println!("{said} {name}: {}", match &icon {
                    None => "no answer".to_string(),
                    Some(Icons { large: Some(icon), small }) => format!("{}x{}, small {:?}", icon.width, icon.height, small.as_ref().map(|icon| icon.width)),
                    Some(Icons { small, .. }) => {
                        let colour = small.as_ref().and_then(super::super::icon_ground::key_colour).map(|c| ((c >> 16) & 255, (c >> 8) & 255, c & 255));
                        format!("a letter on {colour:?}, small {:?}", small.as_ref().map(|icon| icon.width))
                    }
                });
                let Icons { large, small } = icon.unwrap_or_default();
                for (kind, icon) in [("large", large), ("small", small)] {
                    if let (Some(folder), Some(icon)) = (&folder, icon) {
                        let png = image::png_of(&icon).expect("a picture");
                        std::fs::write(folder.join(format!("{said}-{name}-{kind}.png")), png).expect("written");
                    }
                }
            }
        }
    }

    #[test]
    fn no_icon_is_stretched_over_a_tile() {
        assert!(fills(&icon(72), 72.0) && !fills(&icon(64), 72.0) && !fills(&icon(16), 26.0));
        assert!(fills(&icon(16), 16.0));
        assert!(fills(&icon(144), 144.0) && fills(&icon(120), 144.0), "a phone's, on a display at twice its size");
        let tile = RectF::new(10.0, 20.0, 26.0, 26.0);
        let own = icon(16);
        assert_eq!(in_the_middle(&own, tile).map(|(_, at)| at), Some(RectF::new(15.0, 25.0, 16.0, 16.0)));
        assert!(in_the_middle(&own, RectF::new(0.0, 0.0, 72.0, 72.0)).is_none(), "lost in there: the letter is for that");
        // One larger than a small tile is made smaller, in its own shape.
        let wide = IconBitmap { width: 40, height: 20, bgra_premul: vec![0; 800] };
        assert_eq!(in_the_middle(&wide, tile).map(|(_, at)| (at.width, at.height)), Some((26.0, 13.0)));
    }

    #[test]
    fn the_letters_of_the_first_favorites_have_safaris_colours() {
        use shell_core::i18n::{Language, sonari_strings_in};
        for lang in [Language::PtBr, Language::EnUs] {
            let t = sonari_strings_in(lang);
            let lettered: Vec<_> = t.first_sites.iter().zip(t.first_addresses).filter(|(_, url)| site_key(url).is_some_and(|site| letter_colour(&site).is_some())).map(|(name, _)| *name).collect();
            assert_eq!(lettered, ["Bing", "Google", "LinkedIn"]);
        }
        assert!(has_its_letter("google.com.br") && !has_its_letter("bing.com") && !has_its_letter("docs.google.com"));
        assert_eq!(letter_colour("www.example.com"), None);
    }

    #[test]
    fn a_page_names_its_large_icon_in_many_ways() {
        let named = |html: &str| icon_in(html);
        assert_eq!(named(r#"<head><link rel="apple-touch-icon" sizes="120x120" href="/a.png"><LINK HREF='/b.png?x=1&amp;y=2' REL='apple-touch-icon' SIZES='180x180'/></head>"#).as_deref(), Some("/b.png?x=1&y=2"));
        assert_eq!(named("<link href=/c.png rel=apple-touch-icon-precomposed>").as_deref(), Some("/c.png"));
        // A phone's before one of its own, and that only when it is large and no drawing.
        assert_eq!(named(r#"<link rel="icon" sizes="512x512" href="/i.png"><link rel="apple-touch-icon" href="/t.png">"#).as_deref(), Some("/t.png"));
        assert_eq!(named(r#"<link rel="shortcut icon" sizes="32x32 192x192" href="/i.png">"#).as_deref(), Some("/i.png"));
        assert_eq!(named(r#"<link rel="icon" sizes="32x32" href="/i.png"><link rel="apple-touch-icon" href="/t.svg?v=2"><link rel="stylesheet" href="/s.css">"#), None);
        // What is cut short, or no tag at all, breaks nothing.
        for html in ["", "<link", "<link >", "<link rel", "<link rel=", "<link rel=\"", "<link rel='apple-touch-icon' href=\"/\u{e9}", "\u{130}<link href=x rel=icon"] {
            let _ = named(html);
        }
    }

    #[test]
    fn an_address_leads_where_the_page_says_and_no_less_safely() {
        let to = |href: &str| address_of("https://www.pao.example", href);
        assert_eq!(to("/a/b.png").as_deref(), Some("https://www.pao.example/a/b.png"));
        assert_eq!(to("./b.png?at=1:2").as_deref(), Some("https://www.pao.example/b.png?at=1:2"));
        assert_eq!(to("//cdn.example/b.png").as_deref(), Some("https://cdn.example/b.png"));
        assert_eq!(to("https://cdn.example/b.png").as_deref(), Some("https://cdn.example/b.png"));
        assert_eq!([to("http://cdn.example/b.png"), to("data:image/png;base64,AA"), to("file:///c:/b.png"), to("")], [None, None, None, None]);
        // From the page's own folder, and up from it, but never out of the site.
        let to = |href: &str| address_of("https://www.pao.example/system/14/pt/?at=a/b", href);
        assert_eq!(to("../icons/a.png").as_deref(), Some("https://www.pao.example/system/14/icons/a.png"));
        assert_eq!(to("a.png").as_deref(), Some("https://www.pao.example/system/14/pt/a.png"));
        assert_eq!(to("../../../../../a.png?x=/../b").as_deref(), Some("https://www.pao.example/a.png?x=/../b"));
        assert_eq!(to("/a.png").as_deref(), Some("https://www.pao.example/a.png"));
    }

    #[test]
    fn a_page_names_its_small_icon_and_where_its_addresses_start() {
        let named = |html: &str| small_in(html);
        assert_eq!(named(r#"<link rel="icon" sizes="16x16" href="/16.png"><link rel="icon" sizes="96x96" href="/96.png"><link rel="icon" sizes="32x32" href="/32.png">"#).as_deref(), Some("/32.png"));
        assert_eq!(named(r#"<link rel="shortcut icon" href="/a.ico"><link rel="icon" sizes="16x16" href="/16.png">"#).as_deref(), Some("/a.ico"));
        assert_eq!(named(r#"<link rel="icon" href="/a.svg"><link rel="mask-icon" href="/m.png"><link rel="apple-touch-icon" href="/t.png">"#), None);
        assert_eq!(base_in(r#"<head><basefont size=2><base target=_top><base href="/system/14/"></head>"#).as_deref(), Some("/system/14/"));
        assert_eq!(base_in("<head></head>"), None);
    }

    #[test]
    fn the_largest_picture_of_an_icon_file_is_taken() {
        // SAFETY: For this test's thread, which ends with it.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let files = [16u32, 48, 24].map(|side| (side, image::png_of(&icon(side)).expect("a picture")));
        let mut ico = vec![0u8, 0, 1, 0, files.len() as u8, 0];
        let mut from = 6 + 16 * files.len();
        for (side, file) in &files {
            ico.extend_from_slice(&[*side as u8, *side as u8, 0, 0, 1, 0, 32, 0]);
            ico.extend_from_slice(&(file.len() as u32).to_le_bytes());
            ico.extend_from_slice(&(from as u32).to_le_bytes());
            from += file.len();
        }
        files.iter().for_each(|(_, file)| ico.extend_from_slice(file));
        assert_eq!(image::decode_bytes(&largest_in(&ico), 256).map(|icon| icon.width), Some(48));
        // One that is cut short, or none at all, is left as it is.
        for cut in [0, 3, 6, 20, 30, ico.len() - files[2].1.len() - files[1].1.len()] {
            assert_eq!(largest_in(&ico[..cut]).as_ref(), &ico[..cut]);
        }
    }

    /// A site on this machine that answers `pages`, and what it was asked for with which headers.
    fn site(pages: Vec<(&'static str, Vec<u8>)>, asks: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let origin = format!("http://{}", listener.local_addr().expect("its address"));
        let served = std::thread::spawn(move || {
            (0..asks)
                .map(|_| {
                    let (mut stream, _) = listener.accept().expect("asked");
                    let mut asked = Vec::new();
                    let mut part = [0u8; 2048];
                    while !asked.windows(4).any(|end| end == b"\r\n\r\n") {
                        let read = stream.read(&mut part).expect("read");
                        asked.extend_from_slice(&part[..read]);
                    }
                    let asked = String::from_utf8_lossy(&asked).into_owned();
                    let path = asked.split(' ').nth(1).unwrap_or_default().to_string();
                    let found = pages.iter().find(|(at, _)| *at == path);
                    let (status, body) = found.map_or(("404 Not Found", &b""[..]), |(_, body)| ("200 OK", &body[..]));
                    let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nset-cookie: a=b\r\nconnection: close\r\n\r\n", body.len());
                    stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body)).expect("answered");
                    asked
                })
                .collect()
        });
        (origin, served)
    }

    #[test]
    fn a_site_that_was_not_visited_since_gives_its_large_icon() {
        // SAFETY: For this test's thread, which ends with it.
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let picture = |side: u32| super::image::png_of(&icon(side)).expect("a picture");
        let page = br#"<html><link rel="apple-touch-icon" href="/large.png"></html>"#.to_vec();
        let (origin, served) = site(vec![("/", page.clone()), ("/large.png", picture(180)), ("/favicon.ico", picture(32))], 3);
        let came = fetched(&origin).expect("it answered");
        assert_eq!(came.large.map(|icon| (icon.width, icon.bgra_premul[0])), Some((SIDE, 0xFF_2050C0)));
        assert_eq!(came.small.map(|icon| icon.width), Some(SMALL));
        let asked = served.join().expect("served");
        assert!(asked.iter().all(|one| one.contains("iPhone") && !one.to_ascii_lowercase().contains("cookie:")), "as a phone, and nobody's");
        // Where one is by custom, when the page names none, or one too small.
        let (origin, served) = site(vec![("/", page), ("/large.png", picture(32)), ("/apple-touch-icon.png", picture(152))], 5);
        assert_eq!(fetched(&origin).expect("it answered").large.map(|icon| icon.width), Some(SIDE));
        served.join().expect("served");
        // The page may start its addresses from elsewhere.
        let based = br#"<html><base href="/v/14/pt/"><link rel="apple-touch-icon" href="../a.png"></html>"#.to_vec();
        let (origin, served) = site(vec![("/", based), ("/v/14/a.png", picture(180))], 3);
        assert!(fetched(&origin).expect("it answered").large.is_some());
        served.join().expect("served");
        // A site that refuses its page has its icon by custom all the same.
        let (origin, served) = site(vec![("/apple-touch-icon.png", picture(180))], 4);
        assert!(fetched(&origin).expect("it answered").large.is_some());
        served.join().expect("served");
        // None at all is known too, but not when nobody answered, or all is refused.
        let (origin, served) = site(vec![("/", b"<html></html>".to_vec())], 4);
        assert!(fetched(&origin).is_some_and(|came| came.large.is_none() && came.small.is_none()));
        served.join().expect("served");
        let (origin, served) = site(Vec::new(), 4);
        assert!(fetched(&origin).is_none());
        served.join().expect("served");
        assert!(fetched(&origin).is_none(), "nobody is there any more");
    }
}
