//! The pictures a page shows, each at the very size it is drawn at.

use std::collections::{HashMap, HashSet};

use shell_core::IconBitmap;
use store_core::AppId;

use super::page::{Picture, Piece, What};

/// How large an app's icon is drawn for its square to be `square` pixels: around it is its shadow.
pub(super) fn icon_side(square: f32) -> u32 {
    let square = square.round().max(1.0);
    // With as many pixels on one side of the square as on the other.
    let beside = ((square / crate::icon_square::SQUARE - square) / 2.0).round();
    (square + 2.0 * beside) as u32
}

/// A picture and its size in pixels.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Want {
    /// An app's icon, on its square.
    Logo(AppId, u32),
    /// A picture that fills its frame, or that is `whole` inside it.
    Shot { of: Picture, wide: u32, high: u32, whole: bool },
}

impl Want {
    /// What a piece shows, drawn at `scale`.
    pub(super) fn of(piece: &Piece, scale: f32) -> Option<Self> {
        let px = |dips: f32| (dips * scale).round().max(1.0) as u32;
        match &piece.what {
            What::Logo(app) => Some(Self::Logo(app.clone(), icon_side(piece.at.width * scale))),
            What::Picture { of, whole, .. } => {
                Some(Self::Shot { of: of.clone(), wide: px(piece.at.width), high: px(piece.at.height), whole: *whole })
            }
            _ => None,
        }
    }
}

/// As many pixels as are kept: some four pages of pictures on a large display.
const MOST: usize = 24_000_000;

/// The pictures that came, and those on their way.
#[derive(Default)]
pub(super) struct Pictures {
    /// `None`: nobody has one.
    ready: HashMap<Want, (Option<IconBitmap>, u64)>,
    asked: HashSet<Want>,
    held: usize,
    clock: u64,
}

impl Pictures {
    pub(super) fn get(&self, want: &Want) -> Option<Option<&IconBitmap>> {
        self.ready.get(want).map(|(picture, _)| picture.as_ref())
    }

    /// Of `wanted`, those that nobody asked for yet. They are asked for from now on.
    pub(super) fn missing(&mut self, wanted: impl IntoIterator<Item = Want>) -> Vec<Want> {
        self.clock += 1;
        let mut missing = Vec::new();
        for want in wanted {
            match self.ready.get_mut(&want) {
                Some((_, used)) => *used = self.clock,
                None if self.asked.insert(want.clone()) => missing.push(want),
                None => {}
            }
        }
        missing
    }

    pub(super) fn came(&mut self, want: Want, picture: Option<IconBitmap>) {
        self.asked.remove(&want);
        self.held += picture.as_ref().map_or(0, |picture| picture.bgra_premul.len());
        self.ready.insert(want, (picture, self.clock));
        while self.held > MOST {
            // What was on no page for the longest goes first; what is on this one stays.
            let oldest = self.ready.iter().filter(|(_, (_, used))| *used < self.clock).min_by_key(|(_, (_, used))| *used);
            let Some(oldest) = oldest.map(|(want, _)| want.clone()) else { break };
            if let Some((Some(picture), _)) = self.ready.remove(&oldest) {
                self.held -= picture.bgra_premul.len();
            }
        }
    }

    /// Lets those go that could not be had, to be asked for again.
    pub(super) fn try_again(&mut self) {
        self.ready.retain(|_, (picture, _)| picture.is_some());
    }

    /// Every icon is out of date: Mako's own were turned on or off.
    pub(super) fn forget_logos(&mut self) {
        self.ready.retain(|want, _| !matches!(want, Want::Logo(..)));
        self.held = self.ready.values().filter_map(|(picture, _)| picture.as_ref()).map(|one| one.bgra_premul.len()).sum();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(name: &str) -> Want {
        Want::Logo(AppId::store(name), 1000)
    }

    #[test]
    fn a_picture_is_asked_for_once_and_the_old_ones_go() {
        let mut pictures = Pictures::default();
        assert_eq!(pictures.missing([want("a"), want("a")]), [want("a")]);
        assert!(pictures.missing([want("a")]).is_empty(), "it is on its way");
        assert_eq!(pictures.get(&want("a")), None);
        pictures.came(want("a"), None);
        assert_eq!(pictures.get(&want("a")), Some(None));
        pictures.try_again();
        assert_eq!(pictures.missing([want("a")]), [want("a")]);
        let large = || Some(IconBitmap::new(1000, 1000, vec![0; 1_000_000]));
        for at in 0..40 {
            pictures.missing([want(&format!("p{at}"))]);
            pictures.came(want(&format!("p{at}")), large());
        }
        assert!(pictures.held <= MOST);
        assert!(pictures.get(&want("p39")).is_some() && pictures.get(&want("p0")).is_none());
    }
}
