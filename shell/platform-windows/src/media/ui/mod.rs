//! Native Mako Media application host (`mako-media.exe`) built on `MakoAppWindow`.
//!
//! Coordinates:
//! - [`crate::media::FfmpegMediaBackend`] (demux + `D3D11VA` zero-copy video + audio decode)
//! - [`crate::media::VideoPresenter`] (`SwapChainLayer` below Mako's translucent UI overlay)
//! - [`crate::media::WasapiAudioSink`] + [`media_core::MasterClock`] + [`media_core::FrameScheduler`]
//! - [`crate::media::SubtitleEngine`] + sidecar auto-discovery + embedded subtitle messages
//! - [`crate::media::ThumbnailWorker`] + [`media_core::ScrubPreviewState`]
//! - Mako's single native Liquid Glass menu (`show_glass_menu` + `GlassMenuEntry`)
//! - Persisted [`media_core::MediaPreferences`] (`%APPDATA%\MakoShell\media.json`) and live theme/DPI

pub(crate) mod layout;
mod plates;
pub(crate) mod scene;
mod signs;
pub(crate) mod still;
mod words;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mako_chrome::{ChromeAction, ChromeAnimation, ChromeHitTarget};
use mako_ui::motion::{DampedSpring, MotionPreference, SpringSpec};
use mako_ui::text::TextEngine;
use mako_ui::tokens::ThemeTokens;
use mako_ui::widgets::chrome::Lights;
use media_core::kinds::{self, Kind, kind_of};
use media_core::look::Fit;
use media_core::playback::PLAYBACK_SPEED_PRESETS;
use media_core::{
    AspectRatioMode, AudioFormat, AudioSink, BackendEvent, DecodeLimits, DecoderMode,
    FrameDecision, FrameScheduler, MasterClock, MediaBackend, MediaError, MediaMetadata,
    MediaPreferences, PREVIOUS_RESTART_THRESHOLD_US, PlaybackEffect, PlaybackSession,
    PlaybackSpeed, PlaybackState, Playlist, PreviousAction, RepeatMode, ScrubAction,
    ScrubPreviewState, SeekGeneration, SeekTarget, SubtitleFormat, SubtitleStyle, SyncSource,
    THUMBNAIL_MAX_HEIGHT, THUMBNAIL_MAX_WIDTH, ThumbnailImage, TrackId, TrackInventory, TrackSelection,
    TransportCommand, VideoSink, discover_sidecar_subtitles, fit_thumbnail_dimensions,
};
use shell_core::i18n::{Language, MediaStrings, fill, media_strings_in};
use shell_core::{
    Appearance, DockConfig, DockTheme, DockThemeMode, MonitorMetrics, ScreenRect,
    set_active_language,
};
use shell_ipc::MediaMessage;
use shell_ports::{FontSourcePort, PortError, SystemFonts};
use shell_ui::{AnchorPlacement, GlassMenuEntry, GlassMenuIcon, RectF};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, SetThreadExecutionState};

use self::layout::{
    Control, Layout, LayoutInput, PLAYLIST_ROW_H_DIP, StillControls, StillKind, format_speed,
};
use self::plates::{There, look_of, plates};
use self::scene::{
    MediaScene, MediaView, Preview, control_bounds, controls_bounds, ground, hud_capsule_bounds,
    is_glass_dark, list_bounds, plate_bounds, status_banner_band, top_bar_bounds, whole_glass,
};
use self::still::{Shown, StillView};
use crate::app_kit::damage::Damage;
use crate::app_kit::file_dialog::pick_open_path;
use crate::app_kit::input::system_prefers_reduced_motion;
use crate::app_window::{
    AppWakeHandle, AppWindowConfig, AppWindowEvent, AppWindowHandler, MakoAppWindow, ModalTask,
    WinCursor, WinModifiers, standard_chrome_hit_test, vk, windows_apps_use_dark_theme,
};
use crate::display_clock::display_period;
use crate::dpi::{displays, pointer_monitor_metrics};
use crate::finder_fonts::Win32FontSource;
use crate::finder_ipc::MediaIpcServer;
use crate::finder_window::{
    MenuCapture, refresh_menu_capture_wallpaper, start_menu_capture, wait_for_menu_capture,
};
use crate::glass_menu::{GlassBackdropContext, gpu, show_glass_menu};
use crate::media::cover::{self, Cover};
use crate::media::hud_glass::HudLook;
use crate::media::still::{Failure, kind_of_file};
use crate::media::still_layer::{Ground, StillLayer};
use crate::media::subtitles::SubtitlePaintKey;
use crate::media::thumbnail_worker::STAND_IN_US;
use crate::media::{
    AdaptiveMediaBackend, AudioClockShared, DecodedVideoFrame, MediaSmtcPublisher, SmtcCommand,
    SmtcMetadata, SmtcNavCaps, SmtcPlaybackState, SubtitleCompositor, SubtitleEngine,
    ThumbnailWorker, VideoPresenter, WasapiAudioSink,
};
use crate::settings::{default_dock_config_path, dock_config_path};
use crate::system_ui_language;

const DEFAULT_SIZE: (f32, f32) = (1040.0, 640.0);
const PREFS_FILE: &str = "media.json";
/// Where the pointer is when it is not over the window: over none of the controls, which can hide.
const POINTER_AWAY: (f32, f32) = (-1.0, -1.0);
const HUD_IDLE_HIDE_DELAY: Duration = Duration::from_millis(2_600);
const RESIZE_COALESCE_IDLE: Duration = Duration::from_millis(120);
const PRESENT_ATTEMPTS: u8 = 3;

/// A list of files longer than this is not one.
const LONGEST_LIST: u64 = 4 << 20;
/// How many pictures of the same folder are at hand on each side of the one that was opened.
const BESIDE: usize = 1_000;
const SUBTITLE_FILE_PATTERN: &str = "*.srt;*.vtt;*.ass;*.ssa";

/// Returns `true` only when `AudioClockShared` is safe to drive `MasterClock`: no seek is in
/// flight, the session is actively playing audio, and the ring holds a valid post-flush PTS
/// matching the session's active `SeekGeneration`.
fn should_sync_audio_clock(
    seek_in_flight: Option<SeekGeneration>,
    has_audio: bool,
    state: &PlaybackState,
    shared: &AudioClockShared,
    cur_gen: SeekGeneration,
) -> bool {
    seek_in_flight.is_none()
        && has_audio
        && matches!(state, PlaybackState::Playing)
        && shared.has_valid_pts()
        && shared.seek_generation() == cur_gen
}

/// Every file that opens, as a file dialog asks for it.
fn media_file_pattern() -> String {
    kinds::pattern(&[
        kinds::FILMS,
        kinds::SOUNDS,
        kinds::PICTURES,
        kinds::PAGES,
        kinds::COMICS,
        kinds::DOCUMENTS,
        kinds::TEXTS,
        kinds::LISTS,
    ])
}

/// Returns `true` for extensions that are exclusively audio containers so opening them never
/// allocates a dedicated D3D11 video device or DXGI swapchain.
pub(crate) fn is_known_audio_only_path(path: &Path) -> bool {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    kind_of(&extension, b"") == Some(Kind::Sound)
}

/// The files that a list names and that are there, or the list itself, to be read.
fn listed(path: &Path) -> Vec<PathBuf> {
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let is_short = std::fs::metadata(path).is_ok_and(|about| about.len() <= LONGEST_LIST);
    let mut files = Vec::new();
    if kind_of(&extension, b"") == Some(Kind::List)
        && is_short
        && let (Ok(bytes), Some(folder)) = (std::fs::read(path), path.parent())
    {
        files = media_core::lists::files_of(&bytes, &extension, folder);
        files.retain(|file| file.is_file());
        // One name for each file, however the list says where it is: its place is kept by it.
        for file in &mut files {
            if let Ok(plain) = std::path::absolute(&file) {
                *file = plain;
            }
        }
    }
    if files.is_empty() {
        files.push(path.to_path_buf());
    }
    files
}

/// A path and what the list calls it.
fn listed_as(path: &Path) -> (PathBuf, String) {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    (path.to_path_buf(), name.into_owned())
}

// Win32 virtual key codes not already listed in `app_window::vk`.
const VK_BACK: u16 = 0x08;
const VK_RETURN: u16 = 0x0D;
const VK_C: u16 = b'C' as u16;
const VK_F: u16 = b'F' as u16;
const VK_J: u16 = b'J' as u16;
const VK_K: u16 = b'K' as u16;
const VK_L: u16 = b'L' as u16;
const VK_M: u16 = b'M' as u16;
const VK_O: u16 = b'O' as u16;
const VK_P: u16 = b'P' as u16;
const VK_0: u16 = b'0' as u16;
const VK_1: u16 = b'1' as u16;
const VK_NUMPAD1: u16 = 0x61;
const VK_OEM_COMMA: u16 = 0xBC;
const VK_OEM_PERIOD: u16 = 0xBE;
const VK_OEM_4: u16 = 0xDB; // '['
const VK_OEM_6: u16 = 0xDD; // ']'

// Glass menu command IDs.
const CMD_PLAY_PAUSE: u32 = 1;
const CMD_STOP: u32 = 2;
const CMD_OPEN_FILE: u32 = 3;
const CMD_LOAD_SUBTITLE: u32 = 4;
const CMD_STEP_FWD: u32 = 5;
const CMD_STEP_BACK: u32 = 6;
const CMD_FULLSCREEN: u32 = 7;
const CMD_TOGGLE_PLAYLIST: u32 = 8;
const CMD_TOGGLE_SHUFFLE: u32 = 9;
const CMD_TOGGLE_HW_DECODE: u32 = 10;
const CMD_REPEAT_OFF: u32 = 11;
const CMD_REPEAT_ALL: u32 = 12;
const CMD_REPEAT_ONE: u32 = 13;
const CMD_AV_OFFSET_MINUS: u32 = 14;
const CMD_AV_OFFSET_PLUS: u32 = 15;
const CMD_AV_OFFSET_RESET: u32 = 16;
const CMD_SUB_DELAY_MINUS: u32 = 17;
const CMD_SUB_DELAY_PLUS: u32 = 18;
const CMD_SUB_DELAY_RESET: u32 = 19;
const CMD_SUBTITLE_OFF: u32 = 20;
const CMD_ZOOM_IN: u32 = 21;
const CMD_ZOOM_OUT: u32 = 22;
const CMD_ACTUAL_SIZE: u32 = 23;
const CMD_FIT_WINDOW: u32 = 24;
const CMD_FIT_WIDTH: u32 = 25;
const CMD_PREVIOUS: u32 = 26;
const CMD_NEXT: u32 = 27;
const CMD_ASPECT_BASE: u32 = 100;
const CMD_SPEED_BASE: u32 = 200;
const CMD_AUDIO_TRACK_BASE: u32 = 1_000;
const CMD_SUBTITLE_TRACK_BASE: u32 = 2_000;
const CMD_CHAPTER_BASE: u32 = 4_000;

/// `%APPDATA%\MakoShell\media.json`.
pub fn default_media_prefs_path() -> PathBuf {
    default_dock_config_path().with_file_name(PREFS_FILE)
}

fn load_media_prefs(path: &Path) -> MediaPreferences {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| MediaPreferences::from_json_str(&raw).ok())
        .unwrap_or_default()
}

fn save_media_prefs(path: &Path, prefs: &MediaPreferences) {
    if let Ok(json) = prefs.to_json_pretty() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, json);
    }
}

fn load_shell_appearance() -> Appearance {
    DockConfig::load_or_create(&dock_config_path())
        .map(|cfg| cfg.appearance())
        .unwrap_or_default()
}

fn unix_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn centered_rect(monitor: MonitorMetrics) -> ScreenRect {
    let wa = monitor.work_area;
    let s = monitor.dpi_scale.clamp(1.0, 2.5);
    let w = (DEFAULT_SIZE.0 * s).round().min(wa.width as f32 - 40.0) as i32;
    let h = (DEFAULT_SIZE.1 * s).round().min(wa.height as f32 - 40.0) as i32;
    ScreenRect::new(
        wa.x + (wa.width - w) / 2,
        wa.y + (wa.height - h) / 2,
        w.max(640),
        h.max(400),
    )
}

/// Keeps the display awake strictly during active video playback (`ES_DISPLAY_REQUIRED`) and
/// releases immediately on pause, idle, audio-only, or Drop.
struct DisplaySleepGuard {
    active: bool,
}

impl DisplaySleepGuard {
    const fn new() -> Self {
        Self { active: false }
    }

    fn set_inhibit(&mut self, inhibit: bool) {
        if self.active == inhibit {
            return;
        }
        self.active = inhibit;
        let flags = if inhibit {
            ES_CONTINUOUS | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        // SAFETY: Standard Win32 thread execution state toggle for video playback.
        unsafe {
            let _ = SetThreadExecutionState(flags);
        }
    }
}

impl Drop for DisplaySleepGuard {
    fn drop(&mut self) {
        self.set_inhibit(false);
    }
}

/// Spring bundle driving HUD auto-hide, knob swell, the preview and playlist slide (settles to 0%
/// GPU idle).
#[derive(Debug, Clone)]
pub(crate) struct MediaMotion {
    pub hud_alpha: DampedSpring,
    pub seek_knob: DampedSpring,
    pub vol_knob: DampedSpring,
    pub still_knob: DampedSpring,
    /// How much there is of the preview over the timeline.
    pub scrub: DampedSpring,
    pub playlist_slide: DampedSpring,
}

impl MediaMotion {
    pub(crate) fn new() -> Self {
        Self {
            hud_alpha: DampedSpring::new(1.0, SpringSpec::CONTROL_POP),
            seek_knob: DampedSpring::new(0.0, SpringSpec::LIQUID_MORPH),
            vol_knob: DampedSpring::new(0.0, SpringSpec::LIQUID_MORPH),
            still_knob: DampedSpring::new(0.0, SpringSpec::LIQUID_MORPH),
            scrub: DampedSpring::new(0.0, SpringSpec::CONTROL_POP),
            playlist_slide: DampedSpring::new(0.0, SpringSpec::SWITCH_POSITION),
        }
    }

    pub(crate) fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        let mut changed = false;
        changed |= self.hud_alpha.step_with_motion(dt, pref);
        changed |= self.seek_knob.step_with_motion(dt, pref);
        changed |= self.vol_knob.step_with_motion(dt, pref);
        changed |= self.still_knob.step_with_motion(dt, pref);
        changed |= self.scrub.step_with_motion(dt, pref);
        changed |= self.playlist_slide.step_with_motion(dt, pref);
        changed
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.hud_alpha.is_moving()
            || self.seek_knob.is_moving()
            || self.vol_knob.is_moving()
            || self.still_knob.is_moving()
            || self.scrub.is_moving()
            || self.playlist_slide.is_moving()
    }
}

enum PickerResult {
    MediaFile(PathBuf),
    SubtitleFile(PathBuf),
}

#[derive(Clone, Copy)]
enum DragTarget {
    SeekBar,
    Volume,
    /// What does not play, or its scrollbar.
    Still,
    /// The slider among its controls.
    StillBar,
}

#[derive(Clone, Copy)]
enum PendingMenuKind {
    Context {
        anchor: (f32, f32),
    },
    Subtitles {
        anchor: (f32, f32),
        placement: AnchorPlacement,
    },
    Speed {
        anchor: (f32, f32),
        placement: AnchorPlacement,
    },
    Zoom {
        anchor: (f32, f32),
        placement: AnchorPlacement,
    },
    Options {
        anchor: (f32, f32),
        placement: AnchorPlacement,
    },
}

/// Snapshot of dynamic UI overlay state used to emit localized `Damage` rects only when
/// visible overlay elements actually change (keeping hidden-HUD video playback at 0 UI repaints).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct UiVisualState {
    pub elapsed_sec: i64,
    pub seek_px: i32,
    pub hud_alpha_q: u8,
    pub subtitle_key: Option<SubtitlePaintKey>,
    pub chapter_idx: Option<usize>,
    /// Where the preview is, and how much of it is there.
    pub scrub: Option<(RectF, u8)>,
    pub scrub_hover_sec: Option<i64>,
    pub scrub_chapter_idx: Option<usize>,
    pub scrub_thumb_stamp: Option<(i64, u32, u32)>,
    pub status_banner: Option<String>,
}

/// Pure snapshot of the current frame's dynamic overlay inputs evaluated by
/// [`compute_dynamic_damage`].
pub(crate) struct DynamicUiInput<'a> {
    pub layout: &'a Layout,
    pub has_media: bool,
    pub has_video: bool,
    pub position_us: i64,
    pub duration_us: Option<i64>,
    pub hud_alpha: f32,
    pub subtitle_key: Option<SubtitlePaintKey>,
    pub chapter_idx: Option<usize>,
    pub scrub: Option<(RectF, u8)>,
    pub scrub_hover_sec: Option<i64>,
    pub scrub_chapter_idx: Option<usize>,
    pub scrub_thumb_stamp: Option<(i64, u32, u32)>,
    pub status_banner: Option<&'a str>,
}

/// Diffs `input` against the last painted `prev` visual snapshot and marks only the affected
/// regions in `damage`.
pub(crate) fn compute_dynamic_damage(
    prev: &mut UiVisualState,
    input: &DynamicUiInput<'_>,
    damage: &mut Damage,
) {
    let effective_alpha = if !input.has_media || !input.has_video {
        1.0
    } else {
        input.hud_alpha.clamp(0.0, 1.0)
    };
    let hud_visible = effective_alpha > 0.02;
    let hud_alpha_q = (effective_alpha * 255.0).round() as u8;

    if hud_alpha_q != prev.hud_alpha_q {
        damage.mark(top_bar_bounds(input.layout));
        controls_bounds(input.layout).for_each(|bounds| damage.mark(bounds));
        for (preview, _) in [prev.scrub, input.scrub].into_iter().flatten() {
            damage.mark(plate_bounds(preview, input.layout.scale));
        }
        prev.hud_alpha_q = hud_alpha_q;
    }

    if input.has_media && hud_visible {
        let elapsed_sec = input.position_us.max(0) / 1_000_000;
        let seek_px = match input.duration_us {
            Some(dur) if dur > 0 => ((input.position_us as f64 / dur as f64).clamp(0.0, 1.0)
                * input.layout.seek_track.width as f64)
                .round() as i32,
            _ => 0,
        };
        if elapsed_sec != prev.elapsed_sec || seek_px != prev.seek_px {
            damage.mark(hud_capsule_bounds(input.layout));
            prev.elapsed_sec = elapsed_sec;
            prev.seek_px = seek_px;
        }
    }

    if hud_visible && input.chapter_idx != prev.chapter_idx {
        damage.mark(top_bar_bounds(input.layout));
        prev.chapter_idx = input.chapter_idx;
    }

    if input.has_video && input.has_media && input.subtitle_key != prev.subtitle_key {
        let vp = input.layout.subtitle_viewport();
        damage.mark(RectF::new(vp.x, vp.y, vp.width, vp.height));
        prev.subtitle_key = input.subtitle_key;
    }

    let scrub_changed = input.scrub != prev.scrub
        || input.scrub_hover_sec != prev.scrub_hover_sec
        || input.scrub_chapter_idx != prev.scrub_chapter_idx
        || input.scrub_thumb_stamp != prev.scrub_thumb_stamp;
    if scrub_changed {
        for (preview, _) in [prev.scrub, input.scrub].into_iter().flatten() {
            let bounds = plate_bounds(preview, input.layout.scale);
            damage.mark(bounds);
            // What it lies on goes and comes back with it.
            for slab in &input.layout.slabs {
                let RectF { x, y, width, height } = slab.rect;
                if preview.contains(x, y)
                    || preview.contains(x + width - 1.0, y)
                    || preview.contains(x + width - 1.0, y + height - 1.0)
                    || slab.rect.contains(preview.x, preview.y)
                    || slab.rect.contains(preview.x, preview.bottom() - 1.0)
                {
                    damage.mark(plate_bounds(slab.rect, input.layout.scale));
                }
            }
        }
        prev.scrub = input.scrub;
        prev.scrub_hover_sec = input.scrub_hover_sec;
        prev.scrub_chapter_idx = input.scrub_chapter_idx;
        prev.scrub_thumb_stamp = input.scrub_thumb_stamp;
    }

    if prev.status_banner.as_deref() != input.status_banner {
        damage.mark(status_banner_band(input.layout));
        prev.status_banner = input.status_banner.map(ToString::to_string);
    }
}

