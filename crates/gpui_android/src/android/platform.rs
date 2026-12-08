use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use anyhow::{Result, anyhow};
use futures::channel::oneshot;
use ndk::native_window::NativeWindow;

use gpui::{
    Action, ActivityGuard, AnyWindowHandle, AppLifecyclePhase, BackgroundExecutor, Bounds,
    ClipboardItem, CursorStyle, DispatchEventResult, DummyKeyboardMapper, ForegroundExecutor,
    KeyDownEvent, KeyUpEvent, Keymap, Keystroke, Menu, MenuItem, Modifiers, PathPromptOptions,
    Pixels, Platform, PlatformDisplay, PlatformInput, PlatformInputHandler, PlatformKeyboardLayout,
    PlatformKeyboardMapper, PlatformTextSystem, PlatformWindow, Point, RequestFrameOptions,
    ScrollDelta, ScrollEvent, Size, Task, ThermalState, TouchPhase, WindowAppearance, WindowParams,
    point, px,
};

use gpui_wgpu::{CosmicTextSystem, GpuContext};

use super::{
    callbacks::CallbackSlot,
    dispatcher::AndroidDispatcher,
    display::AndroidDisplay,
    keyboard::{self, TextEvent},
    surface::AndroidSurface,
    window::AndroidWindow,
};

#[derive(Clone, Copy)]
enum RevealAttempt {
    AtScreenEdge,
    AtCaret,
}

/// Space left between a revealed caret and the keyboard.
const CARET_MARGIN: Pixels = px(32.);

pub struct AndroidPlatform {
    surface: Rc<RefCell<AndroidSurface>>,
    launch_callback: CallbackSlot<Box<dyn FnOnce()>>,
    dispatcher: Arc<AndroidDispatcher>,
    background_executor: BackgroundExecutor,
    foreground_executor: ForegroundExecutor,
    text_system: Arc<dyn PlatformTextSystem>,
    display: Rc<AndroidDisplay>,
    input_callback: Rc<CallbackSlot<Box<dyn FnMut(PlatformInput) -> DispatchEventResult>>>,
    frame_callback: Rc<CallbackSlot<Box<dyn FnMut(RequestFrameOptions)>>>,
    /// Set when the surface contents were lost and the next frame must redraw.
    needs_redraw: Cell<bool>,
    resize_callback: Rc<CallbackSlot<Box<dyn FnMut(Size<Pixels>, f32)>>>,
    /// Set when the window got shorter, which usually means the keyboard opened
    /// and may now cover the focused text field.
    reveal_input: Cell<Option<RevealAttempt>>,
    /// The focused text field, if any. Shared with the window.
    input_handler: Rc<RefCell<Option<PlatformInputHandler>>>,

    displays_changed: CallbackSlot<Box<dyn FnMut()>>,
    lifecycle_changed: CallbackSlot<Box<dyn FnMut(AppLifecyclePhase)>>,
    memory_warning: CallbackSlot<Box<dyn FnMut()>>,
    open_urls: CallbackSlot<Box<dyn FnMut(Vec<String>)>>,
    quit: CallbackSlot<Box<dyn FnMut() -> bool>>,
    reopen: CallbackSlot<Box<dyn FnMut()>>,
    system_sleep: CallbackSlot<Box<dyn FnMut()>>,
    system_wake: CallbackSlot<Box<dyn FnMut()>>,
    thermal_changed: CallbackSlot<Box<dyn FnMut()>>,
    keyboard_changed: CallbackSlot<Box<dyn FnMut()>>,
}

