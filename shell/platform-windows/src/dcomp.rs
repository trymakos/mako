use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use shell_core::ScreenRect;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, POINT};
use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR,
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionSurface, IDCompositionTarget,
    IDCompositionEffectGroup, IDCompositionScaleTransform, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_FRAME_STATISTICS, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
    IDXGISwapChain2,
};
use windows::core::Interface;

use crate::gpu::Gpu;
use crate::mac_popover::Spring;

/// What one thread shows its surfaces with: the graphics device all of them share (`Gpu`), and a
/// composition of its own. Reused across the Dock and its menus, so opening popups incurs zero
/// device-creation latency (~0.4 ms swapchain bind).
pub struct DCompContext {
    gpu: Gpu,
    factory: IDXGIFactory2,
    dcomp: IDCompositionDevice,
}

/// The same with a device nobody else draws with, for whoever waits for what the GPU makes.
pub(crate) struct DCompAlone(DCompContext);

impl std::ops::Deref for DCompAlone {
    type Target = DCompContext;

    fn deref(&self) -> &DCompContext {
        &self.0
    }
}

impl DCompAlone {
    pub(crate) fn new() -> Option<Self> {
        DCompContext::with(Gpu::alone(None)?).map(Self)
    }

    pub(crate) fn immediate_context(&self) -> &ID3D11DeviceContext {
        self.0.gpu.context_alone()
    }
}

impl DCompContext {
    pub(crate) fn dxgi_device(&self) -> windows::core::Result<IDXGIDevice> {
        self.device().cast()
    }

    pub fn new() -> Option<Self> {
        Self::with(Gpu::shared(None)?)
    }

    pub(crate) fn for_dock(rect: ScreenRect) -> Option<Self> {
        crate::dock_capture::adapter_for_rect(rect)
            .and_then(|adapter| Self::with(Gpu::shared(Some(&adapter))?))
            .or_else(Self::new)
    }

    pub(crate) fn device(&self) -> &ID3D11Device {
        self.gpu.device()
    }

    /// The composition device, for a surface of one's own.
    pub(crate) fn composition(&self) -> &IDCompositionDevice {
        &self.dcomp
    }

    pub(crate) fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// A device of one's own, with its context.
    #[cfg(test)]
    pub(crate) fn create_hardware(
        adapter: Option<&IDXGIAdapter>,
    ) -> Option<(ID3D11Device, ID3D11DeviceContext)> {
        let gpu = Gpu::alone(adapter)?;
        Some((gpu.device().clone(), gpu.context_alone().clone()))
    }

    fn with(gpu: Gpu) -> Option<Self> {
        let dxgi_device: IDXGIDevice = gpu.device().cast().ok()?;
        let adapter: IDXGIAdapter = gpu.adapter().ok()?;
        // SAFETY: Queries the DXGI factory for `CreateSwapChainForComposition`.
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent() }.ok()?;
        // SAFETY: Creates DirectComposition device bound to our DXGI device.
        let dcomp: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device) }.ok()?;
        Some(Self { gpu, factory, dcomp })
    }

    /// Creates a native GPU Flip-Model transparent per-pixel-alpha DirectComposition surface
    /// bound to `hwnd` (`WS_EX_NOREDIRECTIONBITMAP`) for true 120/144/240 Hz DWM composition.
    pub fn create_surface(
        &self,
        hwnd: HWND,
        width: u32,
        height: u32,
        waitable_latency: bool,
    ) -> Option<DCompWindowSurface> {
        let w = width.max(1);
        let h = height.max(1);
        let flags = if waitable_latency {
            DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32
        } else {
            0
        };
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 3,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: flags,
        };

        // SAFETY: Creates a premultiplied-alpha flip-model swapchain for DirectComposition.
        let swap_chain = unsafe {
            self.factory
                .CreateSwapChainForComposition(self.device(), &desc, None)
        }
        .ok()?;

        let waitable_chain = if waitable_latency {
            let chain = swap_chain.cast::<IDXGISwapChain2>().ok()?;
            // SAFETY: Latency = 1 locks every visible `Present(1, 0)` 1:1 to hardware VSync
            // with minimum latency and zero 2-frame startup burst.
            unsafe { chain.SetMaximumFrameLatency(1) }.ok()?;
            Some(chain)
        } else {
            None
        };

        // SAFETY: Binds swapchain -> visual -> HWND DirectComposition target and commits once.
        let target = unsafe { self.dcomp.CreateTargetForHwnd(hwnd, true) }.ok()?;
        let visual = unsafe { self.dcomp.CreateVisual() }.ok()?;
        unsafe {
            visual.SetContent(&swap_chain).ok()?;
            target.SetRoot(&visual).ok()?;
            self.dcomp.Commit().ok()?;
        }

        let waitable_handle = if let Some(chain) = waitable_chain {
            // SAFETY: The configured swap chain owns the latency event until it returns this handle.
            let handle = unsafe { chain.GetFrameLatencyWaitableObject() };
            if handle.is_invalid() {
                return None;
            }
            Some(handle)
        } else {
            None
        };

        Some(DCompWindowSurface {
            gpu: self.gpu.clone(),
            dcomp: self.dcomp.clone(),
            swap_chain,
            _target: target,
            _visual: visual,
            waitable_handle,
            width: w,
            height: h,
            flags,
            aside: Cell::new(false),
            kept: RefCell::new(None),
            whole: RefCell::new(None),
        })
    }
}

