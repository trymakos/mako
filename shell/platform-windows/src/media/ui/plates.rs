//! Which pieces of glass there are now, and how much of each.
//!
//! Over a film or a picture that the display's card shows, the card draws them; over anything else
//! the window does. Both go by this list, and what lies on the glass is drawn where it says.

use shell_core::DockTheme;
use shell_ui::RectF;

use super::layout::{Layout, PLAYLIST_RADIUS};
use crate::glass_menu::gpu::GlassTile;
use crate::media::hud_glass::{HudLook, Pane};

/// What a piece of glass is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Of {
    /// The one of the layout's slabs with that number.
    Controls(usize),
    List,
    /// The preview over the timeline.
    Preview,
    Message,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plate {
    pub of: Of,
    pub rect: RectF,
    pub radius: f32,
    /// How much of it is there, `0..=1`.
    pub shown: f32,
    /// Those of the same one are drawn at once.
    group: u8,
}

/// How much of everything is there now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct There {
    pub controls: f32,
    pub list: f32,
    pub preview: Option<(RectF, f32)>,
    pub message: Option<RectF>,
}

/// How round the preview over the timeline is.
pub(crate) fn preview_radius(layout: &Layout, preview: RectF) -> f32 {
    (14.0 * layout.scale).round().min(preview.height * 0.5)
}

/// How far `a` and `b` lie on each other, `0..=1`: all the way once that is as much as a button.
fn meet(a: RectF, b: RectF, s: f32) -> f32 {
    let across = a.right().min(b.right()) - a.x.max(b.x);
    let down = a.bottom().min(b.bottom()) - a.y.max(b.y);
    (across.min(down) / (24.0 * s)).clamp(0.0, 1.0)
}

/// All that show, the ones on top last.
pub(crate) fn plates(layout: &Layout, there: &There) -> Vec<Plate> {
    let mut plates = Vec::with_capacity(layout.slabs.len() + 3);
    let mut add = |of, rect, radius, shown: f32, group| {
        if shown > 0.01 {
            plates.push(Plate { of, rect, radius, shown: shown.min(1.0), group });
        }
    };
    for (i, slab) in layout.slabs.iter().enumerate() {
        // What the preview would lie on makes way for it.
        let under = there.preview.map_or(0.0, |(preview, shown)| {
            shown.clamp(0.0, 1.0) * meet(preview, slab.rect, layout.scale)
        });
        let left = 1.0 - under;
        add(Of::Controls(i), slab.rect, slab.radius, there.controls * left, slab.group);
    }
    let round = (PLAYLIST_RADIUS * layout.scale).round();
    add(Of::List, layout.playlist_drawer, round, f32::from(u8::from(there.list > 0.01)), 100);
    if let Some((rect, shown)) = there.preview {
        add(Of::Preview, rect, preview_radius(layout, rect), shown * there.controls, 101);
    }
    if let Some(rect) = there.message {
        add(Of::Message, rect, rect.height * 0.5, 1.0, 102);
    }
    plates
}

/// `plates` for the display's card, on something that is `by` times as large as the window, across
/// and down.
pub(crate) fn look_of(
    plates: &[Plate],
    theme: DockTheme,
    scale: f32,
    ground: u32,
    by: (f32, f32),
) -> HudLook {
    let mut panes: Vec<(u8, Pane)> = Vec::new();
    for plate in plates {
        let rect = plate.rect;
        let tile = GlassTile {
            center: [rect.center_x() * by.0, rect.center_y() * by.1],
            half_size: [rect.width * 0.5 * by.0, rect.height * 0.5 * by.1],
            radius: plate.radius * by.0.min(by.1),
            lift: 0.0,
        };
        let near = panes
            .iter_mut()
            .find(|(group, pane)| *group == plate.group && pane.shown == plate.shown);
        match near {
            Some((_, pane)) => pane.tiles.push(tile),
            None => panes.push((plate.group, Pane { tiles: vec![tile], shown: plate.shown })),
        }
    }
    let panes = panes.into_iter().map(|(_, pane)| pane).collect();
    HudLook { theme, scale, ground, panes }
}

#[cfg(test)]
mod tests {
    use super::super::layout::{Control, LayoutInput, tests::film};
    use super::*;

    const ALL: There = There { controls: 1.0, list: 0.0, preview: None, message: None };

    #[test]
    fn the_preview_puts_away_what_it_would_lie_on_and_nothing_else() {
        let layout = Layout::compute(film((1040.0, 640.0), 1.0));
        assert_eq!(plates(&layout, &ALL).len(), layout.slabs.len());
        let preview = layout.scrub_popover_rect(1.0, true, 240, 135, false);
        let shown = |much: f32| {
            let there = There { preview: Some((preview, much)), ..ALL };
            let all = plates(&layout, &there);
            let of = |control| {
                let rect = layout.slab_of(control).unwrap().rect;
                all.iter().find(|plate| plate.rect == rect).map_or(0.0, |plate| plate.shown)
            };
            let on_it = all.iter().find(|plate| plate.of == Of::Preview).unwrap().shown;
            [of(Control::SpeedMenu), of(Control::SeekBar), of(Control::PlayPause), on_it]
        };
        assert_eq!(shown(1.0), [0.0, 1.0, 1.0, 1.0]);
        assert_eq!(shown(0.25), [0.75, 1.0, 1.0, 0.25]);
    }

    #[test]
    fn nothing_is_there_while_the_controls_are_hidden_but_what_does_not_hide() {
        let layout = Layout::compute(LayoutInput {
            playlist_progress: 0.4,
            hud_alpha: 0.0,
            ..film((1040.0, 640.0), 1.0)
        });
        let message = RectF::new(400.0, 50.0, 200.0, 32.0);
        let there = There { controls: 0.0, list: 0.4, message: Some(message), ..ALL };
        let left: Vec<_> = plates(&layout, &there).iter().map(|plate| plate.of).collect();
        assert_eq!(left, [Of::List, Of::Message]);
    }

    #[test]
    fn the_card_gets_what_is_near_together_and_as_large_as_what_it_draws_on() {
        let layout = Layout::compute(film((1040.0, 640.0), 1.0));
        let look = look_of(&plates(&layout, &ALL), DockTheme::dark(), 1.0, 0, (0.5, 2.0));
        assert_eq!(look.panes.len(), 4);
        let all: usize = look.panes.iter().map(|pane| pane.tiles.len()).sum();
        assert_eq!(all, layout.slabs.len());
        let play = layout.slab_of(Control::PlayPause).unwrap().rect;
        let tile = look.panes.iter().flat_map(|pane| &pane.tiles).find(|tile| {
            tile.center == [play.center_x() * 0.5, play.center_y() * 2.0]
        });
        assert_eq!(tile.unwrap().half_size, [19.0, 76.0]);
        assert!(plates(&layout, &There { controls: 0.0, ..ALL }).is_empty());
    }
}
