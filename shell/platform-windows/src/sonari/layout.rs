//! Sonari's geometry in physical pixels, in Safari's two tab layouts.
//!
//! Separate: the toolbar (marbles, sidebar, back, forward, the Smart Search field centred,
//! share, new tab, tab overview), then the Favorites bar and the tab bar when shown.
//! Compact: the tabs sit in the toolbar itself and the tab in front is the Smart Search field.
//! Drops: under the toolbar, a glass island centred in the tab row, as the Dock in its band: the
//! tab in front a wide pill, every other drop (one tab, or a site's stack) a round drop.
//! The sidebar, when open, takes a column on the left under the toolbar.

use mako_chrome::TrafficLightsLayout;
use shell_core::sonari::drops::{Drop, drop_of};
use shell_core::sonari::settings::{TabLayout, WindowButtons};
use shell_ui::RectF;

use super::glass::{EDGE, GAP, ITEM};
use super::tab_bar::Ask;
use super::start_buttons::{Beside, StartButtons};
use shell_core::sonari::toolbar::{BarItem, Toolbar};
use super::bar_place::{self, Cell, Placed, Room};
use super::tab_compact;
use super::bar_buttons::BarPart;
use super::transitions::Slide;
use super::win_buttons;

/// Sizes in DIPs.
pub(super) const TOOLBAR_H: f32 = 52.0;
pub(super) const TAB_STRIP_H: f32 = super::tab_bar::STRIP_H;
/// Favorites under the toolbar, as in Safari 27.2: the bar, each of them, what is between two, and
/// what is left clear at each end of the bar, where the "»" goes.
pub(super) const FAVORITES_H: f32 = 24.0;
const FAVORITE_H: f32 = 20.0;
const FAVORITES_GAP: f32 = 8.0;
const FAVORITES_MARGIN: f32 = 28.0;
const FAVORITE_MOST_W: f32 = 200.0;
/// In a favorite: from its ends to what it holds, the room of its icon and the icon, from there to
/// its name, and what a folder's chevron takes.
pub(super) const FAVORITE_PAD: f32 = 5.0;
pub(super) const FAVORITE_SLOT: f32 = 18.0;
pub(super) const FAVORITE_ICON: f32 = 16.0;
pub(super) const FAVORITE_WORD: f32 = 5.0;
pub(super) const FAVORITE_FOLD: f32 = 12.0;

/// What a favorite of the bar takes besides its name.
pub(super) fn favorite_room(folder: bool) -> f32 {
    FAVORITE_PAD * 2.0 + FAVORITE_SLOT + FAVORITE_WORD + if folder { FAVORITE_FOLD } else { 0.0 }
}
/// How wide Safari's sidebar is until it is dragged.
#[cfg(test)]
pub(super) const SIDEBAR_W: f32 = 240.0;
/// The height of every glass capsule of the toolbar, and the width of the buttons in them.
const CAPSULE_H: f32 = ITEM;
#[cfg(test)]
pub(super) const ITEM_W: f32 = ITEM;
/// Drops' row, its island, the drops in it and the pill of the tab in front; the second sizes are
/// for a crowded island.
pub(super) const DROPS_STRIP_H: f32 = 54.0;
pub(super) const ISLAND_H: f32 = 44.0;
const ISLAND_PAD: f32 = 5.0;
pub(super) const DROP: f32 = 34.0;
const DROP_CROWDED: f32 = 26.0;
const DROP_GAP: f32 = 8.0;
const DROP_GAP_CROWDED: f32 = 4.0;
const PILL_W: f32 = 300.0;
const PILL_CROWDED: f32 = 190.0;
/// The room the line between pinned drops and the others takes.
const DIVIDER_W: f32 = 17.0;

/// A control of the chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Sidebar,
    /// The arrow beside it, or the group in front's own button: the Tab Groups' menu.
    TabGroups,
    /// "Add Tab Group", on the open sidebar.
    AddGroup,
    Back,
    Forward,
    Home,
    PageMenu,
    Address,
    /// The speaker in the field: the page in front makes a sound, or was silenced.
    Sound,
    /// The page in front is in another language, or was translated from it: what is done about that.
    Translate,
    Reload,
    Share,
    Downloads,
    /// An extension's button, by the engine's id for it.
    Extension(&'static str),
    /// The "»" at the toolbar's end: the extensions there is no room for.
    MoreExtensions,
    NewTab,
    Overview,
    Tab(usize),
    TabClose(usize),
    TabAudio(usize),
    /// An item of the Favorites bar, by its place in it.
    Favorite(usize),
    /// The Favorites bar's "»": what does not fit in it.
    FavoritesMore,
    /// The toolbar's Favorites button.
    Favorites,
    /// The shield before the address field: the Privacy Report of the page.
    Privacy,
    /// Drops' "+N": the drops that do not fit, in the tab overview.
    MoreTabs,
    /// The menu of an app, on its bar.
    AppMenu,
    /// A button of Safari's that was asked for.
    Bar(BarPart),
    /// In the field: the page in front wanted to open windows, and was kept from it.
    Popups,
}

/// One drop on the island: where it is, the tab it stands for (the tab in front for the pill,
/// else its first), how many tabs it holds, and its place in the drops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DropRect {
    pub rect: RectF,
    pub tab: usize,
    pub index: usize,
    pub count: usize,
    pub pill: bool,
    pub pinned: bool,
}

/// Where a drop being dragged would land: on another drop (they stack), or before drop `n`
/// (`n` = the count: at the end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropTarget {
    Onto(usize),
    Before(usize),
}

impl Hit {
    /// A button that answers a click with a menu rather than an action of its own.
    pub(super) fn opens_menu(self) -> bool {
        matches!(self, Self::Share | Self::TabGroups | Self::AddGroup | Self::AppMenu | Self::Translate | Self::MoreExtensions)
    }

    /// What it is while the address is typed in: the field has then neither the page menu's button nor
    /// Reload, but for the × of a page that is `loading`.
    pub(super) fn typed_over(self, loading: bool) -> Self {
        match self {
            Self::PageMenu => Self::Address,
            Self::Reload if !loading => Self::Address,
            hit => hit,
        }
    }
}

/// Drops: from the middle of the × at the pill's end to the speaker's, before it.
pub(super) const PILL_NEXT: f32 = 22.0;

#[derive(Clone, Debug)]
pub(super) struct LayoutInput<'a> {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub mode: TabLayout,
    pub tabs: usize,
    pub pinned: usize,
    /// The tab in front (Compact makes it the address field).
    pub active: usize,
    /// Each favorite's label width in pixels, when the Favorites bar shows.
    pub favorites: Option<&'a [f32]>,
    pub sidebar: bool,
    /// How wide it is once open, in DIPs.
    pub sidebar_width: f32,
    /// A page shows something full screen: no chrome at all.
    pub full_screen: bool,
    /// A tab's × is at its end, not at its start.
    pub close_right: bool,
    /// The Downloads button shows (the list has files).
    pub downloads: bool,
    /// The extensions with a button. In the toolbar they stand where it has them.
    pub extensions: &'a [&'static str],
    /// How much wider the shield is with the number of trackers beside it, in pixels.
    pub trackers: f32,
    /// What the toolbar has, in its order.
    pub bar: Toolbar,
    /// The buttons go from where they were to where they are: how far they are, 0 to 1.
    pub glide: Option<(&'a Placed, f32)>,
    /// Whose the window's own buttons are, and so at which end of the toolbar.
    pub buttons: WindowButtons,
    /// How far open the sliding parts are while they move; None when they are where they go.
    pub slide: Option<Slide>,
    /// The tabs as drops (Drops only; empty otherwise).
    pub drops: &'a [Drop],
}

#[derive(Clone, Debug)]
pub(super) struct Layout {
    pub width: f32,
    pub scale: f32,
    pub mode: TabLayout,
    /// A tab's × is at its end, and its speaker, there otherwise, at its start.
    pub close_right: bool,
    pub lights: TrafficLightsLayout,
    pub toolbar: RectF,
    pub sidebar_button: RectF,
    /// What is in it and beside it.
    pub start: StartButtons,
    pub back: RectF,
    pub forward: RectF,
    /// The glass capsule around Back and Forward. Empty without them.
    pub nav_group: RectF,
    /// Every other capsule of buttons, from the start.
    pub capsules: Vec<RectF>,
    /// The one at the toolbar's end. Empty when no button is there.
    pub actions_group: RectF,
    /// The toolbar's items as they were placed.
    pub placed: Placed,
    /// The Smart Search field: in Compact, the tab in front.
    pub address: RectF,
    pub page_menu: RectF,
    /// Where the field's text goes, between the page menu and Reload.
    pub address_text: RectF,
    pub reload: RectF,
    pub share: RectF,
    pub downloads: Option<RectF>,
    /// The extensions' buttons that fit, and the "»" at the toolbar's end with all there is no room for.
    pub extensions: Vec<Cell>,
    pub extensions_more: Option<RectF>,
    pub favorites_button: Option<RectF>,
    /// Those of Safari's buttons that were asked for and have room.
    pub bar_buttons: Vec<(BarPart, RectF)>,
    pub home: Option<RectF>,
    /// The Privacy Report's shield.
    pub privacy: Option<RectF>,
    /// The capsule the extensions are in. Empty without them.
    pub lead: RectF,
    pub new_tab: RectF,
    pub overview: RectF,
    pub favorites_bar: Option<RectF>,
    /// Above these lines the Favorites bar and the tab strip are hidden while they slide.
    pub favorites_clip: f32,
    pub strip_clip: f32,
    pub favorites: Vec<RectF>,
    /// The "»" at the bar's end, when some do not fit.
    pub favorites_more: Option<RectF>,
    pub tab_strip: Option<RectF>,
    /// The room Compact's bar of tabs has in the toolbar, and what its field has.
    pub compact_row: Option<RectF>,
    pub has: tab_compact::Has,
    pub tabs: Vec<RectF>,
    pub pinned: usize,
    /// The tab in front, and (Separate) the bar the tabs that are not pinned share.
    pub front: usize,
    pub track: Option<RectF>,
    /// Drops: the glass island, its drops, the "+N" drop with how many it hides, and the line
    /// after the pinned drops.
    pub island: Option<RectF>,
    pub drops: Vec<DropRect>,
    pub more: Option<(RectF, usize)>,
    pub divider: Option<RectF>,
    pub sidebar: Option<RectF>,
    /// The toolbar, the Favorites bar and the tab bar together: what Sonari draws above.
    pub chrome: RectF,
    /// Where the page goes.
    pub page: RectF,
    /// The window has two pages side by side, `page` being the one in front.
    pub cut: Option<super::halves::Cut>,
    /// The window is of an app: this is over its page, and nothing of the toolbar but what it shares.
    pub app: Option<super::app_bar::AppBar>,
}

pub(super) fn snap(rect: RectF) -> RectF {
    let x = rect.x.round();
    let y = rect.y.round();
    RectF::new(
        x,
        y,
        (rect.right().round() - x).max(0.0),
        (rect.bottom().round() - y).max(0.0),
    )
}

/// So many extensions, for what is drawn or measured with them.
#[cfg(test)]
pub(super) fn some_extensions(count: usize) -> &'static [&'static str] {
    static IDS: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(|| (0..30).filter_map(|n| shell_core::sonari::toolbar::extension_id(&format!("ext{n}"))).collect());
    &IDS[..count]
}

/// A toolbar with nothing but what every one comes with.
pub(super) fn plain_bar() -> Toolbar {
    Toolbar::with(&Default::default(), Default::default())
}

