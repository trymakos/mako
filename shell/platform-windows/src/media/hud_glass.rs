//! The glass the player's controls are on, over a film, a picture or a page.
//!
//! The display's card has just drawn what is behind it, so the glass bends and blurs that very
//! picture: nothing of the screen is captured, and nobody waits for a pixel to come back. Only what a
//! piece sees around it is copied (`hud_glass.hlsl`), and at rest nothing is drawn at all.

use std::mem::size_of;

use shell_core::DockTheme;
use windows::Win32::Foundation::{E_FAIL, RECT};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE,
    D3D11_BLEND_OP_ADD, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_VIEWPORT, ID3D11BlendState,
    ID3D11Device, ID3D11DeviceContext, ID3D11RasterizerState, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{Result, s};

use crate::dock_glass::{Program, Texture, compile, compile_source};
use crate::glass_blur::{Backdrop, GlassBlur};
use crate::glass_menu::gpu::{GlassTile, MAX_GLASS_TILES, MenuMaterial, is_warm, menu_program};
use crate::glass_plate::{GlassPlate, PlateLook, material_of};

pub(super) const HUD_GLASS_HLSL: &str = include_str!("hud_glass.hlsl");

/// Pieces of glass that come and go together, near enough to one another to be seen at once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pane {
    pub tiles: Vec<GlassTile>,
    /// How much of it is there, `0..=1`.
    pub shown: f32,
}

/// All the glass there is over a film or a picture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HudLook {
    pub theme: DockTheme,
    pub scale: f32,
    /// Behind what is not opaque: `0xRRGGBB`.
    pub ground: u32,
    pub panes: Vec<Pane>,
}

impl HudLook {
    /// Nothing of it is to be seen.
    pub(crate) fn is_empty(&self) -> bool {
        self.panes.iter().all(|pane| pane.shown <= 0.0 || pane.tiles.is_empty())
    }
}

/// `cbuffer Room` of the shader.
#[repr(C, align(16))]
struct Room {
    from: [f32; 4],
    ground: [f32; 4],
}

/// Where what a pane sees is, and where it goes in the small picture, both by their top left.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    at: (u32, u32),
}

impl Place {
    /// Around `tiles`, with no place in the picture yet.
    fn around(tiles: &[GlassTile], reach: f32) -> Self {
        let far = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let [l, t, r, b] = tiles.iter().fold(far, |[l, t, r, b], tile| {
            let ([x, y], [w, h]) = (tile.center, tile.half_size);
            [l.min(x - w), t.min(y - h), r.max(x + w), b.max(y + h)]
        });
        let (left, top) = ((l - reach).floor() as i32, (t - reach).floor() as i32);
        Self {
            left,
            top,
            width: ((r + reach).ceil() as i32 - left).max(1) as u32,
            height: ((b + reach).ceil() as i32 - top).max(1) as u32,
            at: (0, 0),
        }
    }

    /// The part of something of `size` it is in, if any is.
    fn cut(&self, size: (u32, u32)) -> Option<RECT> {
        let cut = RECT {
            left: self.left.max(0),
            top: self.top.max(0),
            right: (self.left + self.width as i32).min(size.0 as i32),
            bottom: (self.top + self.height as i32).min(size.1 as i32),
        };
        (cut.left < cut.right && cut.top < cut.bottom).then_some(cut)
    }
}

/// Finds each of `places` one of its own in the picture, the tallest first and side by side as far as
/// the widest goes. Tells how much of the picture that takes.
fn pack(places: &mut [Place]) -> (u32, u32) {
    let across = places.iter().map(|place| place.width).max().unwrap_or(0);
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(places[i].height));
    let (mut x, mut y, mut high) = (0, 0, 0);
    for i in order {
        let place = &mut places[i];
        if x + place.width > across {
            (x, y, high) = (0, y + high, 0);
        }
        place.at = (x, y);
        x += place.width;
        high = high.max(place.height);
    }
    (across, y + high)
}

/// What is behind all the pieces.
struct Behind {
    size: (u32, u32),
    picture: Texture,
    target: ID3D11RenderTargetView,
    blur: GlassBlur,
}