/// Per-window DirectComposition Flip-Model surface (`DXGI_FORMAT_B8G8R8A8_UNORM` premultiplied).
pub struct DCompWindowSurface {
    gpu: Gpu,
    dcomp: IDCompositionDevice,
    swap_chain: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    waitable_handle: Option<HANDLE>,
    width: u32,
    height: u32,
    flags: u32,
    /// The next frame is kept for a blink, and not shown (`put_next_aside`).
    aside: Cell<bool>,
    kept: RefCell<Option<IDCompositionSurface>>,
    /// All of what it shows, once it is more than its own frames (`blink`).
    whole: RefCell<Option<IDCompositionVisual>>,
}

impl DCompWindowSurface {
    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The next frame drawn is kept for [`Self::blink`]: what it shows now stays.
    pub(crate) fn put_next_aside(&self) {
        self.aside.set(true);
    }

    /// Shows the frame put aside for `seconds`, and then what it shows now again, by the compositor
    /// alone. It begins with [`Self::fade_out`] or [`Self::shrink_out`], that come after it.
    pub(crate) fn blink(&self, seconds: f32) -> windows::core::Result<()> {
        let Some(kept) = self.kept.take() else {
            return Ok(());
        };
        // One goes as the other comes: laid over it, what is clear in the one would show the other.
        let step = |visual: &IDCompositionVisual, from: f32, to: f32| {
            // SAFETY: The device and the visuals are this surface's, on its thread.
            unsafe {
                let animation = self.dcomp.CreateAnimation()?;
                animation.AddCubic(0.0, from, 0.0, 0.0, 0.0)?;
                animation.End(f64::from(seconds), to)?;
                let effect = self.dcomp.CreateEffectGroup()?;
                effect.SetOpacity(&animation)?;
                visual.SetEffect(&effect)
            }
        };
        // SAFETY: As above.
        unsafe {
            let (whole, over) = (self.dcomp.CreateVisual()?, self.dcomp.CreateVisual()?);
            over.SetContent(&kept)?;
            self._target.SetRoot(&whole)?;
            whole.AddVisual(&self._visual, false, None)?;
            whole.AddVisual(&over, false, None)?;
            step(&self._visual, 0.0, 1.0)?;
            step(&over, 1.0, 0.0)?;
            self.whole.replace(Some(whole));
        }
        Ok(())
    }

