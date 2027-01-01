//! The pictures of what is chosen by how it looks: the gallery's widgets, the looks and the pages
//! ready made. Each is the very thing, made small over this very page, a few in each frame.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mako_ui::canvas::Canvas;
use mako_ui::geom::RectF;
use shell_core::i18n::Language;
use shell_core::sonari::start::{ClockFace, Kind, Material, Place, Shows, WidgetKind, WidgetLook};
use shell_core::{Appearance, IconBitmap};

use super::draw::PageLook;
use super::live::today;
use super::panel::{Row, Shown};
use super::{Item, StartData, View, gallery, sample};
use crate::sonari::SonariApp;
use crate::sonari::start_backdrop::{CoverKey, Glass, Piece};

/// How long they are made for in a frame.
const FOR: Duration = Duration::from_millis(3);
/// So many frames what is behind the glass is waited for, once.
const PATIENCE: u8 = 90;
/// How much smaller than on the page a widget is that shows a look, and the page seen round it.
const LOOK_PART: f32 = 0.42;
const LOOK_ROUND: f32 = 14.0;
/// How much of a page is seen on its card, across, in DIPs.
const PAGE_WIDE: f32 = 1120.0;
/// The corners of a card with some of the page on it.
pub(super) const CORNER: f32 = 10.0;

/// What a card's picture is made of.
struct Stage {
    /// How much smaller than on the page.
    part: f32,
    /// How large it is and what is on it, in the page's DIPs from its corner.
    room: (f32, f32),
    items: Vec<Item>,
    /// The page is seen round them. Otherwise the one there is takes all of it.
    page: bool,
}

/// All the pictures say the same with the same of these.
type Of = (Appearance, CoverKey, WidgetLook, u32, Language);

/// The cards' pictures, as they were last made.
#[derive(Default)]
pub(in crate::sonari) struct Previews {
    /// Each with the turn it was made in: one of a turn before is shown until there is another.
    pictures: HashMap<Shown, (IconBitmap, u32)>,
    turn: u32,
    of: Option<Of>,
    /// The picture some of them show.
    sample: HashMap<u64, IconBitmap>,
    /// So many times there was nothing at hand yet to draw their glass with.
    waited: u8,
    /// Counts those made.
    pub made: u64,
    /// Some that are seen are still to be made.
    pub due: bool,
}

impl Previews {
    pub(super) fn picture(&self, shown: Shown) -> Option<&IconBitmap> {
        self.pictures.get(&shown).map(|(picture, _)| picture)
    }
}

impl SonariApp {
    /// What a widget shows on a card: what it would on the page, or what it may one day.
    fn card_view(&self, kind: &WidgetKind, material: Material, data: &StartData) -> View {
        let (t, one) = (self.strings(), kind.kind());
        // Flat, some are Safari's own sections.
        if material == Material::Flat
            && let section @ View::Section(_) = self.view_in(0, kind, &Shows::default(), material)
        {
            return section;
        }
        let sample = sample::view(one, t, self.lang, today()).map(|view| match (view, kind) {
            (View::Clock { now, .. }, WidgetKind::Clock { face, .. }) => View::Clock { hands: *face == ClockFace::Hands, now },
            (view, _) => view,
        });
        sample.unwrap_or_else(|| match one {
            Kind::Folder => View::Tiles {
                title: t.widget_folder.to_string(),
                entries: data.favorites.iter().filter(|e| e.folder.is_none()).take(8).cloned().collect(),
                nothing: t.widget_nothing_yet.to_string(),
            },
            Kind::Shortcut => View::Shortcut(data.favorites.iter().find(|e| e.folder.is_none()).cloned()),
            _ => self.view(0, kind, &Shows::default()),
        })
    }

    fn stage(&self, shown: Shown, page: WidgetLook, data: &StartData) -> Stage {
        let item = |kind: &WidgetKind, place: RectF, look: WidgetLook, title: bool| Item {
            id: 0,
            kind: kind.kind(),
            place,
            look,
            title,
            grows: false,
            scroll: 0.0,
            view: self.card_view(kind, look.material(), data),
            shows: Shows::default(),
            pop: 1.0,
            lifted: false,
        };
        match shown {
            Shown::Widget(kind, size) => {
                let (w, h) = kind.size(size);
                let room = (w as f32, h as f32);
                let one = item(&WidgetKind::new(kind, today()), RectF::new(0.0, 0.0, room.0, room.1), page, true);
                Stage { part: gallery::part(kind, size), room, items: vec![one], page: false }
            }
            Shown::Look(_, preset) => {
                let (w, h) = gallery::seen(shown);
                let room = (w / LOOK_PART, h / LOOK_PART);
                let place = RectF::new(LOOK_ROUND, LOOK_ROUND, room.0 - LOOK_ROUND * 2.0, room.1 - LOOK_ROUND * 2.0);
                Stage { part: LOOK_PART, room, items: vec![item(&WidgetKind::Clock { face: ClockFace::Digital, seconds: false }, place, preset.on(page), true)], page: true }
            }
            Shown::Page(template) => {
                let (w, h) = gallery::seen(shown);
                let part = w / PAGE_WIDE;
                let whole = template.page(1, today());
                let place = |p: Place| RectF::new(p.x as f32 + PAGE_WIDE * 0.5, p.y as f32, p.w as f32, p.h as f32);
                let items = whole.widgets.iter().map(|w| item(&w.kind, place(w.place), w.look.over(page), w.title)).collect();
                Stage { part, room: (PAGE_WIDE, h / part), items, page: true }
            }
        }
    }