impl Behind {
    fn new(device: &ID3D11Device, size: (u32, u32)) -> Result<Self> {
        let bind = D3D11_BIND_RENDER_TARGET.0;
        let picture = Texture::with_format(device, size, DXGI_FORMAT_B8G8R8A8_UNORM, bind)?;
        let mut target = None;
        // SAFETY: The texture was made just above to be drawn on.
        unsafe { device.CreateRenderTargetView(&picture.texture, None, Some(&mut target))? };
        let target = target.ok_or(E_FAIL)?;
        let blur = GlassBlur::new(device, size)?;
        Ok(Self { size, picture, target, blur })
    }

    /// Whether `used` goes in it, and it is not much too large for that.
    fn suits(&self, used: (u32, u32)) -> bool {
        let is = |side: u32, used: u32| side >= used && side <= used * 2 + Self::STEP;
        is(self.size.0, used.0) && is(self.size.1, used.1)
    }

    /// It grows by so much, so that a window that is being made larger does not have a new one with
    /// each frame.
    const STEP: u32 = 128;

    const fn room_for(used: (u32, u32)) -> (u32, u32) {
        (
            used.0.next_multiple_of(Self::STEP),
            used.1.next_multiple_of(Self::STEP),
        )
    }
}

/// What the glass is drawn over: something of the card's that was drawn a moment ago.
pub(crate) struct Paper {
    size: (u32, u32),
    pub(crate) target: ID3D11RenderTargetView,
    seen: ID3D11ShaderResourceView,
}

impl Paper {
    /// `picture` is one that can be both drawn on and read.
    pub(crate) fn new(device: &ID3D11Device, picture: &ID3D11Texture2D, size: (u32, u32)) -> Result<Self> {
        let (mut target, mut seen) = (None, None);
        // SAFETY: Whole views of a live texture of this device.
        unsafe {
            device.CreateRenderTargetView(picture, None, Some(&mut target))?;
            device.CreateShaderResourceView(picture, None, Some(&mut seen))?;
        }
        Ok(Self { size, target: target.ok_or(E_FAIL)?, seen: seen.ok_or(E_FAIL)? })
    }
}

/// The glass over something the card draws, and how it is now.
#[derive(Default)]
pub(crate) struct Hud {
    glass: Option<HudGlass>,
    look: Option<HudLook>,
    /// The card did not do it once, and is not asked again.
    is_refused: bool,
}

impl Hud {
    /// It is as `look` has it from the next frame on, its places from the corner of what it is over.
    /// Tells whether there is something to be drawn anew for that: another look than now, or the
    /// first one the card can do.
    pub(crate) fn set(&mut self, look: Option<HudLook>) -> bool {
        let look = look.filter(|look| !look.is_empty());
        let is_first = look.is_some() && self.glass.is_none() && self.can_be_drawn();
        let is_other = look != self.look;
        self.look = look;
        is_other || is_first
    }

    /// Whether the card draws it, or would. Until the display's driver has what it makes of the glass
    /// it does not: with a new build that takes it more than a second, and nobody is to wait for it.
    pub(crate) fn can_be_drawn(&self) -> bool {
        !self.is_refused && (self.glass.is_some() || is_warm())
    }

    /// Makes what it is drawn with, before the turn it is drawn in.
    pub(crate) fn prepare(&mut self, device: &ID3D11Device) {
        if self.look.is_some() && self.glass.is_none() && self.can_be_drawn() {
            self.glass = HudGlass::new(device).ok();
            self.is_refused = self.glass.is_none();
        }
    }

    /// Lays it over what is on `paper`.
    pub(crate) fn lay(&mut self, turn: &ID3D11DeviceContext, paper: &Paper) {
        if let (Some(look), Some(glass)) = (&self.look, &mut self.glass)
            && glass.draw(turn, paper, look).is_err()
        {
            (self.glass, self.is_refused) = (None, true);
        }
    }

    /// Lets go of the picture it draws with.
    pub(crate) fn rest(&mut self) {
        if let Some(glass) = &mut self.glass {
            glass.behind = None;
        }
    }
}

