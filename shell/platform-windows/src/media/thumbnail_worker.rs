//! The small pictures over the timeline: read from the film on a thread of their own, and scaled
//! down there to the size they are shown in.
//!
//! - Nothing is opened until the pointer is on the timeline, and the film is closed again
//!   [`KEEP_OPEN`] after the last picture asked for: a decoder keeps tens of megabytes.
//! - Without the graphics card, so that they never hold up the film itself.
//! - The last one asked for wins, and [`media_core::ThumbnailCache`] keeps a few.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use media_core::{
    ColorDescriptor, ColorRange, ColorSpace, ColorTransfer, DecodeLimits, PixelFormat, ScrubBucket,
    ScrubThumbnailRequest, SeekGeneration, THUMBNAIL_MAX_HEIGHT, THUMBNAIL_MAX_WIDTH,
    ThumbnailCache, ThumbnailImage,
};

use super::backend::ffmpeg::demuxer::Demuxer;
use super::backend::ffmpeg::ffi::{AVRational, FfmpegApi};
use super::backend::ffmpeg::session::WakeCallback;
use super::backend::ffmpeg::video_decoder::{DecodedVideoFrame, VideoDecoder, VideoStreamConfig};
use super::backend::ffmpeg::wrappers::AvPacket;
use super::backend::mf::{MfThumbnailReader, PREVIEW_LOOKS_FOR};
use super::video_pipeline::VideoFrameSurface;

/// Cap on compressed packets read for one preview, so that broken files never stall.
const MAX_PACKETS_PER_THUMBNAIL: usize = 4_096;

/// How long the film stays open once no more previews are asked for.
const KEEP_OPEN: Duration = Duration::from_secs(2);

/// How far from the pointer a picture may be to stand in for the one that is on its way.
pub(crate) const STAND_IN_US: i64 = 15_000_000;

struct WorkerShared {
    shutdown: AtomicBool,
    pending_request: Mutex<Option<ScrubThumbnailRequest>>,
    wake_cv: Condvar,
    cache: Mutex<ThumbnailCache>,
    /// What the pictures measure, exactly as they are shown.
    size: Mutex<(u32, u32)>,
    waker: Option<WakeCallback>,
}

/// Asynchronous scrub-preview thumbnail decoder backed by a bounded LRU [`ThumbnailCache`].
pub struct ThumbnailWorker {
    shared: Arc<WorkerShared>,
    thread: Option<JoinHandle<()>>,
}

impl Default for ThumbnailWorker {
    fn default() -> Self {
        Self::new(None)
    }
}

impl ThumbnailWorker {
    /// Creates an idle thumbnail worker with zero threads and an empty cache.
    pub fn new(waker: Option<WakeCallback>) -> Self {
        Self {
            shared: Arc::new(WorkerShared {
                shutdown: AtomicBool::new(false),
                pending_request: Mutex::new(None),
                wake_cv: Condvar::new(),
                cache: Mutex::new(ThumbnailCache::default()),
                size: Mutex::new((THUMBNAIL_MAX_WIDTH, THUMBNAIL_MAX_HEIGHT)),
                waker,
            }),
            thread: None,
        }
    }

    /// Starts the lazy background thumbnail worker for `source`.
    ///
    /// The worker stays asleep on a `Condvar` (0% CPU, file not yet opened) until [`Self::request`]
    /// is invoked by a timeline hover.
    pub fn open(&mut self, source: &Path, limits: DecodeLimits) {
        self.close();
        self.shared.shutdown.store(false, Ordering::Release);
        {
            let mut cache = self
                .shared
                .cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            cache.clear();
        }
        {
            let mut pending = self
                .shared
                .pending_request
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *pending = None;
        }

        let path = source.to_path_buf();
        let sw_limits = DecodeLimits {
            allow_hardware_decode: false,
            ..limits
        };
        let shared = Arc::clone(&self.shared);

        if let Ok(handle) = thread::Builder::new()
            .name("mako-media-thumb".into())
            .spawn(move || worker_main(&path, &sw_limits, &shared))
        {
            self.thread = Some(handle);
        }
    }

