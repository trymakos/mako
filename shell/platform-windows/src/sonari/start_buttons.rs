//! What stands right after the marbles: the sidebar's button and, beside it, the arrow that opens
//! the Tab Groups' menu. Two controls, as in Safari: with no profile pill or group in front they
//! share one capsule; the group in front has a capsule of its own, with its name; a private window
//! says so there, and has no arrow. With the sidebar open the capsule is on it, as in macOS 27, and
//! has "Add Tab Group" before the icon in place of the arrow.
//!
//! With several profiles that second capsule is always there, in the profile's colour: its symbol,
//! and its name or that of the group in front ([`Face`]).

use mako_ui::canvas::{Canvas, ClipRect};
use mako_ui::color::with_alpha;
use mako_ui::geom::{RectF, inflate, inset_rect};
use mako_ui::text::FontFace;
use mako_ui::tokens::{ThemeTokens as Palette, Typography};

use super::glass::Weight;
use super::layout::{Hit, Layout};
use super::profile_face::Face;
use super::scene::{Scene, View};
use super::toolbar_marks::{Icon, ROOM, centring};

/// Sizes in DIPs. The sidebar's disk is as tall as every toolbar capsule.
const ICON_W: f32 = super::glass::ITEM;
/// Without a profile pill, the sidebar and its arrow share one capsule.
const BOTH_W: f32 = 63.0;
const ARROW_W: f32 = 36.0;
/// Between the icon's capsule and the group's.
const APART: f32 = 8.0;
/// In the group's capsule: before the name and all that is not name; the most it takes.
const NAME_X: f32 = 13.0;
const NAME_ROOM: f32 = 42.0;
const NAMED_MOST: f32 = 200.0;
/// In a profile's: the middle of its symbol, before the name, and all that is not name. With no room
/// for a name the symbol is alone.
const SYMBOL_X: f32 = 20.0;
const LABEL_X: f32 = 31.5;
/// What the profile pill adds around its symbol and name: the public build's compact capsule,
/// not the roomier 143-DIP "Personal" of the first Safari 27 capture. "Personal" now reads as
/// one compact pill beside the sidebar's disk, like Safari's Apple News pill.
const LABEL_ROOM: f32 = 59.0;
/// How tall the symbol is.
const SYMBOL: f32 = 14.0;
/// A private window's word: where it starts in the capsule, and what is after it.
const WORD_X: f32 = 40.0;
const WORD_AFTER: f32 = 11.0;
/// On the open sidebar: what is left between the capsule and the sidebar's edge.
const OPEN_EDGE: f32 = 10.0;

/// What stands beside the sidebar's icon while the sidebar is closed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Beside {
    /// The arrow, in the icon's own capsule.
    #[default]
    Arrow,
    /// The group in front: its name, this many pixels wide, and the arrow.
    Named(f32),
    /// The window's profile: its symbol, its name or the group's in front, this wide, and the arrow.
    Profile(f32),
    /// The word that says the window is private, this wide.
    Word(f32),
    /// The picker was taken out of the toolbar, or stands elsewhere in it.
    Nothing,
}

/// Where they are, in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct StartButtons {
    /// The capsule the icon is in, and the icon's own part of it.
    pub button: RectF,
    pub icon: RectF,
    /// The capsule of the group in front, or of the profile.
    pub group: Option<RectF>,
    /// That capsule starts with the profile's symbol.
    pub symbol: bool,
    /// Where the arrow answers.
    pub arrow: Option<RectF>,
    /// "Add Tab Group", on the open sidebar.
    pub add: Option<RectF>,
    /// It has that button there: a private window has no groups.
    pub adds: bool,
    /// How far open the sidebar is, 0 to 1: the arrow and the group's capsule go as it opens.
    pub open: f32,
}