struct HudGlass {
    device: ID3D11Device,
    glass: Program,
    copy: Program,
    over: ID3D11BlendState,
    cut: ID3D11RasterizerState,
    behind: Option<Behind>,
    turn: u32,
}

impl HudGlass {
    /// For what is drawn with `device`.
    fn new(device: &ID3D11Device) -> Result<Self> {
        let glass = menu_program(device)?;
        let vertex = compile(s!("dock_vertex"), s!("vs_4_0"))?;
        let pixel = compile_source(HUD_GLASS_HLSL, s!("hud_glass.hlsl"), s!("room_ps"), s!("ps_4_0"))?;
        let copy = Program::from_shaders(device, &vertex, &pixel, size_of::<Room>() as u32)?;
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
        let raster = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            ScissorEnable: true.into(),
            ..Default::default()
        };
        let (mut over, mut cut) = (None, None);
        // SAFETY: States of this device, described in full.
        unsafe {
            device.CreateBlendState(&blend, Some(&mut over))?;
            device.CreateRasterizerState(&raster, Some(&mut cut))?;
        }
        Ok(Self {
            device: device.clone(),
            glass,
            copy,
            over: over.ok_or(E_FAIL)?,
            cut: cut.ok_or(E_FAIL)?,
            behind: None,
            turn: 0,
        })
    }

    /// Lays the glass over what is on `paper`, whose corner its places are from. It is this thread's
    /// turn to draw (`Gpu::turn`).
    fn draw(&mut self, turn: &ID3D11DeviceContext, paper: &Paper, look: &HudLook) -> Result<()> {
        let reach = GlassPlate::REACH * look.scale;
        let seen = look.panes.iter().filter(|pane| pane.shown > 0.0 && !pane.tiles.is_empty());
        let (panes, mut places): (Vec<_>, Vec<_>) = seen
            .flat_map(|pane| pane.tiles.chunks(MAX_GLASS_TILES).map(|tiles| (tiles, pane.shown)))
            .map(|(tiles, shown)| ((tiles, shown), Place::around(tiles, reach)))
            .filter(|(_, place)| place.cut(paper.size).is_some())
            .unzip();
        if panes.is_empty() {
            return Ok(());
        }
        let used = pack(&mut places);
        if !self.behind.as_ref().is_some_and(|behind| behind.suits(used)) {
            self.behind = None;
            self.behind = Some(Behind::new(&self.device, Behind::room_for(used))?);
        }
        self.turn = self.turn.wrapping_add(1);
        let behind = self.behind.as_mut().ok_or(E_FAIL)?;
        let ground = [16, 8, 0].map(|shift| (look.ground >> shift & 0xFF) as f32 / 255.0);
        // SAFETY: Everything bound is alive and of this device, for as long as the turn is; what is
        // drawn on is never read at the same time.
        unsafe {
            turn.OMSetBlendState(None, None, u32::MAX);
            turn.RSSetState(None);
            turn.OMSetRenderTargets(Some(&[Some(behind.target.clone())]), None);
            Self::bind(turn, &self.copy);
            turn.PSSetShaderResources(0, Some(&[Some(paper.seen.clone())]));
            for place in &places {
                let room = Room {
                    from: [
                        place.left as f32 - place.at.0 as f32,
                        place.top as f32 - place.at.1 as f32,
                        1.0 / paper.size.0 as f32,
                        1.0 / paper.size.1 as f32,
                    ],
                    ground: [ground[0], ground[1], ground[2], 1.0],
                };
                turn.UpdateSubresource(&self.copy.constants, 0, None, (&raw const room).cast(), 0, 0);
                turn.RSSetViewports(Some(&[viewport(place.at, (place.width, place.height))]));
                turn.Draw(3, 0);
            }
            turn.PSSetShaderResources(0, Some(&[None]));
            turn.OMSetRenderTargets(None, None);
        }
        let backdrop = Backdrop { view: &behind.picture.view, size: behind.size, used, turn: self.turn };
        for ((tiles, shown), place) in panes.into_iter().zip(&places) {
            let Some(cut) = place.cut(paper.size) else { continue };
            // What goes by behind is not known ahead: as for the busiest there is.
            let mut material = material_of(&plate(look), 1.0, tiles);
            material.shown(shown);
            let from = [place.left as f32 - place.at.0 as f32, place.top as f32 - place.at.1 as f32];
            let end = [(place.at.0 + place.width) as f32, (place.at.1 + place.height) as f32];
            material.over_room(behind.size, from, end);
            let wide = material.blur_wanted().map(|deviation| {
                let view = behind.blur.of(turn, &backdrop, deviation);
                material.blurred(behind.blur.scale());
                view
            });
            // SAFETY: As above.
            unsafe {
                let constants: *const MenuMaterial = &raw const material;
                turn.UpdateSubresource(&self.glass.constants, 0, None, constants.cast(), 0, 0);
                turn.RSSetViewports(Some(&[viewport((0, 0), paper.size)]));
                turn.RSSetState(&self.cut);
                turn.RSSetScissorRects(Some(&[cut]));
                turn.OMSetRenderTargets(Some(&[Some(paper.target.clone())]), None);
                turn.OMSetBlendState(&self.over, None, u32::MAX);
                Self::bind(turn, &self.glass);
                let views = [Some(behind.picture.view.clone()), None, wide, None];
                turn.PSSetShaderResources(0, Some(&views));
                turn.Draw(3, 0);
                turn.PSSetShaderResources(0, Some(&[None, None, None, None]));
                turn.OMSetBlendState(None, None, u32::MAX);
                turn.RSSetState(None);
            }
        }
        Ok(())
    }

    /// # Safety
    /// It is this thread's turn to draw with `turn`, which is of the device `program` is of.
    unsafe fn bind(turn: &ID3D11DeviceContext, program: &Program) {
        // SAFETY: As said above.
        unsafe {
            turn.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            turn.VSSetShader(&program.vertex, None);
            turn.PSSetShader(&program.pixel, None);
            turn.PSSetConstantBuffers(0, Some(&[Some(program.constants.clone())]));
            turn.PSSetSamplers(0, Some(&[Some(program.sampler.clone())]));
        }
    }
}