    /// Has the pictures made in exactly `size` from now on; those of another size are let go of.
    pub fn set_size(&self, size: (u32, u32)) {
        let mut now = self
            .shared
            .size
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *now != size {
            *now = size;
            let mut cache = self
                .shared
                .cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            cache.clear();
        }
    }

    /// Stops and joins the background worker and frees all cached thumbnails (0 bytes idle).
    pub fn close(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        {
            let mut pending = self
                .shared
                .pending_request
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *pending = None;
        }
        self.shared.wake_cv.notify_all();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.shared
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Submits a latest-wins thumbnail decode request; skips waking the worker if already cached.
    pub fn request(&self, req: ScrubThumbnailRequest) {
        if self.thread.is_none() {
            return;
        }
        {
            let cache = self
                .shared
                .cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if cache.contains(req.bucket) {
                return;
            }
        }
        {
            let mut pending = self
                .shared
                .pending_request
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *pending = Some(req);
        }
        self.shared.wake_cv.notify_one();
    }

    /// Cancels any pending unstarted thumbnail decode request (e.g. when pointer leaves timeline).
    pub fn cancel_pending(&self) {
        let mut pending = self
            .shared
            .pending_request
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *pending = None;
    }

    /// Reads an exact cached thumbnail for `bucket`, promoting it in LRU order.
    pub fn get_exact(&self, bucket: ScrubBucket) -> Option<ThumbnailImage> {
        self.shared
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_exact(bucket)
            .cloned()
    }

    /// Reads the nearest cached thumbnail within `max_distance_us` as an immediate fallback.
    pub fn get_nearest(&self, pts_us: i64, max_distance_us: i64) -> Option<ThumbnailImage> {
        self.shared
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_nearest(pts_us, max_distance_us)
            .cloned()
    }

    /// Runs a read-only inspection against the shared [`ThumbnailCache`].
    pub fn with_cache<R>(&self, f: impl FnOnce(&ThumbnailCache) -> R) -> R {
        let cache = self
            .shared
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        f(&cache)
    }

    pub const fn is_open(&self) -> bool {
        self.thread.is_some()
    }
}

impl Drop for ThumbnailWorker {
    fn drop(&mut self) {
        self.close();
    }
}

struct LazyThumbDecoder {
    api: Arc<FfmpegApi>,
    demuxer: Demuxer,
    video_stream_index: usize,
    decoder: VideoDecoder,
    packet: AvPacket,
}

impl LazyThumbDecoder {
    fn open(path: &Path, limits: &DecodeLimits) -> Option<Self> {
        if !limits.allow_network && !path.exists() {
            return None;
        }
        let api = FfmpegApi::load().ok()?;
        let demuxer = Demuxer::open(Arc::clone(&api), path, limits).ok()?;
        let v_track = demuxer
            .tracks()
            .video
            .iter()
            .find(|t| t.is_default)
            .or_else(|| demuxer.tracks().video.first())?;
        let v_idx = v_track.id.0 as usize;
        let params = demuxer.stream_params(&api, v_idx)?;
        let time_base = demuxer.stream_time_base(v_idx).unwrap_or(AVRational {
            num: 1,
            den: 90_000,
        });
        let cfg = VideoStreamConfig {
            params,
            time_base,
            width: v_track.width,
            height: v_track.height,
            color: v_track.color,
            limits: *limits,
        };
        let decoder = VideoDecoder::open(Arc::clone(&api), cfg, None).ok()?;
        let packet = AvPacket::new(Arc::clone(&api)).ok()?;
        Some(Self {
            api,
            demuxer,
            video_stream_index: v_idx,
            decoder,
            packet,
        })
    }

