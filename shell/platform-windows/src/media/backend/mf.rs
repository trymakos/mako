//! Native Windows 11 Media Foundation decoder backend (`mfplat.dll` + `mfreadwrite.dll`).
//!
//! Provides zero-external-dependency playback for standard Windows media containers and codecs
//! (`.mp4`, `.m4v`, `.mov`, `.wmv`, `.avi`, `.mp3`, `.m4a`, `.aac`, `.wav`, `.flac`, `.alac`,
//! `.wma`, `.opus`, and Windows-codec `.mkv`) whenever shared FFmpeg 8.x DLLs are not bundled
//! alongside `mako-media.exe`.
//!
//! Outputs `NV12` video frames directly into [`DecodedVideoFrame`] (consumed by
//! [`crate::media::VideoPresenter`]) and `f32` interleaved PCM through
//! [`crate::media::AudioDspPipeline`] into the lock-free [`crate::media::AudioRingProducer`]
//! feeding [`crate::media::WasapiAudioSink`].

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use media_core::{
    AudioFormat, AudioTrackInfo, BackendEvent, ColorDescriptor, ColorPrimaries, ColorRange,
    ColorSpace, ColorTransfer, DecodeLimits, DecoderMode, FallbackReason, MediaBackend, MediaError,
    MediaMetadata, MediaOpenResult, PixelFormat, PlaybackSpeed, SeekGeneration, ThumbnailImage,
    TrackId, TrackInventory, VideoFrameMeta, VideoTrackInfo,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVDecNumWorkerThreads, ICodecAPI, IMF2DBuffer2, IMFAttributes, IMFDXGIBuffer,
    IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader,
    IMFSourceReaderEx, IMFTransform, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
    MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX,
    MF_PD_DURATION, MF_PROPERTY_HANDLER_SERVICE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_D3D_MANAGER,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_SOURCE_READERF_STREAMTICK,
    MF_VERSION, MF2DBuffer_LockFlags_Read, MFAudioFormat_AAC, MFAudioFormat_ADTS,
    MFAudioFormat_ALAC, MFAudioFormat_Dolby_AC3, MFAudioFormat_Dolby_DDPlus, MFAudioFormat_FLAC,
    MFAudioFormat_Float, MFAudioFormat_MP3, MFAudioFormat_Opus, MFAudioFormat_PCM,
    MFAudioFormat_WMAudio_Lossless, MFAudioFormat_WMAudioV8, MFAudioFormat_WMAudioV9,
    MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateMediaType,
    MFCreateSourceReaderFromByteStream, MFCreateSourceReaderFromURL, MFMediaType_Audio,
    MFMediaType_Video, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup, MFVideoArea, MFVideoFormat_AV1,
    MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_HEVC_ES, MFVideoFormat_MJPG,
    MFVideoFormat_MP4V, MFVideoFormat_MPEG2, MFVideoFormat_NV12, MFVideoFormat_VP80,
    MFVideoFormat_VP90, MFVideoFormat_WMV3, MFVideoFormat_WVC1,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToString};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{GUID, Interface, PCWSTR};

use super::ffmpeg::video_decoder::Nv12BufferPool;
use super::ffmpeg::{DecodedVideoFrame, WakeCallback};
use crate::media::audio_dsp::AudioDspPipeline;
use crate::media::audio_ring::{AudioClockShared, AudioRingProducer};
use crate::tracker::to_wide_null;

const MAX_BUFFERED_VIDEO_FRAMES: usize = 3;
const MAX_MF_THUMBNAIL_READS: usize = 16;
const AUDIO_BACKPRESSURE_POLL: Duration = Duration::from_millis(4);
const STREAM_VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const STREAM_AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const STREAM_ALL: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
const STREAM_SOURCE: u32 = MF_SOURCE_READER_MEDIASOURCE.0 as u32;

// Official Windows Property System keys (`propkey.h`) for media metadata.
const PKEY_TITLE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xF29F_85E0_4FF9_1068_AB91_0800_2B27_B3D9),
    pid: 2,
};
const PKEY_AUTHOR: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xF29F_85E0_4FF9_1068_AB91_0800_2B27_B3D9),
    pid: 4,
};
const PKEY_MUSIC_ARTIST: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x56A3_372E_CE9C_11D2_9F0E_0060_97C6_86F6),
    pid: 2,
};
const PKEY_MUSIC_ALBUM_TITLE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x56A3_372E_CE9C_11D2_9F0E_0060_97C6_86F6),
    pid: 4,
};

struct SendD3d11Device(ID3D11Device);

// SAFETY: `ID3D11Device` from `Gpu::alone_video` enables `SetMultithreadProtected(TRUE)` and is
// bound via `IMFDXGIDeviceManager::ResetDevice` across the MF worker thread safely.
unsafe impl Send for SendD3d11Device {}

struct ComMtaGuard {
    should_uninit: bool,
}

impl ComMtaGuard {
    fn init() -> Self {
        // SAFETY: Balanced with `CoUninitialize` in `Drop` only when `CoInitializeEx` succeeded.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self {
            should_uninit: hr.is_ok(),
        }
    }
}

impl Drop for ComMtaGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Balances a successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

struct MfSessionGuard;

impl MfSessionGuard {
    fn startup() -> Result<Self, MediaError> {
        // SAFETY: Standard Windows Media Foundation reference-counted initialization.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }.map_err(|e| {
            MediaError::OpenFailed {
                detail: format!("MFStartup failed: {e}"),
            }
        })?;
        Ok(Self)
    }
}

impl Drop for MfSessionGuard {
    fn drop(&mut self) {
        // SAFETY: Balances `MFStartup`.
        let _ = unsafe { MFShutdown() };
    }
}

#[derive(Default)]
struct PendingCommands {
    seek: Option<(i64, SeekGeneration)>,
    step_forward: u32,
    pending_audio_output: Option<Option<(AudioRingProducer, AudioFormat)>>,
}

impl PendingCommands {
    fn any(&self) -> bool {
        self.seek.is_some() || self.step_forward > 0 || self.pending_audio_output.is_some()
    }
}

struct MfControl {
    stop: AtomicBool,
    playing: AtomicBool,
    speed_bits: AtomicU64,
    drift_bits: AtomicU64,
    has_audio_output: AtomicBool,
    audio_clock: Mutex<Option<Arc<AudioClockShared>>>,
    pending: Mutex<PendingCommands>,
    wake_lock: Mutex<()>,
    wake_cv: Condvar,
    events: Mutex<VecDeque<BackendEvent>>,
    video_frames: Mutex<VecDeque<DecodedVideoFrame>>,
    event_waker: Option<WakeCallback>,
}

impl MfControl {
    fn new(speed: PlaybackSpeed, drift_ratio: f64, event_waker: Option<WakeCallback>) -> Self {
        Self {
            stop: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            speed_bits: AtomicU64::new((speed.as_f32() as f64).to_bits()),
            drift_bits: AtomicU64::new(drift_ratio.to_bits()),
            has_audio_output: AtomicBool::new(false),
            audio_clock: Mutex::new(None),
            pending: Mutex::new(PendingCommands::default()),
            wake_lock: Mutex::new(()),
            wake_cv: Condvar::new(),
            events: Mutex::new(VecDeque::new()),
            video_frames: Mutex::new(VecDeque::new()),
            event_waker,
        }
    }

    fn speed(&self) -> PlaybackSpeed {
        PlaybackSpeed::new(f64::from_bits(self.speed_bits.load(Ordering::Acquire)) as f32)
    }

    fn drift_ratio(&self) -> f64 {
        f64::from_bits(self.drift_bits.load(Ordering::Acquire))
    }

    fn wake(&self) {
        let _guard = self
            .wake_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.wake_cv.notify_all();
    }

    /// Sleeps until `wake`, or for `at_most`. What was asked is looked at again under the lock
    /// `wake` takes: a call that came just before would be slept through, and `shutdown` would
    /// then wait for this thread for ever.
    fn sleep(&self, at_most: Option<Duration>, was_playing: bool) {
        let guard = self
            .wake_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.stop.load(Ordering::Acquire)
            || self.playing.load(Ordering::Acquire) != was_playing
            || self
                .pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .any()
        {
            return;
        }
        match at_most {
            Some(at_most) => drop(self.wake_cv.wait_timeout(guard, at_most)),
            None => drop(self.wake_cv.wait(guard)),
        }
    }

    fn push_event(&self, event: BackendEvent) {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(event);
        if let Some(waker) = &self.event_waker {
            waker();
        }
    }

    fn push_video_frame(&self, frame: DecodedVideoFrame) {
        let mut q = self
            .video_frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if q.len() > MAX_BUFFERED_VIDEO_FRAMES {
            q.pop_front();
        }
        q.push_back(frame);
        drop(q);
        if let Some(waker) = &self.event_waker {
            waker();
        }
    }

