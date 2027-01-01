//! What the tab overview needs of the engine: its pages' place in the window, and their pictures, as
//! large as a tile.

use super::super::picture::unbase64;
use super::*;

/// How wide a page's picture is without an overview to show it in: for a tab's card.
pub(super) const CARD_WIDE: u32 = 480;
/// And at most, however large the tiles are.
const MOST_WIDE: u32 = 1280;

/// Whether a wheel's message is of two fingers on the trackpad: Windows tells of them as of a wheel
/// with Ctrl, which nobody holds then.
pub(in super::super) fn is_pinch(keys: usize) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
    const MK_CONTROL: usize = 0x0008;
    // SAFETY: Reads the keyboard.
    keys & MK_CONTROL != 0 && unsafe { GetAsyncKeyState(i32::from(VK_CONTROL.0)) } >= 0
}

impl Web {
    /// Whether what a page says of two fingers is so: they were on it a moment ago.
    pub(in super::super) fn felt_fingers(&self) -> bool {
        self.fingers.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(500))
    }

    /// What the pages are in, over what the window draws.
    pub(in super::super) fn host(&self) -> Option<&ContainerVisual> {
        self.host.as_ref()
    }

    /// The pictures of pages are for tiles so many pixels wide (or high, for a page higher than it is
    /// wide) from now on. None, and they are for cards.
    pub(in super::super) fn picture_for_tiles(&self, wide: Option<f32>) {
        self.preview_most.set(wide.map_or(CARD_WIDE, |wide| (wide.ceil() as u32).clamp(CARD_WIDE, MOST_WIDE)));
    }

    /// Asks for a picture of what is seen of page `id`, which is in the window; it comes as
    /// [`Note::Preview`]. One taken of the window and not of the page's surface is there six times as
    /// soon, when nothing moves in the page.
    pub(in super::super) fn capture_seen(&self, id: u64) -> bool {
        let Some(view) = self.view(id) else {
            return false;
        };
        let (previews, wake, most) = (self.previews.clone(), self.wake, self.preview_most.get());
        let what = r#"{"format":"png","optimizeForSpeed":true,"fromSurface":false}"#;
        ask_devtools(view, "Page.captureScreenshot", what, move |answer| {
            let _ = std::thread::Builder::new().name("sonari-preview".into()).spawn(move || {
                let png = serde_json::from_str::<serde_json::Value>(&answer).ok().and_then(|answer| unbase64(answer.get("data")?.as_str()?));
                if let Some(image) = png.and_then(|png| image::decode_away(&png, most))
                    && let Ok(mut previews) = previews.lock()
                {
                    previews.push((id, image));
                    drop(previews);
                    wake.wake();
                }
            });
        });
        true
    }
}
