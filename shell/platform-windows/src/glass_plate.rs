//! The glass of the menus (`mac_menu`) over a picture already in memory (Sonari's Start Page), drawn
//! into that picture. It has no window, takes no picture of the screen and does nothing in between:
//! what it drew is kept by whoever asked, until the glass or what is behind it changes.
//!
//! What it draws with is made once for the whole program ([`warm`]) and is the same for every window.
//! The display's driver may want seconds for that the first time a program runs. Nobody waits for it,
//! and nothing else stands where the glass will be: the processor draws the very same glass until the
//! display can ([`Press`]).

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use shell_core::ScreenRect;
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, RECT};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
    D3D11_BOX, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_CPU_ACCESS_READ, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Device, ID3D11RasterizerState,
    ID3D11RenderTargetView, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::core::{Result, s};

use crate::dock_glass::{Program, compile, compile_source};
use crate::gpu::Gpu;
use crate::mac_menu::{Access, Constants, Frame, SHADOW_REACH};
use crate::mac_pyramid::{Desktop, Pyramid};

/// How long the display has to be ready before the processor is got ready too: once a program ran,
/// its driver has the glass at hand and is there sooner than this.
const PATIENCE: Duration = Duration::from_millis(90);
/// How long until the display is tried again, once it could not be drawn with.
const AGAIN: Duration = Duration::from_secs(20);

/// One piece of glass: where it is, in the picture's pixels, and what makes it other than a menu's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Slab {
    /// Its middle and its half size.
    pub center: [f32; 2],
    pub half_size: [f32; 2],
    pub radius: f32,
    /// How far its edge bends what is behind: `1` as a menu's.
    pub depth: f32,
    /// How clear it is, `0..=1`: a menu's at `0`, and at `1` only its edge tells it is there.
    pub clear: f32,
    /// What is laid over its face, straight alpha: with an alpha of 1 nothing is seen through it.
    pub coat: Option<[f32; 4]>,
}

/// What all the pieces of a picture have in common.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlateLook {
    pub scale: f32,
    pub dark: bool,
    pub access: Access,
}

impl Slab {
    /// What `mac_menu.hlsl` is told of it.
    fn constants(&self, look: &PlateLook) -> Constants {
        let mut told = Constants::new(&Frame {
            body: [self.center[0], self.center[1], self.half_size[0], self.half_size[1]],
            scale: look.scale,
            radius: self.radius,
            dark: look.dark,
            shown: 1.0,
            hover: [0.0; 4],
            hover_radius: 0.0,
            hover_amount: 0.0,
            parent: false,
            accent: [0.0; 3],
            access: look.access,
        })
        .held_back();
        // The two amounts bend; the two heights say how far in.
        told.lens[1] *= self.depth;
        told.lens[3] *= self.depth;
        // Not where Windows is asked to let nothing through.
        let clear = if look.access.reduce_transparency { 0.0 } else { self.clear.clamp(0.0, 1.0) };
        if clear > 0.0 {
            let less = 1.0 - clear;
            let toward = |from: f32, to: f32| from + (to - from) * clear;
            told.blurs[0] = toward(told.blurs[0], 1.0);
            for much in &mut told.fill[1..] {
                *much *= less;
            }
            told.face = [toward(told.face[0], 0.0), toward(told.face[1], 1.0), toward(told.face[2], 1.05), told.face[3] * less];
            told.face_fill[3] *= less;
            told.bleed[1] *= less;
        }
        if let Some([r, g, b, a]) = self.coat {
            // Over the face's own fill, as two sheets one on the other.
            let [fr, fg, fb, fa] = told.face_fill;
            let all = a + fa * (1.0 - a);
            let mix = |top: f32, under: f32| if all > 0.0 { (top * a + under * fa * (1.0 - a)) / all } else { 0.0 };
            told.face_fill = [mix(r, fr), mix(g, fg), mix(b, fb), all];
            // Nor does it take the colour around in where the coat covers it.
            told.bleed[1] *= 1.0 - a;
        }
        told
    }

