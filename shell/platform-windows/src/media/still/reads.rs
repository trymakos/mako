//! Pictures, pages and drawings as Windows reads them: WIC for the pictures it knows, its PDF
//! reader for pages, Direct2D for SVG and GDI for the metafiles of old documents.

use std::path::Path;

use media_core::look::Part;
use media_core::pictures::{Drawing, Picture};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Foundation::{Rect, Size};
use windows::Storage::Streams::{IRandomAccessStream, InMemoryRandomAccessStream};
use windows::UI::Color;
use windows::Win32::Foundation::{GENERIC_READ, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1CreateFactory, ID2D1DeviceContext5, ID2D1Factory,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteEnhMetaFile, DeleteObject, ENHMETAHEADER, GdiFlush, GetEnhMetaFileHeader,
    GetEnhMetaFileW, HENHMETAFILE, PlayEnhMetaFile, SelectObject,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICBmpEncoder, CLSID_WICImagingFactory, GUID_ContainerFormatIco,
    GUID_ContainerFormatTiff, GUID_ContainerFormatWebp, GUID_WICPixelFormat32bppPBGRA,
    IWICBitmapDecoder, IWICBitmapFrameDecode, IWICBitmapSource, IWICImagingFactory,
    WICBitmapCacheOnDemand, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToUInt32};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    IStream,
};
use windows::Win32::System::DataExchange::{METAFILEPICT, SetWinMetaFileBits};
use windows::Win32::System::WinRT::{
    CreateRandomAccessStreamOnFile, CreateStreamOverRandomAccessStream,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Interface, PCWSTR, w};
use windows_numerics::Matrix3x2;

use crate::tracker::to_wide_null;

/// COM on this thread, for as long as this lives.
pub(super) struct Com(bool);

impl Com {
    pub(super) fn on_this_thread() -> Self {
        // SAFETY: Undone in `Drop`, on the same thread.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches the `CoInitializeEx` of `on_this_thread`.
            unsafe { CoUninitialize() };
        }
    }
}