    /// The picture at `target_pts_us`, or the nearest before it that is found in time.
    fn decode_at(
        &mut self,
        target_pts_us: i64,
        generation: SeekGeneration,
        size: (u32, u32),
        should_cancel: impl Fn() -> bool,
    ) -> Option<ThumbnailImage> {
        self.demuxer.seek_us(target_pts_us.max(0)).ok()?;
        self.decoder.flush();
        let _ = &self.api;

        let began = Instant::now();
        let mut decoded: Vec<DecodedVideoFrame> = Vec::with_capacity(2);
        let mut nearest: Option<DecodedVideoFrame> = None;
        for _ in 0..MAX_PACKETS_PER_THUMBNAIL {
            if should_cancel() {
                return None;
            }
            let more = self.demuxer.read_packet(&mut self.packet).ok()?;
            if more && self.packet.stream_index() != self.video_stream_index as i32 {
                continue;
            }
            // Without a packet, at the end of the film, the decoder gives what it still holds.
            let packet = more.then_some(&self.packet);
            self.decoder
                .decode_packet(packet, generation, &mut decoded)
                .ok()?;
            for frame in decoded.drain(..) {
                if nearest
                    .as_ref()
                    .is_none_or(|had| had.meta.pts_us < target_pts_us)
                {
                    nearest = Some(frame);
                }
            }
            let reached = nearest
                .as_ref()
                .is_some_and(|had| had.meta.pts_us >= target_pts_us);
            if reached || !more || (nearest.is_some() && began.elapsed() >= PREVIEW_LOOKS_FOR) {
                break;
            }
        }
        let frame = nearest?;
        let surface = frame.as_surface()?;
        downscale_surface_to_thumbnail(&surface, frame.meta.color, frame.meta.pts_us, size)
    }
}

enum ThumbDecoder {
    Ffmpeg(Box<LazyThumbDecoder>),
    Mf(MfThumbnailReader),
}

impl WorkerShared {
    fn cache(&self) -> std::sync::MutexGuard<'_, ThumbnailCache> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn size(&self) -> (u32, u32) {
        *self.size.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `pictures`, made in `size`, and has the window show them; unless it went to a display
    /// of another scale meanwhile, where they would be blurred.
    fn keep(
        &self,
        size: (u32, u32),
        pictures: impl IntoIterator<Item = (ScrubBucket, ThumbnailImage)>,
    ) {
        // Held on to, so that `ThumbnailWorker::set_size` comes before or after, never between.
        let now = self.size.lock().unwrap_or_else(PoisonError::into_inner);
        if *now == size {
            let mut cache = self.cache();
            for (of, picture) in pictures {
                cache.insert(of, picture);
            }
        }
        drop(now);
        if let Some(waker) = &self.waker {
            waker();
        }
    }

