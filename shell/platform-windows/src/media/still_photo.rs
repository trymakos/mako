//! A large picture that is whole on the display's card and nowhere else. A photo of 24 million dots
//! takes 96 MB: it goes there a band at a time as it is read, and the parts that show are made there
//! too (`still_layer.hlsl`). A picture that moves goes there a frame at a time, of any size.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Arc;
use std::time::Duration;

use media_core::look::Part;
use media_core::pictures::{Glance, Picture, Through, Way, way};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX,
    D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_WRITE, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_WRITE,
    D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    D3D11_VIEWPORT, ID3D11Buffer, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;
use windows::core::s;

use crate::dock_glass::{blob_bytes, compile_source};
use crate::gpu::Gpu;
use crate::media::still_layer::{LONGEST, OnCard, STILL_LAYER_HLSL};

/// From this many dots on (8 MB) a picture is not kept whole in memory when it can be on the card.
pub(crate) const LARGE_FROM: u64 = 2_000_000;
/// How many dots a band has at most (2 MB), whatever its shape.
pub(crate) const BAND: u32 = 1 << 19;

/// `cbuffer Cut` of the shader.
#[repr(C)]
#[derive(Clone, Copy)]
struct Cut {
    step_by: [f32; 2],
    part_from: [f32; 2],
    all: [f32; 2],
    way: f32,
    unused: f32,
}

const _: () = assert!(size_of::<Cut>().is_multiple_of(16));

/// Where a band waits for the card to take it. There are two: one is filled as the other goes.
struct Stage {
    texture: ID3D11Texture2D,
    size: (u32, u32),
}

/// What a part is made on. Once nobody shows it any more, the next one is.
struct Paper {
    size: (u32, u32),
    view: ID3D11ShaderResourceView,
    target: ID3D11RenderTargetView,
    in_use: Arc<()>,
}

pub(crate) struct Photo {
    gpu: Gpu,
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
    stages: [Option<Stage>; 2],
    vertices: ID3D11VertexShader,
    cuts: ID3D11PixelShader,
    numbers: ID3D11Buffer,
    papers: Vec<Paper>,
    glance: Glance,
}

fn texture_is((width, height): (u32, u32)) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    }
}