/// Pure decision for HUD auto-hide and `VSyncPacer` animation scheduling, honoring minimized
/// and glass-menu modal states so the window never burns CPU/GPU or starves modal menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AnimationDecision {
    pub hud_wanted: bool,
    pub should_animate: bool,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_animation_decision(
    minimized: bool,
    modal_open: bool,
    pending_menu: bool,
    playing_video: bool,
    active_rendering: bool,
    motion_moving: bool,
    chrome_animating: bool,
    pending_presenter_resize: bool,
    dragging: bool,
    playlist_open: bool,
    over_chrome: bool,
    pointer_recently_active: bool,
) -> AnimationDecision {
    let hud_wanted = !playing_video
        || modal_open
        || pending_menu
        || dragging
        || playlist_open
        || over_chrome
        || pointer_recently_active;

    let should_animate = if minimized {
        false
    } else {
        active_rendering
            || motion_moving
            || chrome_animating
            || pending_presenter_resize
            || (playing_video && pointer_recently_active && !over_chrome && !dragging)
    };

    AnimationDecision {
        hud_wanted,
        should_animate,
    }
}

/// How long after a film opened it plays with all it needs, and a menu that closed is not missed.
const SETTLES_AFTER: Duration = Duration::from_secs(3);

/// Gives back the memory nothing uses any more, `after` a while and on a thread of its own: the
/// film goes on, and a window at rest draws nothing for it.
fn settle_memory_aside(after: Duration) {
    let _ = std::thread::Builder::new()
        .name("mako-media-settle".into())
        .spawn(move || {
            std::thread::sleep(after);
            crate::dpi::settle_memory();
        });
}

/// Drops the CPU overlay framebuffer and pending damage while the window is minimized so
/// background audio playback does not hold a 4-32 MB software surface in RAM.
pub(crate) fn release_minimized_buffers(pixels: &mut Vec<u32>, damage: &mut Damage) {
    *pixels = Vec::new();
    *damage = Damage::default();
}

/// Where the window of a test opens: off the main display, where somebody may be working.
fn test_monitor() -> MonitorMetrics {
    displays()
        .into_iter()
        .find(|display| !display.primary)
        .map_or_else(pointer_monitor_metrics, |display| display.metrics)
}

/// Runs the native Mako Media application (`mako-media.exe`).
///
/// With `test_ms` it is a test's, which ends by itself after that long: it takes no focus, hears no
/// other program and is not told to Windows as what plays now.
pub fn run_media_app(initial_paths: Vec<PathBuf>, test_ms: Option<u32>) -> Result<(), PortError> {
    let appearance = load_shell_appearance();
    let os_dark = windows_apps_use_dark_theme();
    let host_dark = appearance.interface.dark(os_dark);
    let system_lang = system_ui_language();
    let resolved_lang = appearance.menu_bar.language.resolve(system_lang);
    set_active_language(resolved_lang);

    let prefs_path = default_media_prefs_path();
    let prefs = load_media_prefs(&prefs_path);
    let monitor = if test_ms.is_some() {
        test_monitor()
    } else {
        pointer_monitor_metrics()
    };
    let rect = centered_rect(monitor);
    let fonts: SystemFonts = Win32FontSource.load_ui_fonts();

    crate::gpu::Gpu::share_video();
    let mut window = MakoAppWindow::create(&AppWindowConfig::media(rect, host_dark, true))?;
    window.set_title(media_strings_in(resolved_lang).app_title);

    let (ipc_tx, ipc_rx) = mpsc::channel();
    let _ipc_server = match test_ms {
        Some(ms) => {
            window.start_smoke_timer(ms);
            None
        }
        None => MediaIpcServer::start(ipc_tx, window.wake_handle()),
    };

    let mut app = MediaApp::new(
        &fonts,
        &mut window,
        appearance,
        os_dark,
        system_lang,
        prefs,
        prefs_path,
        ipc_rx,
        test_ms.is_some(),
    );

    if !initial_paths.is_empty() {
        app.open_paths(&initial_paths, false);
    }

    app.paint(&mut window);
    window.run_event_loop(&mut app);
    app.shutdown();
    Ok(())
}

struct MediaApp {
    // Platform & visual hosts
    scene: MediaScene,
    presenter: Option<VideoPresenter>,
    presenter_attached: bool,
    backend: AdaptiveMediaBackend,
    audio_sink: WasapiAudioSink,
    subtitles: SubtitleEngine,
    thumb_worker: ThumbnailWorker,
    menu_capture: Option<MenuCapture>,
    smtc: Option<MediaSmtcPublisher>,
    sleep_guard: DisplaySleepGuard,
    wake_handle: AppWakeHandle,

    /// What shows and does not play. While it does, the session is idle.
    still: Option<StillView>,
    /// Shows it with the display's card, from when there is something of it to see.
    still_layer: Option<StillLayer>,
    still_below: bool,
    /// The card did not take what is looked at now, or takes nothing here: the window draws it.
    still_refused: bool,
    no_card: bool,
    /// What the controls last told of it, and where their slider was.
    still_shown: (Shown, Option<StillControls>, i32),
    /// What the file is by its name, until it is known, and whether such a picture moves.
    still_kind: Kind,
    still_may_move: bool,
    /// What is being opened is a film, by its name.
    opens_film: bool,
    /// The card shows the film, and draws the glass over it or over what is looked at.
    film_below: bool,
    glass_below: bool,
    /// The cover of the song, and the one that is being looked for.
    cover: Option<Cover>,
    cover_told: Option<Receiver<Option<Cover>>>,
    title_dirty: bool,
    wake_cb: crate::media::WakeCallback,

    // Domain models
    session: PlaybackSession,
    playlist: Playlist,
    clock: MasterClock,
    scheduler: FrameScheduler,
    seek_in_flight: Option<SeekGeneration>,
    scrub: ScrubPreviewState,
    /// Where the preview was last, for as long as something of it shows: how far along, and when.
    scrub_seen: Option<(f64, i64)>,
    metadata: MediaMetadata,
    tracks: TrackInventory,
    selection: TrackSelection,
    prefs: MediaPreferences,
    prefs_path: PathBuf,
    subtitle_style: SubtitleStyle,

    // Appearance, localization & chrome
    appearance: Appearance,
    os_dark: bool,
    system_lang: Language,
    lang: Language,
    tokens: ThemeTokens,
    os_reduced_motion: bool,
    lights: Lights,
    chrome_anim: ChromeAnimation,
    motion: MediaMotion,
    playlist_open: bool,
    playlist_scroll_px: f32,

    // Pointer / keyboard / animation state
    width: u32,
    height: u32,
    dpi_scale: f32,
    display_period_us: i64,
    last_full_screen: bool,
    last_glass_width: f32,
    cursor_hidden: bool,
    minimized: bool,
    modal_open: Rc<Cell<bool>>,
    pending_presenter_resize: bool,
    last_resize_at: Option<Instant>,
    /// When what opening a film took and playing it does not need goes back to Windows.
    memory_settles_at: Option<Instant>,
    layout: Layout,
    pixels: Vec<u32>,
    hovered: Option<Control>,
    pressed: Option<Control>,
    focused: Option<Control>,
    /// The focus came with Tab, so its ring shows; a click needs none.
    focus_ring: bool,
    dragging: Option<DragTarget>,
    last_pointer: (f32, f32),
    last_pointer_activity: Instant,
    start_instant: Instant,
    last_tick: Instant,
    status_notice: Option<(String, Instant)>,
    pending_menu: Option<PendingMenuKind>,
    pending_modal_cmd: Rc<RefCell<Option<u32>>>,
    damage: Damage,
    visual: UiVisualState,
    cached_title: String,
    cached_audio_artist_album: Option<String>,
    cached_audio_codec_badge: Option<String>,
    cached_playlist_titles: Vec<String>,
    smtc_meta_dirty: bool,
    present_failures: u8,
    closing: bool,

    // Async channels
    ipc_rx: Receiver<MediaMessage>,
    smtc_rx: Option<Receiver<SmtcCommand>>,
    picker_tx: Sender<PickerResult>,
    picker_rx: Receiver<PickerResult>,
}

impl MediaApp {
    #[allow(clippy::too_many_arguments)]
    fn new(
        fonts: &SystemFonts,
        window: &mut MakoAppWindow,
        appearance: Appearance,
        os_dark: bool,
        system_lang: Language,
        prefs: MediaPreferences,
        prefs_path: PathBuf,
        ipc_rx: Receiver<MediaMessage>,
        is_test: bool,
    ) -> Self {
        let (width, height, dpi_scale) = window.client_size_and_dpi();
        let lang = appearance.menu_bar.language.resolve(system_lang);
        let tokens = ThemeTokens::from_appearance(&appearance, os_dark);
        let wake_handle = window.wake_handle();
        let (smtc, smtc_rx) = (!is_test)
            .then(|| MediaSmtcPublisher::new(window.hwnd(), wake_handle))
            .flatten()
            .unzip();

        let wake_for_backend = wake_handle;
        let wake_cb: crate::media::WakeCallback = Arc::new(move || wake_for_backend.wake());
        let backend = AdaptiveMediaBackend::new(None).with_event_waker(Arc::clone(&wake_cb));
        let thumb_worker = ThumbnailWorker::new(Some(Arc::clone(&wake_cb)));

        let mut session = PlaybackSession::new();
        let _ = session.apply(TransportCommand::SetVolume(prefs.volume));
        let _ = session.apply(TransportCommand::SetMuted(prefs.muted));
        let _ = session.apply(TransportCommand::SetSpeed(prefs.speed));
        let _ = session.apply(TransportCommand::SetAvOffsetMs(prefs.av_offset_ms));

        let mut playlist = Playlist::new();
        playlist.set_repeat_mode(prefs.repeat);
        playlist.set_shuffle(prefs.shuffle, unix_secs_now().max(1));

        let mut clock = MasterClock::new(SyncSource::AudioMaster);
        clock.set_av_offset_ms(prefs.av_offset_ms);
        clock.set_speed(session.speed(), 0);

        let mut audio_sink = WasapiAudioSink::new();
        audio_sink.set_gain(session.volume(), session.is_muted());
        audio_sink.set_speed(session.speed());

        let now = Instant::now();
        let (picker_tx, picker_rx) = mpsc::channel();
        let layout = Layout::compute(LayoutInput {
            width,
            height,
            dpi_scale,
            full_screen: window.is_full_screen(),
            has_media: false,
            has_video: false,
            still: None,
            hud_alpha: 1.0,
            playlist_progress: 0.0,
            playlist_len: 0,
            playlist_scroll_px: 0.0,
        });

        let lights = Lights::default();
        let chrome_anim = ChromeAnimation::from_state(&lights.state);
        let display_period_us = display_period(window.monitor_rect()).as_micros().max(1) as i64;
        let last_full_screen = window.is_full_screen();
        let cached_title = media_strings_in(lang).app_title.to_string();
        window.set_glass_width(width as f32);
        Self {
            scene: MediaScene::new(fonts),
            presenter: None,
            presenter_attached: false,
            backend,
            audio_sink,
            subtitles: SubtitleEngine::new(),
            thumb_worker,
            menu_capture: None,
            smtc,
            sleep_guard: DisplaySleepGuard::new(),
            wake_handle,
            still: None,
            still_layer: None,
            still_below: false,
            still_refused: false,
            no_card: false,
            still_shown: (Shown::default(), None, 0),
            still_kind: Kind::Picture,
            still_may_move: false,
            opens_film: false,
            film_below: false,
            glass_below: false,
            cover: None,
            cover_told: None,
            title_dirty: false,
            wake_cb,
            session,
            playlist,
            clock,
            scheduler: FrameScheduler::default(),
            seek_in_flight: None,
            scrub: ScrubPreviewState::new(),
            scrub_seen: None,
            metadata: MediaMetadata::default(),
            tracks: TrackInventory::default(),
            selection: TrackSelection::default(),
            prefs,
            prefs_path,
            subtitle_style: SubtitleStyle::default(),
            appearance,
            os_dark,
            system_lang,
            lang,
            tokens,
            os_reduced_motion: system_prefers_reduced_motion(),
            lights,
            chrome_anim,
            motion: MediaMotion::new(),
            playlist_open: false,
            playlist_scroll_px: 0.0,
            width,
            height,
            dpi_scale,
            display_period_us,
            last_full_screen,
            last_glass_width: width as f32,
            cursor_hidden: false,
            minimized: window.is_minimized(),
            modal_open: Rc::new(Cell::new(false)),
            pending_presenter_resize: false,
            last_resize_at: None,
            memory_settles_at: None,
            layout,
            pixels: vec![0u32; (width as usize).saturating_mul(height as usize)],
            hovered: None,
            pressed: None,
            focused: None,
            focus_ring: false,
            dragging: None,
            last_pointer: POINTER_AWAY,
            last_pointer_activity: now,
            start_instant: now,
            last_tick: now,
            status_notice: None,
            pending_menu: None,
            pending_modal_cmd: Rc::new(RefCell::new(None)),
            damage: Damage::FULL,
            visual: UiVisualState::default(),
            cached_title,
            cached_audio_artist_album: None,
            cached_audio_codec_badge: None,
            cached_playlist_titles: Vec::new(),
            smtc_meta_dirty: true,
            present_failures: 0,
            closing: false,
            ipc_rx,
            smtc_rx,
            picker_tx,
            picker_rx,
        }
    }

    fn refresh_cached_strings(&mut self) {
        self.cached_title = self.display_title();
        self.cached_audio_artist_album = match (&self.metadata.artist, &self.metadata.album) {
            (Some(a), Some(b)) => Some(format!("{a} \u{00B7} {b}")),
            (Some(a), None) => Some(a.clone()),
            (None, Some(b)) => Some(b.clone()),
            (None, None) => None,
        };
        self.cached_audio_codec_badge = self.tracks.audio.first().map(|a| {
            format!(
                "{} \u{00B7} {} Hz \u{00B7} {}ch",
                a.codec.to_uppercase(),
                a.sample_rate,
                a.channels
            )
        });
        self.smtc_meta_dirty = true;
    }

    fn refresh_playlist_titles(&mut self) {
        self.cached_playlist_titles = self
            .playlist
            .items()
            .iter()
            .map(|item| item.display_name.clone())
            .collect();
    }

    /// Lazily creates the video-capable D3D11 `VideoPresenter` (without attaching its DComp layer
    /// yet) and hands its `ID3D11Device` to the backend so hardware decoding works on the first
    /// video frame without paying GPU/RAM costs while idle or playing audio.
    fn ensure_presenter_device(&mut self) {
        if self.presenter.is_none()
            && let Ok(mut p) = VideoPresenter::new(self.width.max(1), self.height.max(1), false)
        {
            p.set_aspect_mode(self.prefs.aspect_ratio);
            self.backend.set_d3d11_device(Some(p.device().clone()));
            self.presenter = Some(p);
            self.presenter_attached = false;
        }
    }

    /// Ensures the lazy `VideoPresenter` exists and its `SwapChainLayer` is attached to `window`.
    fn ensure_presenter(&mut self, window: &MakoAppWindow) {
        self.ensure_presenter_device();
        if let Some(p) = self.presenter.as_mut()
            && !self.presenter_attached
        {
            self.presenter_attached = p.attach_to_window(window);
            let _ = p.set_layer_visible(false);
        }
    }

    /// Detaches and drops `VideoPresenter` (freeing the dedicated D3D11 device + 3-buffer DXGI
    /// swapchain) when idle, stopped, or playing audio-only media.
    fn release_presenter(&mut self) {
        self.backend.set_d3d11_device(None);
        if let Some(mut p) = self.presenter.take() {
            p.clear();
            let _ = p.set_layer_visible(false);
            p.detach_from_window();
        }
        self.presenter_attached = false;
    }

    fn sync_glass_backdrop_width(&mut self, window: &mut MakoAppWindow) {
        let desired = if self.is_film() { 0.0 } else { self.width as f32 };
        if (self.last_glass_width - desired).abs() > 0.5 {
            window.set_glass_width(desired);
            self.last_glass_width = desired;
        }
    }

    /// Something plays, or is about to.
    fn has_media(&self) -> bool {
        let state = self.session.state();
        state.has_loaded_media() || matches!(state, PlaybackState::Loading { .. })
    }

    /// What plays is a film, or is being opened as one.
    fn is_film(&self) -> bool {
        let opens = self.opens_film && matches!(self.session.state(), PlaybackState::Loading { .. });
        self.still.is_none() && self.has_media() && (self.metadata.has_video || opens)
    }

    /// The controls go when nobody needs them.
    fn hides_controls(&self) -> bool {
        self.still.is_some() || self.is_film()
    }

