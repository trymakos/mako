//! What is behind a macOS menu as macOS 27.2's glass reads it (QuartzCore's variable blur, read
//! from `variable_blur_downsample_compute` and `glass_background`): the backdrop at a texel a
//! point, halved again and again through a Gaussian of thirteen taps, and each pixel of the glass
//! takes the level its own blur calls for, between two of them. Made once per backdrop, so a still
//! picture costs nothing.

use std::sync::OnceLock;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::{
    D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_SRV_DIMENSION_TEXTURE2D, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_COMPARISON_NEVER,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_RENDER_TARGET_VIEW_DESC,
    D3D11_RENDER_TARGET_VIEW_DESC_0, D3D11_RTV_DIMENSION_TEXTURE2D, D3D11_SAMPLER_DESC,
    D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_TEX2D_RTV,
    D3D11_TEX2D_SRV, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_VIEWPORT, ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11SamplerState,
    ID3D11ShaderResourceView,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC};
use windows::core::{Error, Result, s};

use crate::dock_glass::{Program, compile, compile_source};
use crate::gpu::Gpu;

/// Levels at most: the widest blur a menu's glass asks for (100 points, with transparency reduced)
/// reads between the seventh and the eighth.
const MOST_LEVELS: u32 = 8;

/// The level a blur of `radius` points reads, as macOS 27's glass picks it: the same as `level_of`
/// in `mac_menu.hlsl`.
pub(crate) fn level_of(radius: f32) -> f32 {
    let r = if radius < 2.0 { radius * 0.5 + 1.0 } else { radius };
    r.log2().max(0.0)
}

/// The variance, in points squared, of what level `level` holds: each halving adds four of the
/// texels it starts from, squared, and reading it between its texels spreads it by one of its own.
fn variance_of(level: u32) -> f32 {
    let texel = (1u32 << level) as f32;
    4.0 * (texel * texel - 1.0) / 3.0 + texel * texel / 6.0
}

/// How far a blur of `radius` points spreads what is behind: the deviation of the Gaussian nearest
/// to it, in points. For what cannot read the pyramid (the compositor's blur).
pub(crate) fn deviation_of(radius: f32) -> f32 {
    let level = level_of(radius);
    let low = level.floor();
    let part = level - low;
    let low = low as u32;
    (variance_of(low) * (1.0 - part) + variance_of(low + 1) * part).sqrt()
}

#[repr(C, align(16))]
struct Pass {
    texel: [f32; 4],
    crop: [f32; 4],
}

static SHADERS: OnceLock<Result<[ID3DBlob; 3]>> = OnceLock::new();

fn shaders() -> Result<&'static [ID3DBlob; 3]> {
    const HLSL: &str = include_str!("mac_pyramid.hlsl");
    SHADERS
        .get_or_init(|| {
            let ours = |entry| compile_source(HLSL, s!("mac_pyramid.hlsl"), entry, s!("ps_4_0"));
            Ok([
                compile(s!("dock_vertex"), s!("vs_4_0"))?,
                ours(s!("pyramid_first"))?,
                ours(s!("pyramid_halve"))?,
            ])
        })
        .as_ref()
        .map_err(|error| Error::new(error.code(), error.message()))
}

fn programs(device: &ID3D11Device) -> Result<[Program; 2]> {
    let [vertex, first, halve] = shaders()?;
    let program = |pixel| Program::from_shaders(device, vertex, pixel, size_of::<Pass>() as u32);
    Ok([program(first)?, program(halve)?])
}

/// Gets its shaders ahead, on a thread, for `gpu` to draw with.
pub(crate) fn prewarm(gpu: Option<&Gpu>) {
    if let Some(gpu) = gpu
        && let Ok([first, halve]) = programs(gpu.device())
    {
        gpu.keep(first);
        gpu.keep(halve);
    }
}

/// The desktop behind a menu: a texture `size` pixels large, of which the crop `region` pixels
/// large (upright) holds it, turned `rotation` quarter turns. `turn` goes up with each new one.
pub(crate) struct Desktop<'a> {
    pub(crate) view: &'a ID3D11ShaderResourceView,
    pub(crate) size: (u32, u32),
    pub(crate) region: (u32, u32),
    pub(crate) rotation: u32,
    pub(crate) turn: u32,
}

/// Level 0's size for a crop of `region` pixels at `dpi` pixels a point.
fn base_of((w, h): (u32, u32), dpi: f32) -> (u32, u32) {
    let points = |side: u32| ((side as f32 / dpi).ceil() as u32).max(1);
    (points(w), points(h))
}

fn levels_of((w, h): (u32, u32)) -> u32 {
    (w.min(h).max(1).ilog2() + 1).min(MOST_LEVELS)
}

/// The pyramid behind one menu.
pub(crate) struct Pyramid {
    first: Program,
    halve: Program,
    /// Reads between texels and between levels, the edge repeated past it.
    sampler: ID3D11SamplerState,
    base: (u32, u32),
    all: ID3D11ShaderResourceView,
    levels: Vec<(ID3D11RenderTargetView, ID3D11ShaderResourceView)>,
    /// What it holds: which desktop, turned how, at what scale.
    done: Option<(u32, (u32, u32), u32, f32)>,
}

