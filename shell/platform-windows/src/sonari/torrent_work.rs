//! What the window does for torrents: a link or a file of one opens its sheet (`torrent_sheet.rs`),
//! a yes there puts it in the list with the other files, and from then on it is one of them
//! (`download_work.rs`). What brings it is told so in `web_torrents.rs`.
//!
//! Nothing starts by itself: whatever a page does, the most it gets is the sheet.

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use shell_core::IconBitmap;
use shell_core::sonari::downloads::Download;
use shell_core::sonari::links::file_named;
use shell_core::sonari::settings::site_key;
use shell_core::sonari::torrents::{Found, Layout, Magnet, Now, Rules, Source, Torrent, is_magnet, is_torrent_file, numbered};
use shell_ports::FileIconPort;
use shell_ui::{AnchorPlacement, GlassMenuIcon};

use super::dialog::{Answer, Ask, AskKind, Part, Sheet};
use super::downloads_view;
use super::extensions_ui::Pick;
use super::glide::Scrolls;
use super::menus::{Action, Builder};
use super::torrent_sheet::{Contents, ICON, NewTorrent, Stage, folder_name, line_h, row_at, usual_name};
use super::web::TorrentNews;
use super::{SonariApp, Surface, in_parts, now_secs};
use crate::app_window::{MakoAppWindow, WinModifiers, vk};

/// How long after a no the torrents of the same tab's page are refused with nothing asked: one that
/// opens them in a loop would never let go of the person. Shorter than it takes to go from the sheet
/// to another link and click it.
const NO_LASTS: Duration = Duration::from_millis(800);
/// The same while nobody clicks in the page again: it asks by itself.
const LONE_NO_LASTS: Duration = Duration::from_secs(30);

/// What the window keeps for torrents besides their sheets and their lines.
#[derive(Default)]
pub(super) struct Torrents {
    /// Links and files opened here, to be asked about once the turn is over, and whether the person
    /// typed or dropped them in this very window.
    due: Vec<(String, bool)>,
    /// Looked at with nothing on the screen, for one who wants no question.
    quiet: Vec<NewTorrent>,
    /// The page each torrent's own file comes from, with the tab that asks and its site.
    files: HashMap<u64, (u64, Option<String>)>,
    /// The tab whose page was told no last.
    refused: Option<(u64, Instant)>,
    /// What this window's settings last had torrents go by.
    ruled: Option<Rules>,
}

/// Who opened a torrent.
#[derive(Clone, Debug, PartialEq, Eq)]
enum By {
    /// The person, in Sonari itself.
    Person,
    /// Another program, a favorite, a link of Sonari's own.
    Program,
    /// The page of a site; whether by the person's click.
    Site { site: String, clicked: bool },
}

/// The path of the torrent's file at address `url`, when it is one of this PC's.
pub(super) fn on_disk(url: &str) -> Option<String> {
    file_named(url).filter(|path| is_torrent_file(path))
}

/// The bytes a second of a setting in KB, none of them being no limit.
fn limit(kilobytes: u32) -> Option<u32> {
    (kilobytes > 0).then(|| kilobytes.saturating_mul(1000))
}

/// The name for `layout` in `folder` that nothing there has, nor one of the files that are coming.
fn free_name(folder: &str, layout: &Layout, coming: impl Fn(&Path) -> bool) -> String {
    let at = |name: &str| Path::new(folder).join(name);
    let taken = |name: &str| at(name).exists() || in_parts::unfinished(&at(name)).exists() || coming(&at(name));
    let next = |n: u32| if layout.single { numbered(&layout.top, n) } else { format!("{} ({n})", layout.top) };
    if !taken(&layout.top) {
        return layout.top.clone();
    }
    (1..10_000).map(next).find(|name| !taken(name)).unwrap_or_else(|| layout.top.clone())
}

impl SonariApp {
    // ----- What opens one -----

    /// Whether `url` is a torrent's, which no tab shows: it is asked about as the turn ends.
    pub(super) fn takes_torrent(&mut self, url: &str) -> bool {
        let is = is_magnet(url) || on_disk(url).is_some();
        if is {
            self.torrents.due.push((url.to_string(), false));
            self.web.wakes().wake();
        }
        is
    }

