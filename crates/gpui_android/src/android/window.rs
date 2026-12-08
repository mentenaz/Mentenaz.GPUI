use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use anyhow::{Result, anyhow};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

use gpui::{
    Bounds, Capslock, DispatchEventResult, GpuSpecs, Modifiers, Pixels, PlatformAtlas,
    PlatformDisplay, PlatformInput, PlatformInputHandler, PlatformWindow, Point, PromptButton,
    PromptLevel, RequestFrameOptions, Scene, Size, TextInputConfiguration, TextInputStateChange,
    WindowAppearance, WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowInsets,
    WindowParams, WindowVisibility,
};

use super::{callbacks::CallbackSlot, display::AndroidDisplay, keyboard, surface::AndroidSurface};

/// GPUI's logical window backed by the Android Activity's SurfaceView.
///
/// The Android SurfaceView owns the native window. AndroidSurface owns
/// the WGPU renderer and survives native surface replacement.
pub struct AndroidWindow {
    surface: Rc<RefCell<AndroidSurface>>,
    display: Rc<AndroidDisplay>,
    input_handler: Rc<RefCell<Option<PlatformInputHandler>>>,
    mouse_position: Cell<Point<Pixels>>,
    modifiers: Cell<Modifiers>,
    visibility: Cell<WindowVisibility>,

    request_frame: Rc<CallbackSlot<Box<dyn FnMut(RequestFrameOptions)>>>,
    input: Rc<CallbackSlot<Box<dyn FnMut(PlatformInput) -> DispatchEventResult>>>,
    active_changed: CallbackSlot<Box<dyn FnMut(bool)>>,
    visibility_changed: CallbackSlot<Box<dyn FnMut(WindowVisibility)>>,
    hover_changed: CallbackSlot<Box<dyn FnMut(bool)>>,
    resized: Rc<CallbackSlot<Box<dyn FnMut(Size<Pixels>, f32)>>>,
    moved: CallbackSlot<Box<dyn FnMut()>>,
    display_changed: CallbackSlot<Box<dyn FnMut()>>,
    should_close: CallbackSlot<Box<dyn FnMut() -> bool>>,
    hit_test: CallbackSlot<Box<dyn FnMut() -> Option<WindowControlArea>>>,
    closed: CallbackSlot<Box<dyn FnOnce()>>,
    appearance_changed: CallbackSlot<Box<dyn FnMut()>>,
    insets_changed: CallbackSlot<Box<dyn FnMut(WindowInsets)>>,
    back_handler: CallbackSlot<Box<dyn FnMut()>>,
}

impl AndroidWindow {
    pub fn new(
        _params: WindowParams,
        surface: Rc<RefCell<AndroidSurface>>,
        display: Rc<AndroidDisplay>,
        input: Rc<CallbackSlot<Box<dyn FnMut(PlatformInput) -> DispatchEventResult>>>,
        request_frame: Rc<CallbackSlot<Box<dyn FnMut(RequestFrameOptions)>>>,
        resized: Rc<CallbackSlot<Box<dyn FnMut(Size<Pixels>, f32)>>>,
        input_handler: Rc<RefCell<Option<PlatformInputHandler>>>,
    ) -> Result<Self> {
        if !surface.borrow().is_attached() {
            return Err(anyhow!(
                "Cannot create an Android GPUI window before the SurfaceView is attached"
            ));
        }

        if surface.borrow().sprite_atlas().is_none() {
            return Err(anyhow!(
                "Android WGPU renderer has not initialized its sprite atlas"
            ));
        }

        Ok(Self {
            surface,
            display,
            input_handler,
            mouse_position: Cell::new(Point::default()),
            modifiers: Cell::new(Modifiers::default()),
            visibility: Cell::new(WindowVisibility::Visible),

            request_frame,
            input,
            active_changed: CallbackSlot::default(),
            visibility_changed: CallbackSlot::default(),
            hover_changed: CallbackSlot::default(),
            resized,
            moved: CallbackSlot::default(),
            display_changed: CallbackSlot::default(),
            should_close: CallbackSlot::default(),
            hit_test: CallbackSlot::default(),
            closed: CallbackSlot::default(),
            appearance_changed: CallbackSlot::default(),
            insets_changed: CallbackSlot::default(),
            back_handler: CallbackSlot::default(),
        })
    }

