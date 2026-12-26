//! Hands Media Foundation a film or a sound in the wrapping `media_core::wraps` makes for it, and
//! a song of notes as the sound `media_core::music` makes of it.
//!
//! Only reads: nothing is written to the disk, nor to the file it comes from.

use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use media_core::music::Song;
use media_core::wraps::{Rewrapped, Wrapping, rewrap};
use windows::Win32::Foundation::{E_NOTIMPL, E_POINTER, S_FALSE, S_OK, STG_E_ACCESSDENIED};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFByteStream, MF_BYTESTREAM_CONTENT_TYPE, MFCreateMFByteStreamOnStream,
};
use windows::Win32::System::Com::{
    ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STGTY_STREAM,
    STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::core::{HRESULT, HSTRING, Interface, Ref, Result, implement};

/// The instruments that come with Windows, only read, where they are.
const INSTRUMENTS: &str = "drivers\\gm.dls";
/// Files of notes are small, and one larger than this is none.
const LONGEST_SONG: u64 = 32 << 20;

/// What the new file is made of.
enum Made {
    Wrapped(Rewrapped, File),
    Song(Box<Song>),
}

impl Made {
    fn size(&self) -> u64 {
        match self {
            Self::Wrapped(new, _) => new.size(),
            Self::Song(song) => song.size(),
        }
    }
}

/// The new file, and where the next read begins.
struct Reading {
    new: Made,
    at: u64,
}

#[implement(IStream)]
struct WrappedStream {
    reading: Mutex<Reading>,
}

impl ISequentialStream_Impl for WrappedStream_Impl {
    fn Read(&self, to: *mut c_void, len: u32, done: *mut u32) -> HRESULT {
        if to.is_null() {
            return E_POINTER;
        }
        // SAFETY: Whoever calls gives room for `len` bytes at `to`.
        let out = unsafe { std::slice::from_raw_parts_mut(to.cast::<u8>(), len as usize) };
        let mut reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let Reading { new, at } = &mut *reading;
        let count = match new {
            Made::Wrapped(new, old) => match new.read_at(*at, out, old) {
                Ok(count) => count,
                Err(e) => return windows::core::Error::from(e).code(),
            },
            Made::Song(song) => song.read_at(*at, out),
        };
        *at += count as u64;
        if !done.is_null() {
            // SAFETY: A place for the count, or null.
            unsafe { *done = count as u32 };
        }
        if count == out.len() { S_OK } else { S_FALSE }
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for WrappedStream_Impl {
    fn Seek(&self, by: i64, from: STREAM_SEEK, now: *mut u64) -> Result<()> {
        let mut reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let start = match from {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => reading.at,
            STREAM_SEEK_END => reading.new.size(),
            _ => return Err(E_NOTIMPL.into()),
        };
        reading.at = start.saturating_add_signed(by);
        if !now.is_null() {
            // SAFETY: A place for where it is now, or null.
            unsafe { *now = reading.at };
        }
        Ok(())
    }

    fn Stat(&self, out: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        if out.is_null() {
            return Err(E_POINTER.into());
        }
        let reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        let size = reading.new.size();
        // SAFETY: Whoever calls gives room for one of these.
        unsafe {
            *out = STATSTG {
                r#type: STGTY_STREAM.0 as u32,
                cbSize: size,
                ..Default::default()
            };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }

    fn Revert(&self) -> Result<()> {
        Ok(())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}

/// The song in `file`, when notes are all it has.
fn song(file: &mut File) -> Option<Song> {
    let mut bytes = vec![0; 12];
    file.read_exact(&mut bytes).ok()?;
    let is_song = bytes.starts_with(b"MThd") || (&bytes[..4], &bytes[8..]) == (b"RIFF", b"RMID");
    if !is_song || file.metadata().ok()?.len() > LONGEST_SONG {
        return None;
    }
    file.read_to_end(&mut bytes).ok()?;
    let windows = std::env::var_os("SystemRoot")?;
    let bank = Path::new(&windows).join("System32").join(INSTRUMENTS);
    Song::new(&bytes, std::fs::read(bank).ok()?)
}

/// `path` in a wrapping the system knows, when it needs one.
pub(crate) fn open(path: &Path) -> Option<IMFByteStream> {
    let mut old = File::open(path).ok()?;
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let (new, kind) = if let Some(song) = song(&mut old) {
        (Made::Song(Box::new(song)), Wrapping::Wav)
    } else {
        let new = rewrap(&mut old, &extension)?;
        let kind = new.wrapping;
        (Made::Wrapped(new, old), kind)
    };
    let kind = HSTRING::from(kind.mime());
    let stream: IStream = WrappedStream {
        reading: Mutex::new(Reading { new, at: 0 }),
    }
    .into();
    // SAFETY: The stream is counted, and lives for as long as what reads it.
    unsafe {
        let bytes = MFCreateMFByteStreamOnStream(&stream).ok()?;
        let attributes: IMFAttributes = bytes.cast().ok()?;
        attributes
            .SetString(&MF_BYTESTREAM_CONTENT_TYPE, &kind)
            .ok()?;
        Some(bytes)
    }
}