    fn clear_video_frames(&self) {
        self.video_frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    fn video_queue_len(&self) -> usize {
        self.video_frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

struct ActiveMfSession {
    control: Arc<MfControl>,
    thread: Option<JoinHandle<()>>,
}

impl ActiveMfSession {
    fn shutdown(&mut self) {
        self.control.stop.store(true, Ordering::Release);
        self.control.wake();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// Native Windows 11 Media Foundation implementation of [`MediaBackend`].
pub struct MediaFoundationBackend {
    d3d11_device: Option<SendD3d11Device>,
    event_waker: Option<WakeCallback>,
    staged_events: VecDeque<BackendEvent>,
    staged_audio_output: Option<(AudioRingProducer, AudioFormat)>,
    speed: PlaybackSpeed,
    drift_ratio: f64,
    active_generation: SeekGeneration,
    active: Option<ActiveMfSession>,
}

impl Default for MediaFoundationBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaFoundationBackend {
    pub fn new() -> Self {
        Self {
            d3d11_device: None,
            event_waker: None,
            staged_events: VecDeque::new(),
            staged_audio_output: None,
            speed: PlaybackSpeed::NORMAL,
            drift_ratio: 1.0,
            active_generation: SeekGeneration::INITIAL,
            active: None,
        }
    }

    pub fn with_event_waker(mut self, waker: WakeCallback) -> Self {
        self.event_waker = Some(waker);
        self
    }

    /// Attaches (or detaches) a video-capable `ID3D11Device` for zero-copy DXGI/D3D11VA hardware
    /// decoding on subsequent [`MediaBackend::open`] calls.
    pub fn set_d3d11_device(&mut self, device: Option<ID3D11Device>) {
        self.d3d11_device = device.map(SendD3d11Device);
    }

    pub fn set_audio_producer(&mut self, producer: AudioRingProducer, format: AudioFormat) {
        if let Some(active) = &self.active {
            let clock = Arc::clone(producer.shared());
            *active
                .control
                .audio_clock
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(clock);
            active
                .control
                .has_audio_output
                .store(true, Ordering::Release);
            {
                let mut pending = active
                    .control
                    .pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                pending.pending_audio_output = Some(Some((producer, format)));
            }
            active.control.wake();
        } else {
            self.staged_audio_output = Some((producer, format));
        }
    }

    pub fn clear_audio_producer(&mut self) {
        self.staged_audio_output = None;
        if let Some(active) = &self.active {
            active
                .control
                .has_audio_output
                .store(false, Ordering::Release);
            *active
                .control
                .audio_clock
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            {
                let mut pending = active
                    .control
                    .pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                pending.pending_audio_output = Some(None);
            }
            active.control.wake();
        }
    }

    pub fn set_drift_ratio(&mut self, relative_ratio: f64) {
        let ratio = if relative_ratio.is_finite() {
            relative_ratio.clamp(0.95, 1.05)
        } else {
            1.0
        };
        self.drift_ratio = ratio;
        if let Some(active) = &self.active {
            active
                .control
                .drift_bits
                .store(ratio.to_bits(), Ordering::Release);
        }
    }

    pub fn peek_video_frame_meta(&self) -> Option<VideoFrameMeta> {
        self.active.as_ref().and_then(|active| {
            active
                .control
                .video_frames
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .front()
                .map(|f| f.meta)
        })
    }

    pub fn pop_video_frame(&mut self) -> Option<DecodedVideoFrame> {
        let frame = self.active.as_ref().and_then(|active| {
            active
                .control
                .video_frames
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front()
        });
        if frame.is_some()
            && let Some(active) = &self.active
        {
            active.control.wake();
        }
        frame
    }

    fn stop_active(&mut self) {
        if let Some(mut active) = self.active.take() {
            active.shutdown();
            let mut evs = active
                .control
                .events
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            evs.clear();
        }
    }
}

impl Drop for MediaFoundationBackend {
    fn drop(&mut self) {
        self.stop_active();
    }
}

impl MediaBackend for MediaFoundationBackend {
    fn open(&mut self, path: &Path, generation: SeekGeneration, limits: &DecodeLimits) {
        self.stop_active();
        self.active_generation = generation;

        let control = Arc::new(MfControl::new(
            self.speed,
            self.drift_ratio,
            self.event_waker.clone(),
        ));
        if let Some((prod, fmt)) = self.staged_audio_output.take() {
            let clock = Arc::clone(prod.shared());
            *control
                .audio_clock
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(clock);
            control.has_audio_output.store(true, Ordering::Release);
            control
                .pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pending_audio_output = Some(Some((prod, fmt)));
        }

        let path_owned = path.to_path_buf();
        let limits_owned = *limits;
        let hw_device = if limits.allow_hardware_decode {
            self.d3d11_device
                .as_ref()
                .map(|d| SendD3d11Device(d.0.clone()))
        } else {
            None
        };
        let ctrl_worker = Arc::clone(&control);
        let thread = thread::Builder::new()
            .name("mako-media-mf".into())
            .spawn(move || {
                run_mf_worker(path_owned, generation, limits_owned, hw_device, ctrl_worker);
            })
            .ok();

        if thread.is_none() {
            self.staged_events.push_back(BackendEvent::Error {
                generation,
                error: MediaError::OpenFailed {
                    detail: "failed to spawn Media Foundation worker thread".to_string(),
                },
            });
            if let Some(waker) = &self.event_waker {
                waker();
            }
            return;
        }

        self.active = Some(ActiveMfSession { control, thread });
    }

    fn play(&mut self) {
        if let Some(active) = &self.active {
            active.control.playing.store(true, Ordering::Release);
            active.control.wake();
        }
    }

    fn pause(&mut self) {
        if let Some(active) = &self.active {
            active.control.playing.store(false, Ordering::Release);
            active.control.wake();
        }
    }

    fn close(&mut self) {
        self.stop_active();
    }

    fn seek(&mut self, target_us: i64, generation: SeekGeneration) {
        self.active_generation = generation;
        if let Some(active) = &self.active {
            active.control.clear_video_frames();
            {
                let mut pending = active
                    .control
                    .pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                pending.seek = Some((target_us, generation));
                pending.step_forward = 0;
            }
            active.control.wake();
        }
    }

    fn step_frame(&mut self, forward: bool) {
        if !forward {
            return;
        }
        if let Some(active) = &self.active {
            active.control.playing.store(false, Ordering::Release);
            {
                let mut pending = active
                    .control
                    .pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                pending.step_forward = pending.step_forward.saturating_add(1);
            }
            active.control.wake();
        }
    }

    fn set_speed(&mut self, speed: PlaybackSpeed) {
        self.speed = speed;
        if let Some(active) = &self.active {
            active
                .control
                .speed_bits
                .store((speed.as_f32() as f64).to_bits(), Ordering::Release);
        }
    }

    fn select_audio_track(&mut self, _track: Option<TrackId>) {}

    fn select_subtitle_track(&mut self, _track: Option<TrackId>) {}

    fn poll_events(&mut self, out: &mut Vec<BackendEvent>) {
        while let Some(ev) = self.staged_events.pop_front() {
            out.push(ev);
        }
        if let Some(active) = &self.active {
            let mut q = active
                .control
                .events
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            while let Some(ev) = q.pop_front() {
                out.push(ev);
            }
        }
    }
}

struct VideoStreamInfo {
    /// Its name for a person, when this is one of the usual kinds.
    codec: Option<&'static str>,
    width: u32,
    height: u32,
    /// Rows of brightness in memory. A decoder works in blocks: 1080 rows come as 1088.
    coded_height: u32,
    stride: i32,
    sar_num: u32,
    sar_den: u32,
    fps_num: u32,
    fps_den: u32,
    color: ColorDescriptor,
}

struct AudioStreamInfo {
    /// Its name for a person, when this is one of the usual kinds.
    codec: Option<&'static str>,
    sample_rate: u32,
    channels: u16,
}

/// Maps a Windows Media Foundation `MF_MT_SUBTYPE` GUID to a concise human-readable codec name.
pub(crate) fn map_mf_subtype_name(subtype: GUID) -> Option<&'static str> {
    let name = if subtype == MFVideoFormat_H264 {
        "H.264"
    } else if subtype == MFVideoFormat_HEVC || subtype == MFVideoFormat_HEVC_ES {
        "HEVC"
    } else if subtype == MFVideoFormat_AV1 {
        "AV1"
    } else if subtype == MFVideoFormat_VP90 {
        "VP9"
    } else if subtype == MFVideoFormat_VP80 {
        "VP8"
    } else if subtype == MFVideoFormat_MJPG {
        "MJPEG"
    } else if subtype == MFVideoFormat_WMV3 {
        "WMV3"
    } else if subtype == MFVideoFormat_WVC1 {
        "VC-1"
    } else if subtype == MFVideoFormat_MPEG2 {
        "MPEG-2"
    } else if subtype == MFVideoFormat_MP4V {
        "MPEG-4"
    } else if subtype == MFAudioFormat_AAC || subtype == MFAudioFormat_ADTS {
        "AAC"
    } else if subtype == MFAudioFormat_MP3 {
        "MP3"
    } else if subtype == MFAudioFormat_FLAC {
        "FLAC"
    } else if subtype == MFAudioFormat_Opus {
        "Opus"
    } else if subtype == MFAudioFormat_ALAC {
        "ALAC"
    } else if subtype == MFAudioFormat_PCM || subtype == MFAudioFormat_Float {
        "PCM"
    } else if subtype == MFAudioFormat_Dolby_AC3 {
        "AC-3"
    } else if subtype == MFAudioFormat_Dolby_DDPlus {
        "E-AC-3"
    } else if subtype == MFAudioFormat_WMAudioV8
        || subtype == MFAudioFormat_WMAudioV9
        || subtype == MFAudioFormat_WMAudio_Lossless
    {
        "WMA"
    } else {
        return None;
    };
    Some(name)
}

fn unpack_u64_pair(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, (packed & 0xFFFF_FFFF) as u32)
}

/// Converts Windows Media Foundation color attributes into Mako's [`ColorDescriptor`].
pub(crate) fn map_mf_color_descriptor(
    yuv_matrix: Option<u32>,
    primaries: Option<u32>,
    transfer: Option<u32>,
    nominal_range: Option<u32>,
    width: u32,
    height: u32,
) -> ColorDescriptor {
    let is_hd = width >= 1280 || height >= 720;
    // MFVideoTransferMatrix: 1 = BT709, 2 = BT601, 4 = BT2020_10, 5 = BT2020_12.
    let space = match yuv_matrix {
        Some(1) => ColorSpace::Bt709,
        Some(2) => ColorSpace::Bt601,
        Some(4 | 5) => ColorSpace::Bt2020Ncl,
        _ => {
            if is_hd {
                ColorSpace::Bt709
            } else {
                ColorSpace::Bt601
            }
        }
    };
    // MFVideoPrimaries: 2 = BT709, 4 = BT470_2_SysBG (PAL), 5 = SMPTE170M (NTSC), 9 = BT2020.
    let prim = match primaries {
        Some(2) => ColorPrimaries::Bt709,
        Some(4) => ColorPrimaries::Bt601Pal,
        Some(5) => ColorPrimaries::Bt601Ntsc,
        Some(9) => ColorPrimaries::Bt2020,
        _ => {
            if is_hd {
                ColorPrimaries::Bt709
            } else {
                ColorPrimaries::Bt601Ntsc
            }
        }
    };
    // MFVideoTransferFunction: 5 = 709, 15 = 2084 (PQ), 16 = HLG.
    let xfer = match transfer {
        Some(15) => ColorTransfer::Smpte2084Pq,
        Some(16) => ColorTransfer::AribStdB67Hlg,
        _ => ColorTransfer::Bt709,
    };
    // MFNominalRange: 1 = 0..255 (Full), 2 = 16..235 (Limited).
    let range = match nominal_range {
        Some(1) => ColorRange::Full,
        _ => ColorRange::Limited,
    };
    ColorDescriptor {
        space,
        primaries: prim,
        transfer: xfer,
        range,
        bit_depth: 8,
        hdr_metadata: None,
    }
}

/// The part of the picture that is meant to be seen: what is past it would show as a green edge.
fn shown_size(mt: &IMFMediaType, width: u32, height: u32) -> (u32, u32) {
    let mut area = MFVideoArea::default();
    let mut len = 0u32;
    // SAFETY: `area` is plain data, written up to its own size.
    let read = unsafe {
        let bytes = std::slice::from_raw_parts_mut(
            (&raw mut area).cast::<u8>(),
            std::mem::size_of::<MFVideoArea>(),
        );
        mt.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, Some(&raw mut len))
    };
    if read.is_err() || len as usize != std::mem::size_of::<MFVideoArea>() {
        return (width, height);
    }
    shown_within(
        (width, height),
        (area.OffsetX.value, area.OffsetY.value),
        (area.Area.cx, area.Area.cy),
    )
}

/// `shown` when it starts at the corner of `whole` and fits in it, or `whole`.
fn shown_within(whole: (u32, u32), offset: (i16, i16), shown: (i32, i32)) -> (u32, u32) {
    match (u32::try_from(shown.0), u32::try_from(shown.1)) {
        (Ok(w @ 1..), Ok(h @ 1..)) if offset == (0, 0) && w <= whole.0 && h <= whole.1 => (w, h),
        _ => whole,
    }
}

fn read_video_info(mt: &IMFMediaType, codec: Option<&'static str>) -> Option<VideoStreamInfo> {
    // SAFETY: Standard Media Foundation read-only attribute queries on a valid `IMFMediaType`.
    let packed_size = unsafe { mt.GetUINT64(&MF_MT_FRAME_SIZE) }.ok()?;
    let (coded_width, coded_height) = unpack_u64_pair(packed_size);
    if coded_width == 0 || coded_height == 0 {
        return None;
    }
    let (width, height) = shown_size(mt, coded_width, coded_height);
    let stride = unsafe { mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
        .ok()
        .map(|raw| raw as i32)
        .filter(|&s| s != 0)
        .unwrap_or(coded_width as i32);
    let (fps_num, fps_den) = unsafe { mt.GetUINT64(&MF_MT_FRAME_RATE) }
        .ok()
        .map(unpack_u64_pair)
        .filter(|&(n, d)| n > 0 && d > 0)
        .unwrap_or((30, 1));
    let (sar_num, sar_den) = unsafe { mt.GetUINT64(&MF_MT_PIXEL_ASPECT_RATIO) }
        .ok()
        .map(unpack_u64_pair)
        .filter(|&(n, d)| n > 0 && d > 0)
        .unwrap_or((1, 1));
    let yuv_matrix = unsafe { mt.GetUINT32(&MF_MT_YUV_MATRIX) }.ok();
    let primaries = unsafe { mt.GetUINT32(&MF_MT_VIDEO_PRIMARIES) }.ok();
    let transfer = unsafe { mt.GetUINT32(&MF_MT_TRANSFER_FUNCTION) }.ok();
    let nominal_range = unsafe { mt.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE) }.ok();
    let color = map_mf_color_descriptor(
        yuv_matrix,
        primaries,
        transfer,
        nominal_range,
        width,
        height,
    );
    Some(VideoStreamInfo {
        codec,
        width,
        height,
        coded_height,
        stride,
        sar_num,
        sar_den,
        fps_num,
        fps_den,
        color,
    })
}

fn configure_video_stream(reader: &IMFSourceReader) -> Option<VideoStreamInfo> {
    // Probe whether a video stream exists and capture its native codec subtype for badges.
    // SAFETY: Queries native media type of the first video stream.
    let native = unsafe { reader.GetNativeMediaType(STREAM_VIDEO, 0) }.ok()?;
    let codec = unsafe { native.GetGUID(&MF_MT_SUBTYPE) }
        .ok()
        .and_then(map_mf_subtype_name);
    // SAFETY: Selects the first video stream and requests NV12 output.
    unsafe {
        let _ = reader.SetStreamSelection(STREAM_VIDEO, true);
        let target = MFCreateMediaType().ok()?;
        target.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
        target.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).ok()?;
        reader
            .SetCurrentMediaType(STREAM_VIDEO, None, &target)
            .ok()?;
        let negotiated = reader.GetCurrentMediaType(STREAM_VIDEO).ok()?;
        read_video_info(&negotiated, codec)
    }
}

fn configure_audio_stream(reader: &IMFSourceReader) -> Option<AudioStreamInfo> {
    // SAFETY: Queries native media type of the first audio stream and configures IEEE float PCM.
    let native = unsafe { reader.GetNativeMediaType(STREAM_AUDIO, 0) }.ok()?;
    let codec = unsafe { native.GetGUID(&MF_MT_SUBTYPE) }
        .ok()
        .and_then(map_mf_subtype_name);
    let native_rate = unsafe { native.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND) }
        .unwrap_or(48_000)
        .clamp(8_000, 192_000);
    let native_channels = unsafe { native.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS) }
        .unwrap_or(2)
        .clamp(1, 2);

    unsafe {
        let _ = reader.SetStreamSelection(STREAM_AUDIO, true);
        let target = MFCreateMediaType().ok()?;
        target.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
        target.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float).ok()?;
        let _ = target.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32);
        let _ = target.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, native_channels);
        let _ = target.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, native_rate);
        if reader
            .SetCurrentMediaType(STREAM_AUDIO, None, &target)
            .is_err()
        {
            // Fallback: let MF choose its preferred float channel count & sample rate.
            let loose = MFCreateMediaType().ok()?;
            loose.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
            loose.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float).ok()?;
            reader
                .SetCurrentMediaType(STREAM_AUDIO, None, &loose)
                .ok()?;
        }
        let negotiated = reader.GetCurrentMediaType(STREAM_AUDIO).ok()?;
        let sample_rate = unsafe_get_u32(&negotiated, &MF_MT_AUDIO_SAMPLES_PER_SECOND)
            .unwrap_or(native_rate)
            .clamp(8_000, 192_000);
        let channels = unsafe_get_u32(&negotiated, &MF_MT_AUDIO_NUM_CHANNELS)
            .unwrap_or(native_channels)
            .clamp(1, 8) as u16;
        Some(AudioStreamInfo {
            codec,
            sample_rate,
            channels,
        })
    }
}

