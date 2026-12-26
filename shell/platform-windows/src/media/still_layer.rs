//! Shows pictures and pages with the display's card (`still_layer.hlsl`), under what the window
//! draws itself, as a film is. Each part is sent there once, by the thread that read it: a zoom or a
//! scroll only tells where it goes, and at rest nothing is drawn.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Arc;

use shell_ui::RectF;
use windows::Win32::Foundation::{E_INVALIDARG, RECT};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC,
    D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BUFFER_DESC,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC,
    D3D11_SAMPLER_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_IMMUTABLE, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Buffer,
    ID3D11PixelShader, ID3D11RasterizerState, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, DXGI_USAGE_SHADER_INPUT,
    IDXGIDevice3, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::{Error, Interface, Result, s};

use crate::app_window::MakoAppWindow;
use crate::comp_backdrop::SwapChainLayer;
use crate::dock_glass::{blob_bytes, compile_source};
use crate::gpu::Gpu;
use crate::media::hud_glass::{Hud, HudLook, Paper};
use crate::media::still::{Dots, Piece, Tile};

pub(super) const STILL_LAYER_HLSL: &str = include_str!("still_layer.hlsl");

/// No card takes a picture with a longer side than this.
pub(crate) const LONGEST: u32 = 16_384;

/// What is behind the pieces: the ground of the window, from its top to its bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ground {
    pub top: u32,
    pub bottom: u32,
}

/// `cbuffer Piece` of the shader.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct Quad {
    place: [f32; 4],
    area: [f32; 4],
    first: [f32; 4],
    other: [f32; 4],
    kind: f32,
    side: f32,
    unused: [f32; 2],
}

const _: () = assert!(size_of::<Quad>().is_multiple_of(16));

const PLAIN: f32 = 0.0;
const SQUARES: f32 = 1.0;
const GROUND: f32 = 2.0;
const DOTS: f32 = 3.0;

/// A part of a picture that is on the display's card.
pub(crate) struct OnCard {
    view: ID3D11ShaderResourceView,
    /// The device it is of, which stays the one everybody shares for as long.
    gpu: Gpu,
    /// Told to whoever would draw on it again: not while this is there.
    _in_use: Arc<()>,
}

// SAFETY: The device is not bound to a thread. This is made by one, and is only shown during a turn
// or let go of after that.
unsafe impl Send for OnCard {}

impl OnCard {
    pub(super) const fn new(view: ID3D11ShaderResourceView, gpu: Gpu, in_use: Arc<()>) -> Self {
        Self {
            view,
            gpu,
            _in_use: in_use,
        }
    }

    /// Takes `width * height` dots there. Nobody has to wait for it: it needs no turn.
    pub(crate) fn of(width: u32, height: u32, dots: &[u32]) -> Option<Self> {
        let is_whole = dots.len() == width as usize * height as usize && !dots.is_empty();
        if !is_whole || width.max(height) > LONGEST {
            return None;
        }
        let gpu = Gpu::shared(None)?;
        let texture_is = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let filled = D3D11_SUBRESOURCE_DATA {
            pSysMem: dots.as_ptr().cast::<c_void>(),
            SysMemPitch: width * 4,
            SysMemSlicePitch: 0,
        };
        let (mut texture, mut view) = (None, None);
        // SAFETY: As many dots as the texture has, of four bytes each, are read during the call.
        unsafe {
            let device = gpu.device();
            device
                .CreateTexture2D(&texture_is, Some(&filled), Some(&mut texture))
                .ok()?;
            device
                .CreateShaderResourceView(&texture?, None, Some(&mut view))
                .ok()?;
        }
        Some(Self::new(view?, gpu, Arc::default()))
    }

    /// Takes the dots back, to look at them.
    #[cfg(test)]
    pub(super) fn read(&self) -> ((u32, u32), Vec<u32>) {
        // SAFETY: The view is of a texture.
        let texture = unsafe { self.view.GetResource() }.unwrap();
        tests::read_back(&self.gpu, &texture.cast().unwrap())
    }
}