impl Pyramid {
    pub(crate) fn new(device: &ID3D11Device, region: (u32, u32), dpi: f32) -> Result<Self> {
        let [first, halve] = programs(device)?;
        let base = base_of(region, dpi);
        let count = levels_of(base);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: base.0,
            Height: base.1,
            MipLevels: count,
            ArraySize: 1,
            // Finer steps than the screen's, or soft gradients come out in bands.
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            ..Default::default()
        };
        let view = |first_level: u32, levels: u32| D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: first_level, MipLevels: levels },
            },
        };
        let (mut texture, mut all, mut sampler) = (None, None, None);
        let mut levels = Vec::with_capacity(count as usize);
        // SAFETY: A texture of this device, and views of the levels it was made with.
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            let texture = texture.as_ref().ok_or(E_FAIL)?;
            device.CreateShaderResourceView(texture, Some(&view(0, count)), Some(&mut all))?;
            for level in 0..count {
                let target = D3D11_RENDER_TARGET_VIEW_DESC {
                    Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
                    ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_RENDER_TARGET_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_RTV { MipSlice: level },
                    },
                };
                let (mut drawn, mut read) = (None, None);
                device.CreateRenderTargetView(texture, Some(&target), Some(&mut drawn))?;
                device.CreateShaderResourceView(texture, Some(&view(level, 1)), Some(&mut read))?;
                levels.push((drawn.ok_or(E_FAIL)?, read.ok_or(E_FAIL)?));
            }
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxAnisotropy: 1,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
        }
        Ok(Self {
            first,
            halve,
            sampler: sampler.ok_or(E_FAIL)?,
            base,
            all: all.ok_or(E_FAIL)?,
            levels,
            done: None,
        })
    }

    pub(crate) fn fits(&self, region: (u32, u32), dpi: f32) -> bool {
        self.base == base_of(region, dpi)
    }

    /// From a place in the crop's pixels to one in the pyramid, which is upright.
    pub(crate) fn scale(&self, dpi: f32) -> [f32; 2] {
        [self.base.0, self.base.1].map(|side| 1.0 / (side as f32 * dpi))
    }

    pub(crate) fn sampler(&self) -> &ID3D11SamplerState {
        &self.sampler
    }

    /// The pyramid of `desktop`, at `dpi` pixels a point: every level of it, to be read with
    /// `sampler`.
    pub(crate) fn of(
        &mut self,
        context: &ID3D11DeviceContext,
        desktop: &Desktop<'_>,
        dpi: f32,
    ) -> ID3D11ShaderResourceView {
        let holds = (desktop.turn, desktop.region, desktop.rotation, dpi);
        if self.done != Some(holds) {
            self.done = Some(holds);
            let crop = [desktop.region.0 as f32, desktop.region.1 as f32, dpi, desktop.rotation as f32];
            for level in 0..self.levels.len() {
                let size = ((self.base.0 >> level).max(1), (self.base.1 >> level).max(1));
                let pass = Pass {
                    texel: [
                        1.0 / size.0 as f32,
                        1.0 / size.1 as f32,
                        1.0 / desktop.size.0 as f32,
                        1.0 / desktop.size.1 as f32,
                    ],
                    crop,
                };
                let (program, from) = match level {
                    0 => (&self.first, desktop.view),
                    _ => (&self.halve, &self.levels[level - 1].1),
                };
                draw(context, program, from, &self.sampler, &self.levels[level].0, size, &pass);
            }
        }
        self.all.clone()
    }
}

