use std::fmt;

use ndk::native_window::NativeWindow;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

/// Owns an Android ANativeWindow reference for WGPU.
#[derive(Clone)]
pub struct RawAndroidWindow {
    native_window: NativeWindow,
}

impl RawAndroidWindow {
    pub fn new(native_window: NativeWindow) -> Self {
        Self { native_window }
    }

    pub fn native_window(&self) -> &NativeWindow {
        &self.native_window
    }
}

impl fmt::Debug for RawAndroidWindow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RawAndroidWindow")
            .field("native_window", &self.native_window.ptr())
            .finish()
    }
}

impl HasWindowHandle for RawAndroidWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.native_window.window_handle()
    }
}

impl HasDisplayHandle for RawAndroidWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::android())
    }
}