    fn strings(&self) -> &'static MediaStrings {
        media_strings_in(self.lang)
    }

    fn motion_pref(&self) -> MotionPreference {
        MotionPreference::from_reduced(self.os_reduced_motion || self.appearance.reduce_motion)
    }

    fn mono_us(&self) -> i64 {
        self.start_instant.elapsed().as_micros() as i64
    }

    fn decode_limits(&self) -> DecodeLimits {
        DecodeLimits {
            allow_hardware_decode: self.prefs.hardware_decode,
            ..DecodeLimits::default()
        }
    }

    /// What the previews over the timeline measure, dot for dot, as wide as the film is shown.
    fn preview_size(&self) -> (u32, u32) {
        let of = |side: u32| (side as f32 * self.dpi_scale).round() as u32;
        self.tracks.video.first().map_or((0, 0), |film| {
            let shown_w = u64::from(film.width) * u64::from(film.sar_num.max(1))
                / u64::from(film.sar_den.max(1));
            fit_thumbnail_dimensions(
                u32::try_from(shown_w).unwrap_or(film.width),
                film.height,
                of(THUMBNAIL_MAX_WIDTH),
                of(THUMBNAIL_MAX_HEIGHT),
            )
        })
    }

    fn persist_prefs(&mut self) {
        self.prefs.volume = self.session.volume().as_f32();
        self.prefs.muted = self.session.is_muted();
        self.prefs.speed = self.session.speed().as_f32();
        self.prefs.av_offset_ms = self.session.av_offset_ms();
        self.prefs.repeat = self.playlist.repeat_mode();
        self.prefs.shuffle = self.playlist.is_shuffle();
        if let (Some(src), Some(dur)) = (self.session.source(), self.session.duration_us()) {
            self.prefs.record_resume(
                &src.to_string_lossy(),
                self.session.position_us(),
                dur,
                unix_secs_now(),
            );
        }
        save_media_prefs(&self.prefs_path, &self.prefs);
    }

    fn open_paths(&mut self, paths: &[PathBuf], enqueue: bool) {
        let mut media_paths = Vec::new();
        let mut sub_paths = Vec::new();
        for p in paths.iter().flat_map(|p| listed(p)) {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                let sf = SubtitleFormat::from_extension(ext);
                if !matches!(sf, SubtitleFormat::Unknown) && !sf.is_bitmap() {
                    sub_paths.push((p.clone(), sf));
                    continue;
                }
            }
            media_paths.push(p);
        }

        if !sub_paths.is_empty()
            && media_paths.is_empty()
            && self.session.state().has_loaded_media()
        {
            for (path, format) in sub_paths {
                self.attach_and_select_external_subtitle(path, format);
            }
            let vp = self.layout.subtitle_viewport();
            self.damage
                .mark(RectF::new(vp.x, vp.y, vp.width, vp.height));
            return;
        }

        if media_paths.is_empty() {
            // Subtitles with no film to go with are read.
            media_paths = sub_paths.into_iter().map(|(path, _)| path).collect();
        }
        if media_paths.is_empty() {
            return;
        }
        let entries: Vec<(PathBuf, String)> = media_paths.iter().map(|p| listed_as(p)).collect();
        let is_alone = entries.len() == 1;
        if enqueue && !self.playlist.is_empty() {
            for (path, name) in entries {
                self.playlist.push(path, name);
            }
            self.refresh_playlist_titles();
            self.damage.mark(list_bounds(&self.layout));
            return;
        }
        self.persist_prefs();
        self.playlist.replace_all(entries, unix_secs_now().max(1));
        self.refresh_playlist_titles();
        self.open_current(is_alone);
    }

    /// Opens the item the list is at: what plays goes to the engine, and the rest is looked at.
    /// With `beside`, a picture brings the others of its folder.
    fn open_current(&mut self, beside: bool) {
        let Some(path) = self.playlist.current().map(|item| item.source.clone()) else {
            return;
        };
        let kind = kind_of_file(&path);
        self.opens_film = kind == Kind::Film;
        self.look_for_cover((kind == Kind::Sound).then(|| path.clone()));
        if kind != Kind::Sound {
            self.wait_for_glass();
        }
        match kind {
            Kind::Film | Kind::Sound => {
                self.still = None;
                self.dispatch_command(TransportCommand::Open {
                    path,
                    autoplay: true,
                });
            }
            // A list whose files are not there.
            Kind::List => self.open_still(path, Kind::Text, false),
            kind => self.open_still(path, kind, beside && kind == Kind::Picture),
        }
    }

    /// Looks for the cover of the song `path`. Until it is told, the one before it stays, which is
    /// the same all through an album.
    fn look_for_cover(&mut self, path: Option<PathBuf>) {
        if path.is_none() {
            self.cover = None;
        }
        self.cover_told = path.map(|path| cover::read(path, Arc::clone(&self.wake_cb)));
    }

    fn hear_cover(&mut self) {
        if let Some(cover) = self.cover_told.as_ref().and_then(|told| told.try_recv().ok()) {
            (self.cover, self.cover_told) = (cover, None);
            self.damage.mark_full();
        }
    }

    /// The first time after an update, what the glass is drawn with takes the display's driver a
    /// while. The controls are painted until then, and nobody waits: it wakes the window.
    fn wait_for_glass(&self) {
        if gpu::is_warm() {
            return;
        }
        let wake = Arc::clone(&self.wake_cb);
        let _ = std::thread::Builder::new().name("mako-media-glass".into()).spawn(move || {
            if gpu::warm_within(Duration::from_secs(30)) {
                wake();
            }
        });
    }

    fn open_still(&mut self, path: PathBuf, kind: Kind, beside: bool) {
        // What played goes, with its engine, its sound and its place in the memory of the display.
        // Where it was is kept first: once it stopped, nobody knows.
        if self.session.source().is_some() {
            self.persist_prefs();
            self.dispatch_command(TransportCommand::Stop);
        }
        self.status_notice = None;
        let wake = Arc::clone(&self.wake_cb);
        // The card cannot go on showing what it did not take.
        let before = self.still.take();
        let before = before.filter(|_| self.no_card || !self.still_refused);
        self.still = StillView::open(path, kind, beside, !self.no_card, wake, before);
        self.still_shown = (Shown::default(), None, 0);
        let moves = |path: &Path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
        self.still_kind = kind;
        self.still_may_move = self.still.as_ref().is_some_and(|still| moves(still.path()));
        self.still_refused = self.no_card;
        self.refresh_cached_strings();
        self.title_dirty = true;
        self.damage.mark_full();
    }

    /// Takes what was read of the file that is looked at.
    fn hear_still(&mut self) {
        let Some(still) = self.still.as_mut() else {
            return;
        };
        let news = still.hear(self.scene.engine());
        if let Some(rect) = news.redraw {
            self.mark_still(rect);
        }
        if news.rests {
            if let Some(layer) = &mut self.still_layer {
                layer.rest();
            }
            settle_memory_aside(Duration::ZERO);
        }
        let Some(files) = news.beside.filter(|_| self.playlist.len() == 1) else {
            return;
        };
        let path = self.still.as_ref().map(StillView::path);
        let Some(at) = files.iter().position(|file| Some(file.as_path()) == path) else {
            return;
        };
        let from = at.saturating_sub(BESIDE);
        let near = &files[from..(at + BESIDE).min(files.len())];
        self.playlist
            .replace_all(near.iter().map(|p| listed_as(p)), unix_secs_now().max(1));
        self.playlist.select(at - from);
        self.refresh_playlist_titles();
        self.damage.mark(list_bounds(&self.layout));
    }

    fn still_controls(&self) -> Option<StillControls> {
        let still = self.still.as_ref()?;
        let (at, len) = (
            self.playlist.current_index().unwrap_or(0),
            self.playlist.len(),
        );
        let goes_round =
            len > 1 && (self.playlist.repeat_mode() != RepeatMode::Off || self.playlist.is_shuffle());
        let shown = still.shown();
        let kind = if still.is_opening() {
            match self.still_kind {
                Kind::Text => StillKind::Words,
                Kind::Pages | Kind::Comic => StillKind::Pages,
                _ if self.still_may_move => StillKind::Moving,
                _ => StillKind::Picture,
            }
        } else if still.is_words() {
            StillKind::Words
        } else if shown.moves {
            StillKind::Moving
        } else if shown.page.is_some() {
            StillKind::Pages
        } else if still.is_picture() {
            StillKind::Picture
        } else {
            StillKind::Page
        };
        Some(StillControls {
            kind,
            can_previous: goes_round || at > 0 || still.can_turn(false),
            can_next: goes_round || at + 1 < len || still.can_turn(true),
        })
    }

    /// Fits what is looked at to the window, asks for what is missing of it and tells the controls.
    fn sync_still(&mut self, window: &MakoAppWindow) {
        let Some(still) = self.still.as_mut() else {
            return;
        };
        still.wakes(!self.minimized);
        if self.minimized {
            return;
        }
        let area = self.layout.still_area(window.is_full_screen());
        let moved = still.settle(area, self.dpi_scale, self.scene.engine());
        let shown = still.shown();
        let bar = (still.bar() * self.layout.still_track.width).round() as i32;
        if moved {
            self.damage.mark(area);
        }
        let now = (shown, self.still_controls(), bar);
        if now != self.still_shown {
            let was = self.still_shown;
            if (was.0.page, was.0.is_cut) != (shown.page, shown.is_cut) {
                self.damage.mark(top_bar_bounds(&self.layout));
            }
            if was.1 != now.1 {
                // Each kind has controls of its own.
                self.mark_controls();
                self.recompute_layout(window);
                self.mark_controls();
            } else if self.motion.hud_alpha.value > 0.01 {
                self.damage.mark(hud_capsule_bounds(&self.layout));
            }
            self.still_shown = now;
        }
    }

    /// The next page, or the next file after the last one.
    fn go(&mut self, forward: bool) {
        if self.still.as_mut().is_some_and(|still| still.turn(forward)) {
            return;
        }
        if forward {
            self.play_next_item();
        } else {
            self.play_previous_item();
        }
    }

    fn toggle_play(&mut self) {
        if let Some(still) = self.still.as_mut() {
            still.toggle_play();
        } else {
            self.dispatch_command(TransportCommand::TogglePlayPause);
        }
    }

    /// Changes how large what is looked at shows, and draws it.
    fn with_still(&mut self, change: impl FnOnce(&mut StillView, &mut TextEngine)) {
        if let Some(still) = self.still.as_mut() {
            change(still, self.scene.engine());
            let area = still.area();
            self.mark_still(area);
        }
    }

    /// `rect` of what is looked at changed. Shown by the card, only its bars are drawn here.
    fn mark_still(&mut self, rect: RectF) {
        match &self.still {
            Some(still) if self.still_below => {
                for bar in still.bars() {
                    self.damage.mark(bar);
                }
            }
            _ => self.damage.mark(rect),
        }
    }

    /// All the controls changed, or may have.
    fn mark_controls(&mut self) {
        for bounds in controls_bounds(&self.layout) {
            self.damage.mark(bounds);
        }
    }

    /// How much there is now of all that lies on glass.
    fn there(&mut self, message: Option<&str>) -> There {
        let controls = if self.hides_controls() {
            self.motion.hud_alpha.value.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let preview = self.scrub_seen.map(|(fraction, pts_us)| {
            let is_film = self.is_film();
            let (w, h) = if is_film { self.preview_size() } else { (0, 0) };
            let has_chapter = self.named_chapter_at(pts_us).is_some();
            let rect = self.layout.scrub_popover_rect(fraction, is_film, w, h, has_chapter);
            (rect, self.motion.scrub.value.clamp(0.0, 1.0))
        });
        let message = message.filter(|words| !words.is_empty()).map(|words| {
            let wide = self.scene.message_width(words, self.layout.scale);
            self.layout.banner_rect(wide)
        });
        There { controls, list: self.motion.playlist_slide.value, preview, message }
    }

    /// The glass for the display's card, over something `by` times as large as the window and with
    /// `ground` where it is seen through.
    fn hud_look(&self, there: &There, dark: bool, ground: u32, by: (f32, f32)) -> HudLook {
        let mode = if dark { DockThemeMode::Dark } else { DockThemeMode::Light };
        let theme = DockTheme::from_appearance(self.appearance, self.os_dark).with_mode(mode);
        look_of(&plates(&self.layout, there), theme, self.layout.scale, ground, by)
    }

    /// Has the display's card show what is looked at, or the film, with the glass over it.
    fn show_below(&mut self, window: &MakoAppWindow) {
        let message = self.status_banner_text();
        let there = self.there(message.as_deref());
        let (film_below, film_glass) = self.light_film(&there);
        let still_below = self.draw_still_below(window, window.is_full_screen(), &there);
        let glass_below = if still_below {
            self.still_layer.as_ref().is_some_and(StillLayer::has_glass)
        } else {
            film_glass
        };
        let was = (self.film_below, self.still_below, self.glass_below);
        (self.film_below, self.still_below, self.glass_below) =
            (film_below, still_below, glass_below);
        if was != (film_below, still_below, glass_below) {
            self.damage.mark_full();
        }
    }

    /// Whether the card shows the film, and whether it draws the glass over it. That glass comes with
    /// the next frame, or with the last one once more when there is none to come soon.
    fn light_film(&mut self, there: &There) -> (bool, bool) {
        let is_film = self.is_film();
        let Some((w, h)) = self.presenter.as_ref().filter(|p| p.shows_film()).map(VideoPresenter::size)
        else {
            return (false, false);
        };
        let stage = self.layout.stage_rect;
        let by = (w as f32 / stage.width.max(1.0), h as f32 / stage.height.max(1.0));
        let look = is_film.then(|| self.hud_look(there, true, 0, by));
        let Some(film) = self.presenter.as_mut() else {
            return (false, false);
        };
        if film.set_hud(look) {
            let _ = film.re_present_last();
        }
        (is_film, is_film && film.has_glass())
    }

    /// `true` when there is something of what is looked at to see and the card takes it.
    fn draw_still_below(&mut self, window: &MakoAppWindow, full_screen: bool, there: &There) -> bool {
        let (top, bottom) = ground(self.tokens.dark, full_screen);
        let dark = is_glass_dark(self.tokens.dark, false, full_screen);
        let hud = self.hud_look(there, dark, top & 0xFF_FFFF, (1.0, 1.0));
        let size = (self.width, self.height);
        let Some(still) = self.still.as_mut().filter(|_| !self.still_refused) else {
            return false;
        };
        if self.still_layer.is_none() {
            self.still_layer = StillLayer::under(window);
        }
        let Some(layer) = self.still_layer.as_mut() else {
            (self.no_card, self.still_refused) = (true, true);
            still.without_card();
            return false;
        };
        let Some(pieces) = still.pieces(self.tokens.dark) else {
            return false;
        };
        let behind = Ground { top, bottom };
        let shown = layer.show(size, still.area(), behind, &pieces, Some(hud)).is_ok();
        if !shown {
            self.still_refused = true;
            still.without_card();
        }
        shown
    }

    /// After the window drew what the card showed until now, that goes.
    fn put_layer_away(&mut self) {
        if self.still.is_none() || self.still_refused {
            self.still_layer = None;
        } else if !self.still_below
            && let Some(layer) = self.still_layer.as_mut()
        {
            layer.hide();
        }
    }

    fn attach_and_select_external_subtitle(&mut self, path: PathBuf, format: SubtitleFormat) {
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(ToString::to_string);
        let id = self
            .tracks
            .add_external_subtitle(path.clone(), format, None, title);
        if self.selection.select_subtitle(&self.tracks, Some(id))
            && self.subtitles.load_external_file(&path, format).is_ok()
        {
            self.backend.select_subtitle_track(None);
            self.scene.invalidate_subtitles();
            self.visual.subtitle_key = None;
            let vp = self.layout.subtitle_viewport();
            self.damage
                .mark(RectF::new(vp.x, vp.y, vp.width, vp.height));
            self.damage.mark(top_bar_bounds(&self.layout));
            self.mark_controls();
        }
    }

    fn dispatch_command(&mut self, cmd: TransportCommand) {
        let now_us = self.mono_us();
        let effect = self.session.apply(cmd);
        match effect {
            PlaybackEffect::None => {}
            PlaybackEffect::Open { path, generation } => {
                self.seek_in_flight = None;
                self.audio_sink.pause();
                self.audio_sink.flush();
                self.subtitles.clear();
                self.scene.invalidate_subtitles();
                self.visual = UiVisualState::default();
                self.scheduler.reset();
                self.scrub.reset();
                self.metadata = MediaMetadata::default();
                self.tracks = TrackInventory::default();
                self.selection = TrackSelection::default();
                self.refresh_cached_strings();
                self.clock.reset_for_seek(0, now_us);
                self.clock.set_paused(true, now_us);
                let limits = self.decode_limits();
                self.thumb_worker.close();
                if is_known_audio_only_path(&path) {
                    self.release_presenter();
                } else {
                    self.ensure_presenter_device();
                }
                self.backend.open(&path, generation, &limits);
                self.damage.mark_full();
            }
            PlaybackEffect::ResumeBackend => {
                self.backend.play();
                self.audio_sink.resume();
                if self.seek_in_flight.is_none() {
                    self.clock.set_paused(false, now_us);
                }
                self.last_pointer_activity = Instant::now();
                self.mark_controls();
            }
            PlaybackEffect::PauseBackend => {
                self.backend.pause();
                self.audio_sink.pause();
                self.clock.set_paused(true, now_us);
                self.persist_prefs();
                self.mark_controls();
            }
            PlaybackEffect::StopBackend => {
                self.seek_in_flight = None;
                self.persist_prefs();
                self.backend.close();
                self.audio_sink.pause();
                self.audio_sink.flush();
                self.thumb_worker.close();
                self.subtitles.clear();
                self.scene.invalidate_subtitles();
                self.visual = UiVisualState::default();
                self.release_presenter();
                self.metadata = MediaMetadata::default();
                self.tracks = TrackInventory::default();
                self.selection = TrackSelection::default();
                self.refresh_cached_strings();
                self.clock.set_paused(true, now_us);
                self.damage.mark_full();
            }
            PlaybackEffect::SeekBackend {
                target_us,
                generation,
            } => {
                self.seek_in_flight = Some(generation);
                self.audio_sink.set_seek_generation(generation);
                self.scheduler.on_seek();
                self.clock.reset_for_seek(target_us, now_us);
                // Keep MasterClock frozen at `target_us` while the backend keyframe-to-target
                // pre-roll settles so video never fast-forwards to catch up with a running clock.
                self.clock.set_paused(true, now_us);
                self.backend.seek(target_us, generation);
                if matches!(self.session.state(), PlaybackState::Playing) {
                    self.backend.play();
                    self.audio_sink.resume();
                }
                self.mark_controls();
            }
            PlaybackEffect::StepFrame { forward } => {
                self.audio_sink.pause();
                self.clock.set_paused(true, now_us);
                self.backend.step_frame(forward);
                self.mark_controls();
            }
            PlaybackEffect::UpdateAudioGain { volume, muted } => {
                self.audio_sink.set_gain(volume, muted);
                self.mark_controls();
            }
            PlaybackEffect::UpdateSpeed(speed) => {
                self.backend.set_speed(speed);
                self.audio_sink.set_speed(speed);
                if !self.metadata.has_audio || self.audio_sink.buffered_duration_us() == 0 {
                    self.clock.set_speed(speed, now_us);
                }
                self.mark_controls();
            }
            PlaybackEffect::UpdateAvOffsetMs(offset_ms) => {
                self.clock.set_av_offset_ms(offset_ms);
            }
        }
    }

    fn play_previous_item(&mut self) {
        match self
            .playlist
            .previous(self.session.position_us(), PREVIOUS_RESTART_THRESHOLD_US)
        {
            PreviousAction::RestartCurrent => {
                self.dispatch_command(TransportCommand::Seek(SeekTarget::AbsoluteUs(0)));
            }
            PreviousAction::SelectIndex(_) => {
                self.open_current(false);
            }
            PreviousAction::None => {}
        }
    }

    fn play_next_item(&mut self) {
        if self.playlist.next_manual().is_some() {
            self.open_current(false);
        }
    }

    fn select_subtitle_by_id(&mut self, id: Option<TrackId>) {
        if !self.selection.select_subtitle(&self.tracks, id) {
            return;
        }
        self.subtitles.clear();
        self.scene.invalidate_subtitles();
        self.visual.subtitle_key = None;
        match id {
            None => {
                self.backend.select_subtitle_track(None);
            }
            Some(tid) => {
                if let Some(info) = self.tracks.subtitles.iter().find(|t| t.id == tid).cloned() {
                    if let Some(ext_path) = info.external_path {
                        self.backend.select_subtitle_track(None);
                        let _ = self.subtitles.load_external_file(&ext_path, info.format);
                    } else {
                        self.backend.select_subtitle_track(Some(tid));
                    }
                }
            }
        }
        let vp = self.layout.subtitle_viewport();
        self.damage
            .mark(RectF::new(vp.x, vp.y, vp.width, vp.height));
        self.damage.mark(top_bar_bounds(&self.layout));
        self.mark_controls();
    }

    fn select_audio_by_id(&mut self, id: Option<TrackId>) {
        if self.selection.select_audio(&self.tracks, id) {
            self.backend.select_audio_track(id);
            self.refresh_cached_strings();
            if !self.metadata.has_video {
                self.damage.mark_full();
            }
        }
    }

    fn spawn_file_picker(&self, subtitles: bool) {
        let tx = self.picker_tx.clone();
        let wake = self.wake_handle;
        let label = if subtitles {
            self.strings().filter_subtitle_files.to_string()
        } else {
            self.strings().filter_media_files.to_string()
        };
        let pattern = if subtitles {
            SUBTITLE_FILE_PATTERN.to_string()
        } else {
            media_file_pattern()
        };
        let _ = std::thread::Builder::new()
            .name("mako-media-picker".into())
            .spawn(move || {
                if let Some(path) = pick_open_path(&[(label.as_str(), pattern.as_str())]) {
                    let msg = if subtitles {
                        PickerResult::SubtitleFile(path)
                    } else {
                        PickerResult::MediaFile(path)
                    };
                    let _ = tx.send(msg);
                    wake.wake();
                }
            });
    }

    fn drain_async_channels(&mut self, window: &mut MakoAppWindow) {
        // 1. File picker completions.
        while let Ok(res) = self.picker_rx.try_recv() {
            match res {
                PickerResult::MediaFile(path) => self.open_paths(&[path], false),
                PickerResult::SubtitleFile(path) => {
                    let fmt = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map_or(SubtitleFormat::Srt, SubtitleFormat::from_extension);
                    self.attach_and_select_external_subtitle(path, fmt);
                }
            }
        }

        // 2. Single-instance IPC messages.
        while let Ok(msg) = self.ipc_rx.try_recv() {
            match msg {
                MediaMessage::Focus => window.focus_and_restore(),
                MediaMessage::OpenFiles { paths, enqueue } => {
                    self.open_paths(&paths, enqueue);
                    window.focus_and_restore();
                }
                MediaMessage::TogglePlayPause => self.toggle_play(),
                MediaMessage::AppearanceChanged { appearance } => {
                    self.apply_appearance(window, appearance);
                }
                MediaMessage::LanguageChanged { language } => {
                    self.lang = language;
                    set_active_language(language);
                    self.refresh_cached_strings();
                    self.update_window_title(window);
                    self.damage.mark_full();
                }
                MediaMessage::Quit => {
                    self.closing = true;
                    window.request_close();
                }
            }
        }

        // 2b. System Media Transport Controls (media keys, Dynamic Island, Control Center).
        let mut smtc_cmds = Vec::new();
        if let Some(rx) = &self.smtc_rx {
            while let Ok(cmd) = rx.try_recv() {
                smtc_cmds.push(cmd);
            }
        }
        for cmd in smtc_cmds {
            match cmd {
                SmtcCommand::Play => self.dispatch_command(TransportCommand::Play),
                SmtcCommand::Pause => self.dispatch_command(TransportCommand::Pause),
                SmtcCommand::Stop => self.dispatch_command(TransportCommand::Stop),
                SmtcCommand::Next => self.play_next_item(),
                SmtcCommand::Previous => self.play_previous_item(),
                SmtcCommand::FastForward => {
                    self.dispatch_command(TransportCommand::Seek(SeekTarget::RelativeUs(
                        10_000_000,
                    )));
                }
                SmtcCommand::Rewind => {
                    self.dispatch_command(TransportCommand::Seek(SeekTarget::RelativeUs(
                        -10_000_000,
                    )));
                }
                SmtcCommand::SeekUs(pos_us) => {
                    self.dispatch_command(TransportCommand::Seek(SeekTarget::AbsoluteUs(pos_us)));
                }
            }
        }

        // 3. Embedded subtitle messages from FFmpeg demuxer.
        let cur_gen = self.session.seek_generation();
        let mut sub_msgs = Vec::new();
        self.backend.drain_subtitle_messages(&mut sub_msgs);
        for msg in sub_msgs {
            self.subtitles.apply_embedded_message(msg, cur_gen);
        }

        // 4. Backend lifecycle events.
        let mut events = Vec::new();
        self.backend.poll_events(&mut events);
        for ev in events {
            self.handle_backend_event(window, ev);
        }
    }

    fn handle_backend_event(&mut self, window: &mut MakoAppWindow, event: BackendEvent) {
        let now_us = self.mono_us();
        match event {
            BackendEvent::Opened(opened) => {
                if !self.session.on_loaded(
                    opened.generation,
                    opened.metadata.duration_us,
                    opened.metadata.has_video,
                    opened.metadata.has_audio,
                ) {
                    return;
                }
                self.metadata = opened.metadata;
                self.tracks = opened.tracks;
                self.memory_settles_at = Some(Instant::now() + SETTLES_AFTER);

                // Auto-discover external sidecar subtitles next to the media file.
                if let Some(src) = self.session.source() {
                    for sc in discover_sidecar_subtitles(src) {
                        self.tracks.add_external_subtitle(
                            sc.path,
                            sc.format,
                            sc.language,
                            sc.title,
                        );
                    }
                }

                self.selection = self.tracks.choose_initial_selection(
                    self.prefs.preferred_audio_lang.as_deref(),
                    self.prefs.preferred_subtitle_lang.as_deref(),
                    self.prefs.subtitles_enabled,
                );
                if let Some(sub_id) = self.selection.subtitle {
                    self.select_subtitle_by_id(Some(sub_id));
                }

                // Configure VideoPresenter, SwapChainLayer, and video-only ThumbnailWorker.
                if self.metadata.has_video {
                    self.recompute_layout(window);
                    self.ensure_presenter(window);
                    if let Some(p) = self.presenter.as_mut() {
                        if let Some(vt) = self.tracks.video.first() {
                            p.set_sample_aspect_ratio(vt.sar_num, vt.sar_den);
                            p.configure(vt.width, vt.height, vt.color);
                        }
                        p.set_aspect_mode(self.prefs.aspect_ratio);
                        let _ = p.set_layer_visible(true);
                    }
                    self.flush_presenter_resize();
                    if let Some(src) = self.session.source() {
                        let limits = self.decode_limits();
                        self.thumb_worker.set_size(self.preview_size());
                        self.thumb_worker.open(src, limits);
                    }
                } else {
                    self.thumb_worker.close();
                    self.release_presenter();
                    // A film by its name, and a song in it.
                    if self.opens_film
                        && let Some(path) = self.session.source().cloned()
                    {
                        self.look_for_cover(Some(path));
                    }
                }
                self.opens_film = false;
                self.sync_glass_backdrop_width(window);

                // Configure WASAPI audio sink and attach its lock-free producer to the backend.
                if self.metadata.has_audio {
                    let out_fmt = self
                        .tracks
                        .audio
                        .first()
                        .map(|a| AudioFormat {
                            sample_rate: a.sample_rate.clamp(8_000, 192_000),
                            channels: a.channels.clamp(1, 2),
                        })
                        .unwrap_or(AudioFormat {
                            sample_rate: 48_000,
                            channels: 2,
                        });
                    if self.audio_sink.configure(out_fmt).is_ok() {
                        self.audio_sink.set_seek_generation(opened.generation);
                        if let Some(prod) = self.audio_sink.take_producer() {
                            self.backend.set_audio_producer(prod, out_fmt);
                        }
                        self.audio_sink
                            .set_gain(self.session.volume(), self.session.is_muted());
                        self.audio_sink.set_speed(self.session.speed());
                    }
                    self.clock.set_source(SyncSource::AudioMaster, now_us);
                } else {
                    self.backend.clear_audio_producer();
                    self.audio_sink.pause();
                    self.clock.set_source(SyncSource::ExternalMonotonic, now_us);
                }

                if matches!(opened.decoder_mode, DecoderMode::SoftwareFallback { .. }) {
                    self.status_notice = Some((
                        self.strings().status_software_fallback.to_string(),
                        Instant::now() + Duration::from_secs(4),
                    ));
                }

                // Resume from saved position if available.
                let resume_us = self
                    .session
                    .source()
                    .and_then(|src| self.prefs.resume_position_for(&src.to_string_lossy()));
                if let Some(pos) = resume_us {
                    self.dispatch_command(TransportCommand::Seek(SeekTarget::AbsoluteUs(pos)));
                }

                if matches!(self.session.state(), PlaybackState::Playing) {
                    self.backend.play();
                    if self.metadata.has_audio {
                        self.audio_sink.resume();
                    }
                    if self.seek_in_flight.is_none() {
                        self.clock.set_paused(false, now_us);
                    }
                }
                self.refresh_cached_strings();
                self.update_window_title(window);
                self.sync_smtc(true);
                self.damage.mark_full();
            }
            BackendEvent::SeekCompleted {
                generation,
                position_us,
            } => {
                if self.session.on_seek_settled(generation, position_us) {
                    if self.seek_in_flight == Some(generation) {
                        self.seek_in_flight = None;
                    }
                    self.scheduler.on_seek();
                    self.clock.reset_for_seek(position_us, now_us);
                    if matches!(self.session.state(), PlaybackState::Playing) {
                        self.clock.set_paused(false, now_us);
                    }
                    self.present_pending_video_frames(true);
                    self.sync_smtc(true);
                    self.mark_controls();
                }
            }
            BackendEvent::PositionUpdated {
                generation,
                position_us,
            } => {
                if self.session.on_progress(generation, position_us) {
                    self.clock.reset_for_seek(position_us, now_us);
                    self.present_pending_video_frames(true);
                }
            }
            BackendEvent::Buffering(buffering) => {
                self.session.on_buffering(buffering);
                self.damage.mark(status_banner_band(&self.layout));
            }
            BackendEvent::DecoderModeChanged(mode) => {
                if matches!(mode, DecoderMode::SoftwareFallback { .. }) {
                    self.status_notice = Some((
                        self.strings().status_software_fallback.to_string(),
                        Instant::now() + Duration::from_secs(4),
                    ));
                    self.damage.mark(status_banner_band(&self.layout));
                }
            }
            BackendEvent::EndOfStream { generation } => {
                if self.session.on_end_of_stream(generation) {
                    if self.seek_in_flight == Some(generation) {
                        self.seek_in_flight = None;
                    }
                    self.audio_sink.pause();
                    self.clock.set_paused(true, now_us);
                    self.persist_prefs();
                    if self.playlist.next_on_eos().is_some() {
                        self.open_current(false);
                    } else {
                        self.mark_controls();
                        self.damage.mark(status_banner_band(&self.layout));
                    }
                }
            }
            BackendEvent::Error { generation, error } => {
                if self.session.on_error(generation, error) {
                    if self.seek_in_flight == Some(generation) {
                        self.seek_in_flight = None;
                    }
                    // Nothing more is asked of the file, so its threads can sleep.
                    self.backend.pause();
                    self.audio_sink.pause();
                    self.clock.set_paused(true, now_us);
                    self.mark_controls();
                    self.damage.mark(status_banner_band(&self.layout));
                }
            }
        }
    }

    fn present_pending_video_frames(&mut self, force_first: bool) {
        if self.seek_in_flight.is_some() && !force_first {
            return;
        }
        let cur_gen = self.session.seek_generation();
        let now_us = self.mono_us();
        if let Some(shared) = self.audio_sink.clock_shared()
            && should_sync_audio_clock(
                self.seek_in_flight,
                self.metadata.has_audio,
                self.session.state(),
                &shared,
                cur_gen,
            )
        {
            shared.sync_master_clock(&mut self.clock, now_us);
        }

        let clock_pts = self.clock.snapshot(now_us).pts_us;
        if self.seek_in_flight.is_none() && matches!(self.session.state(), PlaybackState::Playing) {
            self.session
                .on_progress(cur_gen, self.clock.raw_pts_us(now_us));
        }

        for _ in 0..8 {
            let Some(meta) = self.backend.peek_video_frame_meta() else {
                break;
            };
            if force_first {
                if meta.generation != cur_gen {
                    let _ = self.backend.pop_video_frame();
                    continue;
                }
                if let Some(frame) = self.backend.pop_video_frame() {
                    self.submit_video_frame(frame);
                }
                break;
            }
            match self.scheduler.evaluate(
                meta.pts_us,
                meta.generation,
                cur_gen,
                clock_pts,
                self.display_period_us,
            ) {
                FrameDecision::DropStale | FrameDecision::DropLate { .. } => {
                    let _ = self.backend.pop_video_frame();
                }
                FrameDecision::PresentNow => {
                    if let Some(frame) = self.backend.pop_video_frame() {
                        self.submit_video_frame(frame);
                    }
                    break;
                }
                FrameDecision::WaitUs(_) => break,
            }
        }
    }

    fn submit_video_frame(&mut self, frame: DecodedVideoFrame) {
        if self.minimized {
            return;
        }
        if let Some(presenter) = self.presenter.as_mut()
            && let Some(surface) = frame.as_surface()
        {
            let _ = presenter.present_frame(&surface, frame.meta.color, 0);
        }
    }

    /// Updates only the DComp `SwapChainLayer` bounds (GPU transform, zero `ResizeBuffers`) so
    /// interactive window dragging/resizing and playlist drawer sliding stay fluid.
    fn update_presenter_layer_bounds(&mut self) {
        if let Some(p) = self.presenter.as_mut() {
            let sw = self.layout.stage_rect.width.max(1.0).round();
            let sh = self.layout.stage_rect.height.max(1.0).round();
            let _ = p.set_layer_bounds(0.0, 0.0, sw, sh);
        }
    }

    /// Commits a real swapchain resize and immediately redraws the last presented frame from VRAM.
    fn flush_presenter_resize(&mut self) {
        self.pending_presenter_resize = false;
        self.last_resize_at = None;
        if let Some(p) = self.presenter.as_mut() {
            let sw = self.layout.stage_rect.width.max(1.0).round() as u32;
            let sh = self.layout.stage_rect.height.max(1.0).round() as u32;
            let _ = p.resize(sw, sh);
            let _ = p.set_layer_bounds(0.0, 0.0, sw as f32, sh as f32);
            let _ = p.re_present_last();
        }
    }

    fn apply_appearance(&mut self, window: &mut MakoAppWindow, appearance: Appearance) {
        self.appearance = appearance;
        self.lang = appearance.menu_bar.language.resolve(self.system_lang);
        set_active_language(self.lang);
        let dark = appearance.interface.dark(self.os_dark);
        self.tokens = ThemeTokens::from_appearance(&appearance, self.os_dark);
        window.set_dark_mode(dark);
        window.set_glass(appearance.glass, dark);
        self.refresh_cached_strings();
        self.update_window_title(window);
        self.damage.mark_full();
    }

    fn update_window_title(&self, window: &MakoAppWindow) {
        window.set_title(&self.cached_title);
    }

    fn sync_smtc(&mut self, force_timeline: bool) {
        if self.smtc.is_none() {
            return;
        }
        let state = match self.session.state() {
            PlaybackState::Idle => SmtcPlaybackState::Closed,
            PlaybackState::Playing | PlaybackState::Buffering { .. } => SmtcPlaybackState::Playing,
            PlaybackState::Paused | PlaybackState::Loading { .. } => SmtcPlaybackState::Paused,
            PlaybackState::Ended => SmtcPlaybackState::Stopped,
            PlaybackState::Error(_) => {
                if self.session.state().has_loaded_media() {
                    SmtcPlaybackState::Stopped
                } else {
                    SmtcPlaybackState::Closed
                }
            }
        };
        let nav = SmtcNavCaps {
            can_next: self.playlist.len() > 1,
            can_prev: self.playlist.len() > 1
                || self.session.position_us() > PREVIOUS_RESTART_THRESHOLD_US,
        };
        let pos_us = self.session.position_us();
        let dur_us = self.session.duration_us().unwrap_or(0);
        let meta_dirty = self.smtc_meta_dirty;
        let meta = if meta_dirty && state != SmtcPlaybackState::Closed {
            Some(SmtcMetadata {
                title: self.cached_title.clone(),
                artist: self.metadata.artist.clone().unwrap_or_default(),
                album: self.metadata.album.clone().unwrap_or_default(),
                has_video: self.metadata.has_video,
            })
        } else {
            None
        };

        if let Some(smtc) = self.smtc.as_mut() {
            if state == SmtcPlaybackState::Closed {
                smtc.clear();
                self.smtc_meta_dirty = false;
            } else {
                smtc.sync_state(state, nav);
                if let Some(meta) = meta {
                    smtc.sync_metadata(&meta);
                    self.smtc_meta_dirty = false;
                }
                smtc.sync_timeline(
                    pos_us,
                    dur_us,
                    state == SmtcPlaybackState::Playing,
                    force_timeline,
                );
            }
        }
    }

    fn display_title(&self) -> String {
        if let Some(name) = self.still.as_ref().and_then(|s| s.path().file_name()) {
            name.to_string_lossy().into_owned()
        } else if let Some(src) = self.session.source() {
            let fallback = src
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(self.strings().app_title);
            self.metadata.display_title(fallback).to_string()
        } else {
            self.strings().app_title.to_string()
        }
    }

    fn error_text(&self, err: &MediaError) -> &'static str {
        let s = self.strings();
        match err {
            MediaError::NotFound { .. } => s.error_not_found,
            MediaError::UnsupportedFormat { .. } | MediaError::StreamLimitExceeded { .. } => {
                s.error_unsupported_format
            }
            MediaError::OpenFailed { .. } | MediaError::InvalidPreferences { .. } => {
                s.error_open_failed
            }
            MediaError::DecodeFailed { .. } | MediaError::SeekFailed { .. } => {
                s.error_decode_failed
            }
            MediaError::AudioDeviceUnavailable { .. } => s.error_audio_unavailable,
        }
    }

    fn status_banner_text(&self) -> Option<String> {
        let s = self.strings();
        if let Some(still) = &self.still {
            return match still.failure() {
                Some(Failure::Locked) => Some(s.error_locked.to_string()),
                Some(Failure::Other(err)) => Some(self.error_text(err).to_string()),
                None => still.is_slow().then(|| s.status_loading.to_string()),
            };
        }
        match self.session.state() {
            PlaybackState::Loading { .. } => Some(s.status_loading.to_string()),
            PlaybackState::Buffering { .. } => Some(s.status_buffering.to_string()),
            PlaybackState::Ended => Some(s.status_ended.to_string()),
            PlaybackState::Error(err) => Some(self.error_text(err).to_string()),
            _ => self
                .status_notice
                .as_ref()
                .filter(|(_, exp)| Instant::now() < *exp)
                .map(|(text, _)| text.clone()),
        }
    }

    fn recompute_layout(&mut self, window: &MakoAppWindow) {
        self.layout = Layout::compute(LayoutInput {
            width: self.width,
            height: self.height,
            dpi_scale: self.dpi_scale,
            full_screen: window.is_full_screen(),
            has_media: self.has_media(),
            has_video: self.is_film(),
            still: self.still_controls(),
            hud_alpha: self.motion.hud_alpha.value,
            playlist_progress: self.motion.playlist_slide.value,
            playlist_len: self.playlist.len(),
            playlist_scroll_px: self.playlist_scroll_px,
        });
    }

    fn update_animation_targets(&mut self, window: &mut MakoAppWindow) {
        let playing_video = self.metadata.has_video && self.session.state().is_active_rendering();
        let over_chrome = self.layout.is_over_chrome(
            self.last_pointer.0,
            self.last_pointer.1,
            self.playlist_open,
        );
        let modal_open = self.modal_open.get();
        let decision = compute_animation_decision(
            self.minimized,
            modal_open,
            self.pending_menu.is_some(),
            playing_video || self.still.is_some(),
            self.session.state().is_active_rendering(),
            self.motion.is_moving() || self.still.as_ref().is_some_and(StillView::is_moving),
            self.chrome_anim.is_animating(),
            self.pending_presenter_resize,
            self.dragging.is_some(),
            self.playlist_open,
            over_chrome,
            self.last_pointer_activity.elapsed() < HUD_IDLE_HIDE_DELAY,
        );

        self.motion
            .hud_alpha
            .set_target(if decision.hud_wanted { 1.0 } else { 0.0 });
        self.motion.seek_knob.set_target(
            if self.hovered == Some(Control::SeekBar)
                || matches!(self.dragging, Some(DragTarget::SeekBar))
            {
                1.0
            } else {
                0.0
            },
        );
        self.motion.vol_knob.set_target(
            if self.hovered == Some(Control::VolumeSlider)
                || matches!(self.dragging, Some(DragTarget::Volume))
            {
                1.0
            } else {
                0.0
            },
        );
        let is_on_bar = self.hovered == Some(Control::StillBar)
            || matches!(self.dragging, Some(DragTarget::StillBar));
        self.motion.still_knob.set_target(f32::from(u8::from(is_on_bar)));
        self.motion.scrub.set_target(f32::from(u8::from(self.scrub.is_visible())));
        self.motion
            .playlist_slide
            .set_target(if self.playlist_open { 1.0 } else { 0.0 });

        self.sleep_guard
            .set_inhibit(!self.minimized && self.session.should_inhibit_display_sleep());

        // The targets above may have just moved: at the end of a film, or paused from the keyboard,
        // nothing else asks for the frames that bring the controls back. A notice goes by itself.
        let settling = !self.minimized
            && (self.motion.is_moving() || self.status_notice.is_some() || self.scrub.is_waiting());
        window.set_animating(decision.should_animate || settling);

        let want_hidden = !self.minimized
            && !modal_open
            && self.pending_menu.is_none()
            && (playing_video || (self.still.is_some() && window.is_full_screen()))
            && self.motion.hud_alpha.value < 0.05
            && !over_chrome;
        if want_hidden != self.cursor_hidden {
            self.cursor_hidden = want_hidden;
            window.show_cursor(if want_hidden {
                WinCursor::Hidden
            } else {
                WinCursor::Arrow
            });
        }
    }

    /// Evaluates whether any time-varying or async UI element (elapsed time, seek pixel, HUD
    /// alpha, subtitle cue, chapter title, scrub popover/thumbnail, or status banner) changed
    /// since the last paint and marks only the affected rectangles in `self.damage`.
    fn sync_dynamic_ui_damage(&mut self) {
        let has_media = self.has_media();
        let has_video = self.is_film();
        let position_us = self.session.position_us();

        if let Some((_, exp)) = self.status_notice
            && Instant::now() >= exp
        {
            self.status_notice = None;
        }
        let status_banner = self.status_banner_text();

        let subtitle_key = if has_video && has_media {
            let sub_vp = self.layout.subtitle_viewport();
            let sub_content = self.subtitles.resolve_at(
                position_us,
                self.prefs.subtitle_delay_ms,
                sub_vp.width.max(1.0) as u32,
                sub_vp.height.max(1.0) as u32,
            );
            Some(SubtitleCompositor::paint_key(
                &sub_content,
                self.layout.subtitle_place(&sub_content),
                &self.subtitle_style,
            ))
        } else {
            None
        };

        let chapter_idx = self
            .metadata
            .chapters
            .iter()
            .position(|c| c.contains(position_us));

        let there = self.there(status_banner.as_deref());
        let scrub = there.preview.map(|(rect, shown)| (rect, (shown * 255.0).round() as u8));
        let seen = self.scrub_seen.map(|(_, pts_us)| pts_us);
        let scrub_chapter_idx = seen.and_then(|pts_us| self.named_chapter_at(pts_us));
        let scrub_thumb_stamp = seen
            .and_then(|pts_us| self.scrub_picture(pts_us))
            .map(|picture| (picture.pts_us, picture.width, picture.height));

        // Over what does not play, the controls come and go as they do over a film.
        let over_still = self.still.is_some();
        let input = DynamicUiInput {
            layout: &self.layout,
            has_media: has_media || over_still,
            has_video: has_video || over_still,
            position_us,
            duration_us: self.session.duration_us(),
            hud_alpha: self.motion.hud_alpha.value,
            subtitle_key,
            chapter_idx,
            scrub,
            scrub_hover_sec: seen.map(|pts_us| pts_us.max(0) / 1_000_000),
            scrub_chapter_idx,
            scrub_thumb_stamp,
            status_banner: status_banner.as_deref(),
        };
        compute_dynamic_damage(&mut self.visual, &input, &mut self.damage);
    }

    /// Follows the pointer along the timeline, and lets go of the preview once nothing of it shows.
    fn sync_preview(&mut self) {
        if let Some(fraction) = self.scrub.hover_fraction() {
            self.scrub_seen = Some((fraction, self.scrub.hover_pts_us()));
        } else if self.motion.scrub.value <= 0.01 {
            self.scrub_seen = None;
        }
    }

    /// The chapter at `pts_us`, when it has a name.
    fn named_chapter_at(&self, pts_us: i64) -> Option<usize> {
        let mut chapters = self.metadata.chapters.iter();
        chapters.position(|c| c.contains(pts_us) && !c.title.is_empty())
    }

    /// The picture there is of the film at `pts_us`, or near it.
    fn scrub_picture(&self, pts_us: i64) -> Option<ThumbnailImage> {
        if !self.metadata.has_video {
            return None;
        }
        let exact = self.scrub.hover_bucket().and_then(|at| self.thumb_worker.get_exact(at));
        exact.or_else(|| self.thumb_worker.get_nearest(pts_us, STAND_IN_US))
    }

    fn paint(&mut self, window: &mut MakoAppWindow) {
        if self.minimized {
            self.damage = Damage::default();
            return;
        }
        self.recompute_layout(window);
        let w = self.width as usize;
        let h = self.height as usize;
        if w == 0 || h == 0 {
            self.damage = Damage::default();
            return;
        }
        if !self.damage.is_dirty() {
            return;
        }
        if self.pixels.len() != w * h {
            self.pixels.resize(w * h, 0);
        }

        let has_media = self.has_media();
        let has_video = self.is_film();
        let position_us = self.session.position_us();
        let chapter_idx = self
            .metadata
            .chapters
            .iter()
            .position(|c| c.contains(position_us));
        let seen = self.scrub_seen.map(|(_, pts_us)| pts_us);
        let scrub_chapter_idx = seen.and_then(|pts_us| self.named_chapter_at(pts_us));
        let scrub_thumb = seen.and_then(|pts_us| self.scrub_picture(pts_us));
        let status_banner = self.status_banner_text();
        let there = self.there(status_banner.as_deref());
        let chapter_caption = chapter_idx
            .and_then(|i| self.metadata.chapters.get(i))
            .map(|c| c.title.as_str())
            .filter(|t| !t.is_empty());

        let preview_size = self.preview_size();
        let strings = self.strings();
        let sub_vp = self.layout.subtitle_viewport();
        let sub_content = if has_video && has_media {
            self.subtitles.resolve_at(
                position_us,
                self.prefs.subtitle_delay_ms,
                sub_vp.width.max(1.0) as u32,
                sub_vp.height.max(1.0) as u32,
            )
        } else {
            crate::media::SubtitleRenderContent::Empty
        };

        // Keep visual snapshot synchronized with what we are about to paint.
        self.visual.hud_alpha_q = (there.controls * 255.0).round() as u8;
        self.visual.elapsed_sec = position_us.max(0) / 1_000_000;
        self.visual.seek_px = match self.session.duration_us() {
            Some(dur) if dur > 0 => ((position_us as f64 / dur as f64).clamp(0.0, 1.0)
                * self.layout.seek_track.width as f64)
                .round() as i32,
            _ => 0,
        };
        self.visual.chapter_idx = chapter_idx;
        self.visual.subtitle_key = if has_video && has_media {
            Some(SubtitleCompositor::paint_key(
                &sub_content,
                self.layout.subtitle_place(&sub_content),
                &self.subtitle_style,
            ))
        } else {
            None
        };
        self.visual.scrub =
            there.preview.map(|(rect, shown)| (rect, (shown * 255.0).round() as u8));
        self.visual.scrub_hover_sec = seen.map(|pts_us| pts_us.max(0) / 1_000_000);
        self.visual.scrub_chapter_idx = scrub_chapter_idx;
        self.visual.scrub_thumb_stamp = scrub_thumb.as_ref().map(|t| (t.pts_us, t.width, t.height));
        self.visual.status_banner = status_banner.clone();

        let still_caption = self.still.as_ref().and_then(|still| {
            let shown = still.shown();
            shown
                .page
                .map(|(page, of)| fill(strings.page_of, &[&page, &of]))
                .or_else(|| shown.is_cut.then(|| strings.text_cut.to_string()))
        });
        let view = MediaView {
            strings,
            tokens: &self.tokens,
            glass: self.appearance.glass,
            lights: &self.lights,
            title: &self.cached_title,
            subtitle_caption: still_caption.as_deref().or(chapter_caption),
            state: self.session.state(),
            has_media,
            has_video,
            film_below: self.film_below,
            still: self.still.as_ref(),
            still_below: self.still_below,
            glass_below: self.glass_below,
            position_us,
            duration_us: self.session.duration_us(),
            volume: self.session.volume(),
            muted: self.session.is_muted(),
            speed: self.session.speed(),
            full_screen: window.is_full_screen(),
            subtitles_active: self.selection.subtitle.is_some(),
            repeat: self.playlist.repeat_mode(),
            shuffle: self.playlist.is_shuffle(),
            there,
            seek_knob_scale: self.motion.seek_knob.value,
            vol_knob_scale: self.motion.vol_knob.value,
            still_knob_scale: self.motion.still_knob.value,
            playlist_titles: &self.cached_playlist_titles,
            playlist_current: self.playlist.current_index(),
            chapters: &self.metadata.chapters,
            hovered: self.hovered,
            pressed: self.pressed,
            focused: self.focused.filter(|_| self.focus_ring),
            scrub: seen.map(|pts_us| Preview {
                pts_us,
                chapter: scrub_chapter_idx
                    .and_then(|i| self.metadata.chapters.get(i))
                    .map(|c| c.title.as_str()),
                picture: scrub_thumb.as_ref(),
                size: preview_size,
            }),
            status_banner: status_banner.as_deref(),
            audio_artist_album: self.cached_audio_artist_album.as_deref(),
            audio_codec_badge: self.cached_audio_codec_badge.as_deref(),
            cover: self.cover.as_ref(),
            subtitle_style: &self.subtitle_style,
            subtitle_content: &sub_content,
        };

        let glass = whole_glass(&self.layout, &view);
        let rects = self.damage.take_rects((w as i32, h as i32), &glass);
        self.scene
            .paint_rects(&mut self.pixels, w, h, &self.layout, &view, &rects);

        if window
            .present_rects(self.width, self.height, &self.pixels, &rects)
            .is_err()
        {
            self.present_failures = self.present_failures.saturating_add(1);
            if self.present_failures >= PRESENT_ATTEMPTS {
                self.present_failures = 0;
            }
        } else {
            self.present_failures = 0;
        }
    }

    fn activate_control(&mut self, window: &mut MakoAppWindow, ctrl: Control) {
        match ctrl {
            Control::OpenFile | Control::PlaylistAdd => self.spawn_file_picker(false),
            Control::PlaylistToggle => {
                self.playlist_open = !self.playlist_open;
                self.mark_controls();
            }
            Control::OptionsMenu
            | Control::SubtitlesMenu
            | Control::SpeedMenu
            | Control::ZoomMenu => {
                if let Some((anchor, placement)) = self.menu_place(ctrl) {
                    self.pending_menu = Some(match ctrl {
                        Control::SubtitlesMenu => PendingMenuKind::Subtitles { anchor, placement },
                        Control::SpeedMenu => PendingMenuKind::Speed { anchor, placement },
                        Control::ZoomMenu => PendingMenuKind::Zoom { anchor, placement },
                        _ => PendingMenuKind::Options { anchor, placement },
                    });
                }
            }
            Control::PlayPause => self.toggle_play(),
            Control::Previous => self.go(false),
            Control::Next => self.go(true),
            Control::ZoomOut => self.with_still(|still, engine| still.zoom_by(-1.0, None, engine)),
            Control::ZoomLevel => self.with_still(StillView::toggle_size),
            Control::ZoomIn => self.with_still(|still, engine| still.zoom_by(1.0, None, engine)),
            Control::BackTen | Control::ForwardTen => {
                let by = if ctrl == Control::BackTen { -10_000_000 } else { 10_000_000 };
                self.dispatch_command(TransportCommand::Seek(SeekTarget::RelativeUs(by)));
            }
            Control::Mute => self.dispatch_command(TransportCommand::ToggleMute),
            Control::Fullscreen => {
                let next = !window.is_full_screen();
                let _ = window.set_full_screen(next);
                self.damage.mark_full();
            }
            Control::PlaylistRepeat => {
                let next = self.playlist.repeat_mode().cycle();
                self.playlist.set_repeat_mode(next);
                self.persist_prefs();
                self.damage.mark(list_bounds(&self.layout));
            }
            Control::Shuffle | Control::PlaylistShuffle => {
                let next = !self.playlist.is_shuffle();
                self.playlist.set_shuffle(next, unix_secs_now().max(1));
                self.refresh_playlist_titles();
                self.persist_prefs();
                self.damage.mark(list_bounds(&self.layout));
            }
            Control::PlaylistRow(idx) => {
                if self.playlist.select(idx).is_some() {
                    self.open_current(false);
                }
            }
            Control::SeekBar | Control::VolumeSlider | Control::StillBar => {}
        }
    }

    /// Where the menu of the button `ctrl` opens: towards the middle of the window.
    fn menu_place(&self, ctrl: Control) -> Option<((f32, f32), AnchorPlacement)> {
        let rect = self.layout.rect_of(ctrl)?.rect;
        let gap = (4.0 * self.layout.scale).round();
        Some(if rect.center_y() < self.layout.height * 0.5 {
            ((rect.right(), rect.bottom() + gap), AnchorPlacement::BelowRight)
        } else {
            ((rect.center_x(), rect.y - gap), AnchorPlacement::Above)
        })
    }

    fn build_menu_entries(&self, kind: PendingMenuKind, full_screen: bool) -> Vec<GlassMenuEntry> {
        let s = self.strings();
        let item = |id: u32, label: String, icon: GlassMenuIcon, checked: bool, enabled: bool| {
            GlassMenuEntry::Item {
                id,
                label,
                icon,
                shortcut_text: None,
                checked,
                destructive: false,
                enabled,
            }
        };

        let speed_items = || -> Vec<GlassMenuEntry> {
            PLAYBACK_SPEED_PRESETS
                .iter()
                .enumerate()
                .map(|(i, &spd)| {
                    let p = PlaybackSpeed::new(spd);
                    let label = if p.is_normal() {
                        s.speed_normal.to_string()
                    } else {
                        format_speed(p)
                    };
                    let checked = (self.session.speed().as_f32() - spd).abs() < 0.02;
                    item(
                        CMD_SPEED_BASE + i as u32,
                        label,
                        GlassMenuIcon::None,
                        checked,
                        true,
                    )
                })
                .collect()
        };

        let subtitle_items = || -> Vec<GlassMenuEntry> {
            let mut entries = vec![item(
                CMD_SUBTITLE_OFF,
                s.menu_subtitles_off.to_string(),
                GlassMenuIcon::None,
                self.selection.subtitle.is_none(),
                true,
            )];
            for (idx, tr) in self.tracks.subtitles.iter().enumerate() {
                let label = tr
                    .title
                    .clone()
                    .or_else(|| tr.language.clone())
                    .unwrap_or_else(|| fill(s.track_numbered, &[&(idx + 1)]));
                entries.push(item(
                    CMD_SUBTITLE_TRACK_BASE + idx as u32,
                    label,
                    GlassMenuIcon::None,
                    self.selection.subtitle == Some(tr.id),
                    true,
                ));
            }
            entries.push(GlassMenuEntry::Separator);
            entries.push(item(
                CMD_LOAD_SUBTITLE,
                s.menu_load_subtitle.to_string(),
                GlassMenuIcon::Open,
                false,
                self.session.state().has_loaded_media(),
            ));
            entries.push(GlassMenuEntry::Separator);
            entries.push(GlassMenuEntry::section(format!(
                "{} ({})",
                s.menu_subtitle_delay,
                fill(s.offset_ms_value, &[&self.prefs.subtitle_delay_ms])
            )));
            entries.push(item(
                CMD_SUB_DELAY_MINUS,
                fill(s.offset_ms_value, &[&-100]),
                GlassMenuIcon::None,
                false,
                true,
            ));
            entries.push(item(
                CMD_SUB_DELAY_PLUS,
                fill(s.offset_ms_value, &[&100]),
                GlassMenuIcon::None,
                false,
                true,
            ));
            entries.push(item(
                CMD_SUB_DELAY_RESET,
                s.offset_reset.to_string(),
                GlassMenuIcon::None,
                false,
                self.prefs.subtitle_delay_ms != 0,
            ));
            entries
        };

        let audio_items = || -> Vec<GlassMenuEntry> {
            self.tracks
                .audio
                .iter()
                .enumerate()
                .map(|(idx, tr)| {
                    let label = tr
                        .title
                        .clone()
                        .or_else(|| tr.language.clone())
                        .unwrap_or_else(|| fill(s.track_numbered, &[&(idx + 1)]));
                    item(
                        CMD_AUDIO_TRACK_BASE + idx as u32,
                        label,
                        GlassMenuIcon::None,
                        self.selection.audio == Some(tr.id),
                        true,
                    )
                })
                .collect()
        };

        let aspect_items = || -> Vec<GlassMenuEntry> {
            let modes = [
                (AspectRatioMode::Auto, s.aspect_auto),
                (AspectRatioMode::Fill, s.aspect_fill),
                (AspectRatioMode::Stretch, s.aspect_stretch),
                (AspectRatioMode::Ratio16x9, s.aspect_16_9),
                (AspectRatioMode::Ratio4x3, s.aspect_4_3),
                (AspectRatioMode::Ratio21x9, s.aspect_21_9),
            ];
            modes
                .iter()
                .enumerate()
                .map(|(i, &(m, label))| {
                    item(
                        CMD_ASPECT_BASE + i as u32,
                        label.to_string(),
                        GlassMenuIcon::None,
                        self.prefs.aspect_ratio == m,
                        true,
                    )
                })
                .collect()
        };

        let chapter_items = || -> Vec<GlassMenuEntry> {
            let cur_pos = self.session.position_us();
            self.metadata
                .chapters
                .iter()
                .enumerate()
                .map(|(i, ch)| {
                    let label = if ch.title.trim().is_empty() {
                        fill(s.chapter_numbered, &[&(i + 1)])
                    } else {
                        ch.title.clone()
                    };
                    item(
                        CMD_CHAPTER_BASE + i as u32,
                        label,
                        GlassMenuIcon::None,
                        ch.contains(cur_pos),
                        true,
                    )
                })
                .collect()
        };

        let repeat_items = || -> Vec<GlassMenuEntry> {
            vec![
                item(
                    CMD_REPEAT_OFF,
                    s.repeat_off.to_string(),
                    GlassMenuIcon::None,
                    self.playlist.repeat_mode() == RepeatMode::Off,
                    true,
                ),
                item(
                    CMD_REPEAT_ALL,
                    s.repeat_all.to_string(),
                    GlassMenuIcon::None,
                    self.playlist.repeat_mode() == RepeatMode::All,
                    true,
                ),
                item(
                    CMD_REPEAT_ONE,
                    s.repeat_one.to_string(),
                    GlassMenuIcon::None,
                    self.playlist.repeat_mode() == RepeatMode::One,
                    true,
                ),
            ]
        };

        let av_offset_items = || -> Vec<GlassMenuEntry> {
            vec![
                GlassMenuEntry::section(fill(s.offset_ms_value, &[&self.session.av_offset_ms()])),
                item(
                    CMD_AV_OFFSET_MINUS,
                    fill(s.offset_ms_value, &[&-50]),
                    GlassMenuIcon::None,
                    false,
                    true,
                ),
                item(
                    CMD_AV_OFFSET_PLUS,
                    fill(s.offset_ms_value, &[&50]),
                    GlassMenuIcon::None,
                    false,
                    true,
                ),
                item(
                    CMD_AV_OFFSET_RESET,
                    s.offset_reset.to_string(),
                    GlassMenuIcon::None,
                    false,
                    self.session.av_offset_ms() != 0,
                ),
            ]
        };

        let last_items = || -> [GlassMenuEntry; 2] {
            [
                item(
                    CMD_TOGGLE_PLAYLIST,
                    s.menu_playlist.to_string(),
                    GlassMenuIcon::ViewList,
                    self.playlist_open,
                    true,
                ),
                item(
                    CMD_FULLSCREEN,
                    if full_screen {
                        s.exit_fullscreen.to_string()
                    } else {
                        s.fullscreen.to_string()
                    },
                    GlassMenuIcon::Maximize,
                    full_screen,
                    true,
                ),
            ]
        };

        if let Some((still, can)) = self.still.as_ref().zip(self.still_controls()) {
            let row = |id: u32, label: &str, icon: GlassMenuIcon, checked: bool, enabled: bool| {
                item(id, label.to_string(), icon, checked, enabled)
            };
            let shown = still.shown();
            let is_true = shown.percent == 100;
            let mut zoom = vec![
                row(CMD_ZOOM_IN, s.zoom_in, GlassMenuIcon::ZoomIn, false, true),
                row(CMD_ZOOM_OUT, s.zoom_out, GlassMenuIcon::ZoomOut, false, true),
                row(CMD_ACTUAL_SIZE, s.actual_size, GlassMenuIcon::ActualSize, is_true, true),
            ];
            if !still.is_words() {
                let follows = still.follows();
                for (id, label, fit) in [
                    (CMD_FIT_WINDOW, s.fit_window, Fit::Whole),
                    (CMD_FIT_WIDTH, s.fit_width, Fit::Width),
                ] {
                    zoom.push(row(id, label, GlassMenuIcon::None, follows == fit, true));
                }
            }
            if matches!(kind, PendingMenuKind::Zoom { .. }) {
                return zoom;
            }
            let mut entries = Vec::new();
            if shown.moves {
                let label = if shown.plays { s.pause } else { s.play };
                entries.push(row(CMD_PLAY_PAUSE, label, GlassMenuIcon::None, false, true));
                entries.push(GlassMenuEntry::Separator);
            }
            entries.push(row(CMD_OPEN_FILE, s.open_file, GlassMenuIcon::Open, false, true));
            entries.push(GlassMenuEntry::Separator);
            entries.extend(zoom);
            entries.push(GlassMenuEntry::Separator);
            entries.push(row(
                CMD_PREVIOUS,
                s.previous,
                GlassMenuIcon::Back,
                false,
                can.can_previous,
            ));
            entries.push(row(CMD_NEXT, s.next, GlassMenuIcon::Forward, false, can.can_next));
            entries.push(GlassMenuEntry::Separator);
            entries.extend(last_items());
            return entries;
        }

        match kind {
            PendingMenuKind::Speed { .. } => speed_items(),
            PendingMenuKind::Subtitles { .. } => subtitle_items(),
            // Only what does not play is made larger.
            PendingMenuKind::Zoom { .. } => Vec::new(),
            PendingMenuKind::Options { .. } | PendingMenuKind::Context { .. } => {
                let mut entries = Vec::new();
                if matches!(kind, PendingMenuKind::Context { .. })
                    && self.session.state().has_loaded_media()
                {
                    let play_label = if matches!(self.session.state(), PlaybackState::Playing) {
                        s.pause
                    } else {
                        s.play
                    };
                    entries.push(item(
                        CMD_PLAY_PAUSE,
                        play_label.to_string(),
                        GlassMenuIcon::None,
                        false,
                        true,
                    ));
                    entries.push(item(
                        CMD_STOP,
                        s.stop.to_string(),
                        GlassMenuIcon::None,
                        false,
                        true,
                    ));
                    if self.metadata.has_video {
                        entries.push(item(
                            CMD_STEP_FWD,
                            s.step_frame_forward.to_string(),
                            GlassMenuIcon::None,
                            false,
                            true,
                        ));
                        entries.push(item(
                            CMD_STEP_BACK,
                            s.step_frame_backward.to_string(),
                            GlassMenuIcon::None,
                            false,
                            true,
                        ));
                    }
                    entries.push(GlassMenuEntry::Separator);
                }

                entries.push(item(
                    CMD_OPEN_FILE,
                    s.open_file.to_string(),
                    GlassMenuIcon::Open,
                    false,
                    true,
                ));
                entries.push(item(
                    CMD_LOAD_SUBTITLE,
                    s.open_subtitle.to_string(),
                    GlassMenuIcon::File,
                    false,
                    self.session.state().has_loaded_media(),
                ));
                entries.push(GlassMenuEntry::Separator);

                let audio = audio_items();
                if !audio.is_empty() {
                    entries.push(GlassMenuEntry::Submenu {
                        label: s.menu_audio_track.to_string(),
                        icon: GlassMenuIcon::None,
                        items: audio,
                    });
                }
                entries.push(GlassMenuEntry::Submenu {
                    label: s.menu_subtitle_track.to_string(),
                    icon: GlassMenuIcon::None,
                    items: subtitle_items(),
                });
                entries.push(GlassMenuEntry::Submenu {
                    label: s.menu_speed.to_string(),
                    icon: GlassMenuIcon::None,
                    items: speed_items(),
                });
                if self.metadata.has_video {
                    entries.push(GlassMenuEntry::Submenu {
                        label: s.menu_aspect_ratio.to_string(),
                        icon: GlassMenuIcon::None,
                        items: aspect_items(),
                    });
                }
                let chapters = chapter_items();
                if !chapters.is_empty() {
                    entries.push(GlassMenuEntry::Submenu {
                        label: s.menu_chapters.to_string(),
                        icon: GlassMenuIcon::None,
                        items: chapters,
                    });
                }
                entries.push(GlassMenuEntry::Submenu {
                    label: s.menu_av_offset.to_string(),
                    icon: GlassMenuIcon::None,
                    items: av_offset_items(),
                });
                entries.push(GlassMenuEntry::Separator);
                entries.push(GlassMenuEntry::Submenu {
                    label: s.menu_repeat.to_string(),
                    icon: GlassMenuIcon::None,
                    items: repeat_items(),
                });
                entries.push(item(
                    CMD_TOGGLE_SHUFFLE,
                    s.menu_shuffle.to_string(),
                    GlassMenuIcon::None,
                    self.playlist.is_shuffle(),
                    true,
                ));
                entries.push(item(
                    CMD_TOGGLE_PLAYLIST,
                    s.menu_playlist.to_string(),
                    GlassMenuIcon::ViewList,
                    self.playlist_open,
                    true,
                ));
                entries.push(GlassMenuEntry::Separator);
                entries.push(item(
                    CMD_TOGGLE_HW_DECODE,
                    s.menu_hardware_decode.to_string(),
                    GlassMenuIcon::Settings,
                    self.prefs.hardware_decode,
                    true,
                ));
                entries.push(item(
                    CMD_FULLSCREEN,
                    if full_screen {
                        s.exit_fullscreen.to_string()
                    } else {
                        s.fullscreen.to_string()
                    },
                    GlassMenuIcon::Maximize,
                    full_screen,
                    true,
                ));
                entries
            }
        }
    }

    fn apply_menu_command(&mut self, window: &mut MakoAppWindow, id: u32) {
        match id {
            CMD_PLAY_PAUSE => self.toggle_play(),
            CMD_ZOOM_IN => self.with_still(|still, engine| still.zoom_by(1.0, None, engine)),
            CMD_ZOOM_OUT => self.with_still(|still, engine| still.zoom_by(-1.0, None, engine)),
            CMD_ACTUAL_SIZE => self.with_still(StillView::true_size),
            CMD_FIT_WINDOW => self.with_still(|still, engine| still.fit(Fit::Whole, engine)),
            CMD_FIT_WIDTH => self.with_still(|still, engine| still.fit(Fit::Width, engine)),
            CMD_PREVIOUS => self.go(false),
            CMD_NEXT => self.go(true),
            CMD_STOP => self.dispatch_command(TransportCommand::Stop),
            CMD_OPEN_FILE => self.spawn_file_picker(false),
            CMD_LOAD_SUBTITLE => self.spawn_file_picker(true),
            CMD_STEP_FWD => self.dispatch_command(TransportCommand::StepFrame { forward: true }),
            CMD_STEP_BACK => self.dispatch_command(TransportCommand::StepFrame { forward: false }),
            CMD_FULLSCREEN => {
                let next = !window.is_full_screen();
                let _ = window.set_full_screen(next);
                self.damage.mark_full();
            }
            CMD_TOGGLE_PLAYLIST => {
                self.playlist_open = !self.playlist_open;
                self.mark_controls();
            }
            CMD_TOGGLE_SHUFFLE => {
                let next = !self.playlist.is_shuffle();
                self.playlist.set_shuffle(next, unix_secs_now().max(1));
                self.refresh_playlist_titles();
                self.persist_prefs();
                self.damage.mark(list_bounds(&self.layout));
            }
            CMD_TOGGLE_HW_DECODE => {
                self.prefs.hardware_decode = !self.prefs.hardware_decode;
                self.persist_prefs();
            }
            CMD_REPEAT_OFF => {
                self.playlist.set_repeat_mode(RepeatMode::Off);
                self.persist_prefs();
                self.damage.mark(list_bounds(&self.layout));
            }
            CMD_REPEAT_ALL => {
                self.playlist.set_repeat_mode(RepeatMode::All);
                self.persist_prefs();
                self.damage.mark(list_bounds(&self.layout));
            }
            CMD_REPEAT_ONE => {
                self.playlist.set_repeat_mode(RepeatMode::One);
                self.persist_prefs();
                self.damage.mark(list_bounds(&self.layout));
            }
            CMD_AV_OFFSET_MINUS => {
                let next = self.session.av_offset_ms() - 50;
                self.dispatch_command(TransportCommand::SetAvOffsetMs(next));
                self.persist_prefs();
            }
            CMD_AV_OFFSET_PLUS => {
                let next = self.session.av_offset_ms() + 50;
                self.dispatch_command(TransportCommand::SetAvOffsetMs(next));
                self.persist_prefs();
            }
            CMD_AV_OFFSET_RESET => {
                self.dispatch_command(TransportCommand::SetAvOffsetMs(0));
                self.persist_prefs();
            }
            CMD_SUB_DELAY_MINUS => {
                self.prefs.subtitle_delay_ms = (self.prefs.subtitle_delay_ms - 100).clamp(
                    media_core::MIN_SUBTITLE_DELAY_MS,
                    media_core::MAX_SUBTITLE_DELAY_MS,
                );
                self.persist_prefs();
            }
            CMD_SUB_DELAY_PLUS => {
                self.prefs.subtitle_delay_ms = (self.prefs.subtitle_delay_ms + 100).clamp(
                    media_core::MIN_SUBTITLE_DELAY_MS,
                    media_core::MAX_SUBTITLE_DELAY_MS,
                );
                self.persist_prefs();
            }
            CMD_SUB_DELAY_RESET => {
                self.prefs.subtitle_delay_ms = 0;
                self.persist_prefs();
            }
            CMD_SUBTITLE_OFF => self.select_subtitle_by_id(None),
            n if (CMD_ASPECT_BASE..CMD_ASPECT_BASE + 6).contains(&n) => {
                let modes = [
                    AspectRatioMode::Auto,
                    AspectRatioMode::Fill,
                    AspectRatioMode::Stretch,
                    AspectRatioMode::Ratio16x9,
                    AspectRatioMode::Ratio4x3,
                    AspectRatioMode::Ratio21x9,
                ];
                let mode = modes[(n - CMD_ASPECT_BASE) as usize];
                self.prefs.aspect_ratio = mode;
                if let Some(p) = self.presenter.as_mut() {
                    p.set_aspect_mode(mode);
                    let _ = p.re_present_last();
                }
                self.persist_prefs();
            }
            n if (CMD_SPEED_BASE..CMD_SPEED_BASE + PLAYBACK_SPEED_PRESETS.len() as u32)
                .contains(&n) =>
            {
                let spd = PLAYBACK_SPEED_PRESETS[(n - CMD_SPEED_BASE) as usize];
                self.dispatch_command(TransportCommand::SetSpeed(spd));
                self.persist_prefs();
            }
            n if (CMD_AUDIO_TRACK_BASE..CMD_SUBTITLE_TRACK_BASE).contains(&n) => {
                let idx = (n - CMD_AUDIO_TRACK_BASE) as usize;
                if let Some(tr) = self.tracks.audio.get(idx) {
                    self.select_audio_by_id(Some(tr.id));
                }
            }
            n if (CMD_SUBTITLE_TRACK_BASE..CMD_CHAPTER_BASE).contains(&n) => {
                let idx = (n - CMD_SUBTITLE_TRACK_BASE) as usize;
                if let Some(tr) = self.tracks.subtitles.get(idx) {
                    self.select_subtitle_by_id(Some(tr.id));
                }
            }
            n if n >= CMD_CHAPTER_BASE => {
                let idx = (n - CMD_CHAPTER_BASE) as usize;
                if let Some(ch) = self.metadata.chapters.get(idx) {
                    self.dispatch_command(TransportCommand::Seek(SeekTarget::AbsoluteUs(
                        ch.start_us,
                    )));
                }
            }
            _ => {}
        }
    }

    /// The keys of what is looked at. `false` when `key` is none of them.
    fn handle_still_key(&mut self, key: u16) -> bool {
        let Some(still) = self.still.as_mut() else {
            return false;
        };
        match key {
            vk::LEFT | vk::RIGHT
                if self.focus_ring && self.focused == Some(Control::StillBar) =>
            {
                self.last_pointer_activity = Instant::now();
                self.with_still(|still, engine| still.step_bar(key == vk::RIGHT, engine));
                return true;
            }
            VK_OEM_COMMA | VK_OEM_PERIOD if still.shown().moves => {
                self.last_pointer_activity = Instant::now();
                self.with_still(|still, engine| still.step_bar(key == VK_OEM_PERIOD, engine));
                return true;
            }
            vk::UP | vk::DOWN => still.arrow_up_down(key == vk::DOWN),
            vk::PAGE_UP | vk::PAGE_DOWN => still.screen(key == vk::PAGE_DOWN),
            vk::HOME | vk::END => still.go_to_end(key == vk::END),
            // On a button, the space bar pushes it.
            vk::SPACE if self.focused.is_none() && !still.shown().moves => still.screen(true),
            _ => {
                self.last_pointer_activity = Instant::now();
                let zoom = match key {
                    vk::OEM_PLUS | vk::ADD => 1.0,
                    vk::OEM_MINUS | vk::SUBTRACT => -1.0,
                    VK_0 | vk::NUMPAD0 => {
                        self.with_still(StillView::natural_size);
                        return true;
                    }
                    VK_1 | VK_NUMPAD1 => {
                        self.with_still(StillView::true_size);
                        return true;
                    }
                    vk::LEFT | vk::RIGHT => {
                        let forward = key == vk::RIGHT;
                        if still.arrow_sideways(forward) {
                            self.damage.mark(still.area());
                        } else {
                            self.go(forward);
                        }
                        return true;
                    }
                    _ => return false,
                };
                self.with_still(|still, engine| still.zoom_by(zoom, None, engine));
                return true;
            }
        }
        // What is far is jumped to, and no frame follows that would draw it.
        self.damage.mark(still.area());
        true
    }

    fn handle_key(&mut self, window: &mut MakoAppWindow, key: u16, mods: WinModifiers) {
        // Keep system shortcuts intact (Alt+F4, Alt+Space).
        if mods.alt || self.handle_still_key(key) {
            return;
        }
        self.last_pointer_activity = Instant::now();
        match key {
            vk::TAB => {
                let prev_focused = self.focused;
                let order = self.layout.focusable_controls();
                // While the controls are hidden, this brings them back and nothing more.
                if !order.is_empty() {
                    let next = match self
                        .focused
                        .and_then(|cur| order.iter().position(|&c| c == cur))
                    {
                        None => {
                            if mods.shift {
                                *order.last().unwrap()
                            } else {
                                order[0]
                            }
                        }
                        Some(idx) => {
                            if mods.shift {
                                order[(idx + order.len() - 1) % order.len()]
                            } else {
                                order[(idx + 1) % order.len()]
                            }
                        }
                    };
                    self.focused = Some(next);
                    self.focus_ring = true;
                }
                if let Some(c) = prev_focused {
                    self.damage.mark(control_bounds(&self.layout, c));
                }
                if let Some(c) = self.focused {
                    self.damage.mark(control_bounds(&self.layout, c));
                }
            }
            VK_RETURN => {
                if let Some(ctrl) = self.focused {
                    self.activate_control(window, ctrl);
                } else if !self.session.state().has_loaded_media() && self.still.is_none() {
                    self.spawn_file_picker(false);
                }
            }
            vk::SPACE => {
                if let Some(ctrl) = self.focused
                    && !ctrl.is_slider()
                {
                    self.activate_control(window, ctrl);
                } else {
                    self.toggle_play();
                }
            }
            VK_K => self.toggle_play(),
            VK_J => {
                self.dispatch_command(TransportCommand::Seek(SeekTarget::RelativeUs(-10_000_000)));
            }
            VK_L => {
                self.dispatch_command(TransportCommand::Seek(SeekTarget::RelativeUs(10_000_000)));
            }
            vk::LEFT | vk::RIGHT
                if self.focus_ring && self.focused == Some(Control::VolumeSlider) =>
            {
                let volume = self.session.volume();
                let next = if key == vk::RIGHT { volume.step_up() } else { volume.step_down() };
                self.dispatch_command(TransportCommand::SetVolume(next.as_f32()));
            }
            vk::LEFT => {
                if mods.ctrl {
                    if let Some(ch) = self.metadata.previous_chapter(self.session.position_us()) {
                        self.dispatch_command(TransportCommand::Seek(SeekTarget::AbsoluteUs(
                            ch.start_us,
                        )));
                    }
                } else {
                    let step = if mods.shift { -30_000_000 } else { -5_000_000 };
                    self.dispatch_command(TransportCommand::Seek(SeekTarget::RelativeUs(step)));
                }
            }
            vk::RIGHT => {
                if mods.ctrl {
                    if let Some(ch) = self.metadata.next_chapter(self.session.position_us()) {
                        self.dispatch_command(TransportCommand::Seek(SeekTarget::AbsoluteUs(
                            ch.start_us,
                        )));
                    }
                } else {
                    let step = if mods.shift { 30_000_000 } else { 5_000_000 };
                    self.dispatch_command(TransportCommand::Seek(SeekTarget::RelativeUs(step)));
                }
            }
            VK_OEM_COMMA => {
                self.dispatch_command(TransportCommand::StepFrame { forward: false });
            }
            VK_OEM_PERIOD => {
                self.dispatch_command(TransportCommand::StepFrame { forward: true });
            }
            vk::UP => {
                let next = self.session.volume().step_up().as_f32();
                self.dispatch_command(TransportCommand::SetVolume(next));
            }
            vk::DOWN => {
                let next = self.session.volume().step_down().as_f32();
                self.dispatch_command(TransportCommand::SetVolume(next));
            }
            VK_M => self.dispatch_command(TransportCommand::ToggleMute),
            VK_F | vk::F11 => {
                let next = !window.is_full_screen();
                let _ = window.set_full_screen(next);
                self.damage.mark_full();
            }
            VK_OEM_4 => {
                let next = self.session.speed().step_down().as_f32();
                self.dispatch_command(TransportCommand::SetSpeed(next));
            }
            VK_OEM_6 => {
                let next = self.session.speed().step_up().as_f32();
                self.dispatch_command(TransportCommand::SetSpeed(next));
            }
            VK_BACK => {
                self.dispatch_command(TransportCommand::SetSpeed(1.0));
            }
            VK_C => {
                if self.selection.subtitle.is_some() {
                    self.select_subtitle_by_id(None);
                } else if let Some(first) = self.tracks.subtitles.first() {
                    self.select_subtitle_by_id(Some(first.id));
                }
            }
            VK_P => {
                self.playlist_open = !self.playlist_open;
                self.mark_controls();
            }
            VK_O if mods.ctrl => self.spawn_file_picker(false),
            vk::ESCAPE => {
                if window.is_full_screen() {
                    let _ = window.set_full_screen(false);
                    self.damage.mark_full();
                } else if self.playlist_open {
                    self.playlist_open = false;
                    self.mark_controls();
                } else if let Some(prev) = self.focused.take() {
                    self.damage.mark(control_bounds(&self.layout, prev));
                }
            }
            _ => {}
        }
    }

    fn shutdown(&mut self) {
        self.still = None;
        self.persist_prefs();
        self.sleep_guard.set_inhibit(false);
        self.backend.close();
        self.audio_sink.shutdown();
        self.thumb_worker.close();
        if let Some(smtc) = self.smtc.as_mut() {
            smtc.clear();
        }
        if let Some(p) = self.presenter.as_mut() {
            p.detach_from_window();
        }
    }
}