    /// All it draws on, the shadow round it too.
    fn reaches(&self, scale: f32) -> RECT {
        let by = SHADOW_REACH * scale;
        RECT {
            left: (self.center[0] - self.half_size[0] - by).floor() as i32,
            top: (self.center[1] - self.half_size[1] - by).floor() as i32,
            right: (self.center[0] + self.half_size[0] + by).ceil() as i32,
            bottom: (self.center[1] + self.half_size[1] + by).ceil() as i32,
        }
    }
}

/// A device with all the glass is drawn with but the pictures: the display's, or the processor.
struct Press {
    gpu: Gpu,
    program: Program,
    /// Nothing is written on the glass here: an empty picture where a menu has its rows.
    blank: ID3D11ShaderResourceView,
    over: ID3D11BlendState,
    cut: ID3D11RasterizerState,
}

// SAFETY: The device is free-threaded and nobody else draws with it (`Gpu::alone`, `Gpu::soft`); its
// context is reached only by whoever holds the lock its press is in.
unsafe impl Send for Press {}

impl Press {
    fn new(gpu: Gpu) -> Option<Self> {
        let device = gpu.device();
        let vertex = compile(s!("dock_vertex"), s!("vs_4_0")).ok()?;
        let pixel = compile_source(include_str!("mac_menu.hlsl"), s!("mac_menu.hlsl"), s!("mac_menu_pixel"), s!("ps_4_0")).ok()?;
        let program = Program::from_shaders(device, &vertex, &pixel, size_of::<Constants>() as u32).ok()?;
        let (mut over, mut cut, mut blank) = (None, None, None);
        let mut blend = D3D11_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let raster = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), ..Default::default() };
        let none = texture(device, (1, 1), D3D11_BIND_SHADER_RESOURCE.0 as u32, false, Some(&[0])).ok()?;
        // SAFETY: States of this device, described in full, and a whole view of a texture of it.
        unsafe {
            device.CreateBlendState(&blend, Some(&mut over)).ok()?;
            device.CreateRasterizerState(&raster, Some(&mut cut)).ok()?;
            device.CreateShaderResourceView(&none, None, Some(&mut blank)).ok()?;
        }
        let mut press = Self { program, blank: blank?, over: over?, cut: cut?, gpu };
        press.try_out().ok()?;
        Some(press)
    }

    /// Draws a little piece nobody sees: a driver makes what it draws with the first time it is asked
    /// to draw, not when it is told of it.
    fn try_out(&mut self) -> Result<()> {
        const SIDE: usize = 128;
        let behind = vec![0xFF80_8080; SIDE * SIDE];
        let look = PlateLook { scale: 1.0, dark: true, access: Access::default() };
        let slab = Slab { center: [64.0; 2], half_size: [32.0; 2], radius: 16.0, depth: 1.0, clear: 0.0, coat: None };
        let mut sheet = Sheet::new(self, (SIDE as u32, SIDE as u32), look.scale)?;
        sheet.put_behind(self, &behind);
        sheet.draw(self, &mut behind.clone(), &look, &[slab], &[ScreenRect::new(0, 0, SIDE as i32, SIDE as i32)])
    }
}

/// A press, or that it is on its way, or that there is none to be had since then.
enum Slot {
    Asked,
    There(Arc<Mutex<Press>>, u64),
    None(Instant),
}

/// The presses of the program: the display's and the processor's.
struct Presses {
    display: Option<Slot>,
    processor: Option<Slot>,
    made: u64,
}

static PRESSES: Mutex<Presses> = Mutex::new(Presses { display: None, processor: None, made: 0 });
static NEWS: Condvar = Condvar::new();

fn presses() -> MutexGuard<'static, Presses> {
    PRESSES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Has a press made on a thread of its own.
fn make(on_processor: bool) {
    let started = std::thread::Builder::new().name("page-glass".into()).spawn(move || {
        let made = if on_processor { Gpu::soft() } else { Gpu::alone(None) }.and_then(Press::new);
        came(on_processor, made);
    });
    if started.is_err() {
        came(on_processor, None);
    }
}

