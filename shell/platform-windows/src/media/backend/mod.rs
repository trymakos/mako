//! Media decoder backends implementing [`media_core::MediaBackend`].
//!
//! - [`ffmpeg`]: FFmpeg 8.x (`libavformat`/`libavcodec`/`libavutil`/`libswresample` + `D3D11VA`
//!   zero-copy with software fallback) used automatically when shared FFmpeg 8.x DLLs are present.
//! - [`mf`]: Native Windows 11 Media Foundation (`mfplat.dll` + `mfreadwrite.dll`) used
//!   automatically out-of-the-box whenever FFmpeg DLLs are not bundled, covering `.mp4`, `.m4v`,
//!   `.mov`, `.wmv`, `.avi`, `.mp3`, `.m4a`, `.aac`, `.wav`, `.flac`, `.alac`, `.wma`, and `.opus`
//!   with zero external dependencies.

pub mod ffmpeg;
pub mod mf;

use std::path::Path;

use media_core::{
    AudioFormat, BackendEvent, DecodeLimits, MediaBackend, PlaybackSpeed, SeekGeneration, TrackId,
    VideoFrameMeta,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

use self::ffmpeg::ffi::FfmpegApi;
pub use self::ffmpeg::{
    DecodedVideoFrame, EmbeddedSubtitleMessage, FfmpegMediaBackend, WakeCallback,
};
pub use self::mf::MediaFoundationBackend;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveEngine {
    Ffmpeg,
    MediaFoundation,
}

/// Adaptive backend that prefers FFmpeg 8.x when its shared DLLs are available and transparently
/// falls back to Windows 11's native Media Foundation otherwise.
pub struct AdaptiveMediaBackend {
    ffmpeg: FfmpegMediaBackend,
    mf: MediaFoundationBackend,
    active: ActiveEngine,
}

impl AdaptiveMediaBackend {
    pub fn new(d3d11_device: Option<ID3D11Device>) -> Self {
        let initial = if FfmpegApi::load().is_ok() {
            ActiveEngine::Ffmpeg
        } else {
            ActiveEngine::MediaFoundation
        };
        let mut mf = MediaFoundationBackend::new();
        mf.set_d3d11_device(d3d11_device.clone());
        Self {
            ffmpeg: FfmpegMediaBackend::new(d3d11_device),
            mf,
            active: initial,
        }
    }

    pub fn with_event_waker(mut self, waker: WakeCallback) -> Self {
        self.ffmpeg = self.ffmpeg.with_event_waker(waker.clone());
        self.mf = self.mf.with_event_waker(waker);
        self
    }

    /// Updates the video-capable D3D11 device shared with hardware decoders on the next `open()`.
    pub fn set_d3d11_device(&mut self, device: Option<ID3D11Device>) {
        self.ffmpeg.set_d3d11_device(device.clone());
        self.mf.set_d3d11_device(device);
    }

    pub fn set_audio_producer(&mut self, producer: crate::media::AudioRingProducer, format: AudioFormat) {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.set_audio_producer(producer, format),
            ActiveEngine::MediaFoundation => self.mf.set_audio_producer(producer, format),
        }
    }

    pub fn clear_audio_producer(&mut self) {
        self.ffmpeg.clear_audio_producer();
        self.mf.clear_audio_producer();
    }

    pub fn set_drift_ratio(&mut self, relative_ratio: f64) {
        self.ffmpeg.set_drift_ratio(relative_ratio);
        self.mf.set_drift_ratio(relative_ratio);
    }

    pub fn peek_video_frame_meta(&self) -> Option<VideoFrameMeta> {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.peek_video_frame_meta(),
            ActiveEngine::MediaFoundation => self.mf.peek_video_frame_meta(),
        }
    }

    pub fn pop_video_frame(&mut self) -> Option<DecodedVideoFrame> {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.pop_video_frame(),
            ActiveEngine::MediaFoundation => self.mf.pop_video_frame(),
        }
    }

    pub fn drain_subtitle_messages(&mut self, out: &mut Vec<EmbeddedSubtitleMessage>) {
        if self.active == ActiveEngine::Ffmpeg {
            self.ffmpeg.drain_subtitle_messages(out);
        }
    }
}

