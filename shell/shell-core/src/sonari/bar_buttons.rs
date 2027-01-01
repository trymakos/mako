//! The buttons Safari's toolbar may have and does not come with: each is there only once the user
//! asks for it.

use serde::{Deserialize, Deserializer, Serialize};

/// One of them, in the order they stand in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarButton {
    StartPage,
    History,
    FavoritesBar,
    AutoFill,
    /// Two of them, one for smaller and one for larger.
    Zoom,
    SiteSettings,
    CopyLink,
    Mail,
    /// Reload and Stop, besides those of the field.
    Reload,
    Print,
    Inspector,
}

impl BarButton {
    pub const ALL: [Self; 11] = [
        Self::StartPage,
        Self::History,
        Self::FavoritesBar,
        Self::AutoFill,
        Self::Zoom,
        Self::SiteSettings,
        Self::CopyLink,
        Self::Mail,
        Self::Reload,
        Self::Print,
        Self::Inspector,
    ];
}

/// Those that were asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BarButtons(Vec<BarButton>);

impl BarButtons {
    pub fn all(&self) -> &[BarButton] {
        &self.0
    }

    pub fn has(&self, button: BarButton) -> bool {
        self.0.contains(&button)
    }

    pub fn set(&mut self, button: BarButton, on: bool) {
        self.0 = BarButton::ALL.into_iter().filter(|b| if *b == button { on } else { self.has(*b) }).collect();
    }
}

impl<'de> Deserialize<'de> for BarButtons {
    /// One that a later Sonari has is passed over, and so is what is no list.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let names = match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Array(names) => names,
            _ => Vec::new(),
        };
        let said: Vec<BarButton> = names.into_iter().filter_map(|name| serde_json::from_value(name).ok()).collect();
        Ok(Self(BarButton::ALL.into_iter().filter(|b| said.contains(b)).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_stand_in_their_order_whatever_order_they_were_asked_for_in() {
        let mut bar = BarButtons::default();
        assert!(bar.all().is_empty(), "none comes by itself");
        for button in [BarButton::Print, BarButton::History, BarButton::Print] {
            bar.set(button, true);
        }
        assert_eq!(bar.all(), [BarButton::History, BarButton::Print]);
        bar.set(BarButton::History, false);
        assert!(!bar.has(BarButton::History) && bar.has(BarButton::Print));
        let back: BarButtons = serde_json::from_str(&serde_json::to_string(&bar).unwrap()).unwrap();
        assert_eq!(back, bar);
    }

    #[test]
    fn a_file_with_what_is_not_known_keeps_the_rest() {
        let read = |raw: &str| serde_json::from_str::<BarButtons>(raw).unwrap();
        assert_eq!(read(r#"["print","teapot",3,"zoom","print"]"#).all(), [BarButton::Zoom, BarButton::Print]);
        assert_eq!(read("true"), BarButtons::default());
    }
}
