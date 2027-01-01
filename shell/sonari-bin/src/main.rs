#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Sonari entry point (`mako-sonari.exe`), Mako's web browser.
//!
//! Each launch opens a window with a tab for every address or file given on the command line,
//! or one new tab. All OS interop lives in `platform-windows`.

#[cfg(not(windows))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("mako-sonari currently targets Windows");
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use anyhow::Context;
    use platform_windows::{enable_per_monitor_v2, run_sonari_app, torrent_hands};

    let urls: Vec<String> = std::env::args().skip(1).collect();
    // Started by Sonari itself, for the torrents it brings: no window, and nothing of one.
    if urls.first().is_some_and(|arg| arg == sonari_torrents::FLAG) {
        let hands = sonari_torrents::Hands { vouch: torrent_hands::vouch, sparse: torrent_hands::make_sparse, room: torrent_hands::room };
        return sonari_torrents::run(hands).context("bringing torrents");
    }
    enable_per_monitor_v2();
    run_sonari_app(urls, env!("CARGO_PKG_VERSION")).context("running Sonari")
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn what_starts_the_torrents_is_what_is_heard() {
        assert_eq!(platform_windows::torrent_hands::TORRENTS_FLAG, sonari_torrents::FLAG);
    }

    const ICO: &[u8] = include_bytes!("../assets/mako-sonari.ico");

    #[test]
    fn app_icon_has_all_standard_windows_resolutions() {
        assert_eq!(u16::from_le_bytes([ICO[0], ICO[1]]), 0);
        assert_eq!(u16::from_le_bytes([ICO[2], ICO[3]]), 1);
        let count = usize::from(u16::from_le_bytes([ICO[4], ICO[5]]));
        let expected: &[u32] = &[16, 20, 24, 32, 40, 48, 64, 128, 256];
        assert_eq!(count, expected.len());

        let mut sizes = Vec::with_capacity(count);
        for index in 0..count {
            let dir = 6 + index * 16;
            let width = if ICO[dir] == 0 { 256 } else { u32::from(ICO[dir]) };
            let height = if ICO[dir + 1] == 0 { 256 } else { u32::from(ICO[dir + 1]) };
            assert_eq!(width, height, "icon entry {index} must be square");
            let len = u32::from_le_bytes([ICO[dir + 8], ICO[dir + 9], ICO[dir + 10], ICO[dir + 11]]) as usize;
            let off = u32::from_le_bytes([ICO[dir + 12], ICO[dir + 13], ICO[dir + 14], ICO[dir + 15]]) as usize;
            assert!(off + len <= ICO.len(), "icon entry {index} out of bounds");
            assert_eq!(&ICO[off..off + 8], b"\x89PNG\r\n\x1a\n", "icon entry {index} must be PNG");
            sizes.push(width);
        }
        sizes.sort_unstable();
        assert_eq!(sizes, expected);
    }

    /// Those of the lines of its menu in the taskbar, which Windows shows at 16 to 32 pixels.
    #[test]
    fn the_menus_icons_have_a_picture_for_each_size_a_menu_shows() {
        for ico in [include_bytes!("../assets/private.ico").as_slice(), include_bytes!("../assets/new-tab.ico").as_slice()] {
            assert_eq!(ico[..4], [0, 0, 1, 0]);
            let sides: Vec<u8> = ico[6..].chunks(16).take(usize::from(ico[4])).map(|line| line[0]).collect();
            for side in [16, 20, 24, 32, 48, 0] {
                assert!(sides.contains(&side), "{side}");
            }
        }
    }
}