fn read_property_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: Standard read-only property query; `PROPVARIANT` frees itself on drop.
    let pv = unsafe { store.GetValue(key) }.ok()?;
    let mut buf = [0u16; 256];
    // SAFETY: Formats scalar or vector string properties (`VT_LPWSTR` / `VT_VECTOR`) into `buf`.
    unsafe { PropVariantToString(&pv, &mut buf) }.ok()?;
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn read_mf_metadata(reader: &IMFSourceReader) -> (Option<String>, Option<String>, Option<String>) {
    let mut store_opt: Option<IPropertyStore> = None;
    // SAFETY: Requests optional read-only `IPropertyStore` from the open MF media source.
    let hr = unsafe {
        reader.GetServiceForStream(
            STREAM_SOURCE,
            &MF_PROPERTY_HANDLER_SERVICE,
            &IPropertyStore::IID,
            (&raw mut store_opt).cast::<*mut std::ffi::c_void>(),
        )
    };
    if hr.is_err() {
        return (None, None, None);
    }
    let Some(store) = store_opt else {
        return (None, None, None);
    };
    let title = read_property_string(&store, &PKEY_TITLE);
    let artist = read_property_string(&store, &PKEY_MUSIC_ARTIST)
        .or_else(|| read_property_string(&store, &PKEY_AUTHOR));
    let album = read_property_string(&store, &PKEY_MUSIC_ALBUM_TITLE);
    (title, artist, album)
}

fn create_dxgi_device_manager(device: &ID3D11Device) -> Option<IMFDXGIDeviceManager> {
    let mut reset_token = 0u32;
    let mut mgr: Option<IMFDXGIDeviceManager> = None;
    // SAFETY: Allocates a Media Foundation DXGI device manager and binds `device` to it.
    unsafe {
        MFCreateDXGIDeviceManager(&raw mut reset_token, &raw mut mgr).ok()?;
        let mgr = mgr?;
        mgr.ResetDevice(device, reset_token).ok()?;
        Some(mgr)
    }
}

fn unsafe_get_u32(mt: &IMFMediaType, key: &GUID) -> Option<u32> {
    // SAFETY: Standard read-only attribute query on a live `IMFMediaType`.
    unsafe { mt.GetUINT32(key) }.ok()
}

fn query_duration_us(reader: &IMFSourceReader) -> Option<i64> {
    // SAFETY: Queries `MF_PD_DURATION` (100-ns ticks) from the source presentation descriptor.
    let pv = unsafe { reader.GetPresentationAttribute(STREAM_SOURCE, &MF_PD_DURATION) }.ok()?;
    let ticks = u64::try_from(&pv)
        .ok()
        .or_else(|| i64::try_from(&pv).ok().and_then(|v| u64::try_from(v).ok()))?;
    if ticks == 0 {
        None
    } else {
        Some((ticks / 10) as i64)
    }
}

fn open_source_reader(
    path: &Path,
    dxgi_mgr: Option<&IMFDXGIDeviceManager>,
) -> Result<IMFSourceReader, MediaError> {
    let mut attrs: Option<IMFAttributes> = None;
    // SAFETY: Allocates an `IMFAttributes` store for configuring the MF source reader.
    unsafe { MFCreateAttributes(&raw mut attrs, 4) }.map_err(|e| MediaError::OpenFailed {
        detail: format!("MFCreateAttributes failed: {e}"),
    })?;
    let attrs = attrs.ok_or_else(|| MediaError::OpenFailed {
        detail: "MFCreateAttributes returned null".to_string(),
    })?;
    if let Some(mgr) = dxgi_mgr {
        // Bind D3D11 device manager so MF decodes H.264/HEVC/AV1/VP9 directly into D3D11 textures.
        // SAFETY: Sets standard DXGI manager and hardware transform attributes on `attrs`.
        unsafe {
            let _ = attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, mgr);
            let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
            let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1);
        }
    } else {
        // Enable Media Foundation's built-in video processor so any supported codec outputs NV12.
        // SAFETY: Sets a standard UINT32 attribute on `attrs`.
        let _ = unsafe { attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) };
    }

    // SAFETY: `wide` is NUL-terminated UTF-16 and outlives the call; the stream is counted.
    let reader = unsafe {
        match crate::media::wrapped::open(path) {
            Some(bytes) => MFCreateSourceReaderFromByteStream(&bytes, Some(&attrs)),
            None => {
                let wide = to_wide_null(&path.to_string_lossy());
                MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), Some(&attrs))
            }
        }
    }
    .map_err(|e| MediaError::OpenFailed {
        detail: format!("Media Foundation could not open `{}`: {e}", path.display()),
    })?;
    // Deselect all streams initially so only the first video & audio streams are decoded.
    // SAFETY: Standard stream selection call on a newly created `IMFSourceReader`.
    let _ = unsafe { reader.SetStreamSelection(STREAM_ALL, false) };
    Ok(reader)
}