    /// Of `urls`, let go over the window, those of pages: the torrents are asked about.
    pub(super) fn keep_pages(&mut self, window: &MakoAppWindow, urls: Vec<String>) -> Vec<String> {
        let pages: Vec<String> = urls.into_iter().filter(|url| !self.takes_torrent(url)).collect();
        if !self.torrents.due.is_empty() {
            self.torrents_by_hand();
            window.focus_and_restore();
        }
        pages
    }

    /// A torrent's file of this PC was opened as if it were a page.
    pub(super) fn torrent_file_opened(&mut self, window: &mut MakoAppWindow, path: String) {
        if let Some(tab) = self.tabs.active_id() {
            self.ask_torrent(window, tab, Source::File(path), By::Program, false);
        }
    }

    /// What was just opened was typed or dropped here by the person.
    pub(super) fn torrents_by_hand(&mut self) {
        for (_, own) in &mut self.torrents.due {
            *own = true;
        }
    }

    /// The end of a turn of the window.
    pub(super) fn torrents_go_on(&mut self, window: &mut MakoAppWindow) {
        let set = self.settings();
        let rules = Rules { down: limit(set.torrents_down), up: limit(set.torrents_up), share: set.torrents_share };
        if self.torrents.ruled != Some(rules) {
            self.torrents.ruled = Some(rules);
            self.web.rule_torrents(rules);
        }
        if !rules.share {
            let shared: Vec<u64> = self.library.downloads.items.iter().filter(|d| d.is_shared()).map(|d| d.id).collect();
            for id in shared {
                self.stop_sharing(window, id);
            }
        }
        if self.torrents.due.is_empty() {
            return;
        }
        let Some(tab) = self.tabs.active_id() else {
            return;
        };
        for (url, own) in std::mem::take(&mut self.torrents.due) {
            let source = on_disk(&url).map_or(Source::Magnet(url), Source::File);
            self.ask_torrent(window, tab, source, if own { By::Person } else { By::Program }, false);
        }
    }

    /// The page of tab `tab` opened the magnet link `uri`, by the person's click or not as far as the
    /// engine can tell.
    pub(super) fn magnet_opened(&mut self, window: &mut MakoAppWindow, tab: u64, uri: String, site: &str, clicked: bool) {
        let clicked = clicked && self.web.is_touched(tab);
        let site = site_key(site).unwrap_or_else(|| site.to_string());
        self.ask_torrent(window, tab, Source::Magnet(uri), By::Site { site, clicked }, false);
    }

    /// File `request`, about to come to page `page`, is a torrent's: it is only read, and what is in
    /// it is asked about over tab `over`. With no `site` the person asked for it.
    pub(super) fn torrent_file_comes(&mut self, request: u64, page: u64, over: u64, site: Option<String>) {
        self.torrents.files.insert(page, (over, site));
        self.web.bring_torrent_file(request);
    }

    /// Whether the page of tab `tab` was just told no, or is asking already.
    pub(super) fn holds_torrents(&self, tab: u64) -> bool {
        let refused = self.torrents.refused.is_some_and(|(whose, at)| {
            let lasts = if self.web.is_touched_since(tab, at) { NO_LASTS } else { LONE_NO_LASTS };
            whose == tab && at.elapsed() < lasts
        });
        let asks = |sheet: &Sheet| sheet.ask.tab == tab && matches!(&sheet.ask.kind, AskKind::Torrent(new) if new.site.is_some());
        refused || self.sheets.iter().any(asks)
    }

    /// Asks about the torrent of `source`, over tab `tab`; `passing` when its file is not the person's.
    fn ask_torrent(&mut self, window: &mut MakoAppWindow, tab: u64, source: Source, by: By, passing: bool) {
        let (site, clicked) = match &by {
            By::Site { site, clicked } => (Some(site.clone()), *clicked),
            By::Person | By::Program => (None, true),
        };
        if site.is_some() && self.holds_torrents(tab) {
            return;
        }
        if self.sheets.iter().any(|sheet| matches!(&sheet.ask.kind, AskKind::Torrent(new) if new.source == source)) {
            return;
        }
        let magnet = match &source {
            Source::Magnet(link) => Some(Magnet::parse(link)),
            Source::File(_) | Source::Known { .. } => None,
        };
        if let Some(Ok(magnet)) = &magnet
            && clicked
            && self.goes_on_with(window, &magnet.hash)
        {
            return;
        }
        let tells = !self.settings().torrents_told;
        let mut new = NewTorrent::new(source, site, tells, self.web.is_proxied(), self.usual_folder());
        match magnet {
            Some(Err(why)) => new.stage = Stage::Failed(why),
            // To ask what is in it is to be seen already by those who have it.
            Some(Ok(_)) if tells || !clicked => {}
            _ => self.look_at(&mut new, passing),
        }
        let quiet = by == By::Person && !tells && !self.settings().torrents_ask && new.look.is_some();
        if quiet {
            self.say(self.strings().torrent_looking);
            self.torrents.quiet.push(new);
        } else {
            self.show_torrent(window, tab, new);
        }
    }