pub(crate) struct StillLayer {
    // It leaves the window before what it shows goes.
    layer: Option<SwapChainLayer>,
    paper: Option<Paper>,
    vertices: ID3D11VertexShader,
    dots: ID3D11PixelShader,
    numbers: ID3D11Buffer,
    between: ID3D11SamplerState,
    over: ID3D11BlendState,
    /// Nothing goes out of the part of the window that is looked at.
    cut: ID3D11RasterizerState,
    chain: IDXGISwapChain1,
    gpu: Gpu,
    size: (u32, u32),
    /// What it shows: the same again is not drawn again.
    shows: Vec<(Quad, u64)>,
    area: RectF,
    /// The glass over it.
    hud: Hud,
    is_seen: bool,
}

impl StillLayer {
    /// `None` where the window has nothing to put it under, or there is no card.
    pub(crate) fn under(window: &MakoAppWindow) -> Option<Self> {
        let mut made = Self::new((1, 1)).ok()?;
        let layer = window.add_swapchain_layer(&made.chain)?;
        layer.set_visible(false).ok()?;
        made.layer = Some(layer);
        Some(made)
    }

    fn new(size: (u32, u32)) -> Result<Self> {
        let gpu = Gpu::shared(None).ok_or_else(|| Error::from_hresult(E_INVALIDARG))?;
        let missing = || Error::from_hresult(E_INVALIDARG);
        let chain = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.0,
            Height: size.1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT | DXGI_USAGE_SHADER_INPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        let compiled = |entry, profile| {
            compile_source(STILL_LAYER_HLSL, s!("still_layer.hlsl"), entry, profile)
        };
        let vertex_code = compiled(s!("still_vs"), s!("vs_4_0"))?;
        let dot_code = compiled(s!("still_ps"), s!("ps_4_0"))?;
        let numbers_are = D3D11_BUFFER_DESC {
            ByteWidth: size_of::<Quad>() as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let between_is = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let mut over_is = D3D11_BLEND_DESC::default();
        over_is.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let cut_is = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            ScissorEnable: true.into(),
            ..Default::default()
        };
        let (mut vertices, mut dots, mut numbers) = (None, None, None);
        let (mut between, mut over, mut cut) = (None, None, None);
        let device = gpu.device();
        // SAFETY: Each call makes one object of a live device from a description that outlives it.
        let chain = unsafe {
            device.CreateVertexShader(blob_bytes(&vertex_code), None, Some(&mut vertices))?;
            device.CreatePixelShader(blob_bytes(&dot_code), None, Some(&mut dots))?;
            device.CreateBuffer(&numbers_are, None, Some(&mut numbers))?;
            device.CreateSamplerState(&between_is, Some(&mut between))?;
            device.CreateBlendState(&over_is, Some(&mut over))?;
            device.CreateRasterizerState(&cut_is, Some(&mut cut))?;
            let factory: IDXGIFactory2 = gpu.adapter()?.GetParent()?;
            factory.CreateSwapChainForComposition(device, &chain, None)?
        };
        Ok(Self {
            layer: None,
            paper: None,
            vertices: vertices.ok_or_else(missing)?,
            dots: dots.ok_or_else(missing)?,
            numbers: numbers.ok_or_else(missing)?,
            between: between.ok_or_else(missing)?,
            over: over.ok_or_else(missing)?,
            cut: cut.ok_or_else(missing)?,
            chain,
            gpu,
            size,
            shows: Vec::new(),
            area: RectF::new(0.0, 0.0, 0.0, 0.0),
            hud: Hud::default(),
            is_seen: false,
        })
    }