/// Copies the rows of an NV12 picture that are meant to be seen, brightness and then colour.
/// `first` is where the first row starts in `raw`; with a negative `pitch` they go backwards. The
/// colour comes after `coded_height` rows of brightness.
/// `None` when a row is not whole inside `raw`: a file can say a size that its pictures do not have.
fn copy_nv12_rows(
    raw: &[u8],
    first: usize,
    pitch: isize,
    (width, height, coded_height): (u32, u32, u32),
    out: &mut Vec<u8>,
) -> Option<(u32, usize)> {
    // Colours come in pairs: a row of an odd width has a byte more.
    let stride = width.checked_next_multiple_of(2)?;
    let row_bytes = stride as usize;
    let (bright, colour) = (height as usize, height.div_ceil(2) as usize);
    if pitch.unsigned_abs() < row_bytes || raw.len() / row_bytes.max(1) < bright + colour {
        return None;
    }
    out.clear();
    out.reserve(row_bytes * (bright + colour));
    let coded = coded_height.max(height) as usize;
    for row in (0..bright).chain(coded..coded + colour) {
        let at = first.checked_add_signed((row as isize).checked_mul(pitch)?)?;
        out.extend_from_slice(raw.get(at..at.checked_add(row_bytes)?)?);
    }
    Some((stride, row_bytes * bright))
}

/// Extracts a decoded NV12 `IMFSample` into the reusable `out` scratch buffer, returning
/// `(stride_bytes, y_plane_bytes)`.
fn extract_nv12_into(
    sample: &IMFSample,
    info: &VideoStreamInfo,
    out: &mut Vec<u8>,
) -> Option<(u32, usize)> {
    // SAFETY: Converts sample buffers into a single contiguous `IMFMediaBuffer`.
    let buffer: IMFMediaBuffer = unsafe { sample.ConvertToContiguousBuffer() }.ok()?;
    let size = (info.width, info.height, info.coded_height);

    // Prefer `IMF2DBuffer2::Lock2DSize`, for the exact pitch and for where the buffer ends.
    if let Ok(buf2d) = buffer.cast::<IMF2DBuffer2>() {
        let mut scanline0: *mut u8 = std::ptr::null_mut();
        let mut start: *mut u8 = std::ptr::null_mut();
        let mut pitch: i32 = 0;
        let mut len: u32 = 0;
        // SAFETY: Locks the 2D NV12 buffer to read; unlocked below, whatever comes of the copy.
        let locked = unsafe {
            buf2d.Lock2DSize(
                MF2DBuffer_LockFlags_Read,
                &raw mut scanline0,
                &raw mut pitch,
                &raw mut start,
                &raw mut len,
            )
        };
        if locked.is_ok() {
            let result = if start.is_null() {
                None
            } else {
                // SAFETY: `start` has `len` readable bytes for as long as the buffer is locked.
                let raw = unsafe { std::slice::from_raw_parts(start, len as usize) };
                (scanline0 as usize)
                    .checked_sub(start as usize)
                    .and_then(|first| copy_nv12_rows(raw, first, pitch as isize, size, out))
            };
            // SAFETY: Balances `Lock2DSize`.
            let _ = unsafe { buf2d.Unlock2D() };
            if result.is_some() {
                return result;
            }
        }
    }

    // Fallback: linear `IMFMediaBuffer::Lock`.
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut cur_len: u32 = 0;
    // SAFETY: Locks buffer memory; unlocked immediately after copying.
    unsafe { buffer.Lock(&raw mut ptr, None, Some(&raw mut cur_len)) }.ok()?;
    let result = if ptr.is_null() {
        None
    } else {
        // SAFETY: `ptr` points to `cur_len` valid readable bytes while locked.
        let raw = unsafe { std::slice::from_raw_parts(ptr, cur_len as usize) };
        let pitch = info.stride.unsigned_abs().max(info.width) as isize;
        copy_nv12_rows(raw, 0, pitch, size, out)
    };
    // SAFETY: Balances `buffer.Lock`.
    let _ = unsafe { buffer.Unlock() };
    result
}

fn try_extract_d3d11_frame(
    sample: &IMFSample,
    info: &VideoStreamInfo,
    pts_us: i64,
    duration_us: Option<i64>,
    generation: SeekGeneration,
) -> Option<DecodedVideoFrame> {
    // SAFETY: Queries buffer 0 for `IMFDXGIBuffer` to obtain zero-copy `ID3D11Texture2D`.
    let buffer: IMFMediaBuffer = unsafe { sample.GetBufferByIndex(0) }.ok()?;
    let dxgi_buf: IMFDXGIBuffer = buffer.cast().ok()?;
    let mut texture: Option<ID3D11Texture2D> = None;
    // SAFETY: `GetResource` writes an `AddRef`'d `ID3D11Texture2D` pointer on success.
    unsafe {
        dxgi_buf
            .GetResource(
                &ID3D11Texture2D::IID,
                (&raw mut texture).cast::<*mut std::ffi::c_void>(),
            )
            .ok()?;
    }
    let texture = texture?;
    // SAFETY: Plain metadata getter on a live `IMFDXGIBuffer`.
    let array_slice = unsafe { dxgi_buf.GetSubresourceIndex() }.unwrap_or(0);
    Some(DecodedVideoFrame::from_d3d11_mf(
        VideoFrameMeta {
            pts_us,
            duration_us,
            width: info.width,
            height: info.height,
            format: PixelFormat::Nv12,
            color: info.color,
            generation,
        },
        texture,
        array_slice,
        sample.clone(),
    ))
}

fn extract_pooled_nv12_frame(
    sample: &IMFSample,
    info: &VideoStreamInfo,
    pts_us: i64,
    duration_us: Option<i64>,
    generation: SeekGeneration,
    pool: &Nv12BufferPool,
) -> Option<DecodedVideoFrame> {
    let mut out = pool.acquire();
    let Some((stride, y_bytes)) = extract_nv12_into(sample, info, &mut out) else {
        pool.recycle(out);
        return None;
    };
    Some(DecodedVideoFrame::from_pooled_nv12(
        VideoFrameMeta {
            pts_us,
            duration_us,
            width: info.width,
            height: info.height,
            format: PixelFormat::Nv12,
            color: info.color,
            generation,
        },
        out,
        stride,
        y_bytes,
        pool.clone(),
    ))
}

fn extract_audio_f32_into(
    sample: &IMFSample,
    out: &mut Vec<f32>,
    src_channels: u16,
    dst_channels: u16,
) {
    out.clear();
    // SAFETY: Converts sample into a contiguous buffer for linear read.
    let Ok(buffer) = (unsafe { sample.ConvertToContiguousBuffer() }) else {
        return;
    };
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut cur_len: u32 = 0;
    // SAFETY: Locks buffer for read; unlocked immediately after copying.
    if unsafe { buffer.Lock(&raw mut ptr, None, Some(&raw mut cur_len)) }.is_err() {
        return;
    }
    if !ptr.is_null() && cur_len >= 4 {
        // SAFETY: `ptr` points to `cur_len` valid readable bytes while locked.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, cur_len as usize) };
        let src_ch = src_channels.max(1) as usize;
        let dst_ch = dst_channels.max(1) as usize;
        if src_ch == dst_ch {
            out.reserve(bytes.len() / 4);
            let samples = bytes.as_chunks::<4>().0;
            out.extend(samples.iter().map(|b| f32::from_le_bytes(*b)));
        } else {
            // Simple downmix / mono-to-stereo conversion when stream channel count differs.
            let frame_bytes = src_ch * 4;
            let frames = bytes.len() / frame_bytes;
            out.reserve(frames * dst_ch);
            for frame in bytes.chunks_exact(frame_bytes) {
                let mut ch_vals = [0.0f32; 8];
                for (value, b) in ch_vals.iter_mut().zip(frame.as_chunks::<4>().0) {
                    *value = f32::from_le_bytes(*b);
                }
                match dst_ch {
                    1 => {
                        let sum: f32 = ch_vals[..src_ch.min(8)].iter().sum();
                        out.push(sum / src_ch.min(8) as f32);
                    }
                    2 => {
                        if src_ch == 1 {
                            out.push(ch_vals[0]);
                            out.push(ch_vals[0]);
                        } else {
                            out.push(ch_vals[0]);
                            out.push(ch_vals[1]);
                        }
                    }
                    _ => {
                        for i in 0..dst_ch {
                            out.push(ch_vals[i.min(src_ch.min(8) - 1)]);
                        }
                    }
                }
            }
        }
    }
    // SAFETY: Balances `buffer.Lock`.
    let _ = unsafe { buffer.Unlock() };
}

/// Maximum video frames skipped during Media Foundation seek pre-roll from keyframe to target.
const MAX_SEEK_PREROLL_FRAMES: usize = 300;
/// Maximum pre-target audio samples discarded after a Media Foundation seek.
const MAX_AUDIO_PREROLL_SAMPLES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeekPrerollDecision {
    SkipAndHold,
    DeliverTarget,
}

/// Classifies a decoded video frame during keyframe-to-target seek pre-roll.
fn classify_seek_preroll(
    frame_pts_us: i64,
    target_us: i64,
    skipped_frames: usize,
) -> SeekPrerollDecision {
    if frame_pts_us < target_us && skipped_frames < MAX_SEEK_PREROLL_FRAMES {
        SeekPrerollDecision::SkipAndHold
    } else {
        SeekPrerollDecision::DeliverTarget
    }
}