impl Layout {
    #[cfg(test)]
    pub(super) fn compute(input: LayoutInput<'_>) -> Self {
        Self::compute_with(input, Beside::Arrow)
    }

    /// `beside` is what stands beside the sidebar's button.
    pub(super) fn compute_with(input: LayoutInput<'_>, beside: Beside) -> Self {
        let s = input.scale.max(0.5);
        let w = input.width.max(1) as f32;
        let h = input.height.max(1) as f32;
        let toolbar_h = (TOOLBAR_H * s).round();
        let lights = win_buttons::place(input.buttons, w, toolbar_h, 18.0, s, false);
        // Windows' take the toolbar's end; its start is then Sonari's own from the edge.
        let theirs = win_buttons::are_windows(&lights);
        let end = if theirs { lights.group_rect.x } else { w };
        let middle = |height: f32| ((toolbar_h - height) * 0.5).round();
        // Every glass capsule of the toolbar is one height, and every button in them one
        // width, as in Safari 26.
        let capsule = (CAPSULE_H * s).round();
        let top = middle(capsule);
        // The sidebar runs the window's height, as in Safari: the marbles sit on it, and the
        // toolbar starts where it ends. While it slides, the toolbar goes with its edge.
        let slide = input.slide.unwrap_or_else(|| input.settled());
        let open = if input.full_screen { 0.0 } else { slide.sidebar };
        let sidebar_w = (input.sidebar_width * s).round().min(w * 0.5);
        let left = (sidebar_w * open).round();
        let gap = (GAP * s).round();
        let start_x = if theirs { EDGE * s } else { lights.group_rect.right() + 14.0 * s };
        let compact = input.mode == TabLayout::Compact;
        let bar = input.bar.spread(input.extensions);
        // Downloads comes by itself while there are files.
        let mut items: Vec<(Option<usize>, BarItem)> = bar.items().iter().copied().enumerate().map(|(n, item)| (Some(n), item)).collect();
        if input.downloads {
            items.insert(bar.downloads_place(), (None, BarItem::Downloads));
        }
        let kinds: Vec<BarItem> = items.iter().map(|(_, item)| *item).collect();
        let has_sidebar = kinds.first() == Some(&BarItem::Sidebar);
        // The groups' picker beside the sidebar's button is placed with it.
        let with_it = has_sidebar && kinds.get(1) == Some(&BarItem::Groups);
        let at_start = match beside {
            Beside::Word(_) => beside,
            _ if with_it => beside,
            _ => Beside::Nothing,
        };
        // Safari 27.2 live: the Marbles are 14 DIP across and 23 DIP apart, the last one ending at 78,
        // and the sidebar's disk starts at 96, 18 DIP after it. The 14 here is what the 4-DIP hover
        // envelope before the first marble and the 18-DIP air after the last add up to around the
        // 82-DIP cluster.
        let place_start = |room: f32| match has_sidebar {
            true => StartButtons::place(at_start, RectF::new(start_x, top, room, capsule), sidebar_w, open, s),
            false => StartButtons::none(open),
        };
        let from = |start: &StartButtons| if has_sidebar || left > 0.0 { start.right().max(left) + gap } else { start_x };
        let least = place_start(0.0);
        let picker = (!with_it && open < 1.0 && kinds.contains(&BarItem::Groups)).then(|| StartButtons::picker(beside, open, s));
        let mut room = Room {
            s,
            top,
            from: from(&least),
            end: end - EDGE * s,
            middle: (left + end) * 0.5,
            window: w,
            tabs: compact,
            count: input.trackers,
            picker,
        };
        let chosen = bar_place::choose(&kinds, &room);
        // The group's name, or the profile's, goes before any button does.
        let mut start = place_start((least.right() - start_x).max(0.0) + chosen.spare(&room));
        room.from = from(&start);
        let mut placed = chosen.placed(&room);
        // Of one capsule each has the part that is its own.
        let own = |hit: Hit, whole: RectF| start.well(hit).unwrap_or(whole);
        for (at, rect) in [(0, has_sidebar.then(|| own(Hit::Sidebar, start.button))), (1, with_it.then(|| start.group.or_else(|| start.well(Hit::TabGroups))).flatten())] {
            placed.items.extend(rect.map(|rect| (at, rect)));
        }
        if let Some((was, far)) = input.glide {
            placed.come_from(was, far);
        }
        placed.items.retain_mut(|(at, _)| match items[*at].0 {
            Some(own) => {
                *at = own;
                true
            }
            None => false,
        });
        placed.items.sort_by_key(|(at, _)| *at);
        if picker.is_some() {
            start.apart(placed.picker, beside);
        }
        let sidebar_button = start.button;

        let toolbar = RectF::new(left, 0.0, w - left, toolbar_h);
        let mut y = toolbar_h;
        let mut tabs = Vec::new();
        let mut tab_strip = None;
        let mut compact_row = None;
        let mut track = None;
        let address = match input.mode {
            // Safari's Smart Search field keeps its 41% width whenever the clusters leave room for it. It
            // stands in the middle of the toolbar while that fits; a wide left cluster (profile, shield,
            // extensions) moves it to the right of that cluster instead of squeezing it.
            TabLayout::Separate | TabLayout::Vertical | TabLayout::Drops => placed.field,
            TabLayout::Compact => {
                // The field is on the tab in front, and goes with it.
                let room = placed.field;
                let ask = Ask { tabs: input.tabs.max(1), pinned: input.pinned, front: input.active, ..Default::default() };
                let row = tab_compact::place(&ask, room, w * 0.5, s);
                (tabs, track, compact_row) = (row.tabs, Some(row.track), Some(room));
                RectF::default()
            }
        };
        // A part that slides comes down from under what is above it, clipped there.
        let favorites_clip = y;
        let favorites_bar = (slide.favorites > 0.0).then(|| {
            let full = (FAVORITES_H * s).round();
            let shown = (full * slide.favorites).round();
            let bar = RectF::new(left, y + shown - full, w - left, full);
            y += shown;
            bar
        });
        let mut favorites = Vec::new();
        let mut favorites_more = None;
        if let (Some(bar), Some(widths)) = (favorites_bar, input.favorites) {
            let item_h = (FAVORITE_H * s).round();
            let gap = FAVORITES_GAP * s;
            let room = bar.width - FAVORITES_MARGIN * 2.0 * s;
            let wide = |label: f32| label.min(FAVORITE_MOST_W * s);
            let all = widths.iter().map(|&label| wide(label) + gap).sum::<f32>() - gap;
            // In the middle of the bar while there is room for all of them, as Safari's.
            let fit = all <= room;
            let mut x = if fit { bar.x + ((bar.width - all) * 0.5).floor() } else { bar.x + FAVORITES_MARGIN * s };
            for &label in widths {
                favorites.push(snap(RectF::new(x, bar.y, wide(label), item_h)));
                x += wide(label) + gap;
            }
            if !fit {
                // Those that do not fit go under the "»", in what is left clear at the end.
                let end = bar.right() - FAVORITES_MARGIN * s;
                favorites.retain(|r| r.right() <= end);
                favorites_more = Some(snap(RectF::new(bar.right() - 25.0 * s, bar.y, 21.0 * s, item_h)));
            }
        }
        let strip_clip = y;
        let mut island = None;
        let mut drops = Vec::new();
        let mut more = None;
        let mut divider = None;
        if input.mode != TabLayout::Compact && slide.strip > 0.0 && input.tabs >= 1 {
            let drops_mode = input.mode == TabLayout::Drops;
            let full = (if drops_mode { DROPS_STRIP_H } else { TAB_STRIP_H } * s).round();
            let shown = (full * slide.strip).round();
            let strip = RectF::new(left, y + shown - full, w - left, full);
            y += shown;
            if drops_mode {
                let placed = drops_on_island(&input, strip, s);
                tabs = placed.tabs;
                island = placed.island;
                drops = placed.drops;
                more = placed.more;
                divider = placed.divider;
            } else {
                let ask = Ask { tabs: input.tabs, pinned: input.pinned, front: input.active, ..Default::default() };
                let row = super::tab_bar::place(&ask, strip, s);
                (tabs, track) = (row.tabs, Some(row.track).filter(|t| t.width > 0.0));
            }
            tab_strip = Some(strip);
        }

        let side = (input.icon_px(s) as f32 + 6.0 * s).round();
        // In Compact it holds the page's own icon; else the page menu's, whose place is Safari's.
        let (inset, before_text) = if input.mode == TabLayout::Compact { (4.0, 4.0) } else { (7.0, 2.0) };
        let page_menu = snap(RectF::new(
            address.x + inset * s,
            address.y + ((address.height - side) * 0.5).round(),
            side,
            side,
        ));
        let reload_side = (24.0 * s).round();
        let reload = snap(RectF::new(
            address.right() - 1.5 * s - reload_side,
            address.y + ((address.height - reload_side) * 0.5).round(),
            reload_side,
            reload_side,
        ));
        let text_x = page_menu.right() + before_text * s;
        let address_text = RectF::new(
            text_x,
            address.y,
            (reload.x - 4.0 * s - text_x).max(4.0),
            address.height,
        );

        let chrome_bottom = y;
        let sidebar = (left > 0.0).then(|| RectF::new(left - sidebar_w, 0.0, sidebar_w, h));
        let (chrome, page) = if input.full_screen {
            (RectF::new(0.0, 0.0, w, 0.0), RectF::new(0.0, 0.0, w, h))
        } else {
            (
                RectF::new(0.0, 0.0, w, chrome_bottom),
                RectF::new(left, chrome_bottom, w - left, (h - chrome_bottom).max(0.0)),
            )
        };
        let none = RectF::default();
        let mut layout = Self {
            width: w,
            scale: s,
            mode: input.mode,
            close_right: input.close_right,
            lights,
            toolbar,
            sidebar_button,
            start,
            back: none,
            forward: none,
            nav_group: none,
            capsules: Vec::new(),
            actions_group: none,
            placed,
            address,
            page_menu,
            address_text,
            reload,
            share: none,
            downloads: None,
            extensions: Vec::new(),
            extensions_more: None,
            favorites_button: None,
            bar_buttons: Vec::new(),
            home: None,
            privacy: None,
            lead: none,
            new_tab: none,
            overview: none,
            favorites_bar,
            favorites,
            favorites_more,
            favorites_clip,
            strip_clip,
            tab_strip,
            compact_row,
            has: Default::default(),
            tabs,
            pinned: input.pinned.min(input.tabs),
            front: input.active,
            track,
            island,
            drops,
            more,
            divider,
            sidebar,
            chrome,
            page,
            cut: None,
            app: None,
        };
        layout.take_places();
        if layout.compact_row.is_some() {
            layout.field_on_front();
            layout.tabs.truncate(input.tabs);
        }
        layout
    }