/// Where a picture is read from.
#[derive(Clone, Copy)]
pub(super) enum From<'a> {
    File(&'a Path),
    Bytes(&'a [u8]),
}

/// What a file of pictures holds.
pub(super) struct Holds {
    pub frames: u32,
    pub kind: Of,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Of {
    /// Sheets of paper.
    Pages,
    /// One picture that moves.
    Moves,
    /// The same picture in some sizes.
    Sizes,
    One,
}

/// How large a picture is, upright, and how the camera was held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Natural {
    pub size: (u32, u32),
    pub held: u16,
}

pub(super) struct Wic(IWICImagingFactory);

impl Wic {
    pub(super) fn new() -> Option<Self> {
        // SAFETY: COM is there for as long as this thread reads.
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
            .ok()
            .map(Self)
    }

    /// Runs `read` with the file open. The decoder does not outlive the bytes it reads from.
    fn with<R>(
        &self,
        from: From<'_>,
        read: impl FnOnce(&IWICBitmapDecoder) -> Option<R>,
    ) -> Option<R> {
        // SAFETY: Counted interfaces. The bytes are there until this returns, which is after the
        // decoder and all it gave are gone.
        let decoder = unsafe {
            match from {
                From::File(path) => {
                    let wide = to_wide_null(&path.to_string_lossy());
                    self.0
                        .CreateDecoderFromFilename(
                            PCWSTR(wide.as_ptr()),
                            None,
                            GENERIC_READ,
                            WICDecodeMetadataCacheOnDemand,
                        )
                        .ok()?
                }
                From::Bytes(bytes) => {
                    let stream = self.0.CreateStream().ok()?;
                    stream.InitializeFromMemory(bytes).ok()?;
                    self.0
                        .CreateDecoderFromStream(
                            &stream,
                            std::ptr::null(),
                            WICDecodeMetadataCacheOnDemand,
                        )
                        .ok()?
                }
            }
        };
        read(&decoder)
    }

    pub(super) fn holds(&self, from: From<'_>) -> Option<Holds> {
        self.with(from, |decoder| {
            // SAFETY: Asks an open decoder about itself.
            let (frames, format) = unsafe {
                (
                    decoder.GetFrameCount().ok()?,
                    decoder.GetContainerFormat().ok()?,
                )
            };
            let kind = match format {
                _ if frames < 2 => Of::One,
                f if f == GUID_ContainerFormatTiff => Of::Pages,
                f if f == GUID_ContainerFormatWebp => Of::Moves,
                f if f == GUID_ContainerFormatIco => Of::Sizes,
                _ => Of::One,
            };
            Some(Holds { frames, kind })
        })
    }

    pub(super) fn natural(&self, from: From<'_>, frame: u32) -> Option<Natural> {
        self.with(from, |decoder| {
            // SAFETY: Asks an open decoder.
            let frame = unsafe { decoder.GetFrame(frame) }.ok()?;
            natural_of(&frame)
        })
    }

    /// How long each frame of a picture that moves shows, and how often it goes round.
    pub(super) fn paces(&self, from: From<'_>) -> Option<(Vec<u32>, u32)> {
        self.with(from, |decoder| {
            // SAFETY: Asks an open decoder.
            unsafe {
                let rounds = decoder
                    .GetMetadataQueryReader()
                    .ok()
                    .and_then(|told| number(&told, w!("/ANIM/LoopCount")))
                    .unwrap_or(0);
                let paces = (0..decoder.GetFrameCount().ok()?)
                    .map(|i| {
                        let ms = decoder
                            .GetFrame(i)
                            .and_then(|frame| frame.GetMetadataQueryReader())
                            .ok()
                            .and_then(|told| number(&told, w!("/ANMF/FrameDuration")))
                            .unwrap_or(100);
                        if ms <= 10 { 100 } else { ms }
                    })
                    .collect();
                Some((paces, rounds))
            }
        })
    }

    /// The picture as it is in the file or, with `fit`, made as small as that on its way out.
    pub(super) fn read(
        &self,
        from: From<'_>,
        frame: u32,
        fit: Option<(u32, u32)>,
    ) -> Option<Picture> {
        self.with(from, |decoder| {
            // SAFETY: Counted interfaces of this thread; the dots are written to a buffer of the
            // size that is told with it.
            unsafe {
                let source: IWICBitmapSource = decoder.GetFrame(frame).ok()?.cast().ok()?;
                let source = match fit {
                    None => source,
                    Some((width, height)) => {
                        let scaler = self.0.CreateBitmapScaler().ok()?;
                        scaler
                            .Initialize(&source, width, height, WICBitmapInterpolationModeFant)
                            .ok()?;
                        scaler.cast().ok()?
                    }
                };
                self.dots(&self.plain(&source)?)
            }
        })
    }

    /// `source` with the dots of a [`Picture`].
    unsafe fn plain(&self, source: &IWICBitmapSource) -> Option<IWICBitmapSource> {
        // SAFETY: Counted interfaces of this thread, and a constant format.
        unsafe {
            let plain = self.0.CreateFormatConverter().ok()?;
            plain
                .Initialize(
                    source,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            plain.cast().ok()
        }
    }

    /// The picture as it is in the file, from its top down and at most `most` dots at a time, so
    /// that it is never all in memory. `take` is told where the rows begin, and how many there are
    /// in all.
    pub(super) fn bands(
        &self,
        from: From<'_>,
        frame: u32,
        most: u32,
        mut take: impl FnMut((u32, u32), Picture) -> Option<()>,
    ) -> Option<()> {
        self.with(from, |decoder| {
            let (mut width, mut height) = (0, 0);
            // SAFETY: Counted interfaces of this thread, and two numbers to write to.
            let plain = unsafe {
                let frame: IWICBitmapSource = decoder.GetFrame(frame).ok()?.cast().ok()?;
                let plain = self.plain(&frame)?;
                plain.GetSize(&mut width, &mut height).ok()?;
                plain
            };
            // Whole blocks of a JPEG, which are 16 dots high at most: none is made twice.
            let rows = (most / width.max(1) / 16).max(1) * 16;
            for top in (0..height).step_by(rows as usize) {
                let high = rows.min(height - top);
                let mut band = Picture::new(width, high)?;
                let part = WICRect {
                    X: 0,
                    Y: top as i32,
                    Width: width as i32,
                    Height: high as i32,
                };
                // SAFETY: The bytes of the band's dots, as many as `high` rows of `width * 4` take.
                unsafe {
                    let bytes = std::slice::from_raw_parts_mut(
                        band.pixels.as_mut_ptr().cast::<u8>(),
                        band.pixels.len() * 4,
                    );
                    plain.CopyPixels(&part, width * 4, bytes).ok()?;
                }
                take((top, height), band)?;
            }
            Some(())
        })
    }

    /// Copies out of `source`, whose dots are already those of a [`Picture`].
    unsafe fn dots(&self, source: &IWICBitmapSource) -> Option<Picture> {
        let (mut width, mut height) = (0, 0);
        // SAFETY: Two numbers to write to.
        unsafe { source.GetSize(&mut width, &mut height) }.ok()?;
        let mut picture = Picture::new(width, height)?;
        // SAFETY: The bytes of the dots, all of them and nothing else.
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                picture.pixels.as_mut_ptr().cast::<u8>(),
                picture.pixels.len() * 4,
            )
        };
        // SAFETY: As many bytes as rows of `width * 4` take.
        unsafe { source.CopyPixels(std::ptr::null(), width * 4, bytes) }.ok()?;
        Some(picture)
    }

    /// `part` of a drawing that is `whole` dots large.
    pub(super) fn draw(
        &self,
        draws: &ID2D1Factory,
        drawing: &Drawing,
        whole: (u32, u32),
        part: Part,
    ) -> Option<Picture> {
        let how = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let place = Matrix3x2 {
            m11: whole.0 as f32 / drawing.width,
            m12: 0.0,
            m21: 0.0,
            m22: whole.1 as f32 / drawing.height,
            m31: -(part.x as f32),
            m32: -(part.y as f32),
        };
        // SAFETY: Counted interfaces of this thread, drawing into a picture of its own.
        unsafe {
            let paper = self
                .0
                .CreateBitmap(
                    part.width,
                    part.height,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnDemand,
                )
                .ok()?;
            let target = draws.CreateWicBitmapRenderTarget(&paper, &how).ok()?;
            let pen: ID2D1DeviceContext5 = target.cast().ok()?;
            let text = SHCreateMemStream(Some(drawing.text.as_bytes()))?;
            let size = D2D_SIZE_F {
                width: drawing.width,
                height: drawing.height,
            };
            let shapes = pen.CreateSvgDocument(&text, size).ok()?;
            pen.BeginDraw();
            pen.Clear(None);
            pen.SetTransform(&place);
            pen.DrawSvgDocument(&shapes);
            pen.EndDraw(None, None).ok()?;
            self.dots(&paper.cast().ok()?)
        }
    }

    /// `part` of page `i`, when the page is `whole` dots large.
    pub(super) fn page(
        &self,
        pages: &PdfDocument,
        i: u32,
        whole: (u32, u32),
        part: Part,
    ) -> Option<Picture> {
        let page = pages.GetPage(i).ok()?;
        let Size { Width, Height } = page.Size().ok()?;
        let by = (Width / whole.0 as f32, Height / whole.1 as f32);
        let how = PdfPageRenderOptions::new().ok()?;
        how.SetSourceRect(Rect {
            X: part.x as f32 * by.0,
            Y: part.y as f32 * by.1,
            Width: part.width as f32 * by.0,
            Height: part.height as f32 * by.1,
        })
        .ok()?;
        how.SetDestinationWidth(part.width).ok()?;
        how.SetDestinationHeight(part.height).ok()?;
        how.SetBackgroundColor(Color {
            A: 255,
            R: 255,
            G: 255,
            B: 255,
        })
        .ok()?;
        // Not packed: it is read right back.
        how.SetBitmapEncoderId(CLSID_WICBmpEncoder).ok()?;
        let paper = InMemoryRandomAccessStream::new().ok()?;
        page.RenderWithOptionsToStreamAsync(&paper, &how)
            .and_then(|drawing| drawing.join())
            .ok()?;
        paper.Seek(0).ok()?;
        // SAFETY: Counted interfaces of this thread.
        unsafe {
            let stream: IStream = CreateStreamOverRandomAccessStream(&paper).ok()?;
            let decoder = self
                .0
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .ok()?;
            let plain = self.0.CreateFormatConverter().ok()?;
            plain
                .Initialize(
                    &decoder.GetFrame(0).ok()?,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            self.dots(&plain.cast().ok()?)
        }
    }
}

fn natural_of(frame: &IWICBitmapFrameDecode) -> Option<Natural> {
    let (mut w, mut h) = (0, 0);
    // SAFETY: Two numbers to write to.
    unsafe { frame.GetSize(&mut w, &mut h) }.ok()?;
    // SAFETY: Asks an open frame.
    let held = unsafe { frame.GetMetadataQueryReader() }
        .ok()
        .and_then(|told| number(&told, w!("System.Photo.Orientation")))
        .map_or(1, |held| held as u16);
    let size = if media_core::pictures::lies(held) {
        (h, w)
    } else {
        (w, h)
    };
    (w > 0 && h > 0).then_some(Natural { size, held })
}

fn number(
    told: &windows::Win32::Graphics::Imaging::IWICMetadataQueryReader,
    name: PCWSTR,
) -> Option<u32> {
    let mut value = PROPVARIANT::default();
    // SAFETY: A constant name, and an empty value to write to, which frees itself.
    unsafe {
        told.GetMetadataByName(name, &mut value).ok()?;
        PropVariantToUInt32(&value).ok()
    }
}

/// What draws the drawings of this thread.
pub(super) fn draws() -> Option<ID2D1Factory> {
    // SAFETY: Used on this thread only.
    unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.ok()
}

/// Why pages do not open.
pub(super) enum Shut {
    /// Only somebody who has the password reads it.
    Locked,
    Broken,
}

pub(super) fn pages(path: &Path) -> Result<PdfDocument, Shut> {
    /// `ERROR_WRONG_PASSWORD`, as an error of COM.
    const LOCKED: i32 = 0x8007_052B_u32 as i32;
    /// `FileAccessMode::Read`.
    const READS: u32 = 0;
    let wide = to_wide_null(&path.to_string_lossy());
    // SAFETY: A name that ends, there until the call returns.
    unsafe {
        CreateRandomAccessStreamOnFile::<_, IRandomAccessStream>(PCWSTR(wide.as_ptr()), READS)
    }
    .and_then(|file| PdfDocument::LoadFromStreamAsync(&file))
    .and_then(|opening| opening.join())
    .map_err(|e| {
        if e.code().0 == LOCKED {
            Shut::Locked
        } else {
            Shut::Broken
        }
    })
}

/// How large each page is, in dots of a display of 96 to the inch.
pub(super) fn page_sizes(pages: &PdfDocument) -> Vec<(f32, f32)> {
    (0..pages.PageCount().unwrap_or(0))
        .map(|i| {
            pages
                .GetPage(i)
                .and_then(|page| page.Size())
                .map_or((595.0, 842.0), |s| (s.Width.max(1.0), s.Height.max(1.0)))
        })
        .collect()
}

/// A drawing of an old document: the calls that made it, to be made again.
pub(super) struct Metafile {
    calls: HENHMETAFILE,
    pub size: (f32, f32),
}

impl Metafile {
    pub(super) fn read(path: &Path, bytes: &[u8]) -> Option<Self> {
        /// The mark of one that tells its size first, and how long that is.
        const PLACED: [u8; 4] = [0xD7, 0xCD, 0xC6, 0x9A];
        const PLACE_LEN: usize = 22;
        /// `MM_ANISOTROPIC`.
        const STRETCHES: i32 = 8;
        // SAFETY: Reads a file, or bytes that are there until the call returns.
        let calls = unsafe {
            if bytes.get(40..44) == Some(b" EMF") {
                let wide = to_wide_null(&path.to_string_lossy());
                GetEnhMetaFileW(PCWSTR(wide.as_ptr()))
            } else if bytes.starts_with(&PLACED) && bytes.len() > PLACE_LEN {
                let at = |i: usize| i32::from(i16::from_le_bytes([bytes[i], bytes[i + 1]]));
                let inch = at(14).max(1);
                let size = METAFILEPICT {
                    mm: STRETCHES,
                    xExt: (at(10) - at(6)).abs() * 2_540 / inch,
                    yExt: (at(12) - at(8)).abs() * 2_540 / inch,
                    ..Default::default()
                };
                SetWinMetaFileBits(&bytes[PLACE_LEN..], None, Some(&size))
            } else {
                SetWinMetaFileBits(bytes, None, None)
            }
        };
        if calls.is_invalid() {
            return None;
        }
        let mut metafile = Self {
            calls,
            size: (0.0, 0.0),
        };
        let mut head = ENHMETAHEADER::default();
        let len = size_of::<ENHMETAHEADER>() as u32;
        // SAFETY: Room for what is asked for.
        if unsafe { GetEnhMetaFileHeader(calls, len, Some(&mut head)) } == 0 {
            return None;
        }
        // In hundredths of a millimetre.
        let side = |from: i32, to: i32| (to - from).abs() as f32 * 96.0 / 2_540.0;
        let frame = head.rclFrame;
        metafile.size = (side(frame.left, frame.right), side(frame.top, frame.bottom));
        (metafile.size.0 >= 1.0 && metafile.size.1 >= 1.0).then_some(metafile)
    }

    pub(super) fn draw(&self, whole: (u32, u32), part: Part) -> Option<Picture> {
        let mut picture = Picture::new(part.width, part.height)?;
        let paper = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: part.width as i32,
                biHeight: -(part.height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut dots = std::ptr::null_mut();
        let (left, top) = (-(part.x as i32), -(part.y as i32));
        let place = RECT {
            left,
            top,
            right: left + whole.0 as i32,
            bottom: top + whole.1 as i32,
        };
        // SAFETY: A bitmap of this function's own, whose dots are read before it goes.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bitmap = CreateDIBSection(Some(dc), &paper, DIB_RGB_COLORS, &mut dots, None, 0);
            if let Ok(bitmap) = &bitmap
                && !dots.is_null()
            {
                let dots = std::slice::from_raw_parts_mut(dots.cast::<u32>(), picture.pixels.len());
                dots.fill(u32::MAX);
                let before = SelectObject(dc, (*bitmap).into());
                let _ = PlayEnhMetaFile(dc, self.calls, &place);
                let _ = GdiFlush();
                for (to, from) in picture.pixels.iter_mut().zip(dots) {
                    *to = *from | 0xFF00_0000;
                }
                SelectObject(dc, before);
            }
            if let Ok(bitmap) = bitmap {
                let _ = DeleteObject(bitmap.into());
            }
            let _ = DeleteDC(dc);
        }
        Some(picture)
    }
}

impl Drop for Metafile {
    fn drop(&mut self) {
        // SAFETY: Made by `read`, and only this has it.
        unsafe {
            let _ = DeleteEnhMetaFile(Some(self.calls));
        }
    }
}