/// Computes the un-stretched input media duration (microseconds) of a decoded MF audio sample.
///
/// Always uses the original input sample duration (never the WSOLA-stretched output frame count)
/// so playback speed changes from 0.25x..4.0x cannot bias `written_pts_us`.
fn compute_audio_input_duration_us(
    sample_duration_100ns: Option<i64>,
    input_frames: usize,
    input_sample_rate: u32,
) -> i64 {
    if let Some(d100) = sample_duration_100ns
        && d100 > 0
    {
        return d100 / 10;
    }
    ((input_frames as u64).saturating_mul(1_000_000) / u64::from(input_sample_rate.max(1))) as i64
}

/// Decoded sound the ring has no room for yet.
#[derive(Default)]
struct AudioCarry {
    samples: Vec<f32>,
    sent: usize,
    end_pts_us: i64,
    speed: PlaybackSpeed,
    generation: SeekGeneration,
}

impl AudioCarry {
    fn is_empty(&self) -> bool {
        self.sent >= self.samples.len()
    }

    fn clear(&mut self) {
        self.samples.clear();
        self.sent = 0;
    }

    /// Takes the sound that ends at `end_pts_us` of the film, in place of what was there. It keeps
    /// the speed it was made at and the seek it belongs to, however long it waits for room.
    fn fill(
        &mut self,
        samples: &[f32],
        end_pts_us: i64,
        speed: PlaybackSpeed,
        generation: SeekGeneration,
    ) {
        self.clear();
        self.samples.extend_from_slice(samples);
        self.end_pts_us = end_pts_us;
        self.speed = speed;
        self.generation = generation;
    }

    /// Hands over what fits now. It never waits: a pause, a step or another device that comes
    /// while the ring is full is then answered at once.
    fn push(&mut self, producer: &mut AudioRingProducer, channels: usize) {
        let channels = channels.max(1);
        if self.samples.len() - self.sent.min(self.samples.len()) < channels {
            self.clear();
            return;
        }
        self.sent += producer.push_interleaved_for_generation(
            &self.samples[self.sent..],
            self.end_pts_us,
            self.speed,
            self.generation,
        ) * channels;
    }
}