impl AndroidPlatform {
    /// Must be constructed on the Android GPUI render thread,
    /// after ALooper_prepare() has been called.
    pub fn new(
        dispatcher: Arc<AndroidDispatcher>,
        width: i32,
        height: i32,
        density_dpi: i32,
    ) -> Self {
        let dispatcher_trait: Arc<dyn gpui::PlatformDispatcher> = dispatcher.clone();

        let background_executor = BackgroundExecutor::new(dispatcher_trait.clone());

        let foreground_executor = ForegroundExecutor::new(dispatcher_trait);

        // Android's system fonts are not discovered automatically.
        let cosmic_text_system = CosmicTextSystem::new("Roboto");
        cosmic_text_system.load_fonts_dir("/system/fonts");
        let text_system: Arc<dyn PlatformTextSystem> = Arc::new(cosmic_text_system);

        let gpu_context: GpuContext = Rc::new(RefCell::new(None));

        let surface = Rc::new(RefCell::new(AndroidSurface::new(
            gpu_context,
            width,
            height,
        )));
        Self {
            surface,
            launch_callback: CallbackSlot::default(),
            dispatcher,
            background_executor,
            foreground_executor,
            text_system,
            input_callback: Rc::new(CallbackSlot::default()),
            frame_callback: Rc::new(CallbackSlot::default()),
            needs_redraw: Cell::new(false),
            resize_callback: Rc::new(CallbackSlot::default()),
            input_handler: Rc::new(RefCell::new(None)),
            reveal_input: Cell::new(None),
            display: Rc::new(AndroidDisplay::new(1, width, height, density_dpi)),
            displays_changed: CallbackSlot::default(),
            lifecycle_changed: CallbackSlot::default(),
            memory_warning: CallbackSlot::default(),
            open_urls: CallbackSlot::default(),
            quit: CallbackSlot::default(),
            reopen: CallbackSlot::default(),
            system_sleep: CallbackSlot::default(),
            system_wake: CallbackSlot::default(),
            thermal_changed: CallbackSlot::default(),
            keyboard_changed: CallbackSlot::default(),
        }
    }

    fn try_finish_launching(&self) {
        let atlas_ready = self.surface.borrow().sprite_atlas().is_some();
        log::info!("Android launch check: atlas_ready={atlas_ready}");

        if atlas_ready {
            if let Some(callback) = self.launch_callback.take() {
                log::info!("Android launch callback: entering");
                callback();
                log::info!("Android launch callback: completed");
            } else {
                log::info!("Android launch callback: not registered yet");
            }
        }
    }
    /// Update display metrics from the Android host.
    pub fn update_display(&self, width: i32, height: i32, density_dpi: i32) {
        let old_height = self.display.bounds().size.height;
        if !self.display.update(width, height, density_dpi) {
            return;
        }
        if self.display.bounds().size.height < old_height {
            self.reveal_input.set(Some(RevealAttempt::AtScreenEdge));
        }

        self.displays_changed.with(|callback| callback());

        let size = self.display.bounds().size;
        let scale_factor = self.display.scale_factor();
        self.resize_callback
            .with(|callback| callback(size, scale_factor));
    }

    /// Notify GPUI that the Android application lifecycle changed.
    pub fn notify_lifecycle(&self, phase: AppLifecyclePhase) {
        self.lifecycle_changed.with(|callback| callback(phase));
    }

    /// Notify GPUI about Android memory pressure.
    pub fn notify_memory_warning(&self) {
        self.memory_warning.with(|callback| callback());
    }

    /// Notify GPUI that Android's thermal state may have changed.
    pub fn notify_thermal_changed(&self) {
        self.thermal_changed.with(|callback| callback());
    }

    /// Deliver URLs received by the Android Activity.
    pub fn notify_open_urls(&self, urls: Vec<String>) {
        self.open_urls.with(|callback| callback(urls));
    }

    /// Attach an Android native surface.
    pub fn attach_surface(
        &self,
        native_window: NativeWindow,
        width: i32,
        height: i32,
    ) -> Result<()> {
        self.surface
            .borrow_mut()
            .attach(native_window, width, height)?;
        self.needs_redraw.set(true);
        self.try_finish_launching();
        Ok(())
    }

    /// Detach the Android surface without destroying GPU resources.
    pub fn detach_surface(&self) {
        self.surface.borrow_mut().detach();
    }

    /// Update the drawable dimensions.
    pub fn resize_surface(&self, width: i32, height: i32) {
        self.surface.borrow_mut().resize(width, height);
        self.needs_redraw.set(true);
    }

    /// Ask the GPUI window to draw and present if it has anything new.
    ///
    /// The host render loop calls this once per tick.
    pub fn request_frame(&self) {
        if !self.surface.borrow().is_attached() {
            return;
        }

        self.frame_callback.with(|callback| {
            let redraw = self.needs_redraw.replace(false);
            callback(RequestFrameOptions {
                require_presentation: redraw,
                force_render: redraw,
                ..Default::default()
            })
        });

        // Only after the frame above, so the field is laid out at the new size.
        match self.reveal_input.take() {
            // The edge is usually page padding, so this moves the page and not
            // a scrollable box that happens to sit in the middle of it.
            Some(RevealAttempt::AtScreenEdge) => {
                if self.scroll_input_into_view(|_| px(1.)) {
                    self.reveal_input.set(Some(RevealAttempt::AtCaret));
                }
            }
            // Still hidden: the field may be in a panel away from the edge.
            Some(RevealAttempt::AtCaret) => {
                self.scroll_input_into_view(|caret| caret.center().x);
            }
            None => {}
        }
    }