    /// Each button is where it was placed.
    pub(super) fn take_places(&mut self) {
        let placed = &self.placed;
        let cell = |hit: Hit| placed.cell(hit);
        self.nav_group = placed.nav;
        [self.back, self.forward, self.share, self.new_tab, self.overview] =
            [Hit::Back, Hit::Forward, Hit::Share, Hit::NewTab, Hit::Overview].map(|hit| cell(hit).unwrap_or_default());
        [self.favorites_button, self.downloads, self.home, self.privacy] = [Hit::Favorites, Hit::Downloads, Hit::Home, Hit::Privacy].map(cell);
        self.bar_buttons = placed.cells.iter().filter_map(|cell| if let Hit::Bar(part) = cell.hit { Some((part, cell.rect)) } else { None }).collect();
        self.extensions = placed.cells.iter().filter(|cell| matches!(cell.hit, Hit::Extension(_))).copied().collect();
        self.extensions_more = placed.more;
        self.capsules.clone_from(&placed.capsules);
        let holding = |rect: RectF| placed.capsules.iter().copied().find(|c| c.contains(rect.center_x(), rect.center_y()));
        self.lead = self.extensions.first().map(|cell| cell.rect).or(self.privacy).and_then(holding).unwrap_or_default();
        self.actions_group = placed.capsules.last().copied().filter(|c| c.x > placed.field.x).or(placed.more).unwrap_or_default();
    }

    pub(super) fn has_chrome(&self) -> bool {
        self.chrome.height > 0.0
    }

    /// How much of the window, from its left, is seen through: the sidebar. All the rest is opaque, and
    /// what is behind it, blurred again for every frame of a page, took as much of the graphics card as
    /// the page itself.
    pub(super) fn seen_through(&self) -> f32 {
        self.sidebar.map_or(0.0, |side| side.right().max(0.0))
    }

    fn is_pinned(&self, index: usize) -> bool {
        index < self.pinned
    }

    /// "Add" near the end of the address field, on an extension's page in the store.
    pub(super) fn add_button(&self) -> RectF {
        let s = self.scale;
        let width = (88.0 * s).round();
        let inset = (4.0 * s).round();
        RectF::new(
            self.reload.x - width - inset,
            self.address.y + inset,
            width,
            self.address.height - inset * 2.0,
        )
    }

    /// In Drops only the pill (the tab in front) has its × and its speaker.
    fn drops_hide_extras(&self, index: usize) -> bool {
        self.mode == TabLayout::Drops && !self.drops.iter().any(|d| d.pill && d.tab == index)
    }

    /// The × that closes tab `index`, at its start, or its end (none on pinned tabs).
    pub(super) fn tab_close(&self, index: usize) -> Option<RectF> {
        if self.is_pinned(index) || self.drops_hide_extras(index) {
            return None;
        }
        if self.mode != TabLayout::Drops {
            return self.bar_close(index);
        }
        // In one of the pill's round ends: where its icon is, or across from it.
        let tab = self.tabs.get(index)?;
        let side = (20.0 * self.scale).round();
        let middle = if self.close_right { tab.right() - tab.height * 0.5 } else { tab.x + tab.height * 0.5 };
        Some(snap(RectF::new(middle - side * 0.5, tab.y + ((tab.height - side) * 0.5).round(), side, side)))
    }

    /// The speaker that mutes tab `index`, across from its ×.
    pub(super) fn tab_audio(&self, index: usize) -> Option<RectF> {
        if self.is_pinned(index) || self.drops_hide_extras(index) {
            return None;
        }
        if self.mode != TabLayout::Drops {
            return self.bar_audio(index);
        }
        // In the pill's round end, before its × when that is there: its start has the icon.
        let tab = self.tabs.get(index)?;
        let side = (20.0 * self.scale).round();
        let past = if self.close_right { PILL_NEXT * self.scale } else { 0.0 };
        Some(snap(RectF::new(tab.right() - tab.height * 0.5 - past - side * 0.5, tab.y + ((tab.height - side) * 0.5).round(), side, side)))
    }

    /// Where what is typed in the field goes: from the same place in it whatever was there.
    pub(super) fn typing_text(&self) -> RectF {
        use super::tab_compact::{FIELD_PAD, TYPED_AT};
        if self.mode == TabLayout::Compact {
            return self.address_text;
        }
        let x = self.address.x + TYPED_AT * self.scale - FIELD_PAD;
        RectF { x, width: (self.address_text.right() - x).max(4.0), ..self.address_text }
    }

    /// Where the page menu answers: from the very start of the field, all its height.
    fn page_button(&self) -> RectF {
        RectF::new(self.address.x, self.address.y, self.page_menu.right() - self.address.x, self.address.height)
    }

    /// What hangs from the button of `hit` hangs from the "»" while it is under that.
    pub(super) fn hangs(&self, hit: Hit, button: Option<RectF>) -> Option<RectF> {
        button.filter(|button| button.width > 0.0).or(self.extensions_more.filter(|_| self.placed.hidden.contains(&hit)))
    }

    pub(super) fn hit_test(&self, x: f32, y: f32, audio: &[bool]) -> Option<Hit> {
        if !self.has_chrome() || !self.chrome.contains(x, y) {
            return None;
        }
        if let Some(bar) = &self.app {
            return self.app_hit(bar, x, y);
        }
        if let Some(hit) = self.field_tab_at(x, y, audio) {
            return Some(hit);
        }
        if let Some(hit) = self.start.hit(x, y) {
            return Some(hit);
        }
        if self.page_button().contains(x, y) {
            return Some(Hit::PageMenu);
        }
        if self.reload.contains(x, y) {
            return Some(Hit::Reload);
        }
        if let Some(cell) = self.placed.cells.iter().find(|cell| cell.rect.contains(x, y)) {
            return Some(cell.hit);
        }
        if self.extensions_more.is_some_and(|r| r.contains(x, y)) {
            return Some(Hit::MoreExtensions);
        }
        if self.address.contains(x, y) {
            return Some(Hit::Address);
        }
        if let Some(index) = self.favorites.iter().position(|r| r.contains(x, y)) {
            return Some(Hit::Favorite(index));
        }
        if self.favorites_more.is_some_and(|r| r.contains(x, y)) {
            return Some(Hit::FavoritesMore);
        }
        if self.mode == TabLayout::Drops {
            if self.more.is_some_and(|(r, _)| r.contains(x, y)) {
                return Some(Hit::MoreTabs);
            }
            let tab = self.drops.iter().find(|d| d.rect.contains(x, y))?.tab;
            if self.tab_close(tab).is_some_and(|r| r.contains(x, y)) {
                return Some(Hit::TabClose(tab));
            }
            if audio.get(tab).copied().unwrap_or(false) && self.tab_audio(tab).is_some_and(|r| r.contains(x, y)) {
                return Some(Hit::TabAudio(tab));
            }
            return Some(Hit::Tab(tab));
        }
        let index = self.bar_tab_at(x, y)?;
        if self.tab_close(index).is_some_and(|r| r.contains(x, y)) {
            return Some(Hit::TabClose(index));
        }
        if audio.get(index).copied().unwrap_or(false)
            && self.tab_audio(index).is_some_and(|r| r.contains(x, y))
        {
            return Some(Hit::TabAudio(index));
        }
        Some(Hit::Tab(index))
    }

    /// Where dragging moves the window: the toolbar and the tab bar outside their controls. Not the
    /// Favorites bar, which has a menu of its own and takes what is dropped on it, nor what the sidebar
    /// has under the marbles, which stands beside both bars.
    pub(super) fn is_drag_area(&self, x: f32, y: f32) -> bool {
        self.has_chrome()
            && self.chrome.contains(x, y)
            && self.lights.hit_button(x, y).is_none()
            && !self.favorites_bar.is_some_and(|r| r.contains(x, y))
            && !self.sidebar.is_some_and(|r| r.contains(x, y) && y >= self.toolbar.height)
            && self.hit_test(x, y, &[]).is_none()
    }

    /// The drop that stands for tab `index` (the one holding it).
    pub(super) fn drop_for(&self, index: usize) -> Option<&DropRect> {
        self.drops.iter().find(|d| d.tab == index)
    }

    /// Where drop `dragged`, held at `x`, would land: on the middle half of another drop it
    /// stacks with it (pinned ones never stack); elsewhere it goes before the first drop whose
    /// middle is past `x`.
    pub(super) fn drop_target(&self, x: f32, dragged: usize) -> Option<DropTarget> {
        let held = self.drops.iter().find(|d| d.index == dragged)?;
        for d in &self.drops {
            let quarter = d.rect.width * 0.25;
            if d.index != dragged && !d.pinned && !held.pinned && x >= d.rect.x + quarter && x <= d.rect.right() - quarter {
                return Some(DropTarget::Onto(d.index));
            }
        }
        let before = self.drops.iter().find(|d| x < d.rect.center_x()).map_or(usize::MAX, |d| d.index);
        Some(DropTarget::Before(before))
    }
}

impl LayoutInput<'_> {
    /// Where the sliding parts go.
    pub(super) fn settled(&self) -> Slide {
        let open = |b: bool| if b { 1.0 } else { 0.0 };
        Slide {
            sidebar: open(self.sidebar && !self.full_screen),
            strip: open(!matches!(self.mode, TabLayout::Compact | TabLayout::Vertical) && self.tabs >= 2),
            favorites: open(self.favorites.is_some()),
        }
    }

    fn icon_px(&self, s: f32) -> u32 {
        (16.0 * s).round() as u32
    }
}

/// Where the island and its drops go in the row `strip`.
struct Island {
    tabs: Vec<RectF>,
    island: Option<RectF>,
    drops: Vec<DropRect>,
    more: Option<(RectF, usize)>,
    divider: Option<RectF>,
}