impl StartButtons {
    /// `room` is what they may take with the sidebar closed, and `sidebar_w` how wide it is when
    /// open.
    pub(super) fn place(beside: Beside, room: RectF, sidebar_w: f32, open: f32, s: f32) -> Self {
        let RectF { x, y: top, width: room, height } = room;
        let to = |a: f32, b: f32| a + (b - a) * open;
        let snap = |x: f32, w: f32| RectF::new(x.round(), top, w.round().max(0.0), height);
        let shown = 1.0 - open;
        let adds = !matches!(beside, Beside::Word(_));
        // The icon's part, and before it that of "Add Tab Group".
        let opened = if adds { ICON_W * 2.0 } else { ICON_W } * s;
        let at = to(x, sidebar_w - OPEN_EDGE * s - opened);
        // Without a profile pill Safari keeps the sidebar and its chevron in one 63-DIP capsule;
        // the hover lights only the cell under the pointer. (The user's own Safari 27.2 capture
        // with a single profile shows this shared capsule, 65 px wide.)
        let whole = match beside {
            Beside::Arrow => BOTH_W * s,
            Beside::Word(word) if (WORD_X + WORD_AFTER) * s + word <= room => (WORD_X + WORD_AFTER) * s + word,
            Beside::Word(_) | Beside::Named(_) | Beside::Profile(_) | Beside::Nothing => ICON_W * s,
        };
        let button = snap(at, whole * shown + opened * open);
        let icon = snap(at + (opened - ICON_W * s) * open, ICON_W * s);
        let mut out = Self { button, icon, adds, open, ..Self::default() };
        match beside {
            Beside::Arrow if open < 1.0 => {
                let wide = (ARROW_W * s).round().min(button.width);
                out.arrow = Some(RectF::new(button.right() - wide, top, wide, height));
            }
            Beside::Named(name) | Beside::Profile(name) if open < 1.0 => {
                out.symbol = matches!(beside, Beside::Profile(_));
                // A window too narrow for the name keeps the arrow, or the profile's symbol.
                let wide = (name + if out.symbol { LABEL_ROOM } else { NAME_ROOM } * s).min(NAMED_MOST * s).min(room - (ICON_W + APART) * s).max(ARROW_W * s);
                let group = snap(button.right() + APART * s * shown, wide * shown);
                out.group = Some(group);
                out.arrow = Some(group);
            }
            _ => {}
        }
        out.add = out.adding().filter(|_| open >= 1.0).map(|(cell, _)| cell);
        out
    }

    /// The toolbar without them.
    pub(super) fn none(open: f32) -> Self {
        Self { open, ..Self::default() }
    }

    /// How wide the groups' picker is where it stands by itself, and the least of it. It goes as the
    /// sidebar opens, which has the groups in it.
    pub(super) fn picker(beside: Beside, open: f32, s: f32) -> (f32, f32) {
        let least = ARROW_W * s;
        let wide = match beside {
            Beside::Named(name) => (name + NAME_ROOM * s).min(NAMED_MOST * s).max(least),
            Beside::Profile(name) => (name + LABEL_ROOM * s).min(NAMED_MOST * s).max(least),
            Beside::Arrow | Beside::Word(_) | Beside::Nothing => least,
        };
        ((wide * (1.0 - open)).round(), (least * (1.0 - open)).round())
    }

    /// The picker is at `at`, away from the sidebar's button.
    pub(super) fn apart(&mut self, at: Option<RectF>, beside: Beside) {
        let at = at.filter(|_| self.open < 1.0);
        self.symbol = at.is_some() && matches!(beside, Beside::Profile(_));
        (self.group, self.arrow) = (at, at);
    }

    /// "Add Tab Group" as the sidebar opens: its part of the capsule, and how much of it is there.
    fn adding(&self) -> Option<(RectF, f32)> {
        let there = ((self.open - 0.6) / 0.4).clamp(0.0, 1.0);
        (self.adds && there > 0.0).then_some((RectF { width: self.icon.width, ..self.button }, there))
    }

    /// Where the last of them ends.
    pub(super) fn right(&self) -> f32 {
        self.group.unwrap_or(self.button).right().max(self.button.right())
    }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if self.add.is_some_and(|r| r.contains(x, y)) {
            return Some(Hit::AddGroup);
        }
        // While the sidebar moves only its own button answers.
        if self.open > 0.0 {
            return self.icon.contains(x, y).then_some(Hit::Sidebar);
        }
        if let Some(arrow) = self.arrow.filter(|r| r.contains(x, y)) {
            // Where the two meet each takes half.
            return Some(if x < (self.icon.right() + arrow.x) * 0.5 { Hit::Sidebar } else { Hit::TabGroups });
        }
        self.button.contains(x, y).then_some(Hit::Sidebar)
    }

    /// The name of the group in front, or of the profile, goes here.
    fn name(&self, s: f32) -> Option<RectF> {
        let group = self.group?;
        let (before, all) = if self.symbol { (LABEL_X, LABEL_ROOM) } else { (NAME_X, NAME_ROOM) };
        let x = group.x + before * s;
        let room = group.right() - (all - before) * s - x;
        (room >= 12.0 * s).then(|| RectF::new(x, group.y, room, group.height))
    }

    /// The rounded rectangle a control lights up in, and gets its focus ring round.
    pub(super) fn well(&self, hit: Hit) -> Option<RectF> {
        match hit {
            Hit::Sidebar => Some(self.icon).filter(|r| r.width > 0.0),
            Hit::TabGroups => self.arrow,
            Hit::AddGroup => self.add,
            _ => None,
        }
    }
}