fn run_mf_worker(
    path: std::path::PathBuf,
    initial_gen: SeekGeneration,
    limits: DecodeLimits,
    hw_device: Option<SendD3d11Device>,
    control: Arc<MfControl>,
) {
    // Check file existence on the worker thread so unavailable network drives never stall the UI.
    if !path.is_file() {
        control.push_event(BackendEvent::Error {
            generation: initial_gen,
            error: MediaError::NotFound {
                path: path.to_string_lossy().into_owned(),
            },
        });
        return;
    }

    let _com = ComMtaGuard::init();
    let _mf = match MfSessionGuard::startup() {
        Ok(g) => g,
        Err(error) => {
            control.push_event(BackendEvent::Error {
                generation: initial_gen,
                error,
            });
            return;
        }
    };

    let want_hw = limits.allow_hardware_decode && hw_device.is_some();
    let mut dxgi_mgr = hw_device
        .as_ref()
        .and_then(|d| create_dxgi_device_manager(&d.0));

    let (reader, mut video_info, mut hw_active, decoder_mode) = if let Some(mgr) = dxgi_mgr.as_ref()
    {
        match open_source_reader(&path, Some(mgr)) {
            Ok(hw_reader) => {
                let vi = configure_video_stream(&hw_reader);
                if vi.is_some() {
                    (hw_reader, vi, true, DecoderMode::HardwareD3d11Va)
                } else {
                    // Audio-only or video failed to configure with DXGI manager: reopen clean SW.
                    drop(hw_reader);
                    dxgi_mgr = None;
                    let sw_reader = match open_source_reader(&path, None) {
                        Ok(r) => r,
                        Err(error) => {
                            control.push_event(BackendEvent::Error {
                                generation: initial_gen,
                                error,
                            });
                            return;
                        }
                    };
                    let sw_vi = configure_video_stream(&sw_reader);
                    let mode = if sw_vi.is_some() {
                        DecoderMode::SoftwareFallback {
                            reason: FallbackReason::DeviceInitFailed,
                        }
                    } else {
                        DecoderMode::SoftwareConfigured
                    };
                    (sw_reader, sw_vi, false, mode)
                }
            }
            Err(_) => {
                dxgi_mgr = None;
                let sw_reader = match open_source_reader(&path, None) {
                    Ok(r) => r,
                    Err(error) => {
                        control.push_event(BackendEvent::Error {
                            generation: initial_gen,
                            error,
                        });
                        return;
                    }
                };
                let sw_vi = configure_video_stream(&sw_reader);
                let mode = if sw_vi.is_some() {
                    DecoderMode::SoftwareFallback {
                        reason: FallbackReason::DeviceInitFailed,
                    }
                } else {
                    DecoderMode::SoftwareConfigured
                };
                (sw_reader, sw_vi, false, mode)
            }
        }
    } else {
        let sw_reader = match open_source_reader(&path, None) {
            Ok(r) => r,
            Err(error) => {
                control.push_event(BackendEvent::Error {
                    generation: initial_gen,
                    error,
                });
                return;
            }
        };
        let sw_vi = configure_video_stream(&sw_reader);
        let mode = if want_hw && sw_vi.is_some() {
            DecoderMode::SoftwareFallback {
                reason: FallbackReason::DeviceInitFailed,
            }
        } else {
            DecoderMode::SoftwareConfigured
        };
        (sw_reader, sw_vi, false, mode)
    };
    let _keep_dxgi_mgr = dxgi_mgr;

    if let Some(vi) = &video_info
        && !limits.accepts_dimensions(vi.width, vi.height)
    {
        control.push_event(BackendEvent::Error {
            generation: initial_gen,
            error: MediaError::StreamLimitExceeded {
                detail: format!(
                    "video {}x{} exceeds limit {}x{}",
                    vi.width, vi.height, limits.max_width, limits.max_height
                ),
            },
        });
        return;
    }

    let mut audio_info = configure_audio_stream(&reader);
    if video_info.is_none() && audio_info.is_none() {
        control.push_event(BackendEvent::Error {
            generation: initial_gen,
            error: MediaError::UnsupportedFormat {
                detail: format!("no playable video or audio stream in `{}`", path.display()),
            },
        });
        return;
    }

    let duration_us = query_duration_us(&reader);
    // For a kind of picture or sound that has no name here, the file's kind says more.
    let kind = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (meta_title, meta_artist, meta_album) = read_mf_metadata(&reader);
    let mut tracks = TrackInventory::default();
    if let Some(vi) = &video_info {
        let fps = (vi.fps_num as f32) / (vi.fps_den.max(1) as f32);
        tracks.video.push(VideoTrackInfo {
            id: TrackId(0),
            codec: vi.codec.map_or_else(|| kind.clone(), str::to_string),
            width: vi.width,
            height: vi.height,
            frame_rate_fps: if fps.is_finite() && fps > 0.0 {
                Some(fps)
            } else {
                None
            },
            sar_num: vi.sar_num,
            sar_den: vi.sar_den,
            color: vi.color,
            title: None,
            is_default: true,
        });
    }
    if let Some(ai) = &audio_info {
        tracks.audio.push(AudioTrackInfo {
            id: TrackId(1),
            codec: ai.codec.map_or_else(|| kind.clone(), str::to_string),
            language: None,
            title: None,
            sample_rate: ai.sample_rate,
            channels: ai.channels.clamp(1, 2),
            is_default: true,
        });
    }

    let metadata = MediaMetadata {
        title: meta_title.or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_string)
        }),
        artist: meta_artist,
        album: meta_album,
        duration_us,
        has_video: video_info.is_some(),
        has_audio: audio_info.is_some(),
        ..MediaMetadata::default()
    };

    let video_color = video_info.as_ref().map(|vi| vi.color);

    control.push_event(BackendEvent::Opened(Box::new(MediaOpenResult {
        generation: initial_gen,
        metadata,
        tracks,
        decoder_mode,
        video_color,
    })));

    let nv12_pool = Nv12BufferPool::new(MAX_BUFFERED_VIDEO_FRAMES + 1);

    let mut active_gen = initial_gen;
    let mut video_eos = video_info.is_none();
    let mut audio_eos = audio_info.is_none();
    let mut eos_emitted = false;
    let mut need_initial_video_frame = video_info.is_some();
    let mut last_video_pts_us: i64 = 0;
    let mut seek_preroll_target_us: Option<i64> = None;
    let mut preroll_skipped: usize = 0;
    let mut last_preroll_frame: Option<DecodedVideoFrame> = None;
    let mut pending_seek_gen: Option<SeekGeneration> = None;
    let mut audio_preroll_target_us: Option<i64> = None;
    let mut audio_preroll_skipped: usize = 0;

    let mut audio_output: Option<(AudioRingProducer, AudioFormat)> = None;
    let mut dsp: Option<AudioDspPipeline> = None;
    let mut pcm_scratch: Vec<f32> = Vec::new();
    let mut dsp_out: Vec<f32> = Vec::new();
    let mut carry = AudioCarry::default();

    while !control.stop.load(Ordering::Acquire) {
        // 1. Drain pending control commands (audio producer swap, seek, step).
        let (pending_seek, step_forward) = {
            let mut pending = control
                .pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(swap) = pending.pending_audio_output.take() {
                audio_output = swap;
                carry.clear();
                dsp = audio_output.as_ref().zip(audio_info.as_ref()).and_then(
                    |((_, out_fmt), ai)| {
                        AudioDspPipeline::new(ai.sample_rate, out_fmt.sample_rate, out_fmt.channels)
                            .ok()
                    },
                );
            }
            let seek = pending.seek.take();
            let step = if pending.step_forward > 0 {
                pending.step_forward -= 1;
                true
            } else {
                false
            };
            (seek, step)
        };

        if let Some((target_us, seek_gen)) = pending_seek {
            active_gen = seek_gen;
            let clamped_us = match duration_us {
                Some(dur) if dur > 0 => target_us.clamp(0, dur),
                _ => target_us.max(0),
            };
            let ticks = clamped_us.saturating_mul(10);
            let pos_var = PROPVARIANT::from(ticks);
            // SAFETY: Seeks `IMFSourceReader` to `pos_var` (100-ns ticks, `GUID_NULL` time format).
            let seek_res = unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &pos_var) };
            control.clear_video_frames();
            carry.clear();
            if let Some((prod, _)) = audio_output.as_mut() {
                prod.request_flush();
            }
            if let Some(pipeline) = dsp.as_mut() {
                pipeline.reset();
            }
            video_eos = video_info.is_none();
            audio_eos = audio_info.is_none();
            eos_emitted = false;
            need_initial_video_frame = video_info.is_some();
            last_video_pts_us = clamped_us;
            preroll_skipped = 0;
            last_preroll_frame = None;
            audio_preroll_skipped = 0;

            match seek_res {
                Ok(()) => {
                    if video_info.is_some() {
                        // `SetCurrentPosition` lands on the preceding keyframe; silently pre-roll
                        // intermediate video frames before signaling `SeekCompleted` so the UI
                        // never fast-forwards through pre-target frames.
                        seek_preroll_target_us = Some(clamped_us);
                        pending_seek_gen = Some(seek_gen);
                        audio_preroll_target_us = Some(clamped_us);
                    } else {
                        seek_preroll_target_us = None;
                        pending_seek_gen = None;
                        audio_preroll_target_us = Some(clamped_us);
                        control.push_event(BackendEvent::SeekCompleted {
                            generation: seek_gen,
                            position_us: clamped_us,
                        });
                    }
                }
                Err(e) => {
                    seek_preroll_target_us = None;
                    pending_seek_gen = None;
                    audio_preroll_target_us = None;
                    control.push_event(BackendEvent::Error {
                        generation: seek_gen,
                        error: MediaError::SeekFailed {
                            detail: format!("Media Foundation seek failed: {e}"),
                        },
                    });
                }
            }
            continue;
        }

        let is_playing = control.playing.load(Ordering::Acquire);
        if is_playing && let Some((prod, out_fmt)) = audio_output.as_mut() {
            carry.push(prod, out_fmt.channels as usize);
            if audio_eos && carry.is_empty() {
                prod.mark_ended();
            }
        }
        let prerolling_video = seek_preroll_target_us.is_some();
        let want_video = !video_eos
            && (prerolling_video
                || need_initial_video_frame
                || step_forward
                || (is_playing && control.video_queue_len() < MAX_BUFFERED_VIDEO_FRAMES));
        // Hold audio decoding while video keyframe-to-target pre-roll is running so audio cannot
        // race ahead and pull `MasterClock` past the target video frame.
        let want_audio = !audio_eos
            && !prerolling_video
            && is_playing
            && carry.is_empty()
            && audio_output
                .as_ref()
                .is_some_and(|(prod, _)| prod.available_frames() > 512);

        if !want_video && !want_audio {
            if is_playing && video_eos && audio_eos && carry.is_empty() && !eos_emitted {
                eos_emitted = true;
                control.push_event(BackendEvent::EndOfStream {
                    generation: active_gen,
                });
            }
            // 0% CPU while paused or at the end, until Play, Seek, Step or Stop.
            let decoding = is_playing && !(video_eos && audio_eos && carry.is_empty());
            control.sleep(decoding.then_some(AUDIO_BACKPRESSURE_POLL), is_playing);
            continue;
        }

        // 2. Decode one video frame if needed.
        if want_video {
            let mut flags = 0u32;
            let mut timestamp_100ns = 0i64;
            let mut sample_opt: Option<IMFSample> = None;
            // SAFETY: Reads next decoded NV12 video sample from the first video stream.
            let hr = unsafe {
                reader.ReadSample(
                    STREAM_VIDEO,
                    0,
                    None,
                    Some(&raw mut flags),
                    Some(&raw mut timestamp_100ns),
                    Some(&raw mut sample_opt),
                )
            };
            if let Err(e) = hr {
                seek_preroll_target_us = None;
                preroll_skipped = 0;
                last_preroll_frame = None;
                pending_seek_gen = None;
                control.push_event(BackendEvent::Error {
                    generation: active_gen,
                    error: MediaError::DecodeFailed {
                        detail: format!("Media Foundation video decode failed: {e}"),
                    },
                });
                video_eos = true;
            } else {
                if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0
                    && let Ok(mt) = unsafe { reader.GetCurrentMediaType(STREAM_VIDEO) }
                    && let Some(updated) =
                        read_video_info(&mt, video_info.as_ref().and_then(|v| v.codec))
                {
                    // A size that grows midway answers to the same limits as the first one.
                    let fits = limits.accepts_dimensions(updated.width, updated.height);
                    video_info = fits.then_some(updated);
                }
                if (flags & MF_SOURCE_READERF_ERROR.0 as u32) != 0 || video_info.is_none() {
                    video_eos = true;
                }
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 || video_eos {
                    video_eos = true;
                    need_initial_video_frame = false;
                    if seek_preroll_target_us.take().is_some() {
                        preroll_skipped = 0;
                        let settled_pts = if let Some(fallback) = last_preroll_frame.take() {
                            let pts = fallback.meta.pts_us;
                            last_video_pts_us = pts;
                            control.push_video_frame(fallback);
                            pts
                        } else {
                            last_video_pts_us
                        };
                        if let Some(seek_gen) = pending_seek_gen.take()
                            && seek_gen == active_gen
                        {
                            audio_preroll_target_us = Some(settled_pts);
                            control.push_event(BackendEvent::SeekCompleted {
                                generation: seek_gen,
                                position_us: settled_pts,
                            });
                        }
                    }
                } else if let Some(sample) = sample_opt
                    && let Some(vi) = &video_info
                {
                    let pts_us = (timestamp_100ns / 10).max(0);
                    let dur_us = unsafe { sample.GetSampleDuration() }
                        .ok()
                        .map(|d| (d / 10).max(0));
                    let frame = if hw_active {
                        if let Some(hw_frame) =
                            try_extract_d3d11_frame(&sample, vi, pts_us, dur_us, active_gen)
                        {
                            Some(hw_frame)
                        } else {
                            hw_active = false;
                            extract_pooled_nv12_frame(
                                &sample, vi, pts_us, dur_us, active_gen, &nv12_pool,
                            )
                        }
                    } else {
                        extract_pooled_nv12_frame(
                            &sample, vi, pts_us, dur_us, active_gen, &nv12_pool,
                        )
                    };
                    if let Some(frame) = frame {
                        if let Some(target_us) = seek_preroll_target_us {
                            match classify_seek_preroll(pts_us, target_us, preroll_skipped) {
                                SeekPrerollDecision::SkipAndHold => {
                                    last_preroll_frame = Some(frame);
                                    preroll_skipped += 1;
                                }
                                SeekPrerollDecision::DeliverTarget => {
                                    seek_preroll_target_us = None;
                                    preroll_skipped = 0;
                                    last_preroll_frame = None;
                                    last_video_pts_us = pts_us;
                                    need_initial_video_frame = false;
                                    control.push_video_frame(frame);
                                    if let Some(seek_gen) = pending_seek_gen.take()
                                        && seek_gen == active_gen
                                    {
                                        audio_preroll_target_us = Some(pts_us);
                                        control.push_event(BackendEvent::SeekCompleted {
                                            generation: seek_gen,
                                            position_us: pts_us,
                                        });
                                    }
                                }
                            }
                        } else {
                            last_video_pts_us = pts_us;
                            need_initial_video_frame = false;
                            control.push_video_frame(frame);
                            if step_forward {
                                control.push_event(BackendEvent::PositionUpdated {
                                    generation: active_gen,
                                    position_us: pts_us,
                                });
                            }
                        }
                    }
                }
            }
        }

        // 3. Decode one audio sample if playing and ring has room.
        if want_audio {
            let mut flags = 0u32;
            let mut timestamp_100ns = 0i64;
            let mut sample_opt: Option<IMFSample> = None;
            // SAFETY: Reads next decoded IEEE float audio sample from the first audio stream.
            let hr = unsafe {
                reader.ReadSample(
                    STREAM_AUDIO,
                    0,
                    None,
                    Some(&raw mut flags),
                    Some(&raw mut timestamp_100ns),
                    Some(&raw mut sample_opt),
                )
            };
            if let Err(e) = hr {
                control.push_event(BackendEvent::Error {
                    generation: active_gen,
                    error: MediaError::DecodeFailed {
                        detail: format!("Media Foundation audio decode failed: {e}"),
                    },
                });
                audio_eos = true;
            } else {
                if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0
                    && let Ok(mt) = unsafe { reader.GetCurrentMediaType(STREAM_AUDIO) }
                {
                    let sr = unsafe_get_u32(&mt, &MF_MT_AUDIO_SAMPLES_PER_SECOND)
                        .unwrap_or(48_000)
                        .clamp(8_000, 192_000);
                    let ch = unsafe_get_u32(&mt, &MF_MT_AUDIO_NUM_CHANNELS)
                        .unwrap_or(2)
                        .clamp(1, 8) as u16;
                    let codec = audio_info.as_ref().and_then(|a| a.codec);
                    audio_info = Some(AudioStreamInfo {
                        codec,
                        sample_rate: sr,
                        channels: ch,
                    });
                    if let Some((_, out_fmt)) = &audio_output {
                        dsp = AudioDspPipeline::new(sr, out_fmt.sample_rate, out_fmt.channels).ok();
                    }
                }
                if (flags & MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                    audio_eos = true;
                }
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    audio_eos = true;
                } else if let Some(sample) = sample_opt
                    && let Some(ai) = &audio_info
                    && let Some((prod, out_fmt)) = audio_output.as_mut()
                {
                    let pts_us = (timestamp_100ns / 10).max(0);
                    let sample_dur_100ns = unsafe { sample.GetSampleDuration() }.ok();
                    extract_audio_f32_into(
                        &sample,
                        &mut pcm_scratch,
                        ai.channels,
                        out_fmt.channels,
                    );
                    if !pcm_scratch.is_empty() {
                        let out_ch = out_fmt.channels.max(1) as usize;
                        let input_frames = pcm_scratch.len() / out_ch;
                        let input_dur_us = compute_audio_input_duration_us(
                            sample_dur_100ns,
                            input_frames,
                            ai.sample_rate,
                        );
                        let raw_end_pts_us = pts_us.saturating_add(input_dur_us);

                        // Discard audio frames strictly preceding the settled seek target so
                        // keyframe-aligned seeks never drag MasterClock behind the video frame.
                        if let Some(target_us) = audio_preroll_target_us {
                            if raw_end_pts_us <= target_us
                                && audio_preroll_skipped < MAX_AUDIO_PREROLL_SAMPLES
                            {
                                audio_preroll_skipped += 1;
                                continue;
                            }
                            audio_preroll_target_us = None;
                            audio_preroll_skipped = 0;
                        }

                        let speed = control.speed();
                        let (out_slice, dsp_delay_us): (&[f32], i64) =
                            if let Some(pipeline) = dsp.as_mut() {
                                let drift = control.drift_ratio();
                                pipeline.set_speed(speed);
                                pipeline.set_drift_ratio(drift);
                                dsp_out.clear();
                                if pipeline.process(&pcm_scratch, &mut dsp_out).is_ok() {
                                    (&dsp_out, pipeline.buffered_input_duration_us())
                                } else {
                                    (&pcm_scratch, 0)
                                }
                            } else {
                                (&pcm_scratch, 0)
                            };
                        let end_pts_us = raw_end_pts_us.saturating_sub(dsp_delay_us).max(0);
                        carry.fill(out_slice, end_pts_us, speed, active_gen);
                        carry.push(prod, out_ch);
                    }
                }
            }
        }
    }
}