fn came(on_processor: bool, made: Option<Press>) {
    let mut presses = presses();
    presses.made += 1;
    let slot = made.map_or_else(|| Slot::None(Instant::now()), |press| Slot::There(Arc::new(Mutex::new(press)), presses.made));
    if on_processor {
        // It came too late to be of use.
        let late = matches!(presses.display, Some(Slot::There(..)));
        presses.processor = if late { None } else { Some(slot) };
    } else {
        // What the processor drew with goes, once nobody has pictures of it.
        if matches!(slot, Slot::There(..)) {
            presses.processor = None;
        }
        presses.display = Some(slot);
    }
    drop(presses);
    NEWS.notify_all();
}

/// Has the glass got ready, to be there when the first page is drawn: for the beginning of the
/// program. It waits for nothing.
pub(crate) fn warm() {
    let mut presses = presses();
    let due = match &presses.display {
        None => true,
        Some(Slot::None(since)) => since.elapsed() > AGAIN,
        Some(_) => false,
    };
    if due {
        presses.display = Some(Slot::Asked);
        drop(presses);
        make(false);
    }
}

/// Waits until the display is there to draw with or is known not to be: from then on all is drawn
/// with the same, whose last digit the other does not share.
#[cfg(test)]
pub(crate) fn settle() {
    warm();
    let mut now = presses();
    while matches!(now.display, None | Some(Slot::Asked)) {
        now = NEWS.wait(now).unwrap_or_else(PoisonError::into_inner);
    }
}

/// What glass is drawn with now, waited for if it has to be: the display's, or the processor when that
/// takes long. `None` where neither draws.
fn press() -> Option<(Arc<Mutex<Press>>, u64)> {
    warm();
    let began = Instant::now();
    let mut now = presses();
    loop {
        if let Some(Slot::There(press, number)) = &now.display {
            return Some((press.clone(), *number));
        }
        if let Some(Slot::There(press, number)) = &now.processor {
            return Some((press.clone(), *number));
        }
        let gone = matches!(now.display, Some(Slot::None(_)));
        if gone && matches!(now.processor, Some(Slot::None(_))) {
            return None;
        }
        let left = PATIENCE.saturating_sub(began.elapsed());
        if now.processor.is_none() && (gone || left.is_zero()) {
            now.processor = Some(Slot::Asked);
            drop(now);
            make(true);
            now = presses();
            continue;
        }
        now = if now.processor.is_none() {
            NEWS.wait_timeout(now, left).unwrap_or_else(PoisonError::into_inner).0
        } else {
            NEWS.wait(now).unwrap_or_else(PoisonError::into_inner)
        };
    }
}

/// The press `number` cannot be drawn with any more (its driver was changed, or began again): another is
/// made in its place.
fn lost(number: u64) {
    let mut presses = presses();
    if matches!(&presses.display, Some(Slot::There(_, of)) if *of == number) {
        presses.display = Some(Slot::Asked);
        drop(presses);
        make(false);
    } else if matches!(&presses.processor, Some(Slot::There(_, of)) if *of == number) {
        presses.processor = None;
    }
}

fn texture(device: &ID3D11Device, size: (u32, u32), bind: u32, read: bool, pixels: Option<&[u32]>) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: if read { D3D11_USAGE_STAGING } else { D3D11_USAGE_DEFAULT },
        BindFlags: bind,
        CPUAccessFlags: if read { D3D11_CPU_ACCESS_READ.0 as u32 } else { 0 },
        ..Default::default()
    };
    if pixels.is_some_and(|p| p.len() < size.0 as usize * size.1 as usize) {
        return Err(E_INVALIDARG.into());
    }
    let first = pixels.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr().cast(), SysMemPitch: size.0 * 4, SysMemSlicePitch: 0 });
    let mut made = None;
    // SAFETY: A texture of this device, described in full, with as many pixels as it has when any.
    unsafe { device.CreateTexture2D(&desc, first.as_ref().map(std::ptr::from_ref), Some(&mut made))? };
    made.ok_or_else(|| E_FAIL.into())
}