    /// If the focused field's caret is below the bottom edge, scroll whatever
    /// is at the middle of the screen, at the horizontal position `x` picks.
    ///
    /// Returns whether the caret was hidden and a scroll was sent.
    fn scroll_input_into_view(&self, x: impl FnOnce(Bounds<Pixels>) -> Pixels) -> bool {
        let mut caret = None;
        self.with_input_handler(|handler| {
            if handler.query_accepts_text_input() {
                caret = handler
                    .ime_candidate_bounds()
                    .or_else(|| handler.element_bounds());
            }
        });
        let Some(caret) = caret else {
            return false;
        };

        let viewport = self.display.bounds().size;
        let hidden = caret.bottom() + CARET_MARGIN - viewport.height;
        if hidden <= px(0.) {
            return false;
        }

        self.dispatch_input(PlatformInput::Scroll(ScrollEvent {
            position: point(
                x(caret).max(px(0.)).min(viewport.width - px(1.)),
                viewport.height / 2.,
            ),
            delta: ScrollDelta::Pixels(point(px(0.), -hidden)),
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        }));
        true
    }

    /// Access the shared Android rendering surface.
    pub fn surface(&self) -> Rc<RefCell<AndroidSurface>> {
        self.surface.clone()
    }

    pub fn dispatch_input(&self, event: PlatformInput) -> Option<DispatchEventResult> {
        self.input_callback.with(|callback| callback(event))
    }

    /// Apply typing from the soft or hardware keyboard to the focused field.
    pub fn handle_text(&self, event: TextEvent) {
        match event {
            TextEvent::Commit(text) => self.commit_text(&text),
            TextEvent::Compose(text) => self.with_input_handler(|handler| {
                handler.replace_and_mark_text_in_range(None, &text, None);
            }),
            TextEvent::FinishComposing => self.with_input_handler(|handler| handler.unmark_text()),
            TextEvent::Delete { before, after } => {
                for _ in 0..before {
                    self.press_key("backspace", None);
                }
                for _ in 0..after {
                    self.press_key("delete", None);
                }
            }
            TextEvent::Key(key) => {
                self.press_key(key, None);
            }
        }
    }

    /// Show the keyboard again if a tap landed on the focused field, for
    /// example after the user dismissed it.
    pub fn tapped(&self, position: Point<Pixels>) {
        self.with_input_handler(|handler| {
            if handler.query_accepts_text_input()
                && handler
                    .element_bounds()
                    .is_some_and(|bounds| bounds.contains(&position))
            {
                keyboard::set_visible(true);
            }
        });
    }

    fn commit_text(&self, text: &str) {
        if text == "\n" {
            self.press_key("enter", None);
            return;
        }

        // A single character is also a key press, which some widgets such as
        // the OTP input listen for instead of text input.
        let mut characters = text.chars();
        if let (Some(character), None) = (characters.next(), characters.next()) {
            let key = if character == ' ' {
                "space".to_string()
            } else {
                character.to_lowercase().to_string()
            };
            if !self.press_key(&key, Some(text.to_string())) {
                return;
            }
        }

        self.with_input_handler(|handler| handler.replace_text_in_range(None, text));
    }

    /// Returns whether the key press was left unhandled.
    fn press_key(&self, key: &str, key_char: Option<String>) -> bool {
        let keystroke = Keystroke {
            modifiers: Modifiers::default(),
            key: key.to_string(),
            key_char,
        };
        let result = self.dispatch_input(PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        }));
        self.dispatch_input(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
        result.is_none_or(|result| result.propagate)
    }

    fn with_input_handler(&self, apply: impl FnOnce(&mut PlatformInputHandler)) {
        // Release the slot while calling out, as GPUI may re-enter the window.
        let Some(mut handler) = self.input_handler.borrow_mut().take() else {
            return;
        };
        apply(&mut handler);
        self.input_handler.borrow_mut().get_or_insert(handler);
    }

    pub fn scale_factor(&self) -> f32 {
        self.display.scale_factor()
    }

    pub fn dispatcher(&self) -> &Arc<AndroidDispatcher> {
        &self.dispatcher
    }
}

struct AndroidKeyboardLayout;

impl PlatformKeyboardLayout for AndroidKeyboardLayout {
    fn id(&self) -> &str {
        "android-default"
    }

    fn name(&self) -> &str {
        "Android Default"
    }
}