impl MediaBackend for AdaptiveMediaBackend {
    fn open(&mut self, path: &Path, generation: SeekGeneration, limits: &DecodeLimits) {
        self.ffmpeg.close();
        self.mf.close();
        self.active = if FfmpegApi::load().is_ok() {
            ActiveEngine::Ffmpeg
        } else {
            ActiveEngine::MediaFoundation
        };
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.open(path, generation, limits),
            ActiveEngine::MediaFoundation => self.mf.open(path, generation, limits),
        }
    }

    fn close(&mut self) {
        self.ffmpeg.close();
        self.mf.close();
    }

    fn play(&mut self) {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.play(),
            ActiveEngine::MediaFoundation => self.mf.play(),
        }
    }

    fn pause(&mut self) {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.pause(),
            ActiveEngine::MediaFoundation => self.mf.pause(),
        }
    }

    fn seek(&mut self, target_us: i64, generation: SeekGeneration) {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.seek(target_us, generation),
            ActiveEngine::MediaFoundation => self.mf.seek(target_us, generation),
        }
    }

    fn step_frame(&mut self, forward: bool) {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.step_frame(forward),
            ActiveEngine::MediaFoundation => self.mf.step_frame(forward),
        }
    }

    fn set_speed(&mut self, speed: PlaybackSpeed) {
        self.ffmpeg.set_speed(speed);
        self.mf.set_speed(speed);
    }

    fn select_audio_track(&mut self, track: Option<TrackId>) {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.select_audio_track(track),
            ActiveEngine::MediaFoundation => self.mf.select_audio_track(track),
        }
    }

    fn select_subtitle_track(&mut self, track: Option<TrackId>) {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.select_subtitle_track(track),
            ActiveEngine::MediaFoundation => self.mf.select_subtitle_track(track),
        }
    }

    fn poll_events(&mut self, out: &mut Vec<BackendEvent>) {
        match self.active {
            ActiveEngine::Ffmpeg => self.ffmpeg.poll_events(out),
            ActiveEngine::MediaFoundation => self.mf.poll_events(out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// What the player's engine makes of a file: a line for a person to read.
    fn heard_and_seen(path: &Path) -> String {
        let format = AudioFormat { sample_rate: 48_000, channels: 2 };
        let (producer, mut sound, _shared) =
            crate::media::audio_ring_channel(format, crate::media::DEFAULT_RING_CAPACITY_MS);
        let gpu = crate::gpu::Gpu::alone_video(None);
        let mut engine = AdaptiveMediaBackend::new(gpu.map(|gpu| gpu.device().clone()));
        engine.set_audio_producer(producer, format);
        engine.open(path, SeekGeneration::new(1), &DecodeLimits::default());
        let (mut opened, mut picture, mut loudest) = (None, None, 0.0f32);
        let mut samples = vec![0.0f32; 4096];
        let until = Instant::now() + Duration::from_secs(8);
        while Instant::now() < until {
            let mut events = Vec::new();
            engine.poll_events(&mut events);
            for event in events {
                match event {
                    BackendEvent::Opened(result) => {
                        opened = Some(result);
                        engine.play();
                    }
                    BackendEvent::Error { error, .. } => return format!("no: {error:?}"),
                    _ => {}
                }
            }
            if let Some(frame) = engine.pop_video_frame() {
                picture.get_or_insert((frame.meta.width, frame.meta.height));
            }
            let read = sound.read_into_interleaved(&mut samples) * usize::from(format.channels);
            loudest = samples[..read].iter().fold(loudest, |most, s| most.max(s.abs()));
            if let Some(opened) = &opened
                && (picture.is_some() || !opened.metadata.has_video)
                && (loudest > 0.01 || !opened.metadata.has_audio)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        engine.close();
        let Some(opened) = opened else { return "no: silence for 8 s".into() };
        let about = opened.metadata;
        let ok = (picture.is_some() || !about.has_video)
            && (loudest > 0.01 || !about.has_audio)
            && (about.has_video || about.has_audio);
        format!(
            "{}: video {} {picture:?}, sound {} {loudest:.2}, {:.1} s",
            if ok { "ok" } else { "HALF" },
            about.has_video,
            about.has_audio,
            about.duration_us.unwrap_or(0) as f32 / 1e6,
        )
    }

    /// Opens each file of the folder `MAKO_MEDIA_SAMPLES`, unseen and unheard, and says how it went.
    #[test]
    #[ignore = "needs a folder of files"]
    fn what_opens() {
        let folder = std::env::var("MAKO_MEDIA_SAMPLES").expect("MAKO_MEDIA_SAMPLES");
        let mut files: Vec<_> =
            std::fs::read_dir(folder).unwrap().map(|file| file.unwrap().path()).collect();
        files.sort();
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while let Some(path) =
                        files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                    {
                        println!(
                            "{} | {}",
                            path.file_name().unwrap().to_string_lossy(),
                            heard_and_seen(path)
                        );
                    }
                });
            }
        });
    }
}