    /// Shows `pieces`, the first of them at the bottom, in the part `area` of a window of `size`, whose
    /// ground is behind them, and the glass of `hud` over everything. After an error it is of no more
    /// use: the card may have gone.
    pub(crate) fn show(
        &mut self,
        size: (u32, u32),
        area: RectF,
        ground: Ground,
        pieces: &[Piece<'_>],
        hud: Option<HudLook>,
    ) -> Result<()> {
        let quads = quads(size, ground, pieces);
        let shows = || quads.iter().map(|(quad, tile)| (*quad, tile.map_or(0, |t| t.id)));
        let is_other = self.hud.set(hud) | self.resize(size)? | (self.area != area);
        if is_other || !shows().eq(self.shows.iter().copied()) {
            self.area = area;
            self.draw(&quads)?;
            self.shows = shows().collect();
        }
        if let Some(layer) = &self.layer
            && !self.is_seen
        {
            layer.set_visible(true)?;
            self.is_seen = true;
        }
        Ok(())
    }

    /// Whether the card draws the glass over it.
    pub(crate) fn has_glass(&self) -> bool {
        self.hud.can_be_drawn()
    }

    /// Makes room for `size`. Tells whether what it showed is gone with that.
    fn resize(&mut self, size: (u32, u32)) -> Result<bool> {
        if size == self.size && self.paper.is_some() {
            return Ok(false);
        }
        self.paper = None;
        // SAFETY: Nothing is bound at the start of a turn, and the views of the chain are gone.
        unsafe {
            let turn = self.gpu.turn();
            turn.OMSetRenderTargets(None, None);
            drop(turn);
            if size != self.size {
                self.chain.ResizeBuffers(
                    0,
                    size.0,
                    size.1,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
            }
            let back: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            self.paper = Some(Paper::new(self.gpu.device(), &back, size)?);
        }
        if let Some(layer) = &self.layer {
            layer.set_bounds(0.0, 0.0, size.0 as f32, size.1 as f32)?;
        }
        self.size = size;
        Ok(true)
    }

    fn draw(&mut self, quads: &[(Quad, Option<&Tile>)]) -> Result<()> {
        let missing = || Error::from_hresult(E_INVALIDARG);
        let mut views = Vec::with_capacity(quads.len());
        for (_, tile) in quads {
            views.push(match tile.map(|tile| &tile.dots) {
                None => None,
                Some(Dots::OnCard(part)) if part.gpu.device() == self.gpu.device() => {
                    Some(part.view.clone())
                }
                Some(_) => return Err(missing()),
            });
        }
        self.hud.prepare(self.gpu.device());
        let paper = self.paper.as_ref().ok_or_else(missing)?;
        let target = paper.target.clone();
        let side = |at: f32, most: u32| at.round().clamp(0.0, most as f32) as i32;
        let looked_at = RECT {
            left: side(self.area.x, self.size.0),
            top: side(self.area.y, self.size.1),
            right: side(self.area.right(), self.size.0),
            bottom: side(self.area.bottom(), self.size.1),
        };
        let all = D3D11_VIEWPORT {
            Width: self.size.0 as f32,
            Height: self.size.1 as f32,
            MaxDepth: 1.0,
            ..Default::default()
        };
        {
            let turn = self.gpu.turn();
            // SAFETY: Everything bound is alive and of this device, for as long as the turn is.
            unsafe {
                turn.ClearRenderTargetView(&target, &[0.0; 4]);
                turn.OMSetRenderTargets(Some(&[Some(target)]), None);
                turn.RSSetState(None);
                turn.RSSetScissorRects(Some(&[looked_at]));
                turn.OMSetBlendState(&self.over, None, u32::MAX);
                turn.RSSetViewports(Some(&[all]));
                turn.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                turn.VSSetShader(&self.vertices, None);
                turn.PSSetShader(&self.dots, None);
                turn.PSSetSamplers(0, Some(&[Some(self.between.clone())]));
                let numbers = [Some(self.numbers.clone())];
                turn.VSSetConstantBuffers(0, Some(&numbers));
                turn.PSSetConstantBuffers(0, Some(&numbers));
                for ((quad, _), view) in quads.iter().zip(views) {
                    let quad: *const Quad = quad;
                    turn.UpdateSubresource(&self.numbers, 0, None, quad.cast::<c_void>(), 0, 0);
                    turn.PSSetShaderResources(0, Some(&[view]));
                    turn.Draw(4, 0);
                    // The ground is the first, and is everywhere.
                    turn.RSSetState(&self.cut);
                }
                turn.RSSetState(None);
                turn.PSSetShaderResources(0, Some(&[None]));
            }
            self.hud.lay(&turn, paper);
        }
        // SAFETY: Out of the turn, so that nobody waits for this.
        unsafe { self.chain.Present(0, DXGI_PRESENT(0)) }.ok()
    }

    /// Has the display's driver give back what it keeps for the next frame, when there is none for a
    /// while: it makes that again by itself.
    pub(crate) fn rest(&mut self) {
        self.hud.rest();
        let _turn = self.gpu.turn();
        if let Ok(device) = self.gpu.device().cast::<IDXGIDevice3>() {
            // SAFETY: Plain call on a live device, with nothing bound since the turn began.
            unsafe { device.Trim() };
        }
    }

    /// Out of sight.
    pub(crate) fn hide(&mut self) {
        if std::mem::take(&mut self.is_seen)
            && let Some(layer) = &self.layer
        {
            let _ = layer.set_visible(false);
        }
        self.shows.clear();
    }
}

/// What is told to the card of each piece, the ground of a window of `size` first.
fn quads<'a>(
    size: (u32, u32),
    ground: Ground,
    pieces: &[Piece<'a>],
) -> Vec<(Quad, Option<&'a Tile>)> {
    let (width, height) = (size.0 as f32, size.1 as f32);
    let quad = |place: [f32; 4], kind: f32, (first, other): (u32, u32), side: f32| Quad {
        place,
        area: [width, height, 0.0, height],
        first: straight(first),
        other: straight(other),
        kind,
        side: side.max(1.0),
        unused: [0.0; 2],
    };
    let at = |at: &RectF| [at.x, at.y, at.width, at.height];
    let colours = (ground.top, ground.bottom);
    let mut quads = vec![(quad([0.0, 0.0, width, height], GROUND, colours, 1.0), None)];
    quads.extend(pieces.iter().map(|piece| match piece {
        Piece::Plain(place, colour) => (quad(at(place), PLAIN, (*colour, 0), 1.0), None),
        Piece::Squares { at: place, side, colours } => {
            (quad(at(place), SQUARES, *colours, *side), None)
        }
        Piece::Tile(place, tile) => (quad(at(place), DOTS, (0, 0), 1.0), Some(*tile)),
    }));
    quads
}

/// Red, green, blue and alpha of `argb`, from zero to one.
fn straight(argb: u32) -> [f32; 4] {
    [16, 8, 0, 24].map(|shift| ((argb >> shift) & 0xFF) as f32 / 255.0)
}

#[cfg(test)]
pub(in crate::media) mod tests {
    use std::time::{Duration, Instant};

    use media_core::look::Part;
    use media_core::pictures::Through;
    use shell_core::IconBitmap;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_USAGE_STAGING,
    };

    use super::*;
    use crate::media::still::Want;

    const GREY: Ground = Ground {
        top: 0xFF_202020,
        bottom: 0xFF_606060,
    };

    fn tile(width: u32, height: u32, dot: impl Fn(u32, u32) -> u32) -> Tile {
        let dots = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let dots = dots.map(|(x, y)| dot(x, y)).collect();
        let dots: Vec<u32> = dots;
        let whole = (width, height);
        let want = Want {
            sheet: 0,
            whole,
            part: Part::whole(whole),
        };
        Tile::new(
            want,
            OnCard::of(width, height, &dots).map_or_else(
                || Dots::Here(IconBitmap::new(width, height, dots.clone())),
                Dots::OnCard,
            ),
            Through::No,
        )
    }

    /// The dots of a texture that is on the card.
    pub(in crate::media) fn read_back(
        gpu: &Gpu,
        texture: &ID3D11Texture2D,
    ) -> ((u32, u32), Vec<u32>) {
        let mut read = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: A copy of a texture on its own live device; the rows that are read are as long
        // and as far apart as the card says.
        unsafe {
            texture.GetDesc(&mut read);
            read.Usage = D3D11_USAGE_STAGING;
            read.BindFlags = 0;
            read.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut copy = None;
            gpu.device()
                .CreateTexture2D(&read, None, Some(&mut copy))
                .unwrap();
            let copy = copy.unwrap();
            let turn = gpu.turn();
            turn.CopyResource(&copy, texture);
            let mut there = Default::default();
            turn.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut there))
                .unwrap();
            let rows = (0..read.Height).flat_map(|y| {
                let row = there.pData.cast::<u8>().add((y * there.RowPitch) as usize);
                std::slice::from_raw_parts(row.cast::<u32>(), read.Width as usize).to_vec()
            });
            let rows = rows.collect();
            turn.Unmap(&copy, 0);
            ((read.Width, read.Height), rows)
        }
    }

    /// What the card draws of `pieces`, dot by dot: into a picture of its own, as what a chain
    /// showed cannot be read again.
    fn drawn(layer: &mut StillLayer, size: (u32, u32), pieces: &[Piece<'_>]) -> Vec<u32> {
        let area = RectF::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        layer.show(size, area, GREY, pieces, None).unwrap();
        let paper_is = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let mut paper = None;
        // SAFETY: Makes a texture on the layer's own live device.
        unsafe {
            let device = layer.gpu.device().clone();
            device
                .CreateTexture2D(&paper_is, None, Some(&mut paper))
                .unwrap();
            let paper = paper.unwrap();
            layer.paper = Some(Paper::new(&device, &paper, size).unwrap());
            let quads = quads(size, GREY, pieces);
            layer.draw(&quads).unwrap();
            read_back(&layer.gpu, &paper).1
        }
    }

    #[test]
    fn the_card_draws_a_picture_dot_for_dot_over_the_ground_of_the_window() {
        // Without a card there is nothing to try: the window draws it itself.
        let Ok(mut layer) = StillLayer::new((1, 1)) else {
            return;
        };
        let own = |x: u32, y: u32| 0xFF_000000 | (x * 9) << 16 | (y * 7) << 8 | (x ^ y);
        let picture = tile(20, 16, own);
        let half = tile(4, 4, |_, _| 0x80_400000);
        let pieces = [
            Piece::Tile(RectF::new(10.0, 12.0, 20.0, 16.0), &picture),
            Piece::Plain(RectF::new(40.0, 0.0, 4.0, 4.0), 0x80_FFFFFF),
            Piece::Squares {
                at: RectF::new(44.0, 8.0, 8.0, 8.0),
                side: 4.0,
                colours: (0xFF_FFFFFF, 0xFF_000000),
            },
            Piece::Tile(RectF::new(12.0, 14.0, 4.0, 4.0), &half),
        ];
        let dots = drawn(&mut layer, (64, 100), &pieces);
        let at = |x: usize, y: usize| dots[y * 64 + x];
        let near = |a: u32, b: u32| {
            let far = |shift: u32| ((a >> shift & 0xFF) as i32 - (b >> shift & 0xFF) as i32).abs();
            assert!(
                [0, 8, 16, 24].into_iter().all(|s| far(s) <= 1),
                "{a:08X} {b:08X}"
            );
        };
        for y in 0..16 {
            for x in 0..20 {
                if !((2..6).contains(&x) && (2..6).contains(&y)) {
                    near(at(10 + x as usize, 12 + y as usize), own(x, y));
                }
            }
        }
        near(at(0, 0), 0xFF_202020);
        near(at(0, 99), 0xFF_606060);
        // Half of white over the ground, and half of a dark red over the picture.
        near(at(41, 1), 0xFF_909090);
        let under = own(3, 3);
        let half_of = |shift: u32| (under >> shift & 0xFF) * 127 / 255;
        near(
            at(13, 15),
            0xFF_000000 | (half_of(16) + 0x40) << 16 | half_of(8) << 8 | half_of(0),
        );
        assert_eq!(
            [at(45, 9), at(49, 9), at(45, 13), at(49, 13)],
            [0xFF_FFFFFF, 0xFF_000000, 0xFF_000000, 0xFF_FFFFFF]
        );
    }

    #[test]
    fn what_is_looked_at_stays_in_its_part_of_the_window() {
        let Ok(mut layer) = StillLayer::new((1, 1)) else {
            return;
        };
        let green = tile(8, 8, |_, _| 0xFF_00FF00);
        let pieces = [Piece::Tile(RectF::new(0.0, 0.0, 64.0, 100.0), &green)];
        let _ = drawn(&mut layer, (64, 100), &pieces);
        layer.area = RectF::new(0.0, 40.0, 50.0, 60.0);
        let quads = quads((64, 100), GREY, &pieces);
        layer.draw(&quads).unwrap();
        let paper = layer.paper.as_ref().unwrap();
        // SAFETY: The view is of a texture.
        let picture = unsafe { paper.target.GetResource() }.unwrap();
        let dots = read_back(&layer.gpu, &picture.cast().unwrap()).1;
        let at = |x: usize, y: usize| dots[y * 64 + x];
        assert_eq!([at(0, 40), at(49, 99)], [0xFF_00FF00; 2]);
        for (x, y) in [(0, 39), (50, 60), (63, 0)] {
            assert_eq!(at(x, y) >> 8 & 0xFF, at(x, y) & 0xFF, "{x} {y}: the grey of the ground");
        }
    }

    #[test]
    fn nothing_is_drawn_again_at_rest() {
        let Ok(mut layer) = StillLayer::new((1, 1)) else {
            return;
        };
        let (one, other) = (
            tile(8, 8, |_, _| 0xFF_00FF00),
            tile(8, 8, |_, _| 0xFF_FF0000),
        );
        let area = RectF::new(0.0, 40.0, 64.0, 60.0);
        let show = |layer: &mut StillLayer, tile: &Tile, side: f32| {
            let at = RectF::new(0.0, 40.0, side, side);
            layer.show((64, 100), area, GREY, &[Piece::Tile(at, tile)], None).unwrap();
        };
        // How often it drew is told by the chain itself.
        // SAFETY: Asks a live chain for a number.
        let shown = |layer: &StillLayer| unsafe { layer.chain.GetLastPresentCount() }.unwrap();
        show(&mut layer, &one, 8.0);
        let first = shown(&layer);
        show(&mut layer, &one, 8.0);
        assert_eq!(shown(&layer), first, "the same again");
        show(&mut layer, &one, 30.0);
        assert_eq!(shown(&layer), first + 1, "larger");
        show(&mut layer, &other, 30.0);
        assert_eq!(shown(&layer), first + 2, "the next frame of one that moves");
        layer.rest();
        show(&mut layer, &other, 30.0);
        assert_eq!(shown(&layer), first + 2, "still there");
    }

    #[test]
    fn a_part_that_is_not_on_the_card_is_for_the_window_to_draw() {
        let Ok(mut layer) = StillLayer::new((1, 1)) else {
            return;
        };
        let too_long = tile(1, LONGEST + 1, |_, _| 0xFF_00FF00);
        assert!(matches!(too_long.dots, Dots::Here(_)));
        let area = RectF::new(0.0, 0.0, 64.0, 60.0);
        let shown = layer.show((64, 60), area, GREY, &[Piece::Tile(area, &too_long)], None);
        assert!(shown.is_err());
    }

    /// Prints what a frame of a zoom costs on a display of 1920 by 1080.
    #[test]
    #[ignore = "it measures"]
    fn what_a_frame_costs() {
        let mut layer = StillLayer::new((1, 1)).unwrap();
        let picture = tile(1_572, 1_048, |x, y| 0xFF_000000 | (x * y));
        let area = RectF::new(0.0, 32.0, 1_920.0, 1_048.0);
        let mut took = Vec::new();
        for i in 0..240 {
            let by = 1.0 + i as f32 / 100.0;
            let at = RectF::new(-100.0 * by, 32.0 - 50.0 * by, 1_572.0 * by, 1_048.0 * by);
            let from = Instant::now();
            layer
                .show((1_920, 1_080), area, GREY, &[Piece::Tile(at, &picture)], None)
                .unwrap();
            took.push(from.elapsed());
            std::thread::sleep(Duration::from_millis(4));
        }
        took.sort();
        println!(
            "middle {:?}, one in a hundred {:?}, most {:?}",
            took[120], took[237], took[239]
        );
    }
}