impl Platform for AndroidPlatform {
    fn background_executor(&self) -> BackgroundExecutor {
        self.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.text_system.clone()
    }

    /// Android's host owns the event loop. Invoke GPUI startup and return.
    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        log::info!("Android Platform::run entered");
        self.launch_callback.set(on_finish_launching);
        log::info!("Android launch callback registered");
        self.try_finish_launching();
        log::info!("Android Platform::run returning");
    }

    fn quit(&self) {
        log::warn!("Android applications are terminated by the system or user");
    }

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<OsString>) {
        log::warn!("Restart is not supported by the Android platform backend");
    }

    fn activate(&self, _ignoring_other_apps: bool) {}

    fn hide(&self) {}

    fn hide_other_apps(&self) {}

    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        vec![self.display.clone()]
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.display.clone())
    }

    fn on_displays_changed(&self, callback: Box<dyn FnMut()>) {
        self.displays_changed.set(callback);
    }

    fn active_window(&self) -> Option<AnyWindowHandle> {
        None
    }

    fn open_window(
        &self,
        _handle: AnyWindowHandle,
        options: WindowParams,
    ) -> Result<Box<dyn PlatformWindow>> {
        let window = AndroidWindow::new(
            options,
            self.surface.clone(),
            self.display.clone(),
            self.input_callback.clone(),
            self.frame_callback.clone(),
            self.resize_callback.clone(),
            self.input_handler.clone(),
        )?;

        Ok(Box::new(window))
    }

    fn window_appearance(&self) -> WindowAppearance {
        WindowAppearance::Light
    }

    fn open_url(&self, url: &str) {
        log::warn!("Android URL opening is not implemented yet: {url}");
    }

    fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>) {
        self.open_urls.set(callback);
    }

    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }

    fn prompt_for_paths(
        &self,
        _options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        let (sender, receiver) = oneshot::channel();
        let _ = sender.send(Err(anyhow!(
            "Android document picker is not implemented yet"
        )));
        receiver
    }

    fn prompt_for_new_path(
        &self,
        _directory: &Path,
        _suggested_name: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        let (sender, receiver) = oneshot::channel();
        let _ = sender.send(Err(anyhow!("Android save dialog is not implemented yet")));
        receiver
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    fn reveal_path(&self, _path: &Path) {}

    fn open_with_system(&self, path: &Path) {
        log::warn!(
            "Android open-with-system is not implemented: {}",
            path.display()
        );
    }

    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        self.quit.set(callback);
    }

    fn on_reopen(&self, callback: Box<dyn FnMut()>) {
        self.reopen.set(callback);
    }

    fn on_system_sleep(&self, callback: Box<dyn FnMut()>) {
        self.system_sleep.set(callback);
    }

    fn on_system_wake(&self, callback: Box<dyn FnMut()>) {
        self.system_wake.set(callback);
    }

    fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>) {
        self.lifecycle_changed.set(callback);
    }

    fn on_memory_warning(&self, callback: Box<dyn FnMut()>) {
        self.memory_warning.set(callback);
    }

    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, _callback: Box<dyn FnMut(&dyn Action)>) {}

    fn on_will_open_app_menu(&self, _callback: Box<dyn FnMut()>) {}

    fn on_validate_app_menu_command(&self, _callback: Box<dyn FnMut(&dyn Action) -> bool>) {}

    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, callback: Box<dyn FnMut()>) {
        self.thermal_changed.set(callback);
    }

    fn prevent_idle_sleep(&self, _reason: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Err(anyhow!(
            "Android idle sleep prevention is not implemented yet"
        )))
    }

    fn app_path(&self) -> Result<PathBuf> {
        Ok(std::env::current_exe()?)
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        Ok(self.app_path()?.with_file_name(name))
    }

    fn set_cursor_style(&self, _style: CursorStyle) {}

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        false
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        None
    }

    fn write_to_clipboard(&self, _item: ClipboardItem) {}

    fn write_credentials(&self, _url: &str, _username: &str, _password: &[u8]) -> Task<Result<()>> {
        Task::ready(Err(anyhow!(
            "Android credential storage is not implemented yet"
        )))
    }

    fn read_credentials(&self, _url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Err(anyhow!(
            "Android credential storage is not implemented yet"
        )))
    }

    fn delete_credentials(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Err(anyhow!(
            "Android credential storage is not implemented yet"
        )))
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(AndroidKeyboardLayout)
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }

    fn on_keyboard_layout_change(&self, callback: Box<dyn FnMut()>) {
        self.keyboard_changed.set(callback);
    }
}