impl AppWindowHandler for MediaApp {
    fn chrome_hit_test(&self, local_x: f32, local_y: f32) -> ChromeHitTarget {
        if self.layout.hit_test(local_x, local_y).is_some() {
            return ChromeHitTarget::Client;
        }
        let tl = self
            .layout
            .chrome
            .traffic_lights
            .hit_button(local_x, local_y);
        let is_drag = self.layout.top_bar.contains(local_x, local_y) && tl.is_none();
        standard_chrome_hit_test(
            self.layout.width,
            self.layout.height,
            self.layout.scale,
            true,
            self.lights.state.maximized,
            local_x,
            local_y,
            tl,
            is_drag,
        )
    }

    fn cursor_shape(&self) -> WinCursor {
        let fills_display = self.still.is_some() && self.last_full_screen;
        if (fills_display
            || (self.metadata.has_video && self.session.state().is_active_rendering()))
            && self.motion.hud_alpha.value < 0.05
            && !self.layout.is_over_chrome(
                self.last_pointer.0,
                self.last_pointer.1,
                self.playlist_open,
            )
        {
            WinCursor::Hidden
        } else {
            WinCursor::Arrow
        }
    }

    fn on_event(&mut self, window: &mut MakoAppWindow, event: AppWindowEvent) {
        // Apply any result returned by a deferred GlassMenu modal task.
        let modal_cmd = self.pending_modal_cmd.borrow_mut().take();
        if let Some(cmd) = modal_cmd {
            self.apply_menu_command(window, cmd);
        }

        match event {
            AppWindowEvent::MouseMove { x, y, .. } => {
                self.last_pointer = (x, y);
                self.last_pointer_activity = Instant::now();
                let chrome_changed =
                    self.lights
                        .state
                        .on_pointer_move(&self.layout.chrome.traffic_lights, x, y);
                if chrome_changed {
                    self.chrome_anim.sync_targets(&self.lights.state);
                    self.damage.mark(top_bar_bounds(&self.layout));
                }

                if let Some(drag) = self.dragging {
                    match drag {
                        DragTarget::SeekBar => {
                            let frac = self.layout.seek_fraction_at(x);
                            let dur = self.session.duration_us().unwrap_or(0);
                            if let ScrubAction::CommitDragSeek { target_pts_us } =
                                self.scrub.on_drag_move(frac, dur, self.mono_us())
                            {
                                self.dispatch_command(TransportCommand::Seek(
                                    SeekTarget::AbsoluteUs(target_pts_us),
                                ));
                            }
                            self.mark_controls();
                        }
                        DragTarget::Volume => {
                            let vol = self.layout.volume_at(x);
                            self.dispatch_command(TransportCommand::SetVolume(vol));
                        }
                        DragTarget::Still => self.with_still(|still, _| still.drag(x, y)),
                        DragTarget::StillBar => {
                            let part = self.layout.still_fraction_at(x);
                            self.with_still(|still, _| still.hold_bar(part));
                        }
                    }
                } else {
                    if let Some(still) = self.still.as_mut()
                        && still.hover(x, y)
                    {
                        self.damage.mark(still.area());
                    }
                    let next_hover = self.layout.hit_test(x, y);
                    if next_hover != self.hovered {
                        if let Some(prev) = self.hovered {
                            self.damage.mark(control_bounds(&self.layout, prev));
                        }
                        if let Some(next) = next_hover {
                            self.damage.mark(control_bounds(&self.layout, next));
                        }
                        self.hovered = next_hover;
                    }
                    if next_hover == Some(Control::SeekBar)
                        && let Some(dur) = self.session.duration_us()
                    {
                        let frac = self.layout.seek_fraction_at(x);
                        let now_us = self.mono_us();
                        let action = self
                            .thumb_worker
                            .with_cache(|cache| self.scrub.on_hover_move(frac, dur, now_us, cache));
                        if self.metadata.has_video
                            && let ScrubAction::DecodeThumbnail(req) = action
                        {
                            self.thumb_worker.request(req);
                        }
                    } else if self.scrub.is_visible() {
                        self.scrub.on_hover_leave();
                        self.thumb_worker.cancel_pending();
                    }
                }
            }
            AppWindowEvent::MouseLeave => {
                self.last_pointer = POINTER_AWAY;
                if let Some(still) = self.still.as_mut()
                    && still.hover(POINTER_AWAY.0, POINTER_AWAY.1)
                {
                    self.damage.mark(still.area());
                }
                if self.lights.state.on_pointer_leave() {
                    self.chrome_anim.sync_targets(&self.lights.state);
                    self.damage.mark(top_bar_bounds(&self.layout));
                }
                if self.dragging.is_none() {
                    if let Some(prev) = self.hovered.take() {
                        self.damage.mark(control_bounds(&self.layout, prev));
                    }
                    if self.scrub.is_visible() {
                        self.scrub.on_hover_leave();
                        self.thumb_worker.cancel_pending();
                    }
                }
            }
            AppWindowEvent::CaptureLost => {
                self.with_still(|still, _| still.let_go());
                self.with_still(|still, _| still.let_go_of_bar());
                if self.dragging.take().is_some() {
                    let _ = self.scrub.on_drag_end(false);
                    self.mark_controls();
                }
                if let Some(prev) = self.pressed.take() {
                    self.damage.mark(control_bounds(&self.layout, prev));
                }
            }
            AppWindowEvent::MouseDown { x, y, button, .. } => {
                self.last_pointer = (x, y);
                self.last_pointer_activity = Instant::now();
                if button == 1 {
                    // Right-click anywhere opens Mako's native Liquid Glass context menu.
                    self.pending_menu = Some(PendingMenuKind::Context { anchor: (x, y) });
                } else if button == 0 {
                    if self
                        .lights
                        .state
                        .on_pointer_down(&self.layout.chrome.traffic_lights, x, y)
                    {
                        self.chrome_anim.sync_targets(&self.lights.state);
                        self.damage.mark(top_bar_bounds(&self.layout));
                    } else if let Some(ctrl) = self.layout.hit_test(x, y) {
                        if let Some(prev) = self.focused {
                            self.damage.mark(control_bounds(&self.layout, prev));
                        }
                        self.pressed = Some(ctrl);
                        self.focused = Some(ctrl);
                        self.focus_ring = false;
                        self.damage.mark(control_bounds(&self.layout, ctrl));
                        match ctrl {
                            Control::SeekBar => {
                                self.dragging = Some(DragTarget::SeekBar);
                                window.capture_pointer();
                                let frac = self.layout.seek_fraction_at(x);
                                let dur = self.session.duration_us().unwrap_or(0);
                                if let ScrubAction::CommitDragSeek { target_pts_us } =
                                    self.scrub.on_drag_move(frac, dur, self.mono_us())
                                {
                                    self.dispatch_command(TransportCommand::Seek(
                                        SeekTarget::AbsoluteUs(target_pts_us),
                                    ));
                                }
                            }
                            Control::VolumeSlider => {
                                self.dragging = Some(DragTarget::Volume);
                                window.capture_pointer();
                                let vol = self.layout.volume_at(x);
                                self.dispatch_command(TransportCommand::SetVolume(vol));
                            }
                            Control::StillBar => {
                                self.dragging = Some(DragTarget::StillBar);
                                window.capture_pointer();
                                let part = self.layout.still_fraction_at(x);
                                self.with_still(|still, _| still.hold_bar(part));
                            }
                            _ => {}
                        }
                    } else {
                        if let Some(prev) = self.focused.take() {
                            self.damage.mark(control_bounds(&self.layout, prev));
                        }
                        let is_over = self.layout.is_over_chrome(x, y, self.playlist_open)
                            || self.layout.is_on_glass(x, y);
                        let shows = self.motion.hud_alpha.value > 0.15;
                        if let Some(still) = self.still.as_mut()
                            && !(is_over && shows)
                            && still.press(x, y)
                        {
                            self.dragging = Some(DragTarget::Still);
                            window.capture_pointer();
                            self.damage.mark(still.area());
                        }
                    }
                }
            }
            AppWindowEvent::MouseUp { x, y, button, .. } => {
                if button == 0 {
                    let up =
                        self.lights
                            .state
                            .on_pointer_up(&self.layout.chrome.traffic_lights, x, y);
                    if up.dirty || up.action.is_some() {
                        self.chrome_anim.sync_targets(&self.lights.state);
                        self.damage.mark(top_bar_bounds(&self.layout));
                    }
                    if let Some(action) = up.action {
                        match action {
                            ChromeAction::Close => {
                                self.closing = true;
                                window.request_close();
                            }
                            ChromeAction::Minimize => window.minimize(),
                            ChromeAction::ToggleMaximize => window.toggle_maximize(),
                        }
                    } else if let Some(drag) = self.dragging.take() {
                        window.release_pointer();
                        if matches!(drag, DragTarget::SeekBar) {
                            let keep_hover = self.layout.seek_hit.contains(x, y);
                            if let Some(final_pts) = self.scrub.on_drag_end(keep_hover) {
                                self.dispatch_command(TransportCommand::Seek(
                                    SeekTarget::AbsoluteUs(final_pts),
                                ));
                            }
                        } else if matches!(drag, DragTarget::Still) {
                            self.with_still(|still, _| still.let_go());
                        } else if matches!(drag, DragTarget::StillBar) {
                            self.with_still(|still, _| still.let_go_of_bar());
                        } else {
                            self.persist_prefs();
                        }
                        self.pressed = None;
                        self.mark_controls();
                    } else if let Some(pressed) = self.pressed.take() {
                        self.damage.mark(control_bounds(&self.layout, pressed));
                        if self.layout.hit_test(x, y) == Some(pressed) {
                            self.activate_control(window, pressed);
                        }
                    }
                }
            }
            AppWindowEvent::DoubleClick { x, y, .. } => {
                let is_on_glass = self.motion.hud_alpha.value > 0.15
                    && (self.layout.is_on_glass(x, y)
                        || self.layout.is_over_chrome(x, y, self.playlist_open));
                if !is_on_glass && self.layout.stage_rect.contains(x, y) {
                    let next = !window.is_full_screen();
                    let _ = window.set_full_screen(next);
                    self.damage.mark_full();
                }
            }
            AppWindowEvent::Wheel {
                x,
                y,
                delta_x,
                delta_y,
                mods,
                ..
            } => {
                self.last_pointer_activity = Instant::now();
                if self.dragging.is_none() {
                    if self.playlist_open && self.layout.playlist_list_rect.contains(x, y) {
                        let content_h = self.playlist.len() as f32
                            * (PLAYLIST_ROW_H_DIP * self.dpi_scale).round();
                        let max_scroll =
                            (content_h - self.layout.playlist_list_rect.height).max(0.0);
                        self.playlist_scroll_px =
                            (self.playlist_scroll_px - delta_y * 40.0).clamp(0.0, max_scroll);
                        self.damage.mark(list_bounds(&self.layout));
                    } else if self.still.is_some() {
                        let (turned, held) = ((delta_x, delta_y), (mods.ctrl, mods.shift));
                        self.with_still(|still, engine| still.wheel((x, y), turned, held, engine));
                    } else {
                        let next = if delta_y > 0.0 {
                            self.session.volume().step_up().as_f32()
                        } else {
                            self.session.volume().step_down().as_f32()
                        };
                        self.dispatch_command(TransportCommand::SetVolume(next));
                    }
                }
            }
            AppWindowEvent::KeyDown { vk: key, mods } => self.handle_key(window, key, mods),
            AppWindowEvent::Resized {
                width,
                height,
                dpi_scale,
                maximized,
            } => {
                let was_minimized = self.minimized;
                self.minimized = window.is_minimized();
                if self.minimized {
                    release_minimized_buffers(&mut self.pixels, &mut self.damage);
                } else {
                    self.width = width.max(1);
                    self.height = height.max(1);
                    self.dpi_scale = dpi_scale.clamp(1.0, 3.0);
                    self.thumb_worker.set_size(self.preview_size());
                    self.display_period_us =
                        display_period(window.monitor_rect()).as_micros().max(1) as i64;
                    let maximized_changed = self.lights.state.on_maximized_changed(maximized);
                    if maximized_changed {
                        self.chrome_anim.sync_targets(&self.lights.state);
                    }
                    let full_screen = window.is_full_screen();
                    let fullscreen_changed = full_screen != self.last_full_screen;
                    self.last_full_screen = full_screen;

                    self.recompute_layout(window);
                    self.update_presenter_layer_bounds();
                    if maximized_changed || fullscreen_changed || was_minimized {
                        self.flush_presenter_resize();
                    } else {
                        self.pending_presenter_resize = true;
                        self.last_resize_at = Some(Instant::now());
                    }
                    self.scene.invalidate_subtitles();
                    self.visual.subtitle_key = None;
                    self.damage.mark_full();
                }
            }
            AppWindowEvent::Minimized => {
                self.minimized = true;
                self.scrub.on_hover_leave();
                self.thumb_worker.cancel_pending();
                release_minimized_buffers(&mut self.pixels, &mut self.damage);
                if let Some(film) = &mut self.presenter {
                    film.rest();
                }
                self.scene.rest();
                if let Some(still) = self.still.as_mut() {
                    still.rest();
                }
                (self.still_layer, self.still_below) = (None, false);
                settle_memory_aside(Duration::ZERO);
                self.sleep_guard.set_inhibit(false);
                window.set_animating(false);
            }
            AppWindowEvent::MoveFinished => {
                self.display_period_us =
                    display_period(window.monitor_rect()).as_micros().max(1) as i64;
                if self.pending_presenter_resize {
                    self.flush_presenter_resize();
                }
            }
            AppWindowEvent::FocusChanged(focused) => {
                if focused && self.minimized && !window.is_minimized() {
                    self.minimized = false;
                    self.damage.mark_full();
                    if let Some(p) = self.presenter.as_mut() {
                        let _ = p.re_present_last();
                    }
                }
                if self.lights.state.on_focus_changed(focused) {
                    self.chrome_anim.sync_targets(&self.lights.state);
                    self.damage.mark(top_bar_bounds(&self.layout));
                }
                if !focused && self.dragging.take().is_some() {
                    self.with_still(|still, _| still.let_go());
                    self.with_still(|still, _| still.let_go_of_bar());
                    window.release_pointer();
                    let _ = self.scrub.on_drag_end(false);
                    self.mark_controls();
                }
            }
            AppWindowEvent::SystemThemeChanged(dark) => {
                self.os_dark = dark;
                let resolved = self.appearance.interface.dark(dark);
                self.tokens = ThemeTokens::from_appearance(&self.appearance, dark);
                window.set_dark_mode(resolved);
                self.damage.mark_full();
            }
            AppWindowEvent::SystemMotionChanged(reduced) => {
                self.os_reduced_motion = reduced;
            }
            AppWindowEvent::WallpaperChanged => {
                if let Some(cap) = self.menu_capture.as_mut() {
                    refresh_menu_capture_wallpaper(cap);
                }
            }
            AppWindowEvent::ExternalDrop(paths) => {
                self.open_paths(&paths, false);
                window.focus_and_restore();
            }
            AppWindowEvent::WorkerWake => {
                self.drain_async_channels(window);
                self.hear_still();
                self.hear_cover();
                self.present_pending_video_frames(false);
            }
            AppWindowEvent::AnimationTick => {
                let now = Instant::now();
                let dt = now.saturating_duration_since(self.last_tick).as_secs_f32();
                self.last_tick = now;

                self.drain_async_channels(window);
                self.hear_still();
                self.hear_cover();
                self.present_pending_video_frames(false);

                // Poll debounced scrub hover thumbnail dispatch (video streams only).
                if self.metadata.has_video
                    && let Some(dur) = self.session.duration_us()
                {
                    let now_us = self.mono_us();
                    let action = self
                        .thumb_worker
                        .with_cache(|cache| self.scrub.poll_debounce(dur, now_us, cache));
                    if let ScrubAction::DecodeThumbnail(req) = action {
                        self.thumb_worker.request(req);
                    }
                }

                let pref = self.motion_pref();
                if let Some(still) = self.still.as_mut()
                    && still.step(dt, pref)
                {
                    let area = still.area();
                    self.mark_still(area);
                }
                let prev_seek_knob = self.motion.seek_knob.value;
                let prev_vol_knob = self.motion.vol_knob.value;
                let prev_still_knob = self.motion.still_knob.value;
                let prev_drawer = self.motion.playlist_slide.value;
                if self.motion.step(dt, pref) {
                    if (self.motion.seek_knob.value - prev_seek_knob).abs() > 1e-4
                        || (self.motion.vol_knob.value - prev_vol_knob).abs() > 1e-4
                        || (self.motion.still_knob.value - prev_still_knob).abs() > 1e-4
                    {
                        self.mark_controls();
                    }
                    if (self.motion.playlist_slide.value - prev_drawer).abs() > 0.002 {
                        self.recompute_layout(window);
                        self.damage.mark_full();
                    }
                }
                if self.pending_presenter_resize
                    && !self.motion.playlist_slide.is_moving()
                    && self
                        .last_resize_at
                        .is_none_or(|t| t.elapsed() >= RESIZE_COALESCE_IDLE)
                {
                    self.flush_presenter_resize();
                }
                if self.memory_settles_at.is_some_and(|at| now >= at) {
                    self.memory_settles_at = None;
                    settle_memory_aside(Duration::ZERO);
                }
                if self.chrome_anim.is_animating() {
                    self.chrome_anim.step(dt);
                    self.lights.anim = self.chrome_anim.snapshot();
                    self.damage.mark(top_bar_bounds(&self.layout));
                }
            }
            AppWindowEvent::PaintRequested => {
                if !self.minimized && !window.is_minimized() {
                    self.damage.mark_full();
                } else if self.minimized && !window.is_minimized() {
                    self.minimized = false;
                    self.damage.mark_full();
                    if let Some(p) = self.presenter.as_mut() {
                        let _ = p.re_present_last();
                    }
                }
            }
            AppWindowEvent::CloseRequested | AppWindowEvent::SmokeTimeout => {
                self.closing = true;
                self.persist_prefs();
                window.request_close();
            }
            AppWindowEvent::KeyUp { .. }
            | AppWindowEvent::Char(_)
            | AppWindowEvent::DisksChanged
            | AppWindowEvent::FilesOver(_) => {}
        }

        if std::mem::take(&mut self.title_dirty) {
            self.update_window_title(window);
        }
        if !self.minimized {
            self.sync_preview();
            self.recompute_layout(window);
        }
        self.sync_still(window);
        if !self.minimized {
            self.show_below(window);
            self.sync_glass_backdrop_width(window);
            self.sync_dynamic_ui_damage();
        }
        self.sync_smtc(false);
        self.update_animation_targets(window);
        if !self.minimized && self.damage.is_dirty() {
            self.paint(window);
        }
        self.put_layer_away();
    }