    /// Makes some of the pictures of the cards that are seen and have none yet, or one of before.
    pub(super) fn picture_cards(&mut self, data: &StartData) {
        let s = self.scale;
        let Some(cover) = self.start_backdrop.as_ref().map(|(key, _)| key.cover.clone()) else {
            return;
        };
        let page = self.board().map(|b| b.look).unwrap_or_default();
        let of: Of = (self.appearance, cover.clone(), page, s.to_bits(), self.lang);
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.previews.due = false;
        if !editing.panel_there() || editing.over {
            return;
        }
        let list = editing.geom.list;
        let mut seen: Vec<Shown> = Vec::new();
        for (row, rect) in editing.rows.iter().zip(&editing.geom.rows) {
            if let Row::Cards(cards) = row
                && rect.bottom() > list.y
                && rect.y < list.bottom()
            {
                seen.extend(cards.iter().map(|card| card.shown));
            }
        }
        if seen.is_empty() {
            return;
        }
        let previews = &mut editing.previews;
        if previews.of.as_ref() != Some(&of) {
            (previews.of, previews.waited, previews.turn) = (Some(of), 0, previews.turn + 1);
        }
        if previews.sample.is_empty() {
            previews.sample.insert(sample::PICTURE, sample::picture());
        }
        let turn = previews.turn;
        seen.retain(|shown| previews.pictures.get(shown).is_none_or(|(_, made)| *made != turn));
        let (began, count) = (Instant::now(), seen.len());
        let mut made = 0;
        for shown in seen {
            if made > 0 && began.elapsed() > FOR {
                break;
            }
            let Some(picture) = self.picture_card(shown, page, &cover, data) else {
                break;
            };
            if let Some(editing) = &mut self.editing {
                editing.previews.pictures.insert(shown, (picture, turn));
            }
            made += 1;
        }
        if let Some(editing) = &mut self.editing {
            editing.previews.made += made as u64;
            editing.previews.due = made < count;
        }
    }

    /// `None` while what is behind the glass is not at hand: soon, but it is not waited for without
    /// end.
    fn picture_card(&mut self, shown: Shown, page: WidgetLook, cover: &CoverKey, data: &StartData) -> Option<IconBitmap> {
        let (s, t, access) = (self.scale, self.strings(), self.access);
        let stage = self.stage(shown, page, data);
        let k = s * stage.part;
        let (w, h) = ((stage.room.0 * k).round().max(1.0), (stage.room.1 * k).round().max(1.0));
        // Over the middle of this very page.
        let region = RectF::new(((cover.page.0 as f32 - w) * 0.5).floor().max(0.0), ((cover.page.1 as f32 - h) * 0.5).floor().max(0.0), w, h);
        let on_card = |place: RectF| {
            let (x, y) = ((place.x * k).round(), (place.y * k).round());
            RectF::new(x, y, ((place.right() * k).round() - x).max(1.0), ((place.bottom() * k).round() - y).max(1.0))
        };
        let radius = |item: &Item, at: RectF| {
            let corner = if item.kind == Kind::Search && item.look.corner.is_none() { item.place.height * 0.5 } else { item.look.corner() };
            (corner * k).min(at.height * 0.5).min(at.width * 0.5)
        };
        let pieces: Vec<Piece> = stage
            .items
            .iter()
            .filter(|item| item.look.material().is_glass())
            .map(|item| {
                let at = on_card(item.place);
                Piece { rect: RectF { x: at.x + region.x, y: at.y + region.y, ..at }, radius: radius(item, at), look: item.look, over: false }
            })
            .collect();
        let mut picture = IconBitmap::new(w as u32, h as u32, vec![0u32; w as usize * h as usize]);
        if stage.page || !pieces.is_empty() {
            match self.backdrops.alone(cover, &Glass { pieces, scale: k, access }, region) {
                Some(glass) => picture = glass,
                None => {
                    let waited = &mut self.editing.as_mut()?.previews.waited;
                    if *waited < PATIENCE {
                        *waited += 1;
                        return None;
                    }
                    picture.bgra_premul.fill(if cover.dark { 0xFF_2C2C2E } else { 0xFF_F2F2F4 });
                }
            }
            let first = stage.items.first().map_or(0.0, |item| radius(item, on_card(item.place)));
            rounded(&mut picture, if stage.page { CORNER * s } else { first });
        }
        let palette = self.palette();
        let editing = self.editing.as_ref()?;
        // Smaller than words are read at, a page's widgets are drawn as small as they are.
        let small = stage.part < 0.2;
        let look = PageLook {
            strings: t,
            palette: &palette,
            scale: if small { k } else { s },
            icons: &self.site_icons,
            pictures: &editing.previews.sample,
            cover: editing.previews.sample.get(&sample::PICTURE),
            credit: None,
            inks: None,
            pressed: None,
            links: [0.0; 5],
        };
        let mut canvas = Canvas::new(&mut picture.bgra_premul, w as usize, h as usize);
        for item in &stage.items {
            let whole = self.scene.picture_of(item, data, &look);
            canvas.blit_bitmap(&whole, on_card(item.place), 1.0);
        }
        Some(picture)
    }
}

/// Leaves of `picture` what is inside its corners of `radius` pixels.
fn rounded(picture: &mut IconBitmap, radius: f32) {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let (hw, hh) = (w as f32 * 0.5, h as f32 * 0.5);
    let r = radius.clamp(0.0, hw.min(hh));
    for (n, pixel) in picture.bgra_premul.iter_mut().enumerate() {
        let (dx, dy) = (((n % w) as f32 + 0.5 - hw).abs() - hw + r, ((n / w) as f32 + 0.5 - hh).abs() - hh + r);
        let much = (0.5 - (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r)).clamp(0.0, 1.0);
        if much < 1.0 {
            *pixel = super::draw::faded(*pixel, much);
        }
    }
}
