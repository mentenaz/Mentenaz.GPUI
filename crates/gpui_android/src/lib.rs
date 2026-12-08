//! Native Android platform backend for Mentenaz GPUI.
//!
//! Android owns the Activity and SurfaceView lifecycle.
//! GPUI owns the application, UI and rendering logic.

#[cfg(target_os = "android")]
pub mod android;