/// How much of what goes as the sidebar opens is still there.
pub(super) fn left_of(open: f32) -> f32 {
    (1.0 - open * 2.5).clamp(0.0, 1.0)
}

/// The two controls of the toolbar's start as a [`View`] has them.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct StartView<'a> {
    /// The name of the group in front or of the profile, or the private window's word.
    pub name: &'a str,
    /// The sidebar's button does nothing now (the tab overview is over all).
    pub disabled: bool,
    /// The one whose menu is open.
    pub open: Option<Hit>,
    /// The one with the keyboard.
    pub focus: Option<Hit>,
    /// What the window's profile is told by, when there are several.
    pub face: Option<Face>,
    /// Whether the sidebar is dark, when the toolbar may not be as it is: open, the buttons are there.
    pub side_dark: Option<bool>,
    /// The sidebar's own colour, when it is not the one every sidebar has.
    pub side_tone: Option<u32>,
    /// The page in front is a Start Page of one colour, with nothing of its own behind it.
    pub flat: bool,
}

impl StartView<'_> {
    /// What the capsule of the profile is full of, in a window that is in `front` or behind. None
    /// when there is none, or it is of glass as any other.
    pub(super) fn capsule(&self, palette: &Palette, front: bool) -> Option<u32> {
        self.face?.capsule(palette, front)
    }
}