/// Drops: the island's width is what its drops take, centred in the row; a crowded island takes
/// smaller drops, then shows as many as fit, the one in front always, and "+N" for the rest.
fn drops_on_island(input: &LayoutInput<'_>, strip: RectF, s: f32) -> Island {
    let all = input.drops;
    let mut out = Island {
        tabs: vec![RectF::default(); input.tabs],
        island: None,
        drops: Vec::new(),
        more: None,
        divider: None,
    };
    if all.is_empty() || input.tabs == 0 {
        return out;
    }
    let front = drop_of(all, input.active.min(input.tabs - 1));
    let room = (strip.width - 2.0 * crate::sonari::glass::EDGE * s).max(0.0);
    let pad = ISLAND_PAD * s;
    // The width of the island showing `shown` (drop indices) plus "+N" when `more`.
    let width = |shown: &[usize], more: bool, drop: f32, gap: f32, pill: f32| {
        let pinned = shown.iter().filter(|&&n| all[n].pinned).count();
        let line = if pinned > 0 && pinned < shown.len() + usize::from(more) { DIVIDER_W * s - gap } else { 0.0 };
        let items: f32 = shown.iter().map(|&n| if Some(n) == front { pill } else { drop }).sum::<f32>() + if more { drop } else { 0.0 };
        let count = shown.len() + usize::from(more);
        pad * 2.0 + items + gap * count.saturating_sub(1) as f32 + line
    };
    let every: Vec<usize> = (0..all.len()).collect();
    let (mut drop, mut gap, mut pill) = (DROP * s, DROP_GAP * s, PILL_W * s);
    let mut shown = every.clone();
    let mut hidden = 0;
    if width(&shown, false, drop, gap, pill) > room {
        (drop, gap, pill) = (DROP_CROWDED * s, DROP_GAP_CROWDED * s, PILL_CROWDED * s);
        if width(&shown, false, drop, gap, pill) > room {
            // As many as fit with "+N", the one in front among them.
            let mut keep = all.len();
            while keep > 1 {
                keep -= 1;
                let mut pick: Vec<usize> = every.iter().copied().filter(|&n| Some(n) != front).take(keep.saturating_sub(usize::from(front.is_some()))).collect();
                if let Some(f) = front {
                    pick.push(f);
                    pick.sort_unstable();
                }
                if width(&pick, true, drop, gap, pill) <= room || keep == 1 {
                    hidden = all.len() - pick.len();
                    shown = pick;
                    break;
                }
            }
        }
    }
    let wide = width(&shown, hidden > 0, drop, gap, pill).min(room.max(drop + pad * 2.0));
    let height = (ISLAND_H * s).round();
    let island = snap(RectF::new(
        (strip.center_x() - wide * 0.5).max(strip.x + crate::sonari::glass::EDGE * s),
        strip.y + ((strip.height - height) * 0.5).round(),
        wide,
        height,
    ));
    let item_h = drop;
    let top = island.y + ((island.height - item_h) * 0.5).round();
    let mut x = island.x + pad;
    let mut last_pinned = false;
    for (k, &n) in shown.iter().enumerate() {
        let d = &all[n];
        if k > 0 && last_pinned && !d.pinned {
            out.divider = Some(snap(RectF::new(x + (DIVIDER_W * s - gap) * 0.5 - gap * 0.5, top + item_h * 0.2, s.round().max(1.0), item_h * 0.6)));
            x += DIVIDER_W * s - gap;
        }
        last_pinned = d.pinned;
        let is_pill = Some(n) == front;
        let rect = snap(RectF::new(x, top, if is_pill { pill } else { drop }, item_h));
        let tab = if is_pill { input.active.min(input.tabs - 1) } else { d.tabs[0] };
        for &t in &d.tabs {
            if let Some(slot) = out.tabs.get_mut(t) {
                *slot = rect;
            }
        }
        out.drops.push(DropRect {
            rect,
            tab,
            index: n,
            count: d.tabs.len(),
            pill: is_pill,
            pinned: d.pinned,
        });
        x += rect.width + gap;
    }
    if hidden > 0 {
        let rect = snap(RectF::new(x, top, drop, item_h));
        for (n, d) in all.iter().enumerate() {
            if !shown.contains(&n) {
                for &t in &d.tabs {
                    if let Some(slot) = out.tabs.get_mut(t) {
                        *slot = rect;
                    }
                }
            }
        }
        out.more = Some((rect, hidden));
    }
    out.island = Some(island);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::bar_place::{FIELD_FLOOR, FIELD_LEAST, TABS_LEAST};
    use shell_core::sonari::bar_buttons::BarButton;
    use shell_core::sonari::toolbar::{Asked, Kind};

    #[test]
    fn the_row_of_tabs_gives_its_place_to_the_overview_and_the_page_stays() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            let of = |mode| layout((1300.0 * s) as u32, s, mode, 4, 1);
            let (before, mut now) = (of(TabLayout::Separate), of(TabLayout::Separate));
            super::super::overview::strip_gives_way(&mut now);
            assert!(before.tab_strip.is_some() && now.tab_strip.is_none() && now.tabs.is_empty());
            assert_eq!((now.page, now.chrome.bottom()), (before.page, before.strip_clip));
            assert!(now.chrome.bottom() < before.chrome.bottom());
            for mode in [TabLayout::Compact, TabLayout::Vertical] {
                let (before, mut now) = (of(mode), of(mode));
                super::super::overview::strip_gives_way(&mut now);
                assert_eq!((now.chrome, now.page), (before.chrome, before.page), "{mode:?}");
            }
        }
    }

    #[test]
    fn vertical_has_no_row_of_tabs() {
        let of = |mode| layout(1251, 1.0, mode, 5, 0);
        let (row, side) = (of(TabLayout::Separate), of(TabLayout::Vertical));
        assert!(row.tab_strip.is_some() && row.tabs.len() == 5);
        assert!(side.tab_strip.is_none() && side.tabs.is_empty());
        assert_eq!(side.page.y, side.toolbar.bottom(), "the page starts right under the toolbar");
        assert_eq!(side.address, row.address);
    }

    #[test]
    fn the_home_button_stands_after_the_field_but_in_compact_before_the_tabs() {
        for (width, scale) in [(1251, 1.0), (1900, 1.5), (2500, 2.0), (560, 1.0)] {
            for mode in [TabLayout::Separate, TabLayout::Compact, TabLayout::Vertical] {
                for (home, privacy_button) in [(false, false), (true, false), (true, true)] {
                    let l = Layout::compute(LayoutInput { bar: bar_of(mode, home, privacy_button, &[]), ..input_of(width, scale, mode, 3, 0) });
                    let Some(button) = l.home else {
                        assert!(!home || width == 560, "there is room for it at {width}");
                        continue;
                    };
                    assert_eq!((button.y, button.height), (l.nav_group.y, l.nav_group.height));
                    if mode == TabLayout::Compact {
                        assert!(button.x >= l.nav_group.right() + 4.0 * scale);
                        let next = l.privacy.unwrap_or(l.compact_row.unwrap_or(l.address));
                        assert!(next.x >= button.right() + 4.0 * scale, "{mode:?} {width}: {next:?} after {button:?}");
                    } else {
                        assert!(button.x >= l.address.right() + 4.0 * scale, "{mode:?} {width}: {button:?} after {:?}", l.address);
                        assert!(button.right() + 4.0 * scale <= l.actions_group.x, "{mode:?} {width}: {button:?} before {:?}", l.actions_group);
                        if let Some(privacy) = l.privacy {
                            assert!(privacy.right() <= l.address.x + 0.5, "extensions stay before the field");
                        }
                    }
                    assert_eq!(l.hit_test(button.center_x(), button.center_y(), &[]), Some(Hit::Home));
                }
            }
        }
    }

    #[test]
    fn the_buttons_asked_for_stand_before_the_others_and_leave_the_field_its_room() {
        let asked = super::super::bar_buttons::parts_of(&BarButton::ALL).count();
        for (scale, mode) in [1.0f32, 1.5].into_iter().flat_map(|s| [TabLayout::Separate, TabLayout::Compact, TabLayout::Vertical].map(|m| (s, m))) {
            for (sidebar, home) in [(false, false), (true, true)] {
                for width in (720..2600).step_by(47) {
                    let wide = (width as f32 * scale) as u32;
                    let l = Layout::compute(LayoutInput { bar: bar_of(mode, home, false, &BarButton::ALL), sidebar, ..input_of(wide, scale, mode, 3, 0) });
                    let tells = format!("{mode:?} {scale} {width} sidebar {sidebar}");
                    assert_eq!(l.extensions_more.is_some(), !l.placed.hidden.is_empty(), "{tells}: the rest are under the »");
                    if width > 1900 {
                        assert_eq!(l.bar_buttons.len(), asked, "{tells}");
                    }
                    let field = l.compact_row.unwrap_or(l.address);
                    let least = if mode == TabLayout::Compact { TABS_LEAST } else { FIELD_LEAST };
                    assert!(field.width >= least * scale - 1.0 || l.bar_buttons.is_empty() && field.width >= FIELD_FLOOR * scale - 1.0, "{tells}: {field:?}");
                    assert!(field.x >= l.nav_group.right() && field.right() <= l.actions_group.x, "{tells}");
                    assert!(l.new_tab.width > 0.0, "{tells}: New Tab is there at any width");
                    let mut last = l.actions_group.x;
                    for (part, r) in &l.bar_buttons {
                        assert!(r.x >= last - 0.5 && r.right() <= l.new_tab.x + 0.5, "{tells}: {part:?}");
                        assert_eq!(l.hit_test(r.center_x(), r.center_y(), &[]), Some(Hit::Bar(*part)), "{tells}");
                        last = r.right();
                    }
                }
            }
        }
        let none = layout(1251, 1.0, TabLayout::Separate, 3, 0);
        assert!(none.bar_buttons.is_empty() && none.extensions_more.is_none(), "none comes by itself");
    }

    #[test]
    fn the_picker_stands_where_it_was_put_and_the_toolbar_does_without_what_was_taken_out() {
        use BarItem::*;
        for scale in [1.0f32, 1.5, 2.0] {
            let of = |items: &[BarItem], sidebar, beside| {
                Layout::compute_with(LayoutInput { bar: Toolbar::of(items.iter().copied()), sidebar, ..input_of((1500.0 * scale) as u32, scale, TabLayout::Separate, 2, 0) }, beside)
            };
            let name = Beside::Profile(48.0 * scale);
            let l = of(&[Sidebar, BackForward, Field, Groups, Share], false, name);
            let picker = l.start.group.expect("the picker");
            assert_eq!(l.sidebar_button.width, (36.0 * scale).round(), "with nothing beside it");
            assert!(picker.x > l.address.right() && picker.right() < l.share.x);
            assert_eq!(l.hit_test(picker.center_x(), picker.center_y(), &[]), Some(Hit::TabGroups));
            assert_eq!(l.placed.items.iter().find(|(at, _)| *at == 3).map(|(_, r)| *r), Some(picker));
            assert!(of(&[Sidebar, BackForward, Field, Groups, Share], true, name).start.group.is_none(), "the open sidebar has the groups");
            let bare = of(&[Field], false, name);
            assert!(bare.sidebar_button.width == 0.0 && bare.nav_group.width == 0.0 && bare.actions_group.width == 0.0 && bare.start.group.is_none());
            assert_eq!(bare.hit_test(bare.lights.group_rect.right() + 20.0 * scale, bare.address.center_y(), &[]), None);
            assert!((bare.address.center_x() - 750.0 * scale).abs() <= 1.0);
            let far = of(&[BackForward, Field], true, name);
            assert!(far.nav_group.x >= far.toolbar.x + 8.0 * scale, "after the sidebar's edge");
        }
    }

    #[test]
    fn downloads_come_and_go_and_the_places_in_the_list_stay_the_same() {
        let of = |downloads| Layout::compute(LayoutInput { downloads, bar: Toolbar::standard(&Kind::default()), ..input_of(1500, 1.0, TabLayout::Separate, 2, 0) });
        let (with, without) = (of(true), of(false));
        let places = |l: &Layout| l.placed.items.iter().map(|(at, _)| *at).collect::<Vec<_>>();
        assert_eq!(places(&with), places(&without));
        let button = with.downloads.unwrap();
        assert!(without.downloads.is_none() && button.right() == with.share.x, "the first of those at the end");
        let bar = Toolbar::standard(&Kind::default()).spread(&[]);
        let all: Vec<usize> = (0..bar.items().len()).collect();
        assert_eq!(places(&with), all, "every item is there, the spaces too: of extensions there are none");
    }

    #[test]
    fn only_the_sidebar_is_seen_through() {
        for mode in [TabLayout::Separate, TabLayout::Compact, TabLayout::Vertical] {
            let of = |sidebar, slide, full_screen| Layout::compute(LayoutInput { sidebar, slide, full_screen, ..input_of(1251, 1.5, mode, 3, 0) });
            assert_eq!(of(false, None, false).seen_through(), 0.0, "{mode:?}: nothing is blurred under a page");
            assert_eq!(of(true, None, true).seen_through(), 0.0);
            let open = of(true, None, false);
            assert_eq!(open.seen_through(), open.toolbar.x);
            // It goes along with the sidebar's edge, never behind it.
            let half = of(true, Some(Slide { sidebar: 0.5, strip: 1.0, favorites: 0.0 }), false);
            assert_eq!(half.seen_through(), half.toolbar.x);
            assert!(half.seen_through() > 0.0 && half.seen_through() < open.seen_through());
        }
    }

    fn bar_of(mode: TabLayout, home: bool, privacy: bool, buttons: &[BarButton]) -> Toolbar {
        let kind = Kind { compact: mode == TabLayout::Compact, ..Kind::default() };
        Toolbar::with(&kind, Asked { home, privacy, buttons, ..Asked::default() })
    }

    fn layout(width: u32, scale: f32, mode: TabLayout, tabs: usize, pinned: usize) -> Layout {
        Layout::compute(input_of(width, scale, mode, tabs, pinned))
    }

    fn input_of(width: u32, scale: f32, mode: TabLayout, tabs: usize, pinned: usize) -> LayoutInput<'static> {
        LayoutInput {
            width,
            height: 800,
            scale,
            mode,
            tabs,
            pinned,
            active: tabs.saturating_sub(1),
            favorites: None,
            sidebar: false,
            sidebar_width: 240.0,
            full_screen: false,
            close_right: false,
            downloads: false,
            slide: None,
            extensions: &[],
            bar: plain_bar(),
            trackers: 0.0,
            glide: None,
            buttons: Default::default(),
            drops: &[],
        }
    }

    /// Drops for `urls` with the tab `active` in front.
    fn drops_layout(width: u32, scale: f32, urls: &[&str], active: usize, pinned: usize) -> (Layout, Vec<Drop>) {
        let mut tabs = shell_core::sonari::Tabs::new();
        for url in urls {
            tabs.open(url, true);
        }
        for n in 0..pinned {
            let id = tabs.all()[n].id;
            tabs.set_pinned(id, true);
        }
        tabs.select(active);
        let drops = shell_core::sonari::drops::drops(tabs.all());
        let l = Layout::compute(LayoutInput {
            width,
            height: 800,
            scale,
            mode: TabLayout::Drops,
            tabs: urls.len(),
            pinned,
            active,
            favorites: None,
            sidebar: false,
            sidebar_width: 240.0,
            full_screen: false,
            close_right: false,
            downloads: false,
            slide: None,
            extensions: &[],
            bar: plain_bar(),
            trackers: 0.0,
            glide: None,
            buttons: Default::default(),
            drops: &drops,
        });
        (l, drops)
    }

    #[test]
    fn drops_island_is_centred_and_fits() {
        for scale in [1.0, 1.5, 2.0] {
            let urls = ["https://a.com/", "https://b.org/", "https://a.com/2", "https://c.net/"];
            let (l, drops) = drops_layout((1400.0 * scale) as u32, scale, &urls, 1, 0);
            let strip = l.tab_strip.unwrap();
            let island = l.island.unwrap();
            assert!((strip.height - (DROPS_STRIP_H * scale).round()).abs() < 0.5);
            assert!((island.center_x() - strip.center_x()).abs() <= 1.0, "centred at {scale}");
            assert!(island.y >= strip.y && island.bottom() <= strip.bottom());
            // a.com's two tabs are one drop; b.org, in front, is the pill.
            assert_eq!(drops.len(), 3);
            assert_eq!(l.drops.len(), 3);
            let pill = l.drops.iter().find(|d| d.pill).unwrap();
            assert_eq!(pill.tab, 1);
            assert!(pill.rect.width > l.drops[0].rect.width * 3.0);
            assert_eq!(l.drops[0].count, 2);
            for pair in l.drops.windows(2) {
                assert!(pair[0].rect.right() <= pair[1].rect.x, "in order, apart");
            }
            for d in &l.drops {
                assert!(d.rect.x >= island.x && d.rect.right() <= island.right() && d.rect.y >= island.y && d.rect.bottom() <= island.bottom());
            }
            // Both tabs of the stack share its rect; hitting it stands for its first tab.
            assert_eq!(l.tabs[0], l.tabs[2]);
            let r = l.drops[0].rect;
            assert_eq!(l.hit_test(r.center_x(), r.center_y(), &[]), Some(Hit::Tab(0)));
            assert!(l.more.is_none());
        }
    }

    #[test]
    fn pinned_drops_come_first_with_a_line_after_them() {
        let urls = ["https://p.com/", "https://a.com/", "https://b.org/"];
        let (l, _) = drops_layout(1400, 1.0, &urls, 2, 1);
        assert!(l.drops[0].pinned);
        let line = l.divider.expect("a line after the pinned drop");
        assert!(line.x >= l.drops[0].rect.right() && line.right() <= l.drops[1].rect.x);
    }

    #[test]
    fn crowded_drops_overflow_keeps_front() {
        let urls: Vec<String> = (0..60).map(|n| format!("https://site{n}.com/")).collect();
        let urls: Vec<&str> = urls.iter().map(String::as_str).collect();
        for width in [500u32, 900, 1400] {
            let (l, _) = drops_layout(width, 1.0, &urls, 57, 0);
            let strip = l.tab_strip.unwrap();
            let island = l.island.unwrap();
            assert!(island.x >= strip.x && island.right() <= strip.right(), "inside the row at {width}");
            let (more, hidden) = l.more.expect("+N when they cannot all show");
            assert!(more.right() <= island.right());
            assert_eq!(l.drops.len() + hidden, 60);
            assert!(l.drops.iter().any(|d| d.pill && d.tab == 57), "the tab in front always shows");
            assert!(l.drops.iter().all(|d| d.rect.width > 0.0 && d.rect.height > 0.0));
            assert_eq!(l.hit_test(more.center_x(), more.center_y(), &[]), Some(Hit::MoreTabs));
        }
        // A few fit whole, at the smaller size when they must.
        let few: Vec<&str> = urls[..30].to_vec();
        let (l, _) = drops_layout(1100, 1.0, &few, 0, 0);
        assert!(l.more.is_none());
        assert!((l.drops[1].rect.width - DROP_CROWDED).abs() < 0.5);
    }

    #[test]
    fn drop_target_only_applies_on_release() {
        let urls = ["https://a.com/", "https://b.org/", "https://c.net/", "https://d.io/"];
        let (l, _) = drops_layout(1400, 1.0, &urls, 0, 0);
        let (b, c) = (l.drops[1].rect, l.drops[2].rect);
        // Over the middle of c: stack with it. Between b and c: before c. Past the end: last.
        assert_eq!(l.drop_target(c.center_x(), 1), Some(DropTarget::Onto(2)));
        assert_eq!(l.drop_target((b.right() + c.x) * 0.5, 3), Some(DropTarget::Before(2)));
        assert_eq!(l.drop_target(l.island.unwrap().right() + 50.0, 1), Some(DropTarget::Before(usize::MAX)));
        // On itself, nothing to stack with.
        assert_ne!(l.drop_target(b.center_x(), 1), Some(DropTarget::Onto(1)));
    }

    #[test]
    fn pill_has_close_and_drops_do_not() {
        let urls = ["https://a.com/", "https://b.org/"];
        let (l, _) = drops_layout(1400, 1.0, &urls, 1, 0);
        assert!(l.tab_close(1).is_some(), "the pill closes its tab");
        assert!(l.tab_close(0).is_none() && l.tab_audio(0).is_none(), "a drop has neither");
        let close = l.tab_close(1).unwrap();
        assert_eq!(l.hit_test(close.center_x(), close.center_y(), &[]), Some(Hit::TabClose(1)));
    }

    #[test]
    fn the_toolbar_has_safaris_buttons_in_order_and_the_field_between() {
        for scale in [1.0, 1.5, 2.0] {
            for mode in [TabLayout::Separate, TabLayout::Compact] {
                let l = layout((1400.0 * scale) as u32, scale, mode, 3, 0);
                let order = [
                    l.sidebar_button,
                    l.back,
                    l.forward,
                    l.address,
                    l.share,
                    l.new_tab,
                    l.overview,
                ];
                for pair in order.windows(2) {
                    assert!(pair[0].right() <= pair[1].x, "{mode:?} {scale}");
                }
                assert!(l.lights.group_rect.right() < l.sidebar_button.x);
                assert!(l.address_text.right() <= l.reload.x);
                if mode == TabLayout::Compact {
                    assert!(l.reload.right() <= l.page_menu.x + 1.0, "at the field's end, as in Safari");
                } else {
                    assert!(l.page_menu.right() <= l.address_text.x);
                }
            }
        }
        let wide = layout(1400, 1.0, TabLayout::Separate, 1, 0);
        assert!((wide.address.center_x() - 700.0).abs() <= 1.0, "centred");
    }

    #[test]
    fn the_field_keeps_its_width_beside_the_toolbar_controls_and_centres_when_it_fits() {
        // The window as it is used: a profile pill, the shield and an extension, no Home.
        // `Beside::Profile` takes the measured label width ("Pessoal" ≈ 48, "Personal" ≈ 54);
        // the pill adds LABEL_ROOM (59) to it.
        for (width, profile, extensions, scale) in [
            (1371.0f32, 48.0f32, 1, 1.0f32),
            (1465.0, 48.0, 1, 1.0),
            (1465.0, 54.0, 2, 1.0),
            (1600.0, 54.0, 0, 1.5),
            (1251.0, 54.0, 2, 1.0),
        ] {
            let l = Layout::compute_with(
                LayoutInput {
                    width: (width * scale) as u32,
                    height: (800.0 * scale) as u32,
                    scale,
                    tabs: 1,
                    extensions: some_extensions(extensions),
                    bar: bar_of(TabLayout::Separate, false, true, &[]),
                    ..input_of((width * scale) as u32, scale, TabLayout::Separate, 1, 0)
                },
                Beside::Profile(profile * scale),
            );
            let room_right = l.actions_group.x - EDGE * scale;
            let room_left = l.nav_group.right() + GAP * scale
                + if l.lead.width > 0.0 { l.lead.width + GAP * scale } else { 0.0 };
            let want = (width * scale * 0.41).min(640.0 * scale).max(FIELD_LEAST * scale);
            let expected_w = want.min(room_right - room_left);
            let desired_x = (width * scale * 0.5 - expected_w * 0.5).round();
            let expected_x = desired_x.clamp(room_left, (room_right - expected_w).max(room_left));
            let centre = width * scale * 0.5;
            assert!((l.address.width - expected_w).abs() <= 1.0, "{width} {scale}: {:?} want {expected_w}", l.address);
            assert!((l.address.x - expected_x).abs() <= 1.0, "{width} {scale}: {:?} want x {expected_x}", l.address);
            assert!(l.address.width >= 180.0 * scale - 1.0, "{width} {scale}: {:?}", l.address);
            assert!((l.address.x - (l.lead.right() + GAP * scale)).abs() <= 1.0, "lead sits right before the field: {width} {scale}");
            assert!(l.lead.x >= l.nav_group.right() + GAP * scale - 1.0, "lead clears nav: {width} {scale}");
            assert!(l.address.right() <= room_right, "{width} {scale}");
            if desired_x >= room_left && desired_x + expected_w <= room_right + 0.5 {
                assert!((l.address.center_x() - centre).abs() <= 1.0, "{width} {scale}: {:?}", l.address);
            }
        }
        // The user's window (1371 DIP, Pessoal, shield + one extension, no Home): the field keeps
        // Safari's 41% width instead of being squeezed by the wide left cluster: 562 DIP, anchored
        // at the 9-DIP gap after the extension capsule and shifted 14 DIP right of the centre.
        let input = LayoutInput {
            width: 1371,
            height: 808,
            scale: 1.0,
            extensions: some_extensions(1),
            bar: bar_of(TabLayout::Separate, false, true, &[]),
            ..input_of(1371, 1.0, TabLayout::Separate, 1, 0)
        };
        let used = Layout::compute_with(input, Beside::Profile(48.0));
        assert!((used.address.width - 562.11).abs() <= 1.0, "Safari's 41% at 1371 DIP: {:?}", used.address);
        assert!((used.address.x - (used.lead.right() + GAP)).abs() <= 1.0, "anchored after the left cluster: {:?}", used.address);
        assert!(used.address.center_x() > 1371.0 * 0.5, "shifted right instead of squeezed: {:?}", used.address);
        // With the sidebar open the field stands in the middle of what is left of the toolbar.
        let input = LayoutInput {
            width: 1465,
            sidebar: true,
            sidebar_width: 240.0,
            extensions: some_extensions(1),
            bar: bar_of(TabLayout::Separate, false, true, &[]),
            ..input_of(1465, 1.0, TabLayout::Separate, 1, 0)
        };
        let open = Layout::compute_with(input, Beside::Profile(48.0));
        let centre = (SIDEBAR_W + 1465.0) * 0.5;
        assert!((open.address.center_x() - centre).abs() <= 1.0, "{:?}", open.address);
    }

    #[test]
    fn windows_buttons_have_the_toolbars_end_to_themselves() {
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            for mode in [TabLayout::Separate, TabLayout::Compact, TabLayout::Drops, TabLayout::Vertical] {
                for (wide, sidebar) in [(1400.0f32, false), (1400.0, true), (800.0, false), (560.0, false)] {
                    let of = |buttons| {
                        Layout::compute(LayoutInput { buttons, sidebar, ..input_of((wide * scale) as u32, scale, mode, 3, 0) })
                    };
                    let (ours, theirs) = (of(WindowButtons::Marbles), of(WindowButtons::Windows));
                    let what = format!("{mode:?} {wide} {sidebar} {scale}");
                    assert!(theirs.actions_group.right() < theirs.lights.minimize.x, "{what}");
                    assert_eq!(theirs.lights.close.right(), theirs.width, "{what}");
                    assert!(theirs.sidebar_button.x >= 0.0 && theirs.nav_group.x <= ours.nav_group.x, "its start is free of them: {what}");
                    // Nothing else changes place under the toolbar.
                    assert_eq!((theirs.page, theirs.tab_strip), (ours.page, ours.tab_strip), "{what}");
                    let field = if mode == TabLayout::Compact { theirs.tabs[2] } else { theirs.address };
                    assert!(field.width > 60.0 * scale && field.right() <= theirs.actions_group.x, "{what}: {field:?}");
                    // The room beside them still moves the window; they do not.
                    let min = theirs.lights.minimize;
                    assert!(!theirs.is_drag_area(min.center_x(), min.center_y()));
                    assert!(theirs.is_drag_area(min.x - 3.0 * scale, min.center_y()), "{what}");
                }
            }
        }
    }

    #[test]
    fn every_glass_capsule_is_one_height_on_one_line() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for downloads in [false, true] {
                let l = Layout::compute(LayoutInput {
                    width: (1300.0 * scale) as u32,
                    height: 800,
                    scale,
                    mode: TabLayout::Separate,
                    tabs: 2,
                    pinned: 0,
                    active: 0,
                    favorites: None,
                    sidebar: false,
                    sidebar_width: 240.0,
                    full_screen: false,
                    close_right: false,
                    downloads,
                    slide: None,
                    extensions: &[],
                    bar: plain_bar(),
                    trackers: 0.0,
                    glide: None,
                    buttons: Default::default(),
                    drops: &[],
                });
                let capsules = [l.sidebar_button, l.nav_group, l.address, l.actions_group];
                for c in capsules {
                    assert_eq!(c.height, capsules[0].height, "{scale}");
                    assert_eq!(c.center_y(), capsules[0].center_y(), "{scale}");
                }
                let mut buttons = vec![l.back, l.forward, l.share, l.new_tab, l.overview];
                buttons.extend(l.downloads);
                for b in &buttons {
                    assert_eq!(b.width, l.back.width, "one width for every button");
                    assert!(l.nav_group.contains(b.center_x(), b.center_y()) || l.actions_group.contains(b.center_x(), b.center_y()));
                }
            }
        }
    }

    #[test]
    fn back_and_forward_share_safaris_75_dip_capsule_with_centred_cells() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let l = layout((1371.0 * scale) as u32, scale, TabLayout::Separate, 2, 0);
            let item = (ITEM_W * scale).round();
            assert!((l.nav_group.width - 75.0 * scale).abs() <= 1.0, "{scale}: {:?}", l.nav_group);
            assert_eq!(l.nav_group.height, (36.0 * scale).round());
            assert_eq!((l.back.width, l.forward.width), (item, item), "the 36-DIP cells keep their width");
            assert!(l.back.x > l.nav_group.x && l.forward.right() < l.nav_group.right(), "a margin inside each rounded end");
            // The divider is drawn on the capsule's centre, and the two icons are mirror images.
            assert!((l.back.right() - l.nav_group.center_x()).abs() <= 1.0, "{scale}: {:?} {:?}", l.back, l.nav_group);
            assert!((l.back.center_x() + l.forward.center_x() - l.nav_group.x - l.nav_group.right()).abs() <= 1.0);
        }
    }

    #[test]
    fn the_maximised_window_keeps_safaris_toolbar_and_tab_bar_geometry() {
        // The user's window: 1920 DIP wide (their 1912-px capture is this window with the first
        // 7–8 px cut off), five tabs with the fourth in front, "Pessoal", the shield and one
        // extension, no Home. Safari 27.2 live: the sidebar disk at 96, the profile pill at 140,
        // the 75-DIP nav at 256, the lead at 340, the 640-DIP field centred in the window, the
        // trailing capsule at the right edge, and the tabs filling the bar 16 DIP from each side.
        for scale in [1.0f32, 1.25, 1.5, 2.0] {
            let width = 1920.0 * scale;
            let l = Layout::compute_with(
                LayoutInput {
                    width: width as u32,
                    height: (1080.0 * scale) as u32,
                    tabs: 5,
                    active: 3,
                    extensions: some_extensions(1),
                    bar: bar_of(TabLayout::Separate, false, true, &[]),
                    ..input_of(width as u32, scale, TabLayout::Separate, 5, 0)
                },
                Beside::Profile(48.0 * scale),
            );
            let near = |a: f32, b: f32| (a - b).abs() <= 1.5;
            // The sidebar disk is 18 DIP after the last marble, as in Safari's live 1920 capture;
            // at 1× it is x=96, the same geometry as the approved 1371 window.
            assert_eq!(l.sidebar_button.x, (l.lights.maximize.right() + 18.0 * scale).round(), "{scale}");
            assert!(near(l.sidebar_button.width, 36.0 * scale), "{scale}: {:?}", l.sidebar_button);
            // The profile pill follows 8 DIP later and is "Pessoal": 48 + 59 = 107 DIP.
            let profile = l.start.group.expect("the profile's pill");
            assert!(near(profile.x, l.sidebar_button.right() + 8.0 * scale), "{scale}: {profile:?}");
            assert!(near(profile.width, 107.0 * scale), "{scale}: {profile:?}");
            assert!(near(l.nav_group.x, profile.right() + 9.0 * scale), "{scale}: {:?}", l.nav_group);
            assert!(near(l.nav_group.width, 75.0 * scale), "{scale}: {:?}", l.nav_group);
            // Safari 27.2 (`Safari.framework`): a FlexibleSpace separates `[< | >]` from the
            // extensions/lead cluster, which sits 9 DIP directly before the centred 640-DIP field.
            assert!(near(l.lead.right(), l.address.x - 9.0 * scale), "{scale}: lead={:?} addr={:?}", l.lead, l.address);
            assert!(l.lead.x >= l.nav_group.right() + 9.0 * scale - 1.5, "{scale}: {:?}", l.lead);
            assert!(near(l.lead.width, 72.0 * scale), "{scale}: {:?}", l.lead);
            assert_eq!(l.privacy.map(|r| r.x), Some(l.lead.x), "{scale}");
            assert!(near(l.extensions[0].rect.x, l.lead.x + 36.0 * scale), "{scale}: {:?}", l.extensions);
            assert!(near(l.address.width, 640.0 * scale), "{scale}: {:?}", l.address);
            assert!(near(l.address.x, 640.0 * scale), "{scale}: {:?}", l.address);
            assert!(near(l.address.center_x(), width * 0.5), "{scale}: {:?}", l.address);
            // The trailing capsule ends 5 DIP from the window's edge, three 36-DIP cells in it.
            assert!(near(l.actions_group.right(), width - 5.0 * scale), "{scale}: {:?}", l.actions_group);
            assert!(near(l.actions_group.width, 114.0 * scale), "{scale}: {:?}", l.actions_group);
            // Five tabs fill the strip, 16 DIP from each side, at the same width; the track runs
            // under all of them and the fourth is the one in front.
            let strip = l.tab_strip.expect("the strip with five tabs");
            let track = l.track.expect("the track under the tabs");
            assert_eq!(strip.x, 0.0, "{scale}");
            assert_eq!(strip.y, (TOOLBAR_H * scale).round(), "{scale}");
            assert_eq!(strip.height, (TAB_STRIP_H * scale).round(), "{scale}");
            assert!(near(track.x, 16.0 * scale), "{scale}: {track:?}");
            assert!(near(track.right(), width - 16.0 * scale), "{scale}: {track:?}");
            assert!(near(l.tabs[0].x, 16.0 * scale), "{scale}: {:?}", l.tabs[0]);
            assert!(near(l.tabs[4].right(), width - 16.0 * scale), "{scale}: {:?}", l.tabs[4]);
            assert!(l.tabs.iter().all(|t| near(t.width, l.tabs[0].width)), "{scale}: {:?}", l.tabs);
            assert_eq!(l.front, 3, "the fourth tab is in front");
            for pair in l.tabs.windows(2) {
                assert!(pair[0].right() <= pair[1].x, "{scale}: {pair:?}");
            }
        }
        // At 1×, the numbers Safari's live 1920 capture and the user's print both read.
        let l = Layout::compute_with(
            LayoutInput {
                width: 1920,
                height: 1080,
                tabs: 5,
                active: 3,
                extensions: some_extensions(1),
                bar: bar_of(TabLayout::Separate, false, true, &[]),
                ..input_of(1920, 1.0, TabLayout::Separate, 5, 0)
            },
            Beside::Profile(48.0),
        );
        assert_eq!((l.sidebar_button.x, l.sidebar_button.right()), (96.0, 132.0));
        let profile = l.start.group.unwrap();
        assert_eq!((profile.x, profile.right()), (140.0, 247.0));
        assert_eq!((l.nav_group.x, l.nav_group.right()), (256.0, 331.0));
        assert_eq!((l.back.x, l.forward.right()), (257.0, 330.0));
        assert_eq!((l.lead.x, l.lead.right()), (559.0, 631.0));
        assert_eq!((l.address.x, l.address.right()), (640.0, 1280.0));
        assert_eq!((l.actions_group.x, l.actions_group.right()), (1801.0, 1915.0));
        assert_eq!((l.tabs[0].x, l.tabs[4].right()), (16.0, 1904.0));
        assert_eq!((l.track.unwrap().x, l.track.unwrap().right()), (16.0, 1904.0));
    }

    #[test]
    fn separate_shows_the_tab_bar_from_two_tabs_with_pins_first() {
        let one = layout(1200, 1.0, TabLayout::Separate, 1, 0);
        assert!(one.tab_strip.is_none());
        assert_eq!(one.page.y, TOOLBAR_H);
        let l = layout(1200, 1.0, TabLayout::Separate, 4, 2);
        assert_eq!(l.page.y, TOOLBAR_H + TAB_STRIP_H);
        assert_eq!(l.tabs[0].width, 31.0, "a circle as tall as Safari's tab capsules");
        assert!(l.tabs[2].width > l.tabs[0].width);
        assert!(l.tab_close(0).is_none(), "pinned tabs do not close from the bar");
        assert!(l.tab_close(2).is_some());
        for pair in l.tabs.windows(2) {
            assert!(pair[0].right() <= pair[1].x);
        }
    }

    #[test]
    fn compact_puts_the_tabs_in_the_toolbar_and_the_front_one_is_the_field() {
        let l = layout(1400, 1.0, TabLayout::Compact, 5, 1);
        assert!(l.tab_strip.is_none());
        assert_eq!(l.page.y, TOOLBAR_H, "no second row");
        assert_eq!(l.tabs.len(), 5);
        assert_eq!((l.address.x, l.address.width), (l.tabs[4].x + 3.0, 274.0), "the field is the capsule in front");
        assert!(l.tabs[1].width < l.address.width);
        assert!(l.tabs.last().unwrap().right() <= l.share.x);
        // Many tabs shrink to icons but never past the share button.
        let crowded = layout(1000, 1.0, TabLayout::Compact, 30, 0);
        assert!(crowded.tabs.iter().all(|t| t.width >= 32.0));
        assert!(crowded.track.unwrap().right() <= crowded.share.x);
        assert!(crowded.tabs[29].right() <= crowded.track.unwrap().right(), "the one in front stays in sight");
    }

    #[test]
    fn compacts_field_has_its_parts_where_safari_has_them_and_each_is_hit() {
        for scale in [1.0, 1.5, 2.0] {
            let l = layout((1251.0 * scale) as u32, scale, TabLayout::Compact, 5, 0);
            let field = l.address;
            assert!((field.right() - l.page_menu.center_x() - 16.5 * scale).abs() <= 1.0);
            assert!((field.right() - l.reload.center_x() - 38.7 * scale).abs() <= 1.0);
            let close = l.tab_close(4).unwrap();
            assert!((close.center_x() - field.x - 15.0 * scale).abs() <= 1.0);
            let hit = |r: RectF, audio: &[bool]| l.hit_test(r.center_x(), r.center_y(), audio);
            assert_eq!(hit(close, &[]), Some(Hit::TabClose(4)));
            assert_eq!(hit(l.page_menu, &[]), Some(Hit::PageMenu));
            assert_eq!(hit(l.reload, &[]), Some(Hit::Reload));
            assert_eq!(hit(l.address_text, &[]), Some(Hit::Address));
            let speaker = l.tab_audio(4).unwrap();
            assert!(speaker.right() <= l.reload.x + 1.0);
            assert_eq!(hit(speaker, &[false, false, false, false, true]), Some(Hit::TabAudio(4)));
            assert_eq!(hit(speaker, &[]), Some(Hit::Address));
            assert_eq!(hit(l.tabs[1], &[]), Some(Hit::Tab(1)));
            assert_eq!(hit(l.tab_close(1).unwrap(), &[]), Some(Hit::TabClose(1)));
            for part in [Hit::Address, Hit::Reload, Hit::PageMenu, Hit::TabClose(4)] {
                assert_eq!(l.tab_of(Some(part)), Some(4), "all of them are the tab in front");
            }
            assert_eq!(l.tab_of(Some(Hit::Share)), None);
        }
    }

    #[test]
    fn a_click_on_the_first_letters_typed_is_for_the_field_and_not_for_the_button_that_was_there() {
        for scale in [1.0, 1.5, 2.0] {
            let l = layout((1251.0 * scale) as u32, scale, TabLayout::Separate, 2, 0);
            let at = |x: f32| l.hit_test(x, l.address.center_y(), &[]).unwrap();
            let (start, end) = (l.address.x + 2.0, l.reload.center_x());
            assert_eq!((at(start), at(end)), (Hit::PageMenu, Hit::Reload));
            for x in [start, l.typing_text().x, l.typing_text().x + 8.0 * scale, end] {
                assert_eq!(at(x).typed_over(false), Hit::Address, "{x}");
            }
            assert_eq!(at(end).typed_over(true), Hit::Reload, "a page that is coming can be stopped");
            assert_eq!(Hit::Back.typed_over(false), Hit::Back);
        }
    }

    #[test]
    fn a_tabs_cross_is_at_its_end_when_asked_for_and_stands_clear_of_the_rest() {
        let clear = |a: RectF, b: RectF| a.right() <= b.x || b.right() <= a.x;
        for scale in [1.0, 1.5, 2.0] {
            for mode in [TabLayout::Separate, TabLayout::Compact] {
                let ask = input_of((1251.0 * scale) as u32, scale, mode, 4, 1);
                let (start, end) = (Layout::compute(ask.clone()), Layout::compute(LayoutInput { close_right: true, ..ask }));
                assert_eq!(start.tabs, end.tabs, "the tabs stay where they are");
                for n in 1..4 {
                    let (tab, was, now) = (end.tabs[n], start.tab_close(n).unwrap(), end.tab_close(n).unwrap());
                    let (before, after) = (was.center_x() - tab.x, tab.right() - now.center_x());
                    assert!((before - after).abs() <= 1.0, "{mode:?} {n}: {before} from the start, {after} from the end");
                    let audio = end.tab_audio(n).unwrap();
                    assert!(clear(now, audio), "{mode:?} {n}: {now:?} on {audio:?}");
                    let hit = |r: RectF| end.hit_test(r.center_x(), r.center_y(), &[true; 4]);
                    assert_eq!((hit(now), hit(audio)), (Some(Hit::TabClose(n)), Some(Hit::TabAudio(n))), "{mode:?}");
                }
                assert_eq!(end.tab_close(0), None, "a pinned tab has none");
                if mode == TabLayout::Compact {
                    let cross = end.tab_close(3).unwrap();
                    assert!(end.page_menu.right() <= cross.x && end.reload.right() <= end.page_menu.x + 1.0 && end.address_text.right() <= end.reload.x);
                }
            }
            let (mut drops, _) = drops_layout((1251.0 * scale) as u32, scale, &["https://a.com", "https://b.com"], 1, 0);
            let was = drops.tab_close(1).unwrap();
            drops.close_right = true;
            let (now, audio) = (drops.tab_close(1).unwrap(), drops.tab_audio(1).unwrap());
            assert!(was.right() < audio.x && audio.right() <= now.x + 1.0 && now.right() <= drops.tabs[1].right(), "{was:?} {audio:?} {now:?}");
        }
    }

    #[test]
    fn compacts_arrows_are_there_only_with_somewhere_to_go() {
        let mut l = layout(1251, 1.0, TabLayout::Compact, 5, 0);
        let row = l.compact_row.unwrap();
        assert_eq!(row.x, l.nav_group.right() + 8.0);
        l.compact_has(tab_compact::Has { steps: false, ..Default::default() });
        assert_eq!(l.compact_row.unwrap().x, l.start.right() + 8.0, "Safari's 8 points after the buttons");
        assert_eq!(l.compact_row.unwrap().right(), row.right());
        assert!(l.nav_group.width == 0.0 && l.back.width == 0.0);
        assert_ne!(l.hit_test(l.start.right() + 9.0 + 10.0, l.toolbar.center_y(), &[]), Some(Hit::Back));
        // With the sidebar open they are as far from its edge, and not from the buttons on it.
        for (home, privacy_button) in [(false, false), (true, false), (true, true)] {
            for steps in [true, false] {
                let mut l = Layout::compute(LayoutInput { sidebar: true, bar: bar_of(TabLayout::Compact, home, privacy_button, &[]), ..input_of(1251, 1.0, TabLayout::Compact, 5, 0) });
                let edge = l.sidebar.unwrap().right();
                l.compact_has(tab_compact::Has { steps, ..Default::default() });
                let first = if steps { l.nav_group } else { l.home.or(l.compact_row).unwrap() };
                assert!((first.x - edge - 8.5).abs() <= 0.5, "home {home}, shield {privacy_button}, arrows {steps}: {first:?} after {edge}");
            }
        }
    }

    #[test]
    fn the_tab_bar_slides_in_and_out_with_the_page_under_it() {
        // Two tabs as it comes, and the one that is left as it goes.
        for tabs in [2, 1] {
            let mut before = TOOLBAR_H;
            for strip in [0.25f32, 0.5, 1.0] {
                let l = Layout::compute(LayoutInput {
                    width: 1200,
                    height: 800,
                    scale: 1.0,
                    mode: TabLayout::Separate,
                    tabs,
                    pinned: 0,
                    active: tabs - 1,
                    favorites: None,
                    sidebar: false,
                    sidebar_width: 240.0,
                    full_screen: false,
                    close_right: false,
                    downloads: false,
                    slide: Some(Slide { sidebar: 0.0, strip, favorites: 0.0 }),
                    extensions: &[],
                    bar: plain_bar(),
                    trackers: 0.0,
                    glide: None,
                    buttons: Default::default(),
                    drops: &[],
                });
                let bar = l.tab_strip.expect("there while it slides");
                assert_eq!(l.tabs.len(), tabs);
                assert_eq!(bar.height, TAB_STRIP_H, "it comes whole from under the toolbar");
                assert_eq!(l.strip_clip, TOOLBAR_H);
                assert_eq!(l.page.y, bar.bottom());
                assert!(l.page.y > before);
                before = l.page.y;
            }
            assert_eq!(before, TOOLBAR_H + TAB_STRIP_H);
        }
    }

    #[test]
    fn the_favorites_bar_and_the_sidebar_push_the_page() {
        let widths = [40.0, 60.0, 80.0];
        let l = Layout::compute(LayoutInput {
            width: 1200,
            height: 800,
            scale: 1.0,
            mode: TabLayout::Separate,
            tabs: 2,
            pinned: 0,
            active: 0,
            favorites: Some(&widths),
            sidebar: true,
            sidebar_width: 240.0,
            full_screen: false,
            close_right: false,
            downloads: true,
            slide: None,
            extensions: &[],
            bar: plain_bar(),
            trackers: 0.0,
            glide: None,
            buttons: Default::default(),
            drops: &[],
        });
        assert_eq!(l.favorites.len(), 3);
        assert_eq!(l.page.y, TOOLBAR_H + FAVORITES_H + TAB_STRIP_H);
        assert_eq!(l.page.x, SIDEBAR_W);
        assert_eq!(l.hit_test(l.favorites[1].center_x(), l.favorites[1].center_y(), &[]), Some(Hit::Favorite(1)));
    }

    #[test]
    fn favorites_that_fit_are_in_the_middle_of_their_bar() {
        for (scale, sidebar) in [(1.0, false), (1.0, true), (1.5, false), (2.0, true)] {
            let widths = [63.0, 72.0, 55.0, 90.0].map(|w| w * scale);
            let l = Layout::compute(LayoutInput {
                favorites: Some(&widths),
                sidebar,
                ..input_of((1200.0 * scale) as u32, scale, TabLayout::Separate, 2, 0)
            });
            let bar = l.favorites_bar.unwrap();
            let (first, last) = (l.favorites[0], l.favorites[3]);
            assert!(l.favorites_more.is_none());
            assert!(((first.x - bar.x) - (bar.right() - last.right())).abs() <= 2.0, "{first:?} {last:?} in {bar:?}");
            assert!(l.favorites.windows(2).all(|p| (p[1].x - p[0].right() - FAVORITES_GAP * scale).abs() <= 1.0), "8 points between them");
            assert!(l.favorites.iter().all(|r| r.y >= bar.y && r.bottom() <= bar.bottom()));
        }
    }

    #[test]
    fn favorites_that_do_not_fit_go_under_a_button_at_the_bars_end() {
        for scale in [1.0, 1.5, 2.0] {
            let widths = [100.0 * scale; 20];
            let l = Layout::compute(LayoutInput {
                width: (1000.0 * scale) as u32,
                height: 800,
                scale,
                mode: TabLayout::Separate,
                tabs: 1,
                pinned: 0,
                active: 0,
                favorites: Some(&widths),
                sidebar: false,
                sidebar_width: 240.0,
                full_screen: false,
                close_right: false,
                downloads: true,
                slide: None,
                extensions: some_extensions(1),
                bar: Toolbar::with(&Kind::default(), Asked { favorites: true, ..Asked::default() }),
                trackers: 0.0,
                glide: None,
                buttons: Default::default(),
                drops: &[],
            });
            let more = l.favorites_more.expect("20 of them do not fit");
            assert!(!l.favorites.is_empty() && l.favorites.len() < widths.len());
            assert!(l.favorites.iter().all(|r| r.right() < more.x) && more.right() <= l.width);
            assert!((l.favorites[0].x - FAVORITES_MARGIN * scale).abs() <= 1.0, "they begin at the bar's start");
            assert_eq!(l.hit_test(more.center_x(), more.center_y(), &[]), Some(Hit::FavoritesMore));
            let bar = l.favorites_bar.unwrap();
            assert!(!l.is_drag_area(bar.x + 2.0, bar.center_y()), "the bar has a menu of its own");
            // The two buttons that may be there each have their place.
            let button = l.favorites_button.unwrap();
            assert_eq!(l.hit_test(button.center_x(), button.center_y(), &[]), Some(Hit::Favorites));
            // Downloads comes before all of them, as in Safari.
            let row = [l.downloads.unwrap(), button, l.share, l.new_tab, l.overview];
            assert!(row.windows(2).all(|p| (p[0].right() - p[1].x).abs() <= 1.0), "{row:?}");
        }
    }

    #[test]
    fn the_sidebar_under_the_marbles_is_pressed_and_never_moves_the_window() {
        for (mode, scale) in [(TabLayout::Separate, 1.0), (TabLayout::Separate, 1.5), (TabLayout::Compact, 1.0)] {
            for favorites_bar in [false, true] {
                let l = Layout::compute(LayoutInput { sidebar: true, favorites: favorites_bar.then_some(&[40.0, 60.0, 80.0][..]), ..input_of((1251.0 * scale) as u32, scale, mode, 3, 0) });
                let side = l.sidebar.unwrap();
                // The way back of an open list and its "…" are there, beside the tabs and the favorites.
                for x in [side.x + 24.0 * scale, side.center_x(), side.right() - 28.0 * scale] {
                    for y in [l.toolbar.height + 1.0, l.toolbar.height + 20.0 * scale, l.chrome.bottom() - 1.0, l.chrome.bottom() + 40.0] {
                        assert!(y < l.toolbar.height || !l.is_drag_area(x, y), "{mode:?} {scale} {favorites_bar}: {x}, {y}");
                    }
                }
                assert!(l.is_drag_area(side.center_x(), l.toolbar.height * 0.1), "beside the marbles it is held");
            }
        }
    }

    #[test]
    fn every_control_is_hit_where_it_is_drawn_and_the_rest_moves_the_window() {
        let l = layout(1200, 1.5, TabLayout::Separate, 2, 0);
        let centre = |r: RectF| (r.center_x(), r.center_y());
        let arrow = l.start.arrow.expect("the chevron's cell");
        for (rect, hit) in [
            (l.start.icon, Hit::Sidebar),
            (arrow, Hit::TabGroups),
            (l.back, Hit::Back),
            (l.forward, Hit::Forward),
            (l.page_menu, Hit::PageMenu),
            (l.reload, Hit::Reload),
            (l.address_text, Hit::Address),
            (l.share, Hit::Share),
            (l.new_tab, Hit::NewTab),
            (l.overview, Hit::Overview),
            (l.tab_close(1).unwrap(), Hit::TabClose(1)),
        ] {
            let (x, y) = centre(rect);
            assert_eq!(l.hit_test(x, y, &[]), Some(hit));
            assert!(!l.is_drag_area(x, y));
        }
        let audio = l.tab_audio(0).unwrap();
        let (x, y) = centre(audio);
        assert_eq!(l.hit_test(x, y, &[true, false]), Some(Hit::TabAudio(0)));
        assert_eq!(l.hit_test(x, y, &[false, false]), Some(Hit::Tab(0)));
        let gap = (l.address.right() + l.share.x) * 0.5;
        assert!(l.is_drag_area(gap, l.toolbar.center_y()));
        assert_eq!(l.hit_test(600.0, 600.0, &[]), None);
    }

    #[test]
    fn full_screen_gives_the_page_the_whole_window() {
        let l = Layout::compute(LayoutInput {
            width: 1200,
            height: 800,
            scale: 1.0,
            mode: TabLayout::Compact,
            tabs: 3,
            pinned: 0,
            active: 0,
            favorites: None,
            sidebar: true,
            sidebar_width: 240.0,
            full_screen: true,
            close_right: false,
            downloads: false,
            slide: None,
            extensions: &[],
            bar: plain_bar(),
            trackers: 0.0,
            glide: None,
            buttons: Default::default(),
            drops: &[],
        });
        assert!(!l.has_chrome() && l.sidebar.is_none());
        assert_eq!((l.page.x, l.page.y, l.page.height), (0.0, 0.0, 800.0));
    }

    #[test]
    fn the_extensions_share_the_glass_before_the_field_and_those_with_no_room_go_under_a_button() {
        for mode in [TabLayout::Separate, TabLayout::Compact, TabLayout::Vertical] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let lay = |width: f32, extensions: usize, privacy_button: bool| {
                    Layout::compute(LayoutInput {
                        width: (width * scale) as u32,
                        height: 800,
                        scale,
                        mode,
                        tabs: 1,
                        pinned: 0,
                        active: 0,
                        favorites: None,
                        sidebar: false,
                        sidebar_width: 240.0,
                        full_screen: false,
                        close_right: false,
                        downloads: true,
                        extensions: some_extensions(extensions),
                        bar: bar_of(mode, false, privacy_button, &[]),
                        trackers: 0.0,
                        glide: None,
                        buttons: Default::default(),
                        slide: None,
                        drops: &[],
                    })
                };
                let item = (ITEM_W * scale).round();
                let l = lay(1400.0, 3, false);
                assert_eq!((l.extensions.len(), l.extensions_more, l.lead.width), (3, None, item * 3.0));
                assert!(l.extensions.iter().enumerate().all(|(n, cell)| (cell.rect.x - l.lead.x - item * n as f32).abs() <= 1.0 && cell.rect.height == l.lead.height));
                assert!(l.lead.x >= l.nav_group.right() + GAP * scale - 1.0);
                if mode != TabLayout::Compact {
                    assert!(l.address.x >= l.lead.right() + GAP * scale - 1.0, "never closer than the others");
                }
                for (cell, id) in l.extensions.iter().zip(some_extensions(3)) {
                    let (x, y) = (cell.rect.center_x(), cell.rect.center_y());
                    assert_eq!(l.hit_test(x, y, &[]), Some(Hit::Extension(id)));
                    assert!(!l.is_drag_area(x, y));
                }
                // The shield comes first, in the same glass.
                let both = lay(1400.0, 2, true);
                assert_eq!((both.privacy.unwrap().x, both.extensions[0].rect.x), (both.lead.x, both.privacy.unwrap().right()));
                assert_eq!(both.lead.right(), both.extensions[1].rect.right());
                // Without any there is no capsule, and the field is where it was.
                assert_eq!(lay(1400.0, 0, false).lead, RectF::default());

                let many = lay(1000.0, 30, true);
                let more = many.extensions_more.expect("30 of them do not fit");
                assert!(!many.extensions.is_empty() && many.extensions.len() < 30);
                assert!((many.width - more.right() - EDGE * scale).abs() <= 1.0, "at the toolbar's end");
                assert!((more.x - many.actions_group.right() - GAP * scale).abs() <= 1.0);
                assert_eq!(many.hit_test(more.center_x(), more.center_y(), &[]), Some(Hit::MoreExtensions));
                assert!(many.lead.right() < many.actions_group.x && many.lead.x > many.nav_group.right());
                // However narrow the window, the field keeps its least, and none is lost.
                for width in (480..1400).step_by(23) {
                    let l = lay(width as f32, 5, true);
                    let under = l.placed.hidden.iter().filter(|hit| matches!(hit, Hit::Extension(_))).count();
                    assert_eq!(l.extensions.len() + under, 5, "{mode:?} {scale} {width}");
                    assert_eq!(l.extensions_more.is_some(), !l.placed.hidden.is_empty(), "{mode:?} {scale} {width}");
                    if mode != TabLayout::Compact && !l.extensions.is_empty() {
                        assert!(l.address.width >= FIELD_LEAST * scale - 2.0, "{mode:?} {scale} {width}: {:?} lead {:?} nav {:?} actions {:?}", l.address, l.lead, l.nav_group, l.actions_group);
                    }
                }
            }
        }
    }

    #[test]
    fn the_shield_stands_right_before_the_field_and_gives_way_to_it() {
        for mode in [TabLayout::Separate, TabLayout::Compact, TabLayout::Drops] {
            for scale in [1.0, 1.5, 2.0] {
                let lay = |width: f32, privacy_button: bool| {
                    Layout::compute(LayoutInput {
                        width: (width * scale) as u32,
                        height: 800,
                        scale,
                        mode,
                        tabs: 1,
                        pinned: 0,
                        active: 0,
                        favorites: None,
                        sidebar: false,
                        sidebar_width: 240.0,
                        full_screen: false,
                        close_right: false,
                        downloads: false,
                        extensions: &[],
                        bar: {
                            let kind = Kind { compact: mode == TabLayout::Compact, ..Kind::default() };
                            Toolbar::with(&kind, Asked { favorites: true, privacy: privacy_button, ..Asked::default() })
                        },
                        trackers: 0.0,
                        glide: None,
                        buttons: Default::default(),
                        slide: None,
                        drops: &[],
                    })
                };
                let l = lay(1400.0, true);
                let shield = l.privacy.expect("a wide window has room for it");
                assert_eq!((shield.width, shield.height), (l.back.width, l.nav_group.height));
                assert!(shield.x >= l.nav_group.right() && shield.right() <= l.address.x, "{mode:?} at {scale}");
                assert_eq!(l.hit_test(shield.center_x(), shield.center_y(), &[]), Some(Hit::Privacy));
                if mode != TabLayout::Compact {
                    // Safari 27.2 places FlexibleSpace after `[< | >]` so the lead/extensions sit
                    // immediately before the centred field, without pulling it off-centre.
                    assert!((l.address.x - (shield.right() + GAP * scale)).abs() <= 1.0, "{mode:?} at {scale}: shield={shield:?} addr={:?}", l.address);
                    assert_eq!(l.address, lay(1400.0, false).address, "the field stays in the middle");
                }
                let small = lay(620.0, true);
                assert!(small.privacy.is_none_or(|p| p.right() <= small.address.x && small.address.width >= FIELD_LEAST * scale - 1.0));
                assert_eq!(lay(520.0, true).privacy, None, "a narrow one keeps the field");
                assert_eq!(lay(1400.0, false).privacy, None);
            }
        }
    }
}