/// The pictures one page's glass is drawn with, each as large as it.
struct Sheet {
    size: (u32, u32),
    scale: f32,
    behind: ID3D11Texture2D,
    behind_view: ID3D11ShaderResourceView,
    /// What is behind, ever softer: made once for all the pieces, whatever each looks like.
    soft: Pyramid,
    target: ID3D11Texture2D,
    target_view: ID3D11RenderTargetView,
    back: ID3D11Texture2D,
    turn: u32,
    /// The parts asked for that were not taken yet.
    asked: Option<Vec<RECT>>,
}

impl Sheet {
    fn new(press: &Press, size: (u32, u32), scale: f32) -> Result<Self> {
        let device = press.gpu.device();
        let behind = texture(device, size, D3D11_BIND_SHADER_RESOURCE.0 as u32, false, None)?;
        let target = texture(device, size, D3D11_BIND_RENDER_TARGET.0 as u32, false, None)?;
        let (mut behind_view, mut target_view) = (None, None);
        // SAFETY: Whole views of the textures just made.
        unsafe {
            device.CreateShaderResourceView(&behind, None, Some(&mut behind_view))?;
            device.CreateRenderTargetView(&target, None, Some(&mut target_view))?;
        }
        Ok(Self {
            size,
            scale,
            behind,
            behind_view: behind_view.ok_or(E_FAIL)?,
            soft: Pyramid::new(device, size, scale)?,
            target,
            target_view: target_view.ok_or(E_FAIL)?,
            back: texture(device, size, 0, true, None)?,
            turn: 0,
            asked: None,
        })
    }

    fn put_behind(&mut self, press: &Press, pixels: &[u32]) {
        debug_assert!(pixels.len() >= self.size.0 as usize * self.size.1 as usize);
        self.turn = self.turn.wrapping_add(1);
        self.asked = None;
        // SAFETY: The texture is exactly as large as `pixels`.
        unsafe { press.gpu.context_alone().UpdateSubresource(&self.behind, 0, None, pixels.as_ptr().cast(), self.size.0 * 4, 0) };
    }

    fn draw(&mut self, press: &Press, page: &mut [u32], look: &PlateLook, slabs: &[Slab], parts: &[ScreenRect]) -> Result<()> {
        self.ask(press, look, slabs, parts)?;
        self.take(press, page).map(|_| ())
    }