    /// Waits for the next picture to be asked for, `at_most` so long if that is given.
    fn next_request(&self, at_most: Option<Duration>) -> Asked {
        let until = at_most.map(|at_most| Instant::now() + at_most);
        let mut pending = self
            .pending_request
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            if self.shutdown.load(Ordering::Acquire) {
                return Asked::Close;
            }
            if let Some(asked) = pending.take() {
                return Asked::For(asked);
            }
            pending = match until.map(|until| until.saturating_duration_since(Instant::now())) {
                None => self
                    .wake_cv
                    .wait(pending)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(Duration::ZERO) => return Asked::Nothing,
                Some(left) => {
                    self.wake_cv
                        .wait_timeout(pending, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
    }

    /// Whether another picture than that of `bucket` is wanted meanwhile. The same one again, by a
    /// pointer that left the timeline and came back, is what is already being looked for.
    fn cancelled(&self, bucket: ScrubBucket) -> bool {
        self.shutdown.load(Ordering::Acquire)
            || self
                .pending_request
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some_and(|asked| asked.bucket != bucket)
    }
}

enum Asked {
    For(ScrubThumbnailRequest),
    Nothing,
    Close,
}

fn worker_main(path: &Path, limits: &DecodeLimits, shared: &WorkerShared) {
    let mut decoder: Option<ThumbDecoder> = None;
    loop {
        let asked = match shared.next_request(decoder.is_some().then_some(KEEP_OPEN)) {
            Asked::For(asked) => asked,
            Asked::Nothing => {
                decoder = None;
                crate::dpi::settle_memory();
                continue;
            }
            Asked::Close => return,
        };
        if shared.cache().contains(asked.bucket) {
            continue;
        }
        if decoder.is_none() {
            decoder = if let Some(ffmpeg) = LazyThumbDecoder::open(path, limits) {
                Some(ThumbDecoder::Ffmpeg(Box::new(ffmpeg)))
            } else if FfmpegApi::load().is_err() {
                MfThumbnailReader::open(path).map(ThumbDecoder::Mf)
            } else {
                None
            };
        }
        let size = shared.size();
        let (bucket, target_us) = (asked.bucket, asked.target_pts_us);
        // Those passed on the way are shown together with the one asked for: one by one they would
        // run by like a film.
        let mut passed: Vec<(ScrubBucket, ThumbnailImage)> = Vec::new();
        let found = match decoder.as_mut() {
            // Audio only, or not to be read: there is never going to be a picture.
            None => return,
            Some(ThumbDecoder::Ffmpeg(ffmpeg)) => {
                ffmpeg.decode_at(target_us, asked.generation, size, || {
                    shared.cancelled(bucket)
                })
            }
            Some(ThumbDecoder::Mf(mf)) => {
                let last_passed = std::cell::Cell::new(None);
                mf.read_to(
                    target_us,
                    size,
                    || shared.cancelled(bucket),
                    |pts_us| {
                        let of = bucket.at(pts_us);
                        last_passed.replace(Some(of)) != Some(of) && !shared.cache().contains(of)
                    },
                    |picture| {
                        let of = bucket.at(picture.pts_us);
                        let alone = passed.is_empty()
                            && of != bucket
                            && shared.cache().get_nearest(target_us, STAND_IN_US).is_none();
                        if alone {
                            shared.keep(size, [(of, picture)]);
                        } else {
                            passed.push((of, picture));
                        }
                    },
                )
            }
        };
        let found = found.map(|picture| (bucket, picture));
        shared.keep(size, passed.into_iter().chain(found));
    }
}

/// How many of the film's dots, along each side, one dot of a preview is made of at most. More are
/// passed over evenly: a preview costs the same whatever the film measures.
const MOST_DOTS_AVERAGED: usize = 6;

/// The dots of a side `from` long that dot `to_at` of a side `to` long is made of.
fn dots_averaged(from: usize, to: usize, to_at: usize) -> impl Iterator<Item = usize> + Clone {
    let each = (from as f32 / to as f32).max(1.0);
    let count = (each.round() as usize).clamp(1, MOST_DOTS_AVERAGED);
    let start = to_at as f32 * (from as f32 / to as f32);
    (0..count).map(move |i| {
        let at = start + (i as f32 + 0.5) * each / count as f32;
        (at as usize).min(from - 1)
    })
}

/// Converts a software [`VideoFrameSurface`] into a premultiplied BGRA8 [`ThumbnailImage`] of
/// exactly `size`, without requiring `libswscale`. Each dot is the mean of those it stands for, so
/// that thin lines and letters stay whole.
pub(crate) fn downscale_surface_to_thumbnail(
    surface: &VideoFrameSurface<'_>,
    color: ColorDescriptor,
    pts_us: i64,
    size: (u32, u32),
) -> Option<ThumbnailImage> {
    let VideoFrameSurface::SoftwarePlanes {
        plane0,
        stride0,
        plane1,
        stride1,
        plane2,
        stride2,
        width,
        height,
        format,
    } = *surface
    else {
        return None;
    };

    let (out_w, out_h) = size;
    if out_w == 0 || out_h == 0 || width == 0 || height == 0 {
        return None;
    }

    let resolved = color.resolved_for_dimensions(width, height);
    let is_full = resolved.range == ColorRange::Full;
    let is_hdr = matches!(
        resolved.transfer,
        ColorTransfer::Smpte2084Pq | ColorTransfer::AribStdB67Hlg
    );
    let (kr, kb) = match resolved.space {
        ColorSpace::Bt601 => (0.299_f32, 0.114_f32),
        ColorSpace::Bt2020Ncl => (0.2627_f32, 0.0593_f32),
        _ => (0.2126_f32, 0.0722_f32), // BT.709 default
    };
    let kg = 1.0 - kr - kb;

    let mut out = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
    let sw = width as usize;
    let sh = height as usize;
    let s0 = stride0 as usize;
    let s1 = stride1 as usize;
    let s2 = stride2 as usize;

    let columns: Vec<Vec<usize>> = (0..out_w as usize)
        .map(|dx| dots_averaged(sw, out_w as usize, dx).collect())
        .collect();
    for dy in 0..(out_h as usize) {
        let dst_row = dy * (out_w as usize) * 4;
        let rows = dots_averaged(sh, out_h as usize, dy);
        for (dx, column) in columns.iter().enumerate() {
            let mut sum = (0.0_f32, 0.0_f32, 0.0_f32);
            for sy in rows.clone() {
                for &sx in column {
                    let one = if format == PixelFormat::Bgra8 {
                        let i = sy * s0 + sx * 4;
                        let of = |i: usize| f32::from(plane0.get(i).copied().unwrap_or(0));
                        (of(i + 2), of(i + 1), of(i))
                    } else {
                        sample_yuv_normalized(format, plane0, s0, plane1, s1, plane2, s2, sx, sy)
                    };
                    sum = (sum.0 + one.0, sum.1 + one.1, sum.2 + one.2);
                }
            }
            let count = (rows.clone().count() * column.len()) as f32;
            let mean = (sum.0 / count, sum.1 / count, sum.2 / count);
            let (r_u8, g_u8, b_u8) = if format == PixelFormat::Bgra8 {
                (
                    mean.0.round() as u8,
                    mean.1.round() as u8,
                    mean.2.round() as u8,
                )
            } else {
                yuv_to_rgb8(mean.0, mean.1, mean.2, is_full, kr, kg, kb, is_hdr)
            };

            let di = dst_row + dx * 4;
            out[di] = b_u8;
            out[di + 1] = g_u8;
            out[di + 2] = r_u8;
            out[di + 3] = 255;
        }
    }

    ThumbnailImage::new(out_w, out_h, pts_us, out)
}

#[allow(clippy::too_many_arguments)]
fn sample_yuv_normalized(
    format: PixelFormat,
    p0: &[u8],
    s0: usize,
    p1: Option<&[u8]>,
    s1: usize,
    p2: Option<&[u8]>,
    s2: usize,
    sx: usize,
    sy: usize,
) -> (f32, f32, f32) {
    match format {
        PixelFormat::Nv12 => {
            let y = f32::from(*p0.get(sy * s0 + sx).unwrap_or(&16)) / 255.0;
            let uv_idx = (sy / 2) * s1 + (sx & !1);
            let cb = p1
                .and_then(|b| b.get(uv_idx))
                .map_or(0.5, |&v| f32::from(v) / 255.0);
            let cr = p1
                .and_then(|b| b.get(uv_idx + 1))
                .map_or(0.5, |&v| f32::from(v) / 255.0);
            (y, cb, cr)
        }
        PixelFormat::P010 => {
            let y = read_u16_le(p0, sy * s0 + sx * 2).unwrap_or(4_096) as f32 / 65_535.0;
            let uv_idx = (sy / 2) * s1 + (sx & !1) * 2;
            let cb = p1
                .and_then(|b| read_u16_le(b, uv_idx))
                .map_or(0.5, |v| v as f32 / 65_535.0);
            let cr = p1
                .and_then(|b| read_u16_le(b, uv_idx + 2))
                .map_or(0.5, |v| v as f32 / 65_535.0);
            (y, cb, cr)
        }
        PixelFormat::Yuv420p => {
            let y = f32::from(*p0.get(sy * s0 + sx).unwrap_or(&16)) / 255.0;
            let cx = sx / 2;
            let cy = sy / 2;
            let cb = p1
                .and_then(|b| b.get(cy * s1 + cx))
                .map_or(0.5, |&v| f32::from(v) / 255.0);
            let cr = p2
                .and_then(|b| b.get(cy * s2 + cx))
                .map_or(0.5, |&v| f32::from(v) / 255.0);
            (y, cb, cr)
        }
        PixelFormat::Yuv420p10 => {
            let y = (read_u16_le(p0, sy * s0 + sx * 2).unwrap_or(64) & 0x03FF) as f32 / 1_023.0;
            let cx = sx / 2;
            let cy = sy / 2;
            let cb = p1
                .and_then(|b| read_u16_le(b, cy * s1 + cx * 2))
                .map_or(0.5, |v| (v & 0x03FF) as f32 / 1_023.0);
            let cr = p2
                .and_then(|b| read_u16_le(b, cy * s2 + cx * 2))
                .map_or(0.5, |v| (v & 0x03FF) as f32 / 1_023.0);
            (y, cb, cr)
        }
        PixelFormat::Yuv422p => {
            let y = f32::from(*p0.get(sy * s0 + sx).unwrap_or(&16)) / 255.0;
            let cx = sx / 2;
            let cb = p1
                .and_then(|b| b.get(sy * s1 + cx))
                .map_or(0.5, |&v| f32::from(v) / 255.0);
            let cr = p2
                .and_then(|b| b.get(sy * s2 + cx))
                .map_or(0.5, |&v| f32::from(v) / 255.0);
            (y, cb, cr)
        }
        PixelFormat::Yuv444p => {
            let y = f32::from(*p0.get(sy * s0 + sx).unwrap_or(&16)) / 255.0;
            let cb = p1
                .and_then(|b| b.get(sy * s1 + sx))
                .map_or(0.5, |&v| f32::from(v) / 255.0);
            let cr = p2
                .and_then(|b| b.get(sy * s2 + sx))
                .map_or(0.5, |&v| f32::from(v) / 255.0);
            (y, cb, cr)
        }
        PixelFormat::Bgra8 => (0.0, 0.5, 0.5),
    }
}

#[inline]
fn read_u16_le(buf: &[u8], offset: usize) -> Option<u16> {
    let lo = *buf.get(offset)?;
    let hi = *buf.get(offset + 1)?;
    Some(u16::from_le_bytes([lo, hi]))
}

#[allow(clippy::too_many_arguments)]
fn yuv_to_rgb8(
    y_norm: f32,
    cb_norm: f32,
    cr_norm: f32,
    is_full: bool,
    kr: f32,
    kg: f32,
    kb: f32,
    is_hdr: bool,
) -> (u8, u8, u8) {
    let (y, cb, cr) = if is_full {
        (y_norm, cb_norm - 0.5, cr_norm - 0.5)
    } else {
        (
            ((y_norm - (16.0 / 255.0)) * (255.0 / 219.0)).clamp(0.0, 1.0),
            (cb_norm - (128.0 / 255.0)) * (255.0 / 224.0),
            (cr_norm - (128.0 / 255.0)) * (255.0 / 224.0),
        )
    };

    let mut r = (y + 2.0 * (1.0 - kr) * cr).clamp(0.0, 1.0);
    let mut g =
        (y - (2.0 * kb * (1.0 - kb) / kg) * cb - (2.0 * kr * (1.0 - kr) / kg) * cr).clamp(0.0, 1.0);
    let mut b = (y + 2.0 * (1.0 - kb) * cb).clamp(0.0, 1.0);

    if is_hdr {
        // Gentle SDR curve so PQ/HLG scrub thumbnails look vivid without clipping highlights.
        r = (r * 1.45 / (1.0 + r * 0.45)).clamp(0.0, 1.0);
        g = (g * 1.45 / (1.0 + g * 0.45)).clamp(0.0, 1.0);
        b = (b * 1.45 / (1.0 + b * 0.45)).clamp(0.0, 1.0);
    }

    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_yuv420p_and_nv12_produce_accurate_bgra_thumbnails() {
        // 16x16 pure limited-range white YUV420P (Y=235, U=128, V=128).
        let y_plane = vec![235u8; 16 * 16];
        let u_plane = vec![128u8; 8 * 8];
        let v_plane = vec![128u8; 8 * 8];
        let surface = VideoFrameSurface::SoftwarePlanes {
            plane0: &y_plane,
            stride0: 16,
            plane1: Some(&u_plane),
            stride1: 8,
            plane2: Some(&v_plane),
            stride2: 8,
            width: 16,
            height: 16,
            format: PixelFormat::Yuv420p,
        };
        let thumb = downscale_surface_to_thumbnail(
            &surface,
            ColorDescriptor::sdr_bt709(),
            12_000_000,
            (8, 8),
        )
        .expect("thumbnail");
        assert_eq!((thumb.width, thumb.height), (8, 8));
        assert_eq!(thumb.pts_us, 12_000_000);
        // Every pixel should be opaque white (~255, 255, 255, 255).
        for px in thumb.pixels_bgra.as_chunks::<4>().0 {
            assert!(px[0] >= 253 && px[1] >= 253 && px[2] >= 253 && px[3] == 255);
        }

        // 16x16 limited-range black NV12 (Y=16, UV=128).
        let y_blk = vec![16u8; 16 * 16];
        let uv_blk = vec![128u8; 16 * 8];
        let nv12 = VideoFrameSurface::SoftwarePlanes {
            plane0: &y_blk,
            stride0: 16,
            plane1: Some(&uv_blk),
            stride1: 16,
            plane2: None,
            stride2: 0,
            width: 16,
            height: 16,
            format: PixelFormat::Nv12,
        };
        let dark =
            downscale_surface_to_thumbnail(&nv12, ColorDescriptor::sdr_bt709(), 0, (8, 8)).unwrap();
        for px in dark.pixels_bgra.as_chunks::<4>().0 {
            assert!(px[0] <= 2 && px[1] <= 2 && px[2] <= 2 && px[3] == 255);
        }
    }

    #[test]
    fn a_dot_is_the_mean_of_those_it_stands_for() {
        // Lines one dot wide, black and white in turn: picked one by one, all of one kind would go.
        let (w, h) = (48usize, 48usize);
        let bright: Vec<u8> = (0..w * h)
            .map(|i| if i % w % 2 == 0 { 16 } else { 235 })
            .collect();
        let colour = vec![128u8; w * h / 2];
        let film = VideoFrameSurface::SoftwarePlanes {
            plane0: &bright,
            stride0: w as u32,
            plane1: Some(&colour),
            stride1: w as u32,
            plane2: None,
            stride2: 0,
            width: w as u32,
            height: h as u32,
            format: PixelFormat::Nv12,
        };
        let small =
            downscale_surface_to_thumbnail(&film, ColorDescriptor::sdr_bt709(), 0, (12, 12))
                .unwrap();
        assert_eq!((small.width, small.height), (12, 12));
        for px in small.pixels_bgra.as_chunks::<4>().0 {
            assert!((120..=135).contains(&px[1]), "{px:?}");
        }
        // Every dot of a larger side is looked at, from its first to its last.
        assert!(dots_averaged(12, 4, 0).eq([0, 1, 2]));
        assert!(dots_averaged(12, 4, 3).eq([9, 10, 11]));
        assert!(dots_averaged(3_840, 208, 207).all(|at| (3_821..3_840).contains(&at)));
        assert!(dots_averaged(4, 8, 7).eq([3]));
    }

    #[test]
    fn pictures_of_another_size_are_not_kept() {
        let worker = ThumbnailWorker::new(None);
        worker.set_size((4, 2));
        let bucket = ScrubBucket::from_pts(3_000_000, 60_000_000);
        let picture = || ThumbnailImage::new(4, 2, 3_000_000, vec![0; 32]).unwrap();
        worker.shared.keep((4, 2), [(bucket, picture())]);
        assert!(worker.get_exact(bucket).is_some());
        // The window went to a display of twice the scale while one more was being made.
        worker.set_size((8, 4));
        worker.shared.keep((4, 2), [(bucket, picture())]);
        assert!(worker.get_exact(bucket).is_none());
    }

    #[test]
    fn nobody_asking_is_told_from_the_same_picture_asked_for_again() {
        let worker = ThumbnailWorker::new(None);
        let asked = |pts_us| ScrubThumbnailRequest {
            bucket: ScrubBucket::from_pts(pts_us, 60_000_000),
            target_pts_us: pts_us,
            generation: SeekGeneration::new(1),
        };
        let ask = |pts_us| {
            *worker.shared.pending_request.lock().unwrap() = Some(asked(pts_us));
        };
        assert!(matches!(
            worker.shared.next_request(Some(Duration::ZERO)),
            Asked::Nothing
        ));
        ask(3_000_000);
        assert!(!worker.shared.cancelled(asked(3_400_000).bucket));
        assert!(worker.shared.cancelled(asked(9_000_000).bucket));
        assert!(matches!(worker.shared.next_request(None), Asked::For(_)));
        worker.shared.shutdown.store(true, Ordering::Release);
        assert!(matches!(worker.shared.next_request(None), Asked::Close));
    }

    #[test]
    fn thumbnail_worker_starts_idle_and_shuts_down_cleanly_on_missing_file() {
        let mut worker = ThumbnailWorker::new(None);
        assert!(!worker.is_open());

        let missing = std::env::temp_dir().join("mako_thumb_missing_fixture_999.mkv");
        worker.open(&missing, DecodeLimits::default());
        assert!(worker.is_open());

        let bucket = ScrubBucket::from_pts(10_000_000, 120_000_000);
        worker.request(ScrubThumbnailRequest {
            bucket,
            target_pts_us: 10_000_000,
            generation: SeekGeneration::new(1),
        });
        worker.cancel_pending();
        assert!(worker.get_exact(bucket).is_none());
        assert!(worker.get_nearest(10_000_000, 5_000_000).is_none());

        worker.close();
        assert!(!worker.is_open());
        assert_eq!(worker.with_cache(ThumbnailCache::len), 0);
    }

    #[test]
    fn thumbnail_worker_stops_retrying_audio_only_files_cleanly() {
        let dir = std::env::temp_dir().join(format!("mako-thumb-audio-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let wav_path = dir.join("silent.wav");
        let data_bytes = 9_600u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        wav.resize(44 + data_bytes as usize, 0);
        std::fs::write(&wav_path, &wav).expect("write temp audio wav");

        let mut worker = ThumbnailWorker::new(None);
        worker.open(&wav_path, DecodeLimits::default());
        for pts in [1_000_000, 5_000_000] {
            worker.request(ScrubThumbnailRequest {
                bucket: ScrubBucket::from_pts(pts, 60_000_000),
                target_pts_us: pts,
                generation: SeekGeneration::new(1),
            });
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(worker.with_cache(ThumbnailCache::len), 0);
        worker.close();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