    fn take_deferred_modal(&mut self, window: &mut MakoAppWindow) -> Option<ModalTask> {
        let kind = self.pending_menu.take()?;
        let (local_anchor, placement) = match kind {
            PendingMenuKind::Context { anchor } => (anchor, AnchorPlacement::Cursor),
            PendingMenuKind::Subtitles { anchor, placement } => (anchor, placement),
            PendingMenuKind::Speed { anchor, placement }
            | PendingMenuKind::Zoom { anchor, placement }
            | PendingMenuKind::Options { anchor, placement } => (anchor, placement),
        };
        let screen_anchor = window.client_to_screen(local_anchor.0, local_anchor.1);
        let monitor_rect = window.monitor_rect();
        let dpi_scale = self.dpi_scale;
        let entries = self.build_menu_entries(kind, window.is_full_screen());
        let theme = DockTheme::from_mode(self.appearance.glass_mode(self.os_dark))
            .with_appearance(self.appearance, self.os_dark);
        let dcomp_ctx = window.ensure_dcomp_ctx();
        if self.menu_capture.is_none()
            && let Some(ctx) = dcomp_ctx.as_deref()
        {
            self.menu_capture = Some(start_menu_capture(ctx));
        }
        let capture = self.menu_capture.as_ref().and_then(wait_for_menu_capture);
        let out_slot = Rc::clone(&self.pending_modal_cmd);
        let modal_open = Rc::clone(&self.modal_open);
        let wake = self.wake_handle;

        // The film goes on behind the menu: the menu's own loop hands this window its ticks, after
        // its own frames, and showing a frame of the film waits for nothing.
        self.modal_open.set(true);

        Some(Box::new(move || {
            let backdrop = GlassBackdropContext {
                dcomp_ctx: dcomp_ctx.as_deref(),
                capture_source: capture.as_ref(),
                host_backdrop: None,
                liquid_droplet: false,
                dock_material: false,
                hands_back_foreground: false,
                instant_open: false,
            };
            let chosen = show_glass_menu(
                screen_anchor,
                monitor_rect,
                placement,
                &theme,
                dpi_scale,
                &entries,
                backdrop,
            );
            modal_open.set(false);
            // What its glass took of the screen.
            settle_memory_aside(SETTLES_AFTER);
            if let Some(cmd) = chosen {
                *out_slot.borrow_mut() = Some(cmd);
            }
            // Always wake the host, also when nothing was chosen: the controls only stay for as
            // long as the menu is open.
            wake.wake();
            None
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_asks_for_no_frames_at_rest_and_the_controls_over_it_go() {
        let decide = |motion_moving, playlist_open, recently| {
            compute_animation_decision(
                false,
                false,
                false,
                true,
                false,
                motion_moving,
                false,
                false,
                false,
                playlist_open,
                false,
                recently,
            )
        };
        let touched = decide(false, false, true);
        assert!(touched.hud_wanted && touched.should_animate);
        let rests = decide(false, false, false);
        assert!(!rests.hud_wanted && !rests.should_animate);
        // With the list open the controls stay, and nothing has to be drawn for that.
        let listed = decide(false, true, false);
        assert!(listed.hud_wanted && !listed.should_animate);
        assert!(decide(true, false, false).should_animate);
    }

    #[test]
    fn a_list_opens_its_files_and_one_with_none_left_opens_itself() {
        let folder = std::env::temp_dir().join(format!("mako-media-list-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (song, list, lost) = (
            folder.join("a song.mp3"),
            folder.join("list.m3u"),
            folder.join("lost.m3u"),
        );
        std::fs::write(&song, b"x").unwrap();
        std::fs::create_dir_all(folder.join("other")).unwrap();
        std::fs::write(&list, "#EXTM3U\r\nother/../a song.mp3\r\ngone.mp3\r\n").unwrap();
        std::fs::write(&lost, "gone.mp3\n").unwrap();
        assert_eq!(listed(&list), std::slice::from_ref(&song));
        assert_eq!(listed(&lost), std::slice::from_ref(&lost));
        assert_eq!(listed(&song), std::slice::from_ref(&song));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_file_dialog_offers_every_kind_of_file() {
        let pattern = media_file_pattern();
        for kind in ["*.mkv", "*.flac", "*.heic", "*.pdf", "*.cbz", "*.docx", "*.txt", "*.m3u"] {
            assert!(pattern.split(';').any(|p| p == kind), "{kind}");
        }
    }

    #[test]
    fn media_motion_springs_settle_to_zero_idle_cost_in_both_full_and_reduced_motion() {
        let mut motion = MediaMotion::new();
        assert!(!motion.is_moving());

        motion.hud_alpha.set_target(0.0);
        motion.seek_knob.set_target(1.0);
        motion.vol_knob.set_target(1.0);
        motion.playlist_slide.set_target(1.0);
        assert!(motion.is_moving());

        // Step at 120 Hz for at most 1.5 seconds -> every spring MUST settle cleanly (0% GPU idle).
        let mut frames = 0usize;
        while motion.is_moving() && frames < 180 {
            motion.step(1.0 / 120.0, MotionPreference::Full);
            frames += 1;
        }
        assert!(
            !motion.is_moving(),
            "all media UI springs must settle within 1.5s to guarantee 0% GPU at idle"
        );
        assert_eq!(motion.hud_alpha.value, 0.0);
        assert_eq!(motion.seek_knob.value, 1.0);
        assert_eq!(motion.playlist_slide.value, 1.0);

        // Under Reduced Motion, every spring settles on the very first step.
        motion.hud_alpha.set_target(1.0);
        motion.playlist_slide.set_target(0.0);
        assert!(motion.step(1.0 / 60.0, MotionPreference::Reduced));
        assert!(!motion.is_moving());
        assert_eq!(motion.hud_alpha.value, 1.0);
        assert_eq!(motion.playlist_slide.value, 0.0);
    }

    #[test]
    fn dynamic_damage_stays_empty_during_hidden_hud_video_with_static_subtitles() {
        let layout = Layout::compute(LayoutInput {
            width: 1280,
            height: 720,
            dpi_scale: 1.0,
            full_screen: false,
            has_media: true,
            has_video: true,
            still: None,
            hud_alpha: 0.0,
            playlist_progress: 0.0,
            playlist_len: 0,
            playlist_scroll_px: 0.0,
        });
        let sub_key_a = SubtitlePaintKey {
            content_hash: 0xAA,
            viewport_x: 0,
            viewport_y: 0,
            viewport_w: 1280,
            viewport_h: 720,
        };
        let sub_key_b = SubtitlePaintKey {
            content_hash: 0xBB,
            ..sub_key_a
        };

        let mut prev = UiVisualState {
            hud_alpha_q: 0,
            subtitle_key: Some(sub_key_a),
            ..UiVisualState::default()
        };

        // Advancing playback position across multiple frames & seconds with hidden HUD and static
        // subtitles must produce ZERO UI overlay damage.
        for pos_us in [1_000_000, 1_500_000, 2_000_000, 5_300_000] {
            let mut damage = Damage::CLEAN;
            compute_dynamic_damage(
                &mut prev,
                &DynamicUiInput {
                    layout: &layout,
                    has_media: true,
                    has_video: true,
                    position_us: pos_us,
                    duration_us: Some(60_000_000),
                    hud_alpha: 0.0,
                    subtitle_key: Some(sub_key_a),
                    chapter_idx: None,
                    scrub: None,
                    scrub_hover_sec: None,
                    scrub_chapter_idx: None,
                    scrub_thumb_stamp: None,
                    status_banner: None,
                },
                &mut damage,
            );
            assert!(
                !damage.is_dirty(),
                "hidden HUD + static subtitles must not trigger UI repaints at pos_us={pos_us}"
            );
        }

        // Subtitle cue change marks only the subtitle viewport, not full-screen.
        let mut sub_damage = Damage::CLEAN;
        compute_dynamic_damage(
            &mut prev,
            &DynamicUiInput {
                layout: &layout,
                has_media: true,
                has_video: true,
                position_us: 6_000_000,
                duration_us: Some(60_000_000),
                hud_alpha: 0.0,
                subtitle_key: Some(sub_key_b),
                chapter_idx: None,
                scrub: None,
                scrub_hover_sec: None,
                scrub_chapter_idx: None,
                scrub_thumb_stamp: None,
                status_banner: None,
            },
            &mut sub_damage,
        );
        assert!(sub_damage.is_dirty());
        assert!(!sub_damage.full);
        assert_eq!(sub_damage.parts.len(), 1);
    }

    #[test]
    fn dynamic_damage_invalidates_only_hud_on_visible_second_or_seek_pixel_change() {
        let layout = Layout::compute(LayoutInput {
            width: 1040,
            height: 640,
            dpi_scale: 1.0,
            full_screen: false,
            has_media: true,
            has_video: false,
            still: None,
            hud_alpha: 1.0,
            playlist_progress: 0.0,
            playlist_len: 0,
            playlist_scroll_px: 0.0,
        });
        let mut prev = UiVisualState {
            elapsed_sec: 10,
            seek_px: ((10_000_000.0 / 300_000_000.0) * layout.seek_track.width as f64).round()
                as i32,
            hud_alpha_q: 255,
            ..UiVisualState::default()
        };

        // Tiny sub-second advance that changes neither visible second nor quantized seek pixel
        // must produce zero damage.
        let mut sub_tick = Damage::CLEAN;
        compute_dynamic_damage(
            &mut prev,
            &DynamicUiInput {
                layout: &layout,
                has_media: true,
                has_video: false,
                position_us: 10_050_000,
                duration_us: Some(300_000_000),
                hud_alpha: 1.0,
                subtitle_key: None,
                chapter_idx: None,
                scrub: None,
                scrub_hover_sec: None,
                scrub_chapter_idx: None,
                scrub_thumb_stamp: None,
                status_banner: None,
            },
            &mut sub_tick,
        );
        assert!(!sub_tick.is_dirty());

        // Advancing by 1 full second invalidates ONLY the HUD capsule bounds.
        let mut sec_tick = Damage::CLEAN;
        compute_dynamic_damage(
            &mut prev,
            &DynamicUiInput {
                layout: &layout,
                has_media: true,
                has_video: false,
                position_us: 11_000_000,
                duration_us: Some(300_000_000),
                hud_alpha: 1.0,
                subtitle_key: None,
                chapter_idx: None,
                scrub: None,
                scrub_hover_sec: None,
                scrub_chapter_idx: None,
                scrub_thumb_stamp: None,
                status_banner: None,
            },
            &mut sec_tick,
        );
        assert!(sec_tick.is_dirty());
        assert!(!sec_tick.full);
        assert_eq!(sec_tick.parts, vec![hud_capsule_bounds(&layout)]);
    }

    #[test]
    fn the_film_goes_on_behind_a_menu_and_stops_when_minimized_or_at_rest() {
        // Active video playback normally keeps animation pacer running.
        let playing = compute_animation_decision(
            false, false, false, true, true, false, false, false, false, false, false, false,
        );
        assert!(playing.should_animate);
        assert!(!playing.hud_wanted);

        // Minimized stops VSync animation pacer even while playback continues in background.
        let minimized = compute_animation_decision(
            true, false, false, true, true, true, true, false, false, false, false, true,
        );
        assert!(!minimized.should_animate);

        // An open menu keeps the controls, and the film goes on behind it.
        let modal = compute_animation_decision(
            false, true, false, true, true, true, false, false, false, false, false, false,
        );
        assert!(modal.should_animate);
        assert!(modal.hud_wanted);

        // Behind the menu of a paused film nothing moves: 0% GPU/CPU.
        let modal_at_rest = compute_animation_decision(
            false, true, false, false, false, false, false, false, false, false, false, false,
        );
        assert!(!modal_at_rest.should_animate);
        assert!(modal_at_rest.hud_wanted);

        // Pending menu keeps HUD wanted before modal handoff.
        let pending = compute_animation_decision(
            false, false, true, true, true, false, false, false, false, false, false, false,
        );
        assert!(pending.hud_wanted);

        // Paused idle with settled springs -> 0% GPU/CPU at idle.
        let idle = compute_animation_decision(
            false, false, false, false, false, false, false, false, false, false, false, false,
        );
        assert!(!idle.should_animate);
    }

    #[test]
    fn minimize_cleanup_releases_framebuffer_and_clears_damage() {
        let mut pixels = vec![0xFF_112233u32; 1920 * 1080];
        let mut damage = Damage::FULL;
        release_minimized_buffers(&mut pixels, &mut damage);
        assert_eq!(pixels.len(), 0);
        assert_eq!(pixels.capacity(), 0);
        assert!(!damage.is_dirty());
    }

    #[test]
    fn dynamic_damage_throttles_scrub_jitter_and_updates_popover_union_only() {
        let layout = Layout::compute(LayoutInput {
            width: 1040,
            height: 640,
            dpi_scale: 1.0,
            full_screen: false,
            has_media: true,
            has_video: true,
            still: None,
            hud_alpha: 1.0,
            playlist_progress: 0.0,
            playlist_len: 0,
            playlist_scroll_px: 0.0,
        });
        let pop_a = layout.scrub_popover_rect(0.25, true, 160, 90, false);
        let pop_b = layout.scrub_popover_rect(0.50, true, 160, 90, false);
        let round = |rect| plate_bounds(rect, layout.scale);
        let mut prev = UiVisualState {
            elapsed_sec: 10,
            seek_px: ((10_000_000.0 / 120_000_000.0) * layout.seek_track.width as f64).round()
                as i32,
            hud_alpha_q: 255,
            scrub: Some((pop_a, 255)),
            scrub_hover_sec: Some(30),
            scrub_chapter_idx: None,
            scrub_thumb_stamp: Some((30_000_000, 160, 90)),
            ..UiVisualState::default()
        };

        // Identical pixel-snapped popover rect, formatted second, and thumbnail -> 0 damage.
        let mut jitter = Damage::CLEAN;
        compute_dynamic_damage(
            &mut prev,
            &DynamicUiInput {
                layout: &layout,
                has_media: true,
                has_video: true,
                position_us: 10_000_000,
                duration_us: Some(120_000_000),
                hud_alpha: 1.0,
                subtitle_key: None,
                chapter_idx: None,
                scrub: Some((pop_a, 255)),
                scrub_hover_sec: Some(30),
                scrub_chapter_idx: None,
                scrub_thumb_stamp: Some((30_000_000, 160, 90)),
                status_banner: None,
            },
            &mut jitter,
        );
        assert!(!jitter.is_dirty());

        // Moving popover to a new position marks ONLY old and new popover rects (not full screen).
        let mut moved = Damage::CLEAN;
        compute_dynamic_damage(
            &mut prev,
            &DynamicUiInput {
                layout: &layout,
                has_media: true,
                has_video: true,
                position_us: 10_000_000,
                duration_us: Some(120_000_000),
                hud_alpha: 1.0,
                subtitle_key: None,
                chapter_idx: None,
                scrub: Some((pop_b, 255)),
                scrub_hover_sec: Some(60),
                scrub_chapter_idx: None,
                scrub_thumb_stamp: Some((30_000_000, 160, 90)),
                status_banner: None,
            },
            &mut moved,
        );
        assert!(moved.is_dirty());
        assert!(!moved.full);
        assert_eq!(moved.parts, vec![round(pop_a), round(pop_b)]);

        // Arriving thumbnail updates ONLY the current popover rect.
        let mut thumb_arrived = Damage::CLEAN;
        compute_dynamic_damage(
            &mut prev,
            &DynamicUiInput {
                layout: &layout,
                has_media: true,
                has_video: true,
                position_us: 10_000_000,
                duration_us: Some(120_000_000),
                hud_alpha: 1.0,
                subtitle_key: None,
                chapter_idx: None,
                scrub: Some((pop_b, 255)),
                scrub_hover_sec: Some(60),
                scrub_chapter_idx: None,
                scrub_thumb_stamp: Some((60_000_000, 160, 90)),
                status_banner: None,
            },
            &mut thumb_arrived,
        );
        assert!(thumb_arrived.is_dirty());
        assert!(!thumb_arrived.full);
        assert_eq!(thumb_arrived.parts, vec![round(pop_b)]);

        // Over the buttons at the right it takes their place, and they are drawn anew with it.
        let pop_c = layout.scrub_popover_rect(1.0, true, 160, 90, false);
        let mut over = Damage::CLEAN;
        compute_dynamic_damage(
            &mut prev,
            &DynamicUiInput {
                layout: &layout,
                has_media: true,
                has_video: true,
                position_us: 10_000_000,
                duration_us: Some(120_000_000),
                hud_alpha: 1.0,
                subtitle_key: None,
                chapter_idx: None,
                scrub: Some((pop_c, 255)),
                scrub_hover_sec: Some(119),
                scrub_chapter_idx: None,
                scrub_thumb_stamp: Some((60_000_000, 160, 90)),
                status_banner: None,
            },
            &mut over,
        );
        let tools = control_bounds(&layout, Control::SpeedMenu);
        assert_eq!(over.parts, vec![round(pop_b), round(pop_c), tools]);
    }

    #[test]
    fn audio_only_extension_heuristic_avoids_eager_video_presenter() {
        for audio in ["song.mp3", "track.FLAC", "clip.wav", "voice.opus", "a.m4a"] {
            assert!(is_known_audio_only_path(Path::new(audio)), "{audio}");
        }
        for video in ["movie.mp4", "clip.mkv", "demo.webm", "stream.mov", "noext"] {
            assert!(!is_known_audio_only_path(Path::new(video)), "{video}");
        }
    }

    #[test]
    fn audio_clock_sync_guard_blocks_pending_seek_and_stale_generations() {
        let fmt = AudioFormat {
            sample_rate: 48_000,
            channels: 2,
        };
        let (mut prod, _cons, shared) = crate::media::audio_ring_channel(fmt, 120);
        let gen1 = SeekGeneration::new(1);
        let gen2 = SeekGeneration::new(2);
        shared.set_seek_generation(gen1);

        // No valid PTS yet -> must not sync.
        assert!(!should_sync_audio_clock(
            None,
            true,
            &PlaybackState::Playing,
            &shared,
            gen1,
        ));

        let pcm = vec![0.0f32; 480 * 2];
        assert_eq!(
            prod.push_interleaved_for_generation(&pcm, 10_000_000, PlaybackSpeed::NORMAL, gen1),
            480
        );
        // Valid gen1 audio while playing with no seek in flight -> allowed.
        assert!(should_sync_audio_clock(
            None,
            true,
            &PlaybackState::Playing,
            &shared,
            gen1,
        ));
        // While a seek is in flight -> blocked even if old PTS were still present.
        assert!(!should_sync_audio_clock(
            Some(gen2),
            true,
            &PlaybackState::Playing,
            &shared,
            gen2,
        ));
        // Mismatched generation -> blocked.
        assert!(!should_sync_audio_clock(
            None,
            true,
            &PlaybackState::Playing,
            &shared,
            gen2,
        ));
        // After advancing seek generation, PTS is invalidated until fresh gen2 audio arrives.
        shared.set_seek_generation(gen2);
        assert!(!should_sync_audio_clock(
            None,
            true,
            &PlaybackState::Playing,
            &shared,
            gen2,
        ));
        assert_eq!(
            prod.push_interleaved_for_generation(&pcm, 2_000_000, PlaybackSpeed::NORMAL, gen2),
            480
        );
        assert!(should_sync_audio_clock(
            None,
            true,
            &PlaybackState::Playing,
            &shared,
            gen2,
        ));
    }
}
