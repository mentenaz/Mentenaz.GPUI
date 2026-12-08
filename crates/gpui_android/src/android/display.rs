use std::{cell::Cell, time::Duration};

use anyhow::Result;
use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay, Point, Size, px};
use uuid::Uuid;

/// Android display metrics.
///
/// This represents the physical display, not an Android Surface or
/// NativeWindow. Surface lifecycle is managed separately.
#[derive(Debug, Clone)]
pub struct AndroidDisplay {
    id: u64,
    physical_width: Cell<i32>,
    physical_height: Cell<i32>,
    scale_factor: Cell<f32>,
}

impl AndroidDisplay {
    /// Create a display from Android display metrics.
    ///
    /// density_dpi is Android's logical density in dots per inch.
    pub fn new(id: u64, physical_width: i32, physical_height: i32, density_dpi: i32) -> Self {
        let display = Self {
            id,
            physical_width: Cell::new(0),
            physical_height: Cell::new(0),
            scale_factor: Cell::new(1.0),
        };
        display.update(physical_width, physical_height, density_dpi);
        display
    }

    /// Apply new metrics after a rotation or density change.
    ///
    /// Returns whether anything changed.
    pub fn update(&self, physical_width: i32, physical_height: i32, density_dpi: i32) -> bool {
        let scale_factor = if density_dpi > 0 {
            density_dpi as f32 / 160.0
        } else {
            1.0
        };
        let width = physical_width.max(0);
        let height = physical_height.max(0);

        let old_width = self.physical_width.replace(width);
        let old_height = self.physical_height.replace(height);
        let old_scale_factor = self.scale_factor.replace(scale_factor);

        old_width != width || old_height != height || old_scale_factor != scale_factor
    }

    /// Create a display for headless operation and tests.
    pub fn headless(width: i32, height: i32) -> Self {
        Self::new(1, width, height, 160)
    }

    pub fn scale_factor(&self) -> f32 {
        self.scale_factor.get()
    }

    pub fn physical_size(&self) -> (i32, i32) {
        (self.physical_width.get(), self.physical_height.get())
    }
}

impl PlatformDisplay for AndroidDisplay {
    fn id(&self) -> DisplayId {
        DisplayId::new(self.id)
    }

    fn uuid(&self) -> Result<Uuid> {
        // Stable identifier for this Android display ID.
        // The fixed prefix identifies the UUID as belonging to this backend.
        let value = 0x414e_4452_4f49_4400_0000_0000_0000_0000_u128 | self.id as u128;

        Ok(Uuid::from_u128(value))
    }

    fn bounds(&self) -> Bounds<Pixels> {
        let width = self.physical_width.get() as f32 / self.scale_factor();
        let height = self.physical_height.get() as f32 / self.scale_factor();

        Bounds::new(
            Point::new(px(0.0), px(0.0)),
            Size::new(px(width), px(height)),
        )
    }

    fn refresh_interval(&self) -> Option<Duration> {
        None
    }
}