/// One picture of the film, in the size it is previewed in.
type Preview = Option<ThumbnailImage>;

/// What the film's previews are read with, on the previews' own thread: a second decoder, small and
/// without the graphics card, so that it never holds up the film itself.
pub(crate) struct MfThumbnailReader {
    // Declaration order guarantees `reader` drops BEFORE `MFShutdown` and `CoUninitialize`.
    reader: IMFSourceReader,
    info: VideoStreamInfo,
    nv12_scratch: Vec<u8>,
    /// When the last picture read is shown.
    at_us: Option<i64>,
    _mf: MfSessionGuard,
    _com: ComMtaGuard,
}

impl MfThumbnailReader {
    /// Opens `path`, returning `None` immediately when the file does not exist or contains no video
    /// stream (e.g. audio-only `.mp3`/`.wav`/`.flac`).
    pub(crate) fn open(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        let com = ComMtaGuard::init();
        let mf = MfSessionGuard::startup().ok()?;
        let reader = open_source_reader(path, None).ok()?;
        let info = configure_video_stream(&reader)?;
        few_decoder_threads(&reader);
        Some(Self {
            reader,
            info,
            nv12_scratch: Vec::new(),
            at_us: None,
            _mf: mf,
            _com: com,
        })
    }

    /// Reads on to the picture shown at `asked_us`. A file can only be entered at one of its whole
    /// pictures, often many seconds before, and everything in between has to be decoded: each
    /// picture there that is `wanted` goes to `keep` on the way.
    ///
    /// Returns the nearest one when that at `asked_us` was not reached: the film ended before it, or
    /// it took longer than [`PREVIEW_LOOKS_FOR`].
    pub(crate) fn read_to(
        &mut self,
        asked_us: i64,
        size: (u32, u32),
        should_abort: impl Fn() -> bool,
        mut wanted: impl FnMut(i64) -> bool,
        mut keep: impl FnMut(ThumbnailImage),
    ) -> Preview {
        let asked_us = asked_us.max(0);
        if !reads_on(self.at_us, asked_us) {
            self.at_us = None;
            let position = PROPVARIANT::from(asked_us.saturating_mul(10));
            // SAFETY: Seeks our own reader.
            unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &position) }.ok()?;
        }
        let began = Instant::now();
        let mut last = None;
        while !should_abort() {
            let Some((pts_us, sample)) = self.next_picture()? else {
                // The film ended.
                let (pts_us, sample) = last?;
                return self.preview(&sample, pts_us, size);
            };
            self.at_us = Some(pts_us);
            let reached = pts_us >= asked_us;
            if wanted(pts_us)
                && let Some(picture) = self.preview(&sample, pts_us, size)
            {
                keep(picture);
            }
            if reached {
                return None;
            }
            if began.elapsed() >= PREVIEW_LOOKS_FOR {
                return self.preview(&sample, pts_us, size);
            }
            last = Some((pts_us, sample));
        }
        None
    }

    /// The next picture and when it is shown. `Some(None)` at the end of the film.
    #[allow(clippy::option_option)]
    fn next_picture(&mut self) -> Option<Option<(i64, IMFSample)>> {
        for _ in 0..MAX_MF_THUMBNAIL_READS {
            let mut flags = 0u32;
            let mut timestamp_100ns = 0i64;
            let mut sample: Option<IMFSample> = None;
            // SAFETY: Reads the next decoded picture of our own reader.
            unsafe {
                self.reader.ReadSample(
                    STREAM_VIDEO,
                    0,
                    None,
                    Some(&raw mut flags),
                    Some(&raw mut timestamp_100ns),
                    Some(&raw mut sample),
                )
            }
            .ok()?;
            if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0
                && let Ok(mt) = unsafe { self.reader.GetCurrentMediaType(STREAM_VIDEO) }
                && let Some(updated) = read_video_info(&mt, self.info.codec)
            {
                self.info = updated;
            }
            if (flags & MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                return None;
            }
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                self.at_us = None;
                return Some(None);
            }
            if (flags & MF_SOURCE_READERF_STREAMTICK.0 as u32) == 0
                && let Some(sample) = sample
            {
                // Files keep time in units of their own: a picture at 24 s says 23.9999.
                return Some(Some((
                    timestamp_100ns.max(0) / 10 + PTS_ROUNDING_US,
                    sample,
                )));
            }
        }
        None
    }

    fn preview(&mut self, sample: &IMFSample, pts_us: i64, size: (u32, u32)) -> Preview {
        let (stride, y_bytes) = extract_nv12_into(sample, &self.info, &mut self.nv12_scratch)?;
        let surface = crate::media::video_pipeline::VideoFrameSurface::SoftwarePlanes {
            plane0: &self.nv12_scratch[..y_bytes],
            stride0: stride,
            plane1: Some(&self.nv12_scratch[y_bytes..]),
            stride1: stride,
            plane2: None,
            stride2: 0,
            width: self.info.width,
            height: self.info.height,
            format: PixelFormat::Nv12,
        };
        crate::media::thumbnail_worker::downscale_surface_to_thumbnail(
            &surface,
            self.info.color,
            pts_us,
            size,
        )
    }
}

/// How long a preview is looked for beyond the whole picture before it: a long way to go in a large
/// film would keep the pointer waiting, and the nearest found by then says enough.
pub(crate) const PREVIEW_LOOKS_FOR: Duration = Duration::from_millis(700);
/// A preview at most so far ahead of the last one is reached by reading on.
const PREVIEW_READS_ON_US: i64 = 1_500_000;
/// More than any file rounds the time of a picture by, and less than one is shown for.
const PTS_ROUNDING_US: i64 = 1_000;

/// Whether the picture at `asked_us` is so near after the last one read that going back to a whole
/// picture would only be a detour.
fn reads_on(last_us: Option<i64>, asked_us: i64) -> bool {
    last_us.is_some_and(|at| (0..=PREVIEW_READS_ON_US).contains(&(asked_us - at)))
}

/// More make a preview come sooner, and each keeps some 10 MB of a 1080p film.
const PREVIEW_DECODER_THREADS: i32 = 2;