    fn show_torrent(&mut self, window: &mut MakoAppWindow, tab: u64, new: NewTorrent) {
        self.overview = false;
        self.downloads_open = false;
        let origin = new.site.clone().unwrap_or_default();
        self.ask(window, Ask { request: 0, tab, url: String::new(), origin, kind: AskKind::Torrent(Box::new(new)), message: String::new() });
    }

    fn look_at(&self, new: &mut NewTorrent, passing: bool) {
        new.look = Some(Rc::new(self.web.look_at_torrent(new.source.clone(), passing)));
        (new.stage, new.since) = (Stage::Looking { slow: false }, Instant::now());
        new.spoke = new.turns(new.since).filter(|_| !self.reduced_motion());
    }

    /// Where files go when nobody says.
    fn usual_folder(&self) -> String {
        let set = self.settings().download_folder.clone();
        if !set.is_empty() {
            return set;
        }
        let known = crate::stack_fs::default_downloads_folder().map(|folder| folder.to_string_lossy().into_owned());
        known.or_else(|| std::env::var("USERPROFILE").ok().map(|home| format!(r"{home}\Downloads"))).unwrap_or_default()
    }

    /// Whether torrent `hash` is in the list, coming or able to go on: it does, and the list is
    /// shown. There are never two of one.
    fn goes_on_with(&mut self, window: &mut MakoAppWindow, hash: &str) -> bool {
        let Some(item) = self.library.downloads.of_torrent(hash).filter(|d| d.is_active() || d.is_shared() || d.can_go_on()).cloned() else {
            return false;
        };
        if item.can_go_on() {
            self.download_part(window, item.id, downloads_view::Part::Resume);
        }
        if !self.downloads_open && self.surface() != Surface::Downloads {
            self.toggle_downloads(window);
        }
        true
    }

    // ----- What is heard of them -----

    pub(super) fn torrent_news(&mut self, window: &mut MakoAppWindow, news: TorrentNews) {
        match news {
            TorrentNews::Found { look, found } => self.torrent_found(window, look, *found),
            TorrentNews::NotFound { look, why } => self.torrent_is(window, look, Stage::Failed(why)),
            TorrentNews::Slow { look } => self.torrent_is(window, look, Stage::Looking { slow: true }),
            TorrentNews::Is { key, now } => self.torrent_goes(window, key, &now),
            TorrentNews::Shared { key, on } => {
                if let Some(&id) = self.download_keys.get(&key) {
                    let kept = self.prefs.settings.downloads_kept;
                    self.library.downloads.share(id, on, kept);
                }
            }
            TorrentNews::File { page, path } => {
                self.close_empty(window, page);
                let Some((over, site)) = self.torrents.files.remove(&page) else {
                    if let Some(path) = path {
                        let _ = std::fs::remove_file(path);
                    }
                    return;
                };
                let Some(tab) = Some(over).filter(|&tab| self.tabs.get(tab).is_some()).or_else(|| self.tabs.active_id()) else {
                    return;
                };
                let by = site.map_or(By::Person, |site| By::Site { site, clicked: false });
                match path {
                    Some(path) => self.ask_torrent(window, tab, Source::File(path), by, true),
                    None => self.say(self.strings().download_failed),
                }
            }
        }
    }

    /// The torrent that `look` asks about, on its sheet.
    fn asked_by(&mut self, look: u64) -> Option<(usize, &mut NewTorrent)> {
        self.sheets.iter_mut().enumerate().find_map(|(n, sheet)| match &mut sheet.ask.kind {
            AskKind::Torrent(new) if new.look.as_ref().is_some_and(|own| own.is(look)) => Some((n, &mut **new)),
            _ => None,
        })
    }