    /// Has `parts` drawn, which goes on by itself: [`take`](Self::take) waits for what is left of it.
    fn ask(&mut self, press: &Press, look: &PlateLook, slabs: &[Slab], parts: &[ScreenRect]) -> Result<()> {
        let (w, h) = (self.size.0 as i32, self.size.1 as i32);
        let parts: Vec<RECT> = parts
            .iter()
            .map(|p| RECT { left: p.x.clamp(0, w), top: p.y.clamp(0, h), right: p.right().clamp(0, w), bottom: p.bottom().clamp(0, h) })
            .filter(|p| p.left < p.right && p.top < p.bottom)
            .collect();
        let context = press.gpu.context_alone();
        let boxed = |p: &RECT| D3D11_BOX { left: p.left as u32, top: p.top as u32, front: 0, right: p.right as u32, bottom: p.bottom as u32, back: 1 };
        for part in &parts {
            // SAFETY: `part` is inside both textures, which are of one size.
            unsafe { context.CopySubresourceRegion(&self.target, 0, part.left as u32, part.top as u32, 0, &self.behind, 0, Some(&boxed(part))) };
        }
        let desktop = Desktop { view: &self.behind_view, size: self.size, region: self.size, rotation: 0, turn: self.turn };
        let soft = self.soft.of(context, &desktop, self.scale);
        let [across, down] = self.soft.scale(self.scale);
        // SAFETY: Resources of this device, on the one thread that has it now.
        unsafe {
            context.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
            context.RSSetState(&press.cut);
            context.OMSetRenderTargets(Some(&[Some(self.target_view.clone())]), None);
            context.OMSetBlendState(&press.over, None, u32::MAX);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&press.program.vertex, None);
            context.PSSetShader(&press.program.pixel, None);
            context.PSSetConstantBuffers(0, Some(&[Some(press.program.constants.clone())]));
            context.PSSetSamplers(0, Some(&[Some(press.program.sampler.clone()), Some(self.soft.sampler().clone())]));
            context.PSSetShaderResources(0, Some(&[Some(self.behind_view.clone()), Some(press.blank.clone()), Some(soft)]));
        }
        for slab in slabs {
            let round = slab.reaches(look.scale);
            let cuts: Vec<RECT> = parts
                .iter()
                .map(|p| RECT { left: p.left.max(round.left), top: p.top.max(round.top), right: p.right.min(round.right), bottom: p.bottom.min(round.bottom) })
                .filter(|p| p.left < p.right && p.top < p.bottom)
                .collect();
            if cuts.is_empty() {
                continue;
            }
            let mut told = slab.constants(look);
            told.crop = [0.0, 0.0, w as f32, h as f32];
            told.sampling = [1.0 / w as f32, 1.0 / h as f32, 0.0, 1.0];
            told.frost = [across, down, 0.0, 0.0];
            told.blurs[2] = 1.0;
            // SAFETY: The buffer is as large as what it is filled with.
            unsafe {
                context.UpdateSubresource(&press.program.constants, 0, None, (&raw const told).cast(), 0, 0);
                for cut in &cuts {
                    context.RSSetScissorRects(Some(&[*cut]));
                    context.Draw(3, 0);
                }
            }
        }
        // SAFETY: Lets go of what it drew with; the copies are between textures of one size.
        unsafe {
            context.PSSetShaderResources(0, Some(&[None, None, None]));
            context.OMSetRenderTargets(None, None);
            context.OMSetBlendState(None, None, u32::MAX);
            context.RSSetState(None);
            for part in &parts {
                context.CopySubresourceRegion(&self.back, 0, part.left as u32, part.top as u32, 0, &self.target, 0, Some(&boxed(part)));
            }
            context.Flush();
        }
        self.asked = Some(parts);
        Ok(())
    }

    /// Puts the parts asked for last in `page`, waiting for them. Whether any were.
    fn take(&mut self, press: &Press, page: &mut [u32]) -> Result<bool> {
        let w = self.size.0 as usize;
        let Some(parts) = self.asked.take() else {
            return Ok(false);
        };
        if page.len() != w * self.size.1 as usize {
            return Err(E_INVALIDARG.into());
        }
        if parts.is_empty() {
            return Ok(true);
        }
        let context = press.gpu.context_alone();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: Reads back the parts drawn, row by row, into the same places of `page`.
        unsafe {
            context.Map(&self.back, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for part in &parts {
                for y in part.top as usize..part.bottom as usize {
                    let row = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize).cast::<u32>().add(part.left as usize);
                    let row = std::slice::from_raw_parts(row, (part.right - part.left) as usize);
                    let at = y * w + part.left as usize;
                    page[at..at + row.len()].copy_from_slice(row);
                }
            }
            context.Unmap(&self.back, 0);
        }
        Ok(true)
    }
}

/// The glass of one page: what it was drawn with, and its pictures.
#[derive(Default)]
pub(crate) struct GlassPlate {
    on: Option<(Arc<Mutex<Press>>, u64)>,
    sheet: Option<Sheet>,
}

// SAFETY: The pictures are of the press's device, and are only touched with that press locked, by
// whoever has the plate to themselves (`&mut self`).
unsafe impl Send for GlassPlate {}

impl GlassPlate {
    /// How far round a piece it draws (its shadow), in DIPs.
    pub(crate) const REACH: f32 = SHADOW_REACH;

