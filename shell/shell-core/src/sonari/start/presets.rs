//! Looks ready made: for a widget, for a page or for all of them.

use super::{Material, WidgetLook};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    Glass,
    Clear,
    Sea,
    Leaf,
    Dusk,
    Paper,
    Ink,
    Flat,
    Bare,
}

impl Preset {
    pub const ALL: [Self; 9] = [Self::Glass, Self::Clear, Self::Sea, Self::Leaf, Self::Dusk, Self::Paper, Self::Ink, Self::Flat, Self::Bare];

    /// Its material and colours. How deep the glass is and how round the corners are is no part of it.
    pub fn look(self) -> WidgetLook {
        let (material, tint, accent) = match self {
            Self::Glass => (Material::Glass, None, None),
            Self::Clear => (Material::Clear, None, None),
            Self::Sea => (Material::Tinted, Some(0x1F7FD6), Some(0x8FDBFF)),
            Self::Leaf => (Material::Tinted, Some(0x2C8F52), Some(0xC3F28B)),
            Self::Dusk => (Material::Tinted, Some(0xB8476F), Some(0xFFC46B)),
            Self::Paper => (Material::Solid, Some(0xF6F0E2), Some(0xB5522B)),
            Self::Ink => (Material::Solid, Some(0x17191F), Some(0xFFD257)),
            Self::Flat => (Material::Flat, None, None),
            Self::Bare => (Material::Bare, None, None),
        };
        WidgetLook { material: Some(material), tint, accent, ..WidgetLook::default() }
    }

    /// `look` in these clothes, as deep and as round as it is.
    pub fn on(self, look: WidgetLook) -> WidgetLook {
        WidgetLook { depth: look.depth, corner: look.corner, ..self.look() }
    }

    /// The one that `look` is, if it is one.
    pub fn of(look: WidgetLook) -> Option<Self> {
        let same = |one: &Self| {
            let own = one.look();
            (own.material(), own.tint, own.accent) == (look.material(), look.tint, look.accent)
        };
        Self::ALL.into_iter().find(same)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_told_from_the_others_however_deep_or_round() {
        let before = WidgetLook { depth: Some(150), corner: Some(8), tint: Some(0x123456), ..WidgetLook::default() };
        for one in Preset::ALL {
            let look = one.on(before);
            assert_eq!(Preset::of(look), Some(one));
            assert_eq!((look.depth, look.corner), (Some(150), Some(8)));
        }
        assert_eq!(Preset::of(WidgetLook::default()), Some(Preset::Glass));
        assert_eq!(Preset::of(before), None);
    }
}