    /// Keeps the frame just drawn, for a blink.
    fn keep(&self) -> windows::core::Result<()> {
        let drawn = self.backbuffer()?;
        let all = D3D11_BOX { left: 0, top: 0, front: 0, right: self.width, bottom: self.height, back: 1 };
        let turn = self.gpu.turn();
        // SAFETY: The texture is only written between `BeginDraw` and `EndDraw`, where it says, with
        // as many pixels as were asked for.
        unsafe {
            let kept = self.dcomp.CreateSurface(self.width, self.height, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let mut at = POINT::default();
            let texture: ID3D11Texture2D = kept.BeginDraw(None, &raw mut at)?;
            turn.CopySubresourceRegion(&texture, 0, at.x as u32, at.y as u32, 0, &drawn, 0, Some(&raw const all));
            drop(texture);
            kept.EndDraw()?;
            self.kept.replace(Some(kept));
        }
        Ok(())
    }

    /// Shows the frame just drawn, or keeps it if that was asked for.
    fn flip(&self, sync_interval: u32) -> windows::core::Result<()> {
        if self.aside.take() {
            return self.keep();
        }
        // SAFETY: The window thread submits the render and the flip on the same device.
        unsafe { self.swap_chain.Present(sync_interval, DXGI_PRESENT(0)).ok() }
    }

    /// Gives all it shows `effect` and, if there is one, `scale`.
    fn give_all(&self, effect: &IDCompositionEffectGroup, scale: Option<&IDCompositionScaleTransform>) -> windows::core::Result<()> {
        let whole = self.whole.borrow();
        let all = whole.as_ref().unwrap_or(&self._visual);
        // SAFETY: The device and the visuals are this surface's, on its thread.
        unsafe {
            if let Some(scale) = scale {
                all.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                all.SetTransform(scale)?;
            }
            all.SetEffect(effect)?;
            self.dcomp.Commit()
        }
    }

    /// Fades what it shows away over `seconds`, easing in and out, once `after` has passed, as the
    /// compositor does it: no frame of the app's own is drawn for it.
    pub(crate) fn fade_out(&self, after: f32, seconds: f32) -> windows::core::Result<()> {
        let t = seconds.max(0.001);
        // SAFETY: The device and visual are this surface's, on its thread.
        unsafe {
            let animation = self.dcomp.CreateAnimation()?;
            if after > 0.0 {
                animation.AddCubic(0.0, 1.0, 0.0, 0.0, 0.0)?;
            }
            animation.AddCubic(f64::from(after), 1.0, 0.0, -3.0 / (t * t), 2.0 / (t * t * t))?;
            animation.End(f64::from(after + t), 0.0)?;
            let effect = self.dcomp.CreateEffectGroup()?;
            effect.SetOpacity(&animation)?;
            self.give_all(&effect, None)
        }
    }

    /// Has what it shows go into the point `about` (its own pixels) on `spring`, fading as it does, once
    /// `after` has passed, by the compositor alone.
    pub(crate) fn shrink_out(&self, after: f32, about: [f32; 2], spring: Spring) -> windows::core::Result<()> {
        const PIECES: usize = 12;
        let piece = spring.lasts.max(0.01) / PIECES as f32;
        // SAFETY: The device and visual are this surface's, on its thread.
        unsafe {
            let animation = self.dcomp.CreateAnimation()?;
            if after > 0.0 {
                animation.AddCubic(0.0, 1.0, 0.0, 0.0, 0.0)?;
            }
            for n in 0..PIECES {
                let (from, to) = (piece * n as f32, piece * (n + 1) as f32);
                let (a, b) = (1.0 - spring.at(from), 1.0 - spring.at(to));
                let (va, vb) = (-spring.speed(from), if n + 1 == PIECES { 0.0 } else { -spring.speed(to) });
                let slope = (b - a) / piece;
                animation.AddCubic(f64::from(after + from), a, va, (3.0 * slope - 2.0 * va - vb) / piece, (va + vb - 2.0 * slope) / (piece * piece))?;
            }
            animation.End(f64::from(after + piece * PIECES as f32), 0.0)?;
            let scale = self.dcomp.CreateScaleTransform()?;
            scale.SetScaleX(&animation)?;
            scale.SetScaleY(&animation)?;
            scale.SetCenterX2(about[0])?;
            scale.SetCenterY2(about[1])?;
            let effect = self.dcomp.CreateEffectGroup()?;
            effect.SetOpacity(&animation)?;
            self.give_all(&effect, Some(&scale))
        }
    }

    pub(crate) fn backbuffer(&self) -> windows::core::Result<ID3D11Texture2D> {
        // SAFETY: The caller holds this reference only until resizing or dropping the chain.
        unsafe { self.swap_chain.GetBuffer(0) }
    }

    pub(crate) fn present_gpu(&self) -> windows::core::Result<()> {
        self.flip(0)
    }

    /// The last present that reached the screen, and the refresh it did at: for the frame log.
    pub(crate) fn last_shown(&self) -> Option<(u32, u32)> {
        let mut stats = DXGI_FRAME_STATISTICS::default();
        // SAFETY: A read-only query into a local.
        unsafe { self.swap_chain.GetFrameStatistics(&mut stats) }.ok()?;
        Some((stats.PresentCount, stats.PresentRefreshCount))
    }

    pub(crate) fn present_gpu_vsync(&self) -> windows::core::Result<()> {
        // Aligned to VSync, `waitable_handle()` wakes on the monitor's own (120/144/240 Hz).
        self.flip(1)
    }

    /// Returns the hardware VSync frame-latency waitable `HANDLE` if created with `waitable_latency = true`.
    #[inline]
    pub fn waitable_handle(&self) -> Option<HANDLE> {
        self.waitable_handle
    }

    /// Resizes the swapchain backbuffers if dimensions changed, and commits DirectComposition.
    pub fn resize_if_needed(&mut self, width: u32, height: u32) -> bool {
        let w = width.max(1);
        let h = height.max(1);
        if self.width == w && self.height == h {
            return true;
        }
        // SAFETY: No outstanding backbuffer refs exist between presents.
        let ok = unsafe {
            self.swap_chain
                .ResizeBuffers(0, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(self.flags as i32))
        }
        .is_ok();
        if ok {
            self.width = w;
            self.height = h;
            // SAFETY: Commits updated surface dimensions to DWM.
            let _ = unsafe { self.dcomp.Commit() };
        }
        ok
    }

    /// Uploads a premultiplied `0xAARRGGBB` (`BGRA` little-endian) CPU framebuffer directly to the
    /// GPU swapchain backbuffer (`~0.04 ms`) and presents it to DWM (`sync_interval`: `1` = VSync, `0` = immediate).
    pub fn present_premul_bgra(&mut self, pixels: &[u32], width: u32, height: u32, sync_interval: u32) -> bool {
        let w = width.max(1);
        let h = height.max(1);
        let needed = (w as usize).saturating_mul(h as usize);
        if pixels.len() < needed || !self.resize_if_needed(w, h) {
            return false;
        }
        // SAFETY: Borrows backbuffer 0 transiently, uploads premul BGRA bytes, then drops ref before Present.
        let Ok(back_buf) = (unsafe { self.swap_chain.GetBuffer::<ID3D11Texture2D>(0) }) else {
            return false;
        };
        let turn = self.gpu.turn();
        unsafe {
            turn.UpdateSubresource(
                &back_buf,
                0,
                None,
                pixels.as_ptr().cast::<c_void>(),
                w * 4,
                0,
            );
        }
        drop(back_buf);
        self.flip(sync_interval).is_ok()
    }
}

impl Drop for DCompWindowSurface {
    fn drop(&mut self) {
        // SAFETY: Disconnect the swapchain from the DWM visual tree and commit so DWM releases its
        // server-side references immediately instead of retaining them until the next commit.
        unsafe {
            let _ = self._visual.SetContent(None);
            let _ = self._target.SetRoot(None);
            let _ = self.dcomp.Commit();
        }
        if let Some(h) = self.waitable_handle.take()
            && !h.is_invalid()
        {
            // SAFETY: Closes waitable handle returned by `GetFrameLatencyWaitableObject`.
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}