/// Has the video decoder of `reader` work with [`PREVIEW_DECODER_THREADS`]. By itself it takes one
/// for each core, and pictures of its own for every one of them.
fn few_decoder_threads(reader: &IMFSourceReader) {
    let Ok(reader) = reader.cast::<IMFSourceReaderEx>() else {
        return;
    };
    for index in 0..4 {
        let mut step: Option<IMFTransform> = None;
        // SAFETY: Asks our own reader for what it decodes with.
        if unsafe { reader.GetTransformForStream(STREAM_VIDEO, index, None, &raw mut step) }
            .is_err()
        {
            break;
        }
        if let Some(codec) = step.and_then(|step| step.cast::<ICodecAPI>().ok()) {
            let threads = VARIANT::from(PREVIEW_DECODER_THREADS);
            // SAFETY: A plain setting, which a step that does not know it turns down.
            let _ = unsafe { codec.SetValue(&CODECAPI_AVDecNumWorkerThreads, &threads) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_just_ahead_is_reached_by_reading_on() {
        assert!(reads_on(Some(10_000_000), 11_000_000));
        assert!(reads_on(Some(10_000_000), 10_000_000));
        for (last, asked) in [
            (None, 0),
            (Some(10_000_000), 9_000_000),
            (Some(10_000_000), 40_000_000),
        ] {
            assert!(!reads_on(last, asked), "{last:?} {asked}");
        }
    }

    #[test]
    fn a_picture_smaller_than_its_file_says_is_refused() {
        // Two by two, with two bytes between the rows: brightness, brightness, colour.
        let raw = [1, 2, 0, 0, 3, 4, 0, 0, 5, 6];
        let mut out = Vec::new();
        assert_eq!(
            copy_nv12_rows(&raw, 0, 4, (2, 2, 2), &mut out),
            Some((2, 4))
        );
        assert_eq!(out, [1, 2, 3, 4, 5, 6]);
        // From the last row back to the first.
        assert_eq!(
            copy_nv12_rows(&raw, 8, -4, (2, 2, 2), &mut out),
            Some((2, 4))
        );
        assert_eq!(out, [5, 6, 3, 4, 1, 2]);
        for (first, pitch, size) in [
            (1, 4, (2, 2, 2)),
            (0, 4, (2, 4, 4)),
            (0, 1, (2, 2, 2)),
            (4, -4, (2, 2, 2)),
            (0, 4, (2, 2, 3)),
            (0, 4, (u32::MAX, u32::MAX, u32::MAX)),
        ] {
            assert_eq!(
                copy_nv12_rows(&raw, first, pitch, size, &mut out),
                None,
                "{size:?}"
            );
        }
    }

    #[test]
    fn the_rows_a_decoder_adds_below_the_picture_are_left_out() {
        // Two rows are seen and a third is not; the colour comes after all three.
        let raw = [1, 1, 2, 2, 9, 9, 5, 6];
        let mut out = Vec::new();
        assert_eq!(
            copy_nv12_rows(&raw, 0, 2, (2, 2, 3), &mut out),
            Some((2, 4))
        );
        assert_eq!(out, [1, 1, 2, 2, 5, 6]);

        let whole = (1920, 1088);
        assert_eq!(shown_within(whole, (0, 0), (1920, 1080)), (1920, 1080));
        for (offset, shown) in [
            ((0, 4), (1920, 1080)),
            ((0, 0), (0, 0)),
            ((0, 0), (1920, 1090)),
            ((0, 0), (-1, 8)),
        ] {
            assert_eq!(shown_within(whole, offset, shown), whole);
        }
    }

    #[test]
    fn sound_that_does_not_fit_is_kept_for_later_without_waiting() {
        let format = AudioFormat {
            sample_rate: 48_000,
            channels: 2,
        };
        let (mut producer, _consumer, _shared) =
            crate::media::audio_ring::audio_ring_channel(format, 100);
        let channels = 2;
        let room = producer.available_frames();
        let mut carry = AudioCarry::default();
        carry.fill(
            &vec![0.5; (room + 10) * channels],
            1_000_000,
            PlaybackSpeed::NORMAL,
            SeekGeneration::INITIAL,
        );
        carry.push(&mut producer, channels);
        assert!(!carry.is_empty());
        carry.push(&mut producer, channels);
        assert!(!carry.is_empty(), "the ring is still full");
        carry.clear();
        assert!(carry.is_empty());
    }

    #[test]
    fn a_wake_that_comes_before_the_sleep_is_not_lost() {
        let control = MfControl::new(PlaybackSpeed::NORMAL, 1.0, None);
        control.stop.store(true, Ordering::Release);
        control.wake();
        control.sleep(None, false);
    }

    #[test]
    fn mf_color_mapping_selects_bt601_bt709_bt2020_and_range() {
        let sd = map_mf_color_descriptor(None, None, None, None, 640, 480);
        assert_eq!(sd.space, ColorSpace::Bt601);
        assert_eq!(sd.range, ColorRange::Limited);

        let hd = map_mf_color_descriptor(None, None, None, None, 1920, 1080);
        assert_eq!(hd.space, ColorSpace::Bt709);
        assert_eq!(hd.primaries, ColorPrimaries::Bt709);

        let hdr = map_mf_color_descriptor(Some(4), Some(9), Some(15), Some(1), 3840, 2160);
        assert_eq!(hdr.space, ColorSpace::Bt2020Ncl);
        assert_eq!(hdr.primaries, ColorPrimaries::Bt2020);
        assert_eq!(hdr.transfer, ColorTransfer::Smpte2084Pq);
        assert_eq!(hdr.range, ColorRange::Full);
    }

    #[test]
    fn mf_backend_starts_idle_and_reports_missing_file_asynchronously() {
        let woken = Arc::new(AtomicBool::new(false));
        let woken_cb = Arc::clone(&woken);
        let mut backend = MediaFoundationBackend::new()
            .with_event_waker(Arc::new(move || woken_cb.store(true, Ordering::Release)));
        let missing =
            std::env::temp_dir().join(format!("mako-mf-missing-{}.mp4", std::process::id()));
        backend.open(&missing, SeekGeneration::new(1), &DecodeLimits::default());

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut events = Vec::new();
        while std::time::Instant::now() < deadline && events.is_empty() {
            backend.poll_events(&mut events);
            if events.is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        backend.close();
        assert!(woken.load(Ordering::Acquire));
        assert!(matches!(
            events.first(),
            Some(BackendEvent::Error {
                error: MediaError::NotFound { .. },
                ..
            })
        ));
    }

    #[test]
    fn mf_subtype_mapping_and_nv12_pool_recycling_work_cleanly() {
        assert_eq!(map_mf_subtype_name(MFVideoFormat_H264), Some("H.264"));
        assert_eq!(map_mf_subtype_name(MFVideoFormat_HEVC), Some("HEVC"));
        assert_eq!(map_mf_subtype_name(MFVideoFormat_AV1), Some("AV1"));
        assert_eq!(map_mf_subtype_name(MFVideoFormat_VP90), Some("VP9"));
        assert_eq!(map_mf_subtype_name(MFAudioFormat_AAC), Some("AAC"));
        assert_eq!(map_mf_subtype_name(MFAudioFormat_MP3), Some("MP3"));
        assert_eq!(map_mf_subtype_name(MFAudioFormat_FLAC), Some("FLAC"));
        assert_eq!(map_mf_subtype_name(MFAudioFormat_Opus), Some("Opus"));
        assert_eq!(map_mf_subtype_name(MFAudioFormat_PCM), Some("PCM"));
        assert_eq!(map_mf_subtype_name(GUID::zeroed()), None);

        // Verify NV12 buffer pool recycles backing allocation on DecodedVideoFrame::drop.
        let pool = Nv12BufferPool::new(2);
        let mut buf = vec![0u8; 64 * 96];
        let orig_ptr = buf.as_ptr();
        let meta = VideoFrameMeta {
            pts_us: 0,
            duration_us: None,
            width: 64,
            height: 64,
            format: PixelFormat::Nv12,
            color: ColorDescriptor::sdr_bt709(),
            generation: SeekGeneration::INITIAL,
        };
        let frame = DecodedVideoFrame::from_pooled_nv12(meta, buf, 64, 64 * 64, pool.clone());
        assert_eq!(pool.len(), 0);
        drop(frame);
        assert_eq!(pool.len(), 1);
        buf = pool.acquire();
        assert_eq!(buf.as_ptr(), orig_ptr, "pooled NV12 buffer must be reused");
    }

    #[test]
    fn mf_backend_opens_and_decodes_real_wav_audio_end_to_end() {
        let dir = std::env::temp_dir().join(format!("mako-mf-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let wav_path = dir.join("tone.wav");

        // Build a valid 0.2 s 48 kHz stereo 16-bit PCM WAV file in pure Rust.
        let sample_rate = 48_000u32;
        let channels = 2u16;
        let num_frames = 9_600usize;
        let data_bytes = (num_frames * channels as usize * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
        wav.extend_from_slice(&(channels * 2).to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..num_frames {
            let phase = (i as f32 * 440.0 * std::f32::consts::TAU) / sample_rate as f32;
            let sample = (phase.sin() * 12_000.0) as i16;
            wav.extend_from_slice(&sample.to_le_bytes());
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        std::fs::write(&wav_path, &wav).expect("write temp wav");

        let fmt = AudioFormat {
            sample_rate,
            channels,
        };
        let (prod, mut cons, _shared) =
            crate::media::audio_ring_channel(fmt, crate::media::DEFAULT_RING_CAPACITY_MS);
        let mut backend = MediaFoundationBackend::new();
        backend.set_audio_producer(prod, fmt);
        backend.open(&wav_path, SeekGeneration::new(1), &DecodeLimits::default());

        // It ends with the sound. The limit is for a computer that takes seconds to load Media
        // Foundation for the first time.
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        let mut opened = false;
        let mut eos = false;
        let mut decoded_frames = 0usize;
        let mut drain_buf = vec![0.0f32; 2048];
        while std::time::Instant::now() < deadline && !eos {
            let mut evs = Vec::new();
            backend.poll_events(&mut evs);
            for ev in evs {
                match ev {
                    BackendEvent::Opened(res) => {
                        assert!(res.metadata.has_audio);
                        assert!(!res.metadata.has_video);
                        opened = true;
                        backend.play();
                    }
                    BackendEvent::EndOfStream { .. } => {
                        eos = true;
                    }
                    BackendEvent::Error { error, .. } => {
                        panic!("unexpected MF error: {error:?}");
                    }
                    _ => {}
                }
            }
            let read_frames = cons.read_into_interleaved(&mut drain_buf);
            decoded_frames += read_frames;
            if read_frames == 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        backend.close();
        let _ = std::fs::remove_dir_all(&dir);

        assert!(opened, "Media Foundation backend must emit Opened for WAV");
        assert!(
            decoded_frames > 1_000,
            "expected decoded PCM frames from WAV, got {decoded_frames}"
        );
        assert!(eos, "Media Foundation backend must emit EndOfStream");
    }

    #[test]
    fn mf_thumbnail_reader_returns_none_for_audio_only_and_missing_files() {
        let missing =
            std::env::temp_dir().join(format!("mako-mf-thumb-missing-{}.mp4", std::process::id()));
        assert!(MfThumbnailReader::open(&missing).is_none());

        let dir = std::env::temp_dir().join(format!("mako-mf-thumb-audio-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let wav_path = dir.join("audio_only.wav");
        let sample_rate = 48_000u32;
        let channels = 2u16;
        let num_frames = 2_400usize;
        let data_bytes = (num_frames * channels as usize * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
        wav.extend_from_slice(&(channels * 2).to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        wav.resize(44 + data_bytes as usize, 0);
        std::fs::write(&wav_path, &wav).expect("write audio-only wav");

        assert!(
            MfThumbnailReader::open(&wav_path).is_none(),
            "audio-only WAV must immediately return None without opening a video thumbnail reader"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mf_seek_preroll_skips_pre_target_frames_until_target_or_cap() {
        assert_eq!(
            classify_seek_preroll(8_000_000, 12_000_000, 0),
            SeekPrerollDecision::SkipAndHold
        );
        assert_eq!(
            classify_seek_preroll(11_966_000, 12_000_000, MAX_SEEK_PREROLL_FRAMES - 1),
            SeekPrerollDecision::SkipAndHold
        );
        // Reaching or passing target delivers immediately.
        assert_eq!(
            classify_seek_preroll(12_000_000, 12_000_000, 15),
            SeekPrerollDecision::DeliverTarget
        );
        assert_eq!(
            classify_seek_preroll(12_033_000, 12_000_000, 15),
            SeekPrerollDecision::DeliverTarget
        );
        // Safety cap prevents infinite skipping on broken timestamps.
        assert_eq!(
            classify_seek_preroll(9_000_000, 12_000_000, MAX_SEEK_PREROLL_FRAMES),
            SeekPrerollDecision::DeliverTarget
        );
    }

    #[test]
    fn mf_audio_input_duration_uses_unstretched_input_timing() {
        // Sample duration in 100-ns units (21.333 ms AAC frame) takes precedence regardless of speed.
        assert_eq!(
            compute_audio_input_duration_us(Some(213_333), 1_024, 48_000),
            21_333
        );
        // Fallback computes directly from un-stretched input frame count and input sample rate.
        assert_eq!(compute_audio_input_duration_us(None, 1_024, 48_000), 21_333);
        assert_eq!(
            compute_audio_input_duration_us(Some(0), 2_400, 48_000),
            50_000
        );
    }
}