fn draw(
    c: &ID3D11DeviceContext,
    program: &Program,
    from: &ID3D11ShaderResourceView,
    sampler: &ID3D11SamplerState,
    to: &ID3D11RenderTargetView,
    size: (u32, u32),
    pass: &Pass,
) {
    // SAFETY: The surface's immediate context on its own thread, with resources of its device;
    // whoever draws next binds its own.
    unsafe {
        c.UpdateSubresource(&program.constants, 0, None, std::ptr::from_ref(pass).cast(), 0, 0);
        c.RSSetViewports(Some(&[D3D11_VIEWPORT {
            Width: size.0 as f32,
            Height: size.1 as f32,
            MaxDepth: 1.0,
            ..Default::default()
        }]));
        c.OMSetRenderTargets(Some(&[Some(to.clone())]), None);
        c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c.VSSetShader(&program.vertex, None);
        c.PSSetShader(&program.pixel, None);
        c.PSSetConstantBuffers(0, Some(&[Some(program.constants.clone())]));
        c.PSSetSamplers(0, Some(&[Some(sampler.clone())]));
        c.PSSetShaderResources(0, Some(&[Some(from.clone())]));
        c.Draw(3, 0);
        c.PSSetShaderResources(0, Some(&[None]));
        c.OMSetRenderTargets(None, None);
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
        D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA, D3D11_USAGE_STAGING, D3D11CreateDevice,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

    use super::*;

    #[test]
    fn the_level_of_a_blur_is_macs() {
        assert_eq!(level_of(16.0), 4.0);
        assert_eq!(level_of(8.0), 3.0);
        assert!((level_of(1.0) - 1.5_f32.log2()).abs() < 1e-6);
        assert_eq!(level_of(0.0), 0.0);
    }

    #[test]
    fn a_menus_blur_spreads_about_as_far_as_its_radius() {
        // Two levels up, one apart: a blur of 8 texels and one of 16.
        assert!((deviation_of(8.0) - 9.73).abs() < 0.05, "{}", deviation_of(8.0));
        assert!((deviation_of(16.0) - 19.5).abs() < 0.2, "{}", deviation_of(16.0));
    }

    fn half(bits: u16) -> f32 {
        let exponent = i32::from(bits >> 10 & 0x1f);
        let fraction = f32::from(bits & 0x3ff);
        let value = match exponent {
            0 => fraction * 2f32.powi(-24),
            _ => (fraction / 1024.0 + 1.0) * 2f32.powi(exponent - 15),
        };
        if bits >> 15 == 1 { -value } else { value }
    }

    /// The red of the middle row of level `level`.
    fn row(device: &ID3D11Device, context: &ID3D11DeviceContext, pyramid: &Pyramid, level: u32) -> Vec<f32> {
        let (width, height) = ((pyramid.base.0 >> level).max(1), (pyramid.base.1 >> level).max(1));
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let mut staging = None;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: A staging copy of one level, read while mapped and then let go of.
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut staging)).unwrap();
            let staging = staging.unwrap();
            let whole = pyramid.all.GetResource().unwrap();
            context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &whole, level, None);
            context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).unwrap();
            let start = mapped.pData.cast::<u8>().add((height / 2 * mapped.RowPitch) as usize);
            let pixels = std::slice::from_raw_parts(start.cast::<u16>(), width as usize * 4);
            let row = pixels.chunks(4).map(|pixel| half(pixel[0])).collect();
            context.Unmap(&staging, 0);
            row
        }
    }

    /// The next level of a row, as the Mac's kernel has it: across a vertical step only where
    /// each tap stands to the side counts, so its thirteen are five here, a texel of the new level
    /// apart, each between two texels of the old one.
    fn halved(row: &[f32]) -> Vec<f32> {
        let (centre, near, far) = (0.1054688 + 2.0 * (0.09021 + 0.0563354), 0.09021 + 2.0 * 0.0770874, 0.0563354);
        let at = |i: i64| row[i.clamp(0, row.len() as i64 - 1) as usize];
        let tap = |i: i64| 0.5 * (at(i) + at(i + 1));
        (0..row.len() as i64 / 2)
            .map(|i| {
                let j = 2 * i;
                centre * tap(j) + near * (tap(j - 2) + tap(j + 2)) + far * (tap(j - 4) + tap(j + 4))
            })
            .collect()
    }

    /// A step from black to white, halved as the Mac does it: each level holds what its kernel
    /// makes of the one before, and spreads the step as far.
    #[test]
    fn each_level_is_what_macos_kernel_makes_of_the_one_before() {
        let (mut device, mut context) = (None, None);
        // SAFETY: A software device of its own, with no window.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                Default::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
        }
        let (device, context) = (device.unwrap(), context.unwrap());
        let side = 512u32;
        let pixels: Vec<u32> = (0..side * side)
            .map(|i| if i % side < side / 2 { 0xFF00_0000 } else { 0xFFFF_FFFF })
            .collect();
        let desc = D3D11_TEXTURE2D_DESC {
            Width: side,
            Height: side,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: side * 4,
            SysMemSlicePitch: 0,
        };
        let (mut texture, mut view) = (None, None);
        // SAFETY: The pixels live for the call, and fill the texture.
        unsafe {
            device.CreateTexture2D(&desc, Some(&data), Some(&mut texture)).unwrap();
            device.CreateShaderResourceView(texture.as_ref().unwrap(), None, Some(&mut view)).unwrap();
        }
        let view = view.unwrap();
        // Two pixels a point, as on the Mac's screen.
        let mut pyramid = Pyramid::new(&device, (side, side), 2.0).unwrap();
        let desktop = Desktop {
            view: &view,
            size: (side, side),
            region: (side, side),
            rotation: 0,
            turn: 1,
        };
        pyramid.of(&context, &desktop, 2.0);
        let mut wanted: Vec<f32> = (0..side / 2).map(|i| if i < side / 4 { 0.0 } else { 1.0 }).collect();
        for level in 0..=5 {
            let values = row(&device, &context, &pyramid, level);
            assert_eq!(values.len(), wanted.len(), "level {level}");
            for (i, (value, wanted)) in values.iter().zip(&wanted).enumerate() {
                assert!((value - wanted).abs() < 0.004, "level {level}, texel {i}: {value} for {wanted}");
            }
            wanted = halved(&wanted);
        }
    }
}