impl Scene {
    /// The start of the toolbar over its glass.
    pub(super) fn draw_start_buttons(&mut self, canvas: &mut Canvas<'_>, layout: &Layout, view: &View<'_>, palette: &Palette) {
        let s = layout.scale;
        let at = layout.start;
        let start = view.start;
        let front = view.lights.state.focused;
        let dark = start.side_dark.filter(|_| at.open >= 0.5).unwrap_or(palette.dark);
        let ink = |weight: Weight, enabled: bool| super::glass::ink(dark, weight, enabled, front);
        let (whole, sidebar) = (ink(Weight::Strong, true), ink(Weight::Strong, !start.disabled));
        let shown = left_of(at.open);
        let full = start.capsule(palette, front);
        if let Some((capsule, fill)) = at.group.zip(full).filter(|_| shown > 0.0) {
            let motion = view.buttons.motion(Hit::TabGroups);
            let held = if start.open == Some(Hit::TabGroups) { 1.0 } else { motion.press.clamp(0.0, 1.0) };
            let capsule = inflate(capsule, motion.press.clamp(-0.3, 1.2) * 1.5 * s);
            let lit = (0.1 * motion.hover.clamp(0.0, 1.0)).max(0.2 * held);
            super::glass::full(canvas, capsule, super::profile_face::lighter(fill, lit), shown);
        }
        for hit in [Hit::Sidebar, Hit::TabGroups, Hit::AddGroup] {
            let Some(well) = at.well(hit).filter(|_| !view.toolbar.is_away(hit)) else {
                continue;
            };
            if hit == Hit::Sidebar && start.disabled || hit == Hit::TabGroups && at.open > 0.0 {
                continue;
            }
            let motion = view.buttons.motion(hit);
            let held = if start.open == Some(hit) { 1.0 } else { motion.press };
            if hit != Hit::TabGroups || full.is_none() {
                super::glass::whole_well(canvas, well, motion.hover, held, dark);
            }
            if start.focus == Some(hit) {
                canvas.focus_ring(inset_rect(well, 3.0 * s), well.height * 0.5 - 3.0 * s, with_alpha(palette.blue, 0.85), s);
            }
        }
        if at.icon.width > 0.0 {
            self.marks.draw(canvas, Icon::Sidebar, at.icon.center_x() - ICON_W * 0.5 * s, at.icon.y, sidebar, s);
        }
        if let Some((add, there)) = at.adding() {
            super::group_marks::add_group(canvas, add.center_x(), add.center_y(), with_alpha(whole, there), s);
        }
        if shown <= 0.0 || view.toolbar.is_away(Hit::TabGroups) {
            return;
        }
        let size = (Typography::BODY * s).round();
        // White on a colour, the toolbar's own on glass.
        let over = start.face.zip(full).map_or(ink(Weight::Full, true), |(face, _)| face.ink(palette.dark, front));
        let name = at.name(s);
        if let Some((group, face)) = at.group.zip(start.face).filter(|_| at.symbol) {
            let cx = if name.is_some() { group.x + SYMBOL_X * s } else { group.center_x() };
            self.profile_marks.draw(canvas, face.symbol, (cx, group.center_y()), SYMBOL * s, with_alpha(over, shown));
        }
        if let Some(name) = name {
            let face = if at.symbol { FontFace::Semibold } else { FontFace::Regular };
            self.text.draw_text_in_rect(canvas, start.name, name, face, size, with_alpha(over, shown));
        } else if view.private && at.button.width > at.icon.width + 8.0 * s {
            let x = at.button.x + WORD_X * s;
            let word = RectF::new(x, at.button.y, at.button.right() - x, at.button.height);
            let mut inside = canvas.with_clip(ClipRect::from_rect_f(word));
            self.text.draw_text_in_rect(&mut inside, start.name, RectF { width: word.width + 40.0 * s, ..word }, FontFace::Semibold, size, with_alpha(ink(Weight::Full, true), 0.55 * shown));
        }
        if let Some(arrow) = at.arrow.filter(|_| !at.symbol || name.is_some()) {
            // While the sidebar opens the arrow's own disk fades and narrows with it; keep its
            // chevron centred in that disk instead of pinning it to a right edge that no longer
            // has the full 36-DIP room. Groups with a name are wider and keep the right-aligned
            // chevron Safari gives them.
            let room = ROOM * s;
            let x = if arrow.width < room - 0.5 {
                arrow.center_x() - room * 0.5 + centring(s) * s
            } else {
                arrow.right() - room + centring(s) * s
            };
            self.marks.draw(canvas, Icon::Chevron, x, arrow.y, with_alpha(over, shown), s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(beside: Beside, open: f32, s: f32) -> StartButtons {
        StartButtons::place(beside, RectF::new(86.0 * s, 8.0 * s, 600.0 * s, 36.0 * s), 264.0 * s, open, s)
    }

    #[test]
    fn the_icon_and_the_arrow_share_one_capsule_like_safari() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            let b = at(Beside::Arrow, 0.0, s);
            assert!(b.group.is_none() && b.arrow.is_some());
            let arrow = b.arrow.expect("the arrow's cell of the capsule");
            assert!((b.button.width - 63.0 * s).abs() <= 1.0 && b.button.height == 36.0 * s);
            assert!((arrow.width - 36.0 * s).abs() <= 1.0 && arrow.height == 36.0 * s);
            assert!((arrow.right() - b.button.right()).abs() <= 0.6);
            assert!(b.add.is_none());
            let y = b.button.center_y();
            assert_eq!(b.hit(b.button.x + 18.0 * s, y), Some(Hit::Sidebar));
            assert_eq!(b.hit(b.button.x + 33.0 * s, y), Some(Hit::TabGroups));
            assert_eq!(b.hit(b.button.x + 1.0, y), Some(Hit::Sidebar));
            assert_eq!(b.hit(b.button.right() - 1.0, y), Some(Hit::TabGroups));
            assert_eq!(b.hit(arrow.right() + 1.0, y), None);
            let (icon, arrow) = (b.well(Hit::Sidebar).unwrap(), b.well(Hit::TabGroups).unwrap());
            assert!((icon.width - 36.0 * s).abs() <= 1.0 && (arrow.width - 36.0 * s).abs() <= 1.0);
            assert!((icon.right() - arrow.x - 9.0 * s).abs() <= 1.0, "the two hover cells overlap by the arrow's tail");
        }
    }

    #[test]
    fn a_group_in_front_has_its_name_in_a_capsule_of_its_own() {
        let b = at(Beside::Named(54.0), 0.0, 1.0);
        let group = b.group.unwrap();
        assert_eq!((b.button.width, group.width), (36.0, 96.0));
        assert_eq!(group.x - b.button.right(), 8.0);
        assert_eq!(b.right(), group.right());
        assert_eq!(b.hit(group.x + 2.0, group.center_y()), Some(Hit::TabGroups), "all of it opens the menu");
        assert_eq!(b.hit(b.button.right() + 4.0, group.center_y()), None);
        assert_eq!(b.name(1.0).unwrap().width, 54.0);
        // A long name is cut at 200, and in a narrow window the arrow stays.
        assert_eq!(at(Beside::Named(400.0), 0.0, 1.0).group.unwrap().width, 200.0);
        let narrow = StartButtons::place(Beside::Named(400.0), RectF::new(86.0, 8.0, 60.0, 36.0), 264.0, 0.0, 1.0);
        assert_eq!(narrow.group.unwrap().width, 36.0);
        assert!(narrow.name(1.0).is_none());
    }

    #[test]
    fn a_private_window_has_its_word_and_no_groups() {
        let b = at(Beside::Word(47.0), 0.0, 1.0);
        assert_eq!(b.button.width, 98.0);
        assert!(b.arrow.is_none() && b.group.is_none());
        assert_eq!(b.hit(b.button.right() - 2.0, b.button.center_y()), Some(Hit::Sidebar));
        let open = at(Beside::Word(47.0), 1.0, 1.0);
        assert!(open.add.is_none(), "no Add Tab Group either");
        assert_eq!((open.button.x, open.button.right()), (218.0, 254.0), "a disk with the icon alone");
    }

    #[test]
    fn on_the_open_sidebar_there_is_the_icon_and_add_tab_group() {
        for beside in [Beside::Arrow, Beside::Named(80.0), Beside::Profile(56.0)] {
            let b = at(beside, 1.0, 1.0);
            assert!(b.arrow.is_none() && b.group.is_none());
            // As in Safari 27: one capsule 10 from the sidebar's edge, in two equal parts.
            assert_eq!((b.button.width, b.button.height, b.button.right()), (72.0, 36.0, 254.0));
            assert_eq!((b.icon.x, b.icon.right()), (218.0, 254.0));
            let add = b.add.unwrap();
            assert_eq!((add.x, add.right()), (182.0, 218.0));
            assert_eq!((b.well(Hit::Sidebar), b.well(Hit::AddGroup)), (Some(b.icon), Some(add)));
            assert_eq!(b.hit(add.center_x(), add.center_y()), Some(Hit::AddGroup));
            assert_eq!(b.hit(b.icon.center_x(), add.center_y()), Some(Hit::Sidebar));
        }
    }

    #[test]
    fn a_profile_has_its_symbol_and_its_name_in_one_capsule() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            // "Trabalho" is 54 wide in Mako iPanema; the compact profile pill adds 59, so 113.
            let b = at(Beside::Profile(54.0 * s), 0.0, s);
            let capsule = b.group.unwrap();
            assert!((capsule.width - 113.0 * s).abs() <= 1.0 && (capsule.x - b.button.right() - 8.0 * s).abs() <= 1.0);
            assert!((b.name(s).unwrap().x - capsule.x - 31.5 * s).abs() < 0.1 && (b.name(s).unwrap().width - 54.0 * s).abs() <= 1.0);
            for x in [capsule.x + 1.0, capsule.center_x(), capsule.right() - 1.0] {
                assert_eq!(b.hit(x, capsule.center_y()), Some(Hit::TabGroups), "all of it opens the menu");
            }
        }
        // A long name is cut at 200, and in a narrow window the symbol stays, alone.
        assert_eq!(at(Beside::Profile(400.0), 0.0, 1.0).group.unwrap().width, 200.0);
        let narrow = StartButtons::place(Beside::Profile(54.0), RectF::new(86.0, 8.0, 60.0, 36.0), 264.0, 0.0, 1.0);
        assert_eq!(narrow.group.unwrap().width, 36.0);
        assert!(narrow.name(1.0).is_none() && narrow.symbol);
    }

    #[test]
    fn opening_the_sidebar_never_makes_them_jump() {
        for beside in [Beside::Arrow, Beside::Named(150.0), Beside::Profile(120.0), Beside::Word(47.0)] {
            let mut last = at(beside, 0.0, 1.0);
            for n in 1..=200 {
                let b = at(beside, n as f32 / 200.0, 1.0);
                assert!((b.icon.x - last.icon.x).abs() <= 2.0 && (b.right() - last.right()).abs() <= 3.0, "{beside:?} at {n}");
                assert!(b.icon.right() <= b.right() + 0.5);
                last = b;
            }
        }
    }
}