impl Photo {
    /// Room for a picture `size` large. `None` if there is no card, or none that takes it.
    pub(crate) fn new(size: (u32, u32)) -> Option<Self> {
        if size.0 == 0 || size.1 == 0 || size.0.max(size.1) > LONGEST {
            return None;
        }
        let gpu = Gpu::shared(None)?;
        let compiled = |entry, profile| {
            compile_source(STILL_LAYER_HLSL, s!("still_layer.hlsl"), entry, profile).ok()
        };
        let vertex_code = compiled(s!("cut_vs"), s!("vs_4_0"))?;
        let dot_code = compiled(s!("cut_ps"), s!("ps_4_0"))?;
        let numbers_are = D3D11_BUFFER_DESC {
            ByteWidth: size_of::<Cut>() as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let (mut texture, mut view) = (None, None);
        let (mut vertices, mut cuts, mut numbers) = (None, None, None);
        let device = gpu.device();
        // SAFETY: Each call makes one object of a live device from a description that outlives it.
        unsafe {
            device
                .CreateTexture2D(&texture_is(size), None, Some(&mut texture))
                .ok()?;
            device
                .CreateShaderResourceView(texture.as_ref()?, None, Some(&mut view))
                .ok()?;
            device
                .CreateVertexShader(blob_bytes(&vertex_code), None, Some(&mut vertices))
                .ok()?;
            device
                .CreatePixelShader(blob_bytes(&dot_code), None, Some(&mut cuts))
                .ok()?;
            device
                .CreateBuffer(&numbers_are, None, Some(&mut numbers))
                .ok()?;
        }
        Some(Self {
            texture: texture?,
            view: view?,
            size,
            stages: [None, None],
            vertices: vertices?,
            cuts: cuts?,
            numbers: numbers?,
            papers: Vec::new(),
            glance: Glance::at(size.0 as usize * size.1 as usize),
            gpu,
        })
    }

    /// Takes a picture that is here already.
    pub(crate) fn of(picture: &Picture) -> Option<Self> {
        let mut made = Self::new((picture.width, picture.height))?;
        made.shows(picture)?;
        Some(made)
    }

    /// Takes another picture as large, in place of the one before.
    pub(crate) fn shows(&mut self, picture: &Picture) -> Option<()> {
        self.glance = Glance::at(picture.pixels.len());
        let wide = picture.width as usize;
        let rows = (BAND as usize / wide).max(1);
        let mut top = 0;
        for dots in picture.pixels.chunks(rows * wide) {
            let high = (dots.len() / wide) as u32;
            self.put(dots, (0, top), (picture.width, high))?;
            top += high;
        }
        Some(())
    }

    /// Takes the dots of a part `size` large there, to stand from `at` on.
    pub(crate) fn put(&mut self, dots: &[u32], at: (u32, u32), size: (u32, u32)) -> Option<()> {
        let fits = at.0 + size.0 <= self.size.0 && at.1 + size.1 <= self.size.1;
        let (wide, high) = (size.0 as usize, size.1 as usize);
        if !fits || wide == 0 || high == 0 || dots.len() != wide * high {
            return None;
        }
        self.glance.over(dots);
        self.stages.swap(0, 1);
        let stage = &mut self.stages[0];
        // The first band is the largest.
        if stage
            .as_ref()
            .is_none_or(|stage| stage.size.0 < size.0 || stage.size.1 < size.1)
        {
            let stage_is = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..texture_is(size)
            };
            let mut texture = None;
            // SAFETY: Makes one texture of a live device.
            unsafe {
                self.gpu
                    .device()
                    .CreateTexture2D(&stage_is, None, Some(&mut texture))
                    .ok()?;
            }
            *stage = texture.map(|texture| Stage { texture, size });
        }
        let stage = &stage.as_ref()?.texture;
        loop {
            let turn = self.gpu.turn();
            let mut there = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: Asks for the memory of a live texture that is there to be written.
            let mapped = unsafe {
                turn.Map(
                    stage,
                    0,
                    D3D11_MAP_WRITE,
                    D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                    Some(&mut there),
                )
            };
            match mapped {
                Ok(()) => {
                    let taken = D3D11_BOX {
                        left: 0,
                        top: 0,
                        front: 0,
                        right: size.0,
                        bottom: size.1,
                        back: 1,
                    };
                    // SAFETY: The texture is at least `size` large, its rows are `RowPitch` bytes
                    // apart, and each row that is read is one of `dots`. The copy stays within both
                    // textures, as was looked at above.
                    unsafe {
                        for (y, row) in dots.chunks_exact(wide).enumerate() {
                            let to = there.pData.cast::<u8>().add(y * there.RowPitch as usize);
                            std::ptr::copy_nonoverlapping(row.as_ptr(), to.cast::<u32>(), wide);
                        }
                        turn.Unmap(stage, 0);
                        turn.CopySubresourceRegion(
                            &self.texture,
                            0,
                            at.0,
                            at.1,
                            0,
                            stage,
                            0,
                            Some(&taken),
                        );
                        turn.Flush();
                    }
                    return Some(());
                }
                // The card still takes the band before the last. The window can draw meanwhile.
                Err(why) if why.code() == DXGI_ERROR_WAS_STILL_DRAWING => {
                    drop(turn);
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(_) => return None,
            }
        }
    }

    /// Whether one sees through it.
    pub(crate) fn through(&self) -> Through {
        self.glance.tells()
    }

    /// What the bands went through is of no more use.
    pub(crate) fn is_full(&mut self) {
        self.stages = [None, None];
    }

    /// Makes `part` of it, drawn `whole` dots large.
    pub(crate) fn part(&mut self, whole: (u32, u32), part: Part) -> Option<OnCard> {
        let size = (part.width, part.height);
        if whole.0 == 0 || whole.1 == 0 || size.0 == 0 || size.1 == 0 {
            return None;
        }
        if size.0.max(size.1) > LONGEST {
            return None;
        }
        let all = [self.size.0 as f32, self.size.1 as f32];
        let step = (all[0] / whole.0 as f32, all[1] / whole.1 as f32);
        let cut = Cut {
            step_by: [step.0, step.1],
            part_from: [part.x as f32, part.y as f32],
            all,
            way: match way(step) {
                Way::Squares => 0.0,
                Way::Between => 1.0,
                Way::Mean => 2.0,
            },
            unused: 0.0,
        };
        let paper = self.paper(size)?;
        let area = D3D11_VIEWPORT {
            Width: size.0 as f32,
            Height: size.1 as f32,
            MaxDepth: 1.0,
            ..Default::default()
        };
        let turn = self.gpu.turn();
        // SAFETY: Everything bound is alive and of this device, for as long as the turn is.
        unsafe {
            let numbers = std::ptr::from_ref(&cut).cast::<c_void>();
            turn.UpdateSubresource(&self.numbers, 0, None, numbers, 0, 0);
            turn.OMSetRenderTargets(Some(&[Some(paper.target.clone())]), None);
            turn.RSSetViewports(Some(&[area]));
            turn.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            turn.VSSetShader(&self.vertices, None);
            turn.PSSetShader(&self.cuts, None);
            turn.PSSetShaderResources(0, Some(&[Some(self.view.clone())]));
            turn.PSSetConstantBuffers(1, Some(&[Some(self.numbers.clone())]));
            turn.Draw(4, 0);
            turn.OMSetRenderTargets(None, None);
            turn.PSSetShaderResources(0, Some(&[None]));
            turn.Flush();
        }
        drop(turn);
        let made = OnCard::new(paper.view.clone(), self.gpu.clone(), paper.in_use.clone());
        self.papers.push(paper);
        Some(made)
    }

    /// One to make a part on that nobody shows, and which is not kept meanwhile.
    fn paper(&mut self, size: (u32, u32)) -> Option<Paper> {
        self.papers.retain(|paper| paper.size == size);
        let is_free = |paper: &Paper| Arc::strong_count(&paper.in_use) == 1;
        if let Some(free) = self.papers.iter().position(is_free) {
            return Some(self.papers.swap_remove(free));
        }
        let paper_is = D3D11_TEXTURE2D_DESC {
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            ..texture_is(size)
        };
        let (mut texture, mut view, mut target) = (None, None, None);
        // SAFETY: Makes a texture and two views of it, on a live device.
        unsafe {
            let device = self.gpu.device();
            device
                .CreateTexture2D(&paper_is, None, Some(&mut texture))
                .ok()?;
            let texture = texture?;
            device
                .CreateShaderResourceView(&texture, None, Some(&mut view))
                .ok()?;
            device
                .CreateRenderTargetView(&texture, None, Some(&mut target))
                .ok()?;
        }
        Some(Paper {
            size,
            view: view?,
            target: target?,
            in_use: Arc::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use media_core::pictures::scaled;

    use super::*;

    fn noise(width: u32, height: u32) -> Picture {
        let mut picture = Picture::new(width, height).unwrap();
        let mut seed = 7u32;
        for px in &mut picture.pixels {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *px = 0xFF_000000 | seed >> 8;
        }
        picture
    }

    #[test]
    fn the_card_makes_the_parts_the_processor_would() {
        let picture = noise(300, 200);
        // Without a card there is nothing to try: the picture stays in memory.
        let Some(mut photo) = Photo::of(&picture) else {
            return;
        };
        let cases = [
            // As it is, much larger, a little larger, and smaller.
            (
                (300, 200),
                Part {
                    x: 40,
                    y: 30,
                    width: 130,
                    height: 90,
                },
            ),
            (
                (2_400, 1_600),
                Part {
                    x: 256,
                    y: 512,
                    width: 200,
                    height: 100,
                },
            ),
            (
                (500, 333),
                Part {
                    x: 100,
                    y: 0,
                    width: 256,
                    height: 200,
                },
            ),
            (
                (170, 113),
                Part {
                    x: 0,
                    y: 0,
                    width: 170,
                    height: 113,
                },
            ),
            (
                (47, 31),
                Part {
                    x: 3,
                    y: 2,
                    width: 44,
                    height: 29,
                },
            ),
        ];
        for (whole, part) in cases {
            let here = scaled(&picture, whole, part).unwrap();
            let (size, there) = photo.part(whole, part).unwrap().read();
            assert_eq!(size, (here.width, here.height));
            let far = here
                .pixels
                .iter()
                .zip(&there)
                .flat_map(|(a, b)| a.to_le_bytes().into_iter().zip(b.to_le_bytes()))
                .map(|(a, b)| a.abs_diff(b))
                .max();
            assert!(far <= Some(3), "{far:?} at {whole:?}");
        }
    }

    #[test]
    fn a_frame_is_never_made_over_one_that_shows() {
        let Some(mut photo) = Photo::of(&noise(8, 6)) else {
            return;
        };
        let plain = |px: u32| Picture {
            width: 8,
            height: 6,
            pixels: vec![px; 48],
        };
        let size = (16, 12);
        let mut frame = |px: u32| {
            photo.shows(&plain(px)).unwrap();
            (
                photo.part(size, Part::whole(size)).unwrap(),
                photo.papers.len(),
            )
        };
        let (first, _) = frame(0xFF_102030);
        let (second, papers) = frame(0xFF_405060);
        assert_eq!(papers, 2);
        assert!(first.read().1.iter().all(|&px| px == 0xFF_102030));
        // The first is let go of: from here on the two take turns.
        drop(first);
        let (third, papers) = frame(0xFF_708090);
        assert_eq!(papers, 2);
        assert!(second.read().1.iter().all(|&px| px == 0xFF_405060));
        assert!(third.read().1.iter().all(|&px| px == 0xFF_708090));
        // Another size leaves nothing of this one behind.
        photo.part((24, 18), Part::whole((24, 18))).unwrap();
        assert_eq!(photo.papers.len(), 1);
    }

    #[test]
    fn one_that_no_card_takes_stays_in_memory() {
        assert!(Photo::new((LONGEST + 1, 10)).is_none());
        assert!(Photo::new((0, 10)).is_none());
        let Some(mut photo) = Photo::new((10, 10)) else {
            return;
        };
        assert!(photo.put(&[0; 20], (5, 0), (10, 2)).is_none());
        assert!(photo.put(&[0; 19], (0, 0), (10, 2)).is_none());
        assert!(photo.put(&[0; 20], (0, 8), (10, 2)).is_some());
    }
}