    /// Lets go of the pictures it draws with, which are as large as the page.
    pub(crate) fn rest(&mut self) {
        (self.on, self.sheet) = (None, None);
    }

    /// `pixels` (a page `width` across, at `scale`) is what is behind the glass from now on. With
    /// nothing at hand to draw with, that is waited for.
    pub(crate) fn put_behind(&mut self, pixels: &[u32], width: usize, scale: f32) -> Result<()> {
        let size = (width as u32, pixels.len().checked_div(width).unwrap_or(0) as u32);
        if size.0 == 0 || size.1 == 0 {
            return Err(E_INVALIDARG.into());
        }
        let on = press().ok_or(E_FAIL)?;
        let same = self.on.as_ref().is_some_and(|(_, number)| *number == on.1);
        if !same || self.sheet.as_ref().is_none_or(|s| s.size != size || s.scale != scale) {
            self.sheet = None;
        }
        let done = {
            let press = on.0.lock().unwrap_or_else(PoisonError::into_inner);
            let sheet = match self.sheet.take() {
                Some(sheet) => Ok(sheet),
                None => Sheet::new(&press, size, scale),
            };
            sheet.map(|mut sheet| {
                sheet.put_behind(&press, pixels);
                self.sheet = Some(sheet);
            })
        };
        if done.is_err() {
            lost(on.1);
        }
        self.on = Some(on);
        done
    }

    /// Puts in `page` (as large as what is behind) its `parts` anew: what is behind there, with `slabs`
    /// over it, the last on top.
    pub(crate) fn draw(&mut self, page: &mut [u32], look: &PlateLook, slabs: &[Slab], parts: &[ScreenRect]) -> Result<()> {
        self.with(|sheet, press| sheet.draw(press, page, look, slabs, parts))
    }

    /// The first half of [`draw`](Self::draw), which waits for nothing: the pieces are drawn while
    /// something else is done, and then had with [`take`](Self::take).
    pub(crate) fn ask(&mut self, look: &PlateLook, slabs: &[Slab], parts: &[ScreenRect]) -> Result<()> {
        self.with(|sheet, press| sheet.ask(press, look, slabs, parts))
    }

    /// The second. Not where something else was drawn, or put behind, since.
    pub(crate) fn take(&mut self, page: &mut [u32]) -> Result<bool> {
        self.with(|sheet, press| sheet.take(press, page))
    }