const fn viewport((x, y): (u32, u32), (width, height): (u32, u32)) -> D3D11_VIEWPORT {
    D3D11_VIEWPORT {
        TopLeftX: x as f32,
        TopLeftY: y as f32,
        Width: width as f32,
        Height: height as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    }
}

/// Control Center's glass, with nothing of its own.
fn plate(look: &HudLook) -> PlateLook {
    PlateLook {
        theme: look.theme.clone(),
        scale: look.scale,
        depth: 1.0,
        blur: None,
        dye: [0.0; 4],
        even: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use shell_core::DockThemeMode;
    use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

    use super::*;
    use crate::gpu::Gpu;
    use crate::media::still_layer::tests::read_back;

    fn round(x: f32, y: f32, radius: f32) -> GlassTile {
        GlassTile { center: [x, y], half_size: [radius, radius], radius, lift: 0.0 }
    }

    #[test]
    fn what_each_piece_sees_has_a_place_of_its_own() {
        let place = |width, height| Place { left: -9, top: 5, width, height, at: (0, 0) };
        let mut places = [place(300, 40), place(100, 90), place(120, 60), place(100, 60), place(90, 30)];
        let used = pack(&mut places);
        assert_eq!(used.0, 300);
        for (i, a) in places.iter().enumerate() {
            assert!(a.at.0 + a.width <= used.0 && a.at.1 + a.height <= used.1, "{a:?}");
            for b in &places[..i] {
                let beside = a.at.0 >= b.at.0 + b.width || b.at.0 >= a.at.0 + a.width;
                let below = a.at.1 >= b.at.1 + b.height || b.at.1 >= a.at.1 + a.height;
                assert!(beside || below, "{a:?} {b:?}");
            }
        }
        assert!(used.1 < 40 + 90 + 60 + 60 + 30, "side by side where they go: {}", used.1);
        assert_eq!(pack(&mut []), (0, 0));
    }

    #[test]
    fn the_picture_behind_is_not_made_anew_for_each_size() {
        assert_eq!(Behind::room_for((900, 300)), (1024, 384));
        assert_eq!(Behind::room_for((1024, 384)), (1024, 384));
    }

    /// `paint` in a picture of 400 by 300, and the glass over it.
    fn drawn(paint: impl Fn(u32, u32) -> u32, look: &HudLook) -> Option<Vec<u32>> {
        let gpu = Gpu::shared(None)?;
        let (w, h) = (400u32, 300u32);
        let dots: Vec<u32> = (0..w * h).map(|i| paint(i % w, i / w)).collect();
        let picture_is = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let filled = D3D11_SUBRESOURCE_DATA { pSysMem: dots.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 };
        let mut picture = None;
        // SAFETY: As many dots as the texture has are read during the call.
        unsafe { gpu.device().CreateTexture2D(&picture_is, Some(&filled), Some(&mut picture)) }.unwrap();
        let picture = picture.unwrap();
        let paper = Paper::new(gpu.device(), &picture, (w, h)).unwrap();
        let mut glass = HudGlass::new(gpu.device()).unwrap();
        glass.draw(&gpu.turn(), &paper, look).unwrap();
        Some(read_back(&gpu, &picture).1)
    }

    fn look(panes: Vec<Pane>) -> HudLook {
        HudLook { theme: DockTheme::from_mode(DockThemeMode::Dark), scale: 1.0, ground: 0x20_20_20, panes }
    }

    #[test]
    fn the_glass_bends_and_blurs_what_is_under_it_and_nothing_else() {
        // Stripes, which a blur evens out.
        let stripes = |x: u32, _: u32| if (x / 4).is_multiple_of(2) { 0xFF_E0E0E0 } else { 0xFF_202020 };
        let panes = vec![
            Pane { tiles: vec![round(60.0, 60.0, 38.0), round(150.0, 60.0, 26.0)], shown: 1.0 },
            // Half of it past the edge of the window.
            Pane { tiles: vec![round(400.0, 250.0, 40.0)], shown: 1.0 },
        ];
        let Some(dots) = drawn(stripes, &look(panes.clone())) else { return };
        let at = |x: u32, y: u32| dots[(y * 400 + x) as usize];
        let bright = |x, y| (at(x, y) >> 8 & 0xFF) as i32;
        // A stripe apart is as far as from light to dark. A smooth run, as to the window's edge, is not.
        let stripy = |y: u32, from: u32| (from..from + 12).map(|x| (bright(x, y) - bright(x + 4, y)).abs()).max();
        for (y, from) in [(60, 52), (60, 142), (250, 380)] {
            let step = stripy(y, from).unwrap();
            assert!(step < 24, "stripes are left at {from}, {y}: {step}");
        }
        for (x, y) in [(300, 60), (200, 200), (5, 290), (240, 10)] {
            assert_eq!(at(x, y), stripes(x, y), "not touched at {x}, {y}");
        }
        let half = panes.into_iter().map(|pane| Pane { shown: 0.5, ..pane }).collect();
        let half = drawn(stripes, &look(half)).unwrap();
        let mixed = (half[60 * 400 + 56] >> 8 & 0xFF) as i32;
        let between = (bright(56, 60) + (stripes(56, 60) >> 8 & 0xFF) as i32) / 2;
        assert!((mixed - between).abs() <= 6, "half there: {mixed} for {between}");
        let gone = drawn(stripes, &look(vec![Pane { tiles: vec![round(60.0, 60.0, 38.0)], shown: 0.0 }])).unwrap();
        assert!((0..400 * 300).all(|i| gone[i as usize] == stripes(i % 400, i / 400)));
    }

    #[test]
    fn what_is_behind_a_clear_picture_is_the_ground() {
        let look = look(vec![Pane { tiles: vec![round(200.0, 150.0, 60.0)], shown: 1.0 }]);
        let Some(clear) = drawn(|_, _| 0, &look) else { return };
        let opaque = drawn(|_, _| 0xFF_202020, &look).unwrap();
        let (a, b) = (clear[150 * 400 + 200], opaque[150 * 400 + 200]);
        let far = |shift: u32| ((a >> shift & 0xFF) as i32 - (b >> shift & 0xFF) as i32).abs();
        assert!([0, 8, 16, 24].into_iter().all(|shift| far(shift) <= 1), "{a:08X} {b:08X}");
    }
}