    pub fn notify_visibility_changed(&self, visibility: WindowVisibility) {
        if self.visibility.replace(visibility) != visibility {
            self.visibility_changed
                .with(|callback| callback(visibility));
        }
    }

    pub fn notify_active_changed(&self, active: bool) {
        self.active_changed.with(|callback| callback(active));
    }

    pub fn notify_back_pressed(&self) {
        self.back_handler.with(|callback| callback());
    }

    pub fn notify_close(&self) {
        if let Some(mut callback) = self.closed.take() {
            callback();
        }
    }

    pub fn dispatch_input(&self, event: PlatformInput) -> Option<DispatchEventResult> {
        self.input.with(|callback| callback(event))
    }
}

impl HasWindowHandle for AndroidWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // The SurfaceView's ANativeWindow can be destroyed and recreated
        // independently of this GPUI window. Do not expose a stale handle.
        Err(HandleError::NotSupported)
    }
}

impl HasDisplayHandle for AndroidWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::android())
    }
}

impl PlatformWindow for AndroidWindow {
    // The SurfaceView fills the screen, so the window follows the display.
    fn bounds(&self) -> Bounds<Pixels> {
        self.display.bounds()
    }

    fn is_maximized(&self) -> bool {
        true
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Fullscreen(self.display.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.display.bounds().size
    }

    fn resize(&mut self, _size: Size<Pixels>) {}

    fn scale_factor(&self) -> f32 {
        self.display.scale_factor()
    }

    fn appearance(&self) -> WindowAppearance {
        WindowAppearance::Light
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.display.clone())
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.mouse_position.get()
    }

    fn modifiers(&self) -> Modifiers {
        self.modifiers.get()
    }

    fn capslock(&self) -> Capslock {
        Capslock { on: false }
    }

    fn set_input_handler(&mut self, handler: PlatformInputHandler) {
        *self.input_handler.borrow_mut() = Some(handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.input_handler.borrow_mut().take()
    }

    fn set_text_input_configuration(&mut self, _configuration: TextInputConfiguration) {}

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<futures::channel::oneshot::Receiver<usize>> {
        None
    }

    fn activate(&self) {}

    fn is_active(&self) -> bool {
        self.visibility.get() == WindowVisibility::Visible
    }

    fn visibility(&self) -> WindowVisibility {
        self.visibility.get()
    }

    fn is_hovered(&self) -> bool {
        false
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_title(&mut self, _title: &str) {}

    fn set_background_appearance(&self, _appearance: WindowBackgroundAppearance) {}

    fn minimize(&self) {}

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        true
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.request_frame.set(callback);
    }

    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        self.input.set(callback);
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.active_changed.set(callback);
    }

    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        self.visibility_changed.set(callback);
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.hover_changed.set(callback);
    }

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.resized.set(callback);
    }

    fn on_moved(&self, callback: Box<dyn FnMut()>) {
        self.moved.set(callback);
    }

    fn on_display_changed(&self, callback: Box<dyn FnMut()>) {
        self.display_changed.set(callback);
    }

    fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>) {
        self.should_close.set(callback);
    }

    fn on_hit_test_window_control(&self, callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
        self.hit_test.set(callback);
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.closed.set(callback);
    }

    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.appearance_changed.set(callback);
    }

    fn draw(&self, scene: &Scene) {
        self.surface.borrow_mut().draw(scene);
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.surface
            .borrow()
            .sprite_atlas()
            .expect("Android sprite atlas must be initialized before opening a GPUI window")
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.surface.borrow().gpu_specs()
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>) {
        self.insets_changed.set(callback);
    }

    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.back_handler.set(callback);
    }

    fn text_input_state_changed(&self, change: TextInputStateChange) {
        match change {
            TextInputStateChange::FocusGained => keyboard::set_visible(true),
            TextInputStateChange::FocusLost => keyboard::set_visible(false),
            TextInputStateChange::SelectionChanged | TextInputStateChange::ContentChanged => {}
        }
    }
}