    fn with<T>(&mut self, go: impl FnOnce(&mut Sheet, &Press) -> Result<T>) -> Result<T> {
        let ((press, number), sheet) = self.on.as_ref().zip(self.sheet.as_mut()).ok_or(E_FAIL)?;
        let done = go(sheet, &press.lock().unwrap_or_else(PoisonError::into_inner));
        if done.is_err() {
            lost(*number);
            self.rest();
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 240;

    /// Stripes and a slope: what is bent, blurred or moved in it is seen at once.
    fn picture() -> Vec<u32> {
        let at = |n: usize| {
            let (x, y) = ((n % SIDE) as u32, (n / SIDE) as u32);
            let stripe = if (x / 16 + y / 24) % 3 == 0 { 0x70 } else { 0 };
            0xFF00_0000 | (x / 2 + stripe) << 16 | (y / 2 + 0x20) << 8 | (0xC0 - (x + y) / 4)
        };
        (0..SIDE * SIDE).map(at).collect()
    }

    fn slab(x: f32, y: f32) -> Slab {
        Slab { center: [x, y], half_size: [50.0, 36.0], radius: 22.0, depth: 1.0, clear: 0.0, coat: None }
    }

    fn drawn(press: &mut Press, look: &PlateLook, slabs: &[Slab]) -> Vec<u32> {
        let (behind, all) = (picture(), ScreenRect::new(0, 0, SIDE as i32, SIDE as i32));
        let mut page = behind.clone();
        let mut sheet = Sheet::new(press, (SIDE as u32, SIDE as u32), look.scale).unwrap();
        sheet.put_behind(press, &behind);
        sheet.draw(press, &mut page, look, slabs, &[all]).unwrap();
        page
    }

    /// The furthest any channel of the two is apart.
    fn apart(a: &[u32], b: &[u32]) -> u8 {
        a.iter().zip(b).flat_map(|(a, b)| a.to_le_bytes().into_iter().zip(b.to_le_bytes()).map(|(a, b)| a.abs_diff(b))).max().unwrap_or(0)
    }

    /// The page may change from one to the other while it is seen.
    #[test]
    fn the_processor_draws_the_glass_the_display_does() {
        let (Some(mut display), Some(mut processor)) = (Gpu::alone(None).and_then(Press::new), Gpu::soft().and_then(Press::new)) else {
            return eprintln!("no display to draw with here");
        };
        for dark in [false, true] {
            let look = PlateLook { scale: 1.0, dark, access: Access::default() };
            let slabs = [slab(90.0, 80.0), Slab { clear: 1.0, ..slab(150.0, 170.0) }];
            let (a, b) = (drawn(&mut display, &look, &slabs), drawn(&mut processor, &look, &slabs));
            assert!(apart(&a, &picture()) > 24, "nothing was drawn, dark {dark}");
            assert!(apart(&a, &b) <= 3, "{} apart, dark {dark}", apart(&a, &b));
        }
    }

    /// Where something passed over a piece, only that is drawn again.
    #[test]
    fn a_part_drawn_again_is_as_it_was_in_the_whole() {
        let Some(mut press) = Gpu::soft().and_then(Press::new) else {
            return eprintln!("nothing to draw with here");
        };
        let look = PlateLook { scale: 1.0, dark: true, access: Access::default() };
        let slabs = [slab(80.0, 90.0), slab(170.0, 150.0)];
        let whole = drawn(&mut press, &look, &slabs);
        let mut page = vec![0; SIDE * SIDE];
        let mut sheet = Sheet::new(&press, (SIDE as u32, SIDE as u32), look.scale).unwrap();
        sheet.put_behind(&press, &picture());
        let parts = [ScreenRect::new(0, 0, 97, 240), ScreenRect::new(97, 0, 143, 101), ScreenRect::new(97, 101, 143, 139)];
        for part in parts {
            sheet.draw(&press, &mut page, &look, &slabs, &[part]).unwrap();
        }
        assert_eq!(apart(&page, &whole), 0);
        // A piece looks the same whether others are drawn or not, where they do not reach.
        let alone = drawn(&mut press, &look, &slabs[..1]);
        let inside = |page: &[u32]| (70..110).flat_map(|y| page[y * SIDE + 45..y * SIDE + 85].to_vec()).collect::<Vec<_>>();
        assert_eq!(apart(&inside(&alone), &inside(&whole)), 0);
    }

    #[test]
    fn a_coat_covers_and_a_clear_piece_lets_all_through() {
        let look = PlateLook { scale: 1.0, dark: false, access: Access::default() };
        let menu = slab(0.0, 0.0).constants(&look);
        assert_eq!(Slab { coat: Some([0.2, 0.4, 0.6, 1.0]), ..slab(0.0, 0.0) }.constants(&look).face_fill, [0.2, 0.4, 0.6, 1.0]);
        let clear = Slab { clear: 1.0, ..slab(0.0, 0.0) };
        assert_eq!(clear.constants(&look).face_fill[3], 0.0);
        // Not for who asked Windows to let nothing through.
        let still = PlateLook { access: Access { reduce_transparency: true, ..look.access }, ..look };
        assert_eq!(clear.constants(&still).face_fill, slab(0.0, 0.0).constants(&still).face_fill);
        let deep = Slab { depth: 2.0, ..slab(0.0, 0.0) }.constants(&look);
        assert_eq!((deep.lens[1], deep.lens[3], deep.lens[0]), (menu.lens[1] * 2.0, menu.lens[3] * 2.0, menu.lens[0]));
    }
}