    /// What `look` asked about is at `stage` now. One with no sheet gets it: there is something to say.
    fn torrent_is(&mut self, window: &mut MakoAppWindow, look: u64, stage: Stage) {
        if let Some((n, new)) = self.asked_by(look) {
            (new.stage, new.spoke) = (stage, None);
            self.sheets[n].asks_anew(Instant::now());
        } else if let Some(mut new) = self.quiet_one(look) {
            (new.stage, new.spoke) = (stage, None);
            if let Some(tab) = self.tabs.active_id() {
                self.show_torrent(window, tab, new);
            }
        }
        self.list_dirty = true;
        self.mark_chrome();
    }

    fn quiet_one(&mut self, look: u64) -> Option<NewTorrent> {
        let at = self.torrents.quiet.iter().position(|new| new.look.as_ref().is_some_and(|own| own.is(look)))?;
        Some(self.torrents.quiet.remove(at))
    }

    fn torrent_found(&mut self, window: &mut MakoAppWindow, look: u64, found: Found) {
        // One that is in the list already goes on there, unless only its site opened it.
        let mine = self.asked_by(look).is_none_or(|(_, new)| new.site.is_none());
        if mine && self.goes_on_with(window, &found.hash) {
            self.quiet_one(look);
            if let Some((n, _)) = self.asked_by(look) {
                self.sheets.remove(n);
            }
            self.list_dirty = true;
            return;
        }
        let icon = Rc::new(self.torrent_icon(&found.layout, (ICON * self.scale).round() as u32));
        let contents = Contents::new(found);
        if let Some(mut new) = self.quiet_one(look) {
            new.room = in_parts::room(Path::new(&new.folder));
            (new.stage, new.icon, new.spoke) = (Stage::Ready(contents), Some(icon), None);
            if !new.is_off() && !self.settings().downloads_ask {
                return self.start_torrent(window, &new);
            }
            if let Some(tab) = self.tabs.active_id() {
                self.show_torrent(window, tab, new);
            }
            return;
        }
        if let Some((n, new)) = self.asked_by(look) {
            new.room = in_parts::room(Path::new(&new.folder));
            (new.stage, new.icon, new.spoke) = (Stage::Ready(contents), Some(icon), None);
            self.sheets[n].asks_anew(Instant::now());
        }
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// Has the icon of any folder read, for the torrents that will be one.
    pub(super) fn ask_folder_icon(&mut self) {
        if self.library.downloads.items.iter().any(downloads_view::is_folder) {
            self.file_icons.ask([super::opener::FOLDER.to_string()], (52.0 * self.scale).round() as u32);
        }
    }

    /// The icon of what a torrent puts on the disk.
    fn torrent_icon(&mut self, layout: &Layout, side: u32) -> IconBitmap {
        if !layout.single {
            return crate::icons::extract_path_icon_bitmap(Path::new(&layout.top), true, side);
        }
        self.type_icons.get_extension_icon(downloads_view::extension(&layout.top), side).unwrap_or_else(|| IconBitmap::new(1, 1, vec![0]))
    }

    /// Torrent `key` got further, or waits.
    fn torrent_goes(&mut self, window: &MakoAppWindow, key: u64, is: &Now) {
        let now = self.clock.elapsed().as_secs_f64();
        let Some(&id) = self.download_keys.get(&key) else {
            return;
        };
        if let Some(item) = self.library.downloads.get_mut(id) {
            item.sample_torrent(is, now);
        }
        self.download_went(window, id);
    }

    // ----- The sheet -----

    /// The torrent of the sheet on screen.
    pub(super) fn torrent_in_front(&self) -> Option<(usize, &NewTorrent)> {
        let n = self.front_sheet()?;
        match &self.sheets[n].ask.kind {
            AskKind::Torrent(new) => Some((n, new)),
            _ => None,
        }
    }

    fn front_torrent(&mut self) -> Option<&mut NewTorrent> {
        let n = self.front_sheet()?;
        match &mut self.sheets[n].ask.kind {
            AskKind::Torrent(new) => Some(new),
            _ => None,
        }
    }

    /// Whether something turns on the sheet on screen, which it does only until nobody answers.
    pub(super) fn torrent_turns(&self) -> bool {
        !self.reduced_motion() && self.torrent_in_front().is_some_and(|(_, new)| new.turns(Instant::now()).is_some())
    }

    pub(super) fn step_torrent(&mut self, now: Instant) {
        let still = self.reduced_motion();
        let Some(new) = self.front_torrent() else {
            return;
        };
        let spoke = new.turns(now).filter(|_| !still);
        if spoke != new.spoke {
            new.spoke = spoke;
            self.list_dirty = true;
        }
    }

    /// Sheet `sheet`, which was at `n`, was answered.
    pub(super) fn torrent_answered(&mut self, window: &mut MakoAppWindow, n: usize, mut sheet: Sheet, answer: &Answer) {
        let AskKind::Torrent(new) = &mut sheet.ask.kind else {
            return;
        };
        if *answer != Answer::Allow {
            if new.site.is_some() {
                self.torrents.refused = Some((sheet.ask.tab, Instant::now()));
            }
            return;
        }
        if std::mem::take(&mut new.tells) {
            self.prefs.settings.torrents_told = true;
            self.settings_changed(window);
        }
        match &new.stage {
            Stage::Ready(contents) => {
                let hash = contents.found.hash.clone();
                if !self.goes_on_with(window, &hash) {
                    self.start_torrent(window, new);
                }
            }
            Stage::Waits => {
                let hash = match &new.source {
                    Source::Magnet(link) => Magnet::parse(link).map(|magnet| magnet.hash).unwrap_or_default(),
                    Source::File(_) | Source::Known { .. } => String::new(),
                };
                if self.goes_on_with(window, &hash) {
                    return;
                }
                self.look_at(new, false);
                sheet.asks_anew(Instant::now());
                self.sheets.insert(n.min(self.sheets.len()), sheet);
            }
            Stage::Looking { .. } | Stage::Failed(_) => {}
        }
    }

    /// The person said yes: it comes, and is in the list with the other files.
    fn start_torrent(&mut self, window: &mut MakoAppWindow, new: &NewTorrent) {
        let Some(contents) = new.contents() else {
            return;
        };
        let found = &contents.found;
        let items = &self.library.downloads.items;
        let coming = |path: &Path| items.iter().any(|d| (d.is_active() || d.kept) && Path::new(&d.path.to_lowercase()) == Path::new(&path.to_string_lossy().to_lowercase()));
        let name = free_name(&new.folder, &found.layout, coming);
        let chosen = contents.numbers();
        let source = Source::Known { hash: found.hash.clone(), link: found.link.clone() };
        let key = self.web.bring_torrent(&found.hash, source, &new.folder, &name, chosen.clone());
        let path = Path::new(&new.folder).join(&name).to_string_lossy().into_owned();
        let id = self.library.downloads.start(&found.link, &path, Some(contents.size()), now_secs());
        let private = self.private;
        if let Some(item) = self.library.downloads.get_mut(id) {
            item.torrent = Some(Torrent { hash: found.hash.clone(), chosen, folder: !found.layout.single, ..Torrent::default() });
            item.kept = !private;
        }
        self.download_keys.insert(key, id);
        self.file_changed(window, id);
    }

    /// `part` of a torrent's sheet was used, by the keyboard or not.
    pub(super) fn use_torrent_part(&mut self, n: usize, part: Part, keys: bool) {
        self.list_dirty = true;
        let Some(sheet) = self.sheets.get_mut(n) else {
            return;
        };
        let AskKind::Torrent(new) = &mut sheet.ask.kind else {
            return;
        };
        sheet.focus = (keys || part == Part::Folder).then_some(part);
        match part {
            Part::Files => {
                new.open = !new.open;
                new.scroll = 0.0;
            }
            Part::File(row) => {
                if let Stage::Ready(contents) = &mut new.stage {
                    contents.toggle(row);
                }
            }
            Part::Folder => {
                let (usual, folder) = (new.usual.clone(), new.folder.clone());
                let t = self.strings();
                let here = folder == usual;
                let mut menu = Builder::default();
                menu.item_with(&usual_name(&usual, t), GlassMenuIcon::None, None, Action::TorrentFolder(0), here, true);
                if !here {
                    menu.item_with(&folder_name(&folder), GlassMenuIcon::None, None, Action::TorrentFolder(1), true, true);
                }
                menu.separator().item(t.form_other, GlassMenuIcon::None, None, Action::TorrentFolder(2));
                if let Some(rect) = self.sheet_rect(Part::Folder) {
                    self.pending_menu = Some(menu.pending(super::prefs_press::over(rect, usize::from(!here), false, self.scale), AnchorPlacement::Over));
                }
            }
            _ => {}
        }
        self.mark_chrome();
    }

    /// Row `n` of the menu of where a torrent goes.
    pub(super) fn pick_torrent_folder(&mut self, n: usize) {
        match n {
            0 => {
                if let Some(usual) = self.front_torrent().map(|new| new.usual.clone()) {
                    self.torrent_folder_chosen(&usual);
                }
            }
            1 => {}
            _ => self.pending_pick = Some(Pick::TorrentFolder),
        }
    }

    pub(super) fn torrent_folder_chosen(&mut self, folder: &str) {
        let room = in_parts::room(Path::new(folder));
        if let Some(new) = self.front_torrent() {
            (new.folder, new.room) = (folder.to_string(), room);
        }
        self.list_dirty = true;
        self.mark_chrome();
    }

    /// The files of the sheet on screen: how far down they are, and how far they go.
    pub(super) fn torrent_scroll(&self) -> Option<(f32, f32)> {
        let (_, new) = self.torrent_in_front()?;
        let (_, most) = self.sheet_geom.as_ref()?.list?;
        Some((new.scroll.clamp(0.0, most), most))
    }

    pub(super) fn torrent_scroll_to(&mut self, to: f32) {
        // What comes under a pointer that turned the wheel is lit.
        let (page, s) = (self.layout.page, self.scale);
        let view = self.sheet_geom.as_ref().and_then(|geom| geom.list).map(|(view, _)| view);
        let row = self.glide.over.zip(view).filter(|((x, y), view)| view.contains(x - page.x, y - page.y)).map(|((_, y), view)| row_at(y - page.y - view.y + to, s));
        let Some(n) = self.front_sheet() else {
            return;
        };
        let sheet = &mut self.sheets[n];
        if let AskKind::Torrent(new) = &mut sheet.ask.kind {
            new.scroll = to;
            let rows = new.contents().map_or(0, Contents::rows);
            if let Some(row) = row {
                sheet.hover = (row < rows).then_some(Part::File(row));
            }
        }
        self.list_dirty = true;
    }

    /// The wheel over a torrent's sheet. True when it was over it.
    pub(super) fn torrent_wheel(&mut self, x: f32, y: f32, by: f32) -> bool {
        let page = self.layout.page;
        let over = self.torrent_in_front().is_some() && self.sheet_geom.as_ref().is_some_and(|geom| geom.panel.contains(x - page.x, y - page.y));
        if over {
            self.glide_by(Scrolls::TorrentFiles, by);
        }
        over
    }

    /// A key on a torrent's sheet, for its list. True when it was the list's.
    pub(super) fn torrent_key(&mut self, n: usize, key: u16, mods: WinModifiers) -> bool {
        let focus = self.sheets[n].focus;
        let AskKind::Torrent(new) = &self.sheets[n].ask.kind else {
            return false;
        };
        if mods.ctrl || mods.alt {
            return false;
        }
        let rows = new.contents().map_or(0, Contents::rows);
        match (focus, key) {
            (Some(Part::Files), vk::RIGHT) if !new.open => self.use_torrent_part(n, Part::Files, true),
            (Some(Part::Files), vk::LEFT) if new.open => self.use_torrent_part(n, Part::Files, true),
            (Some(Part::Files), vk::DOWN) if new.open => self.stand_on(n, 0),
            (Some(Part::Files), vk::LEFT | vk::RIGHT | vk::UP | vk::DOWN) => {}
            (Some(Part::File(row)), key) => {
                let page = self.sheet_geom.as_ref().and_then(|geom| geom.list).map_or(1, |(view, _)| (view.height / line_h(self.scale)) as usize).max(1);
                let last = rows.saturating_sub(1);
                match key {
                    vk::UP if row == 0 => self.sheets[n].focus = Some(Part::Files),
                    vk::UP => self.stand_on(n, row - 1),
                    vk::DOWN => self.stand_on(n, (row + 1).min(last)),
                    vk::PAGE_UP => self.stand_on(n, row.saturating_sub(page)),
                    vk::PAGE_DOWN => self.stand_on(n, (row + page).min(last)),
                    vk::HOME => self.stand_on(n, 0),
                    vk::END => self.stand_on(n, last),
                    vk::LEFT | vk::RIGHT => {}
                    _ => return false,
                }
            }
            _ => return false,
        }
        self.list_dirty = true;
        true
    }

    /// The keyboard is on row `row` of the list, which is brought into sight.
    fn stand_on(&mut self, n: usize, row: usize) {
        self.sheets[n].focus = Some(Part::File(row));
        self.show_row(row);
    }

    /// Brings row `row` of the list into sight.
    pub(super) fn show_row(&mut self, row: usize) {
        let Some(((view, _), (now, _))) = self.sheet_geom.as_ref().and_then(|geom| geom.list).zip(self.torrent_scroll()) else {
            return;
        };
        let line = line_h(self.scale);
        let (top, pad) = (line * row as f32, (4.0 * self.scale).round());
        let to = if top < now { top } else { now.max(top + line + pad * 2.0 - view.height) };
        if to != now {
            self.glide_to(Scrolls::TorrentFiles, to);
        }
    }

    // ----- Its line of the list -----

    /// Goes on with a torrent of another day, or one that stopped.
    pub(super) fn torrent_goes_on(&mut self, window: &MakoAppWindow, item: &Download) {
        let Some(torrent) = &item.torrent else {
            return;
        };
        let key = self.web.torrent_goes_on(&torrent.hash, &item.path);
        self.download_keys.insert(key, item.id);
        self.library.downloads.ask_again(item.id);
        self.file_changed(window, item.id);
    }

    /// Brings a torrent again from its start, in its own line.
    pub(super) fn torrent_again(&mut self, window: &MakoAppWindow, item: &Download) {
        let path = Path::new(&item.path);
        let Some((torrent, (folder, name))) = item.torrent.as_ref().zip(path.parent().zip(path.file_name())) else {
            return;
        };
        let source = Source::Known { hash: torrent.hash.clone(), link: item.url.clone() };
        let key = self.web.bring_torrent(&torrent.hash, source, &folder.to_string_lossy(), &name.to_string_lossy(), torrent.chosen.clone());
        self.download_keys.insert(key, item.id);
        self.library.downloads.ask_again(item.id);
        self.library.downloads.keep(item.id, !self.private);
        self.file_changed(window, item.id);
    }

    /// Others get file `id` from this PC no more.
    pub(super) fn stop_sharing(&mut self, window: &MakoAppWindow, id: u64) {
        let Some(item) = self.library.downloads.get(id).filter(|d| d.is_shared()).cloned() else {
            return;
        };
        if let Some(key) = self.engine_key(id) {
            self.download_keys.remove(&key);
            self.web.cancel_download(key);
        }
        self.library.downloads.share(id, false, self.prefs.settings.downloads_kept);
        self.changed_or_gone(window, item);
    }

    /// How much there is on the disk of a file that did not come to its end.
    pub(super) fn left_of(item: &Download) -> Option<u64> {
        match &item.torrent {
            Some(torrent) => super::web::torrent_left(&torrent.hash),
            None => in_parts::kept(&item.path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_is_taken_is_numbered() {
        let folder = std::env::temp_dir().join(format!("sonari-torrent-names-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("Fotos 2.0")).unwrap();
        std::fs::write(folder.join("a.tar.sonaripart"), "x").unwrap();
        std::fs::write(folder.join("b.iso"), "x").unwrap();
        let place = folder.to_string_lossy().into_owned();
        let name = |top: &str, single| free_name(&place, &Layout { top: top.into(), single, files: Vec::new() }, |path| path.ends_with("coming"));
        assert_eq!(name("Fotos 2.0", false), "Fotos 2.0 (1)", "a folder has no extension");
        assert_eq!((name("a.tar", true).as_str(), name("b.iso", true).as_str(), name("c.iso", true).as_str()), ("a (1).tar", "b (1).iso", "c.iso"));
        assert_eq!(name("coming", false), "coming (1)", "one that has nothing on the disk yet");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_torrents_file_is_told_from_a_page() {
        assert_eq!(on_disk("file:///C:/D/meu%20filme.torrent").as_deref(), Some(r"C:\D\meu filme.torrent"));
        for page in ["file:///C:/D/a.html", "https://a.com/b.torrent", "magnet:?xt=urn:btih:1"] {
            assert_eq!(on_disk(page), None, "{page}");
        }
        assert_eq!((limit(0), limit(500), limit(u32::MAX)), (None, Some(500_000), Some(u32::MAX)));
    }
}
