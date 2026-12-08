use anyhow::{Context, Result};
use ndk::native_window::NativeWindow;

use gpui::{DevicePixels, PlatformAtlas, Size};
use gpui_wgpu::{GpuContext, WgpuRenderer, WgpuSurfaceConfig, wgpu};

use super::raw_window::RawAndroidWindow;

/// Owns the Android native window and its WGPU renderer.
///
/// This object must remain on the GPUI render thread because GpuContext
/// contains Rc<RefCell<...>>.
pub struct AndroidSurface {
    gpu_context: GpuContext,
    native_window: Option<RawAndroidWindow>,
    renderer: Option<WgpuRenderer>,
    surface_window_addr: Option<usize>,
    physical_size: Size<DevicePixels>,
}

impl AndroidSurface {
    pub fn new(gpu_context: GpuContext, width: i32, height: i32) -> Self {
        Self {
            gpu_context,
            native_window: None,
            renderer: None,
            surface_window_addr: None,
            physical_size: Size {
                width: DevicePixels(width.max(0)),
                height: DevicePixels(height.max(0)),
            },
        }
    }

    fn surface_config(size: Size<DevicePixels>) -> WgpuSurfaceConfig {
        WgpuSurfaceConfig {
            size,
            transparent: false,
            preferred_present_mode: Some(wgpu::PresentMode::Fifo),
        }
    }

    /// Attach or replace the native Android surface.
    ///
    /// The renderer and sprite atlas survive surface recreation.
    pub fn attach(&mut self, native_window: NativeWindow, width: i32, height: i32) -> Result<()> {
        let raw_window = RawAndroidWindow::new(native_window);
        let window_addr = raw_window.native_window().ptr().as_ptr() as usize;

        let size = Size {
            width: DevicePixels(width.max(1)),
            height: DevicePixels(height.max(1)),
        };

        let config = Self::surface_config(size);

        if let Some(renderer) = self.renderer.as_mut() {
            if self.surface_window_addr == Some(window_addr) {
                // Android reused the same ANativeWindow. Recreate the
                // WGPU surface without replacing the renderer's atlas.
                renderer.destroy();
                renderer
                    .recover(&raw_window)
                    .context("Failed to recover Android WGPU surface")?;
            } else {
                // A new ANativeWindow requires a new WGPU surface.
                let context = self.gpu_context.borrow();
                let context = context
                    .as_ref()
                    .context("GPU context missing during Android surface replacement")?;

                renderer
                    .replace_surface(&raw_window, config, &context.instance)
                    .context("Failed to replace Android WGPU surface")?;
            }
        } else {
            let renderer = WgpuRenderer::new(self.gpu_context.clone(), &raw_window, config, None)
                .context("Failed to create Android WGPU renderer")?;

            self.renderer = Some(renderer);
        }

        self.physical_size = size;
        self.surface_window_addr = Some(window_addr);
        self.native_window = Some(raw_window);

        log::info!("Android WGPU surface attached: {}x{}", width, height);

        Ok(())
    }

    /// Release the native surface but retain the renderer and atlas.
    pub fn detach(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.unconfigure_surface();
        }

        // The WGPU surface has been released. It is now safe to release
        // our reference to the Android native window.
        self.native_window.take();

        log::info!("Android WGPU surface detached");
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        let size = Size {
            width: DevicePixels(width.max(1)),
            height: DevicePixels(height.max(1)),
        };

        self.physical_size = size;

        if self.native_window.is_some() {
            if let Some(renderer) = self.renderer.as_mut() {
                renderer.update_drawable_size(size);
            }
        }
    }

    pub fn draw(&mut self, scene: &gpui::Scene) -> bool {
        let Some(renderer) = self.renderer.as_mut() else {
            return false;
        };

        if self.native_window.is_none() {
            return false;
        }

        if renderer.device_lost() {
            let Some(window) = self.native_window.as_ref() else {
                return false;
            };

            if let Err(error) = renderer.recover(window) {
                log::warn!("Android GPU recovery failed: {error}");
                return false;
            }
        }

        renderer.draw(scene)
    }

    pub fn is_attached(&self) -> bool {
        self.native_window.is_some()
    }

    pub fn physical_size(&self) -> Size<DevicePixels> {
        self.physical_size
    }

    pub fn gpu_specs(&self) -> Option<gpui::GpuSpecs> {
        self.renderer.as_ref()?.gpu_specs()
    }

    /// Available after the first Android surface initializes the renderer.
    pub fn sprite_atlas(&self) -> Option<std::sync::Arc<dyn PlatformAtlas>> {
        Some(self.renderer.as_ref()?.sprite_atlas().clone())
    }
}

impl Drop for AndroidSurface {
    fn drop(&mut self) {
        // Permanent destruction is appropriate only when the Android
        // window manager itself is being discarded.
        if let Some(mut renderer) = self.renderer.take() {
            renderer.destroy();
        }

        self.native_window.take();
    }
}
