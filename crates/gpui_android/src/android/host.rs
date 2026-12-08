use std::{
    collections::VecDeque,
    rc::Rc,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::touch::{AndroidPointer, AndroidTouchTracker};
use gpui::{App, Application, AssetSource, Platform, PlatformInput, TouchPhase};
use ndk::native_window::NativeWindow;

use super::{dispatcher::AndroidDispatcher, keyboard::TextEvent, platform::AndroidPlatform};

type Launch = Box<dyn FnOnce(&mut App) + 'static>;

enum Command {
    SurfaceCreated {
        window: NativeWindow,
        width: i32,
        height: i32,
        density_dpi: i32,
    },
    SurfaceDestroyed,
    Text(TextEvent),
    Touch {
        action: u32,
        action_index: usize,
        pointers: Vec<AndroidPointer>,
    },
}

static COMMANDS: OnceLock<Mutex<VecDeque<Command>>> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();
static SURFACE_RELEASED: AtomicBool = AtomicBool::new(true);
static CURRENT_SURFACE: AtomicPtr<ndk_sys::ANativeWindow> = AtomicPtr::new(std::ptr::null_mut());

fn commands() -> &'static Mutex<VecDeque<Command>> {
    COMMANDS.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn post(command: Command) {
    commands()
        .lock()
        .expect("Android host command queue poisoned")
        .push_back(command);
}

pub fn start<F>(assets: impl AssetSource + Send, launch: F)
where
    F: FnOnce(&mut App) + Send + 'static,
{
    if STARTED.set(()).is_err() {
        return;
    }

    thread::Builder::new()
        .name("gpui-android-render".into())
        .spawn(move || render_thread(assets, Box::new(launch)))
        .expect("Failed to start GPUI Android render thread");
}

fn render_thread(assets: impl AssetSource, launch: Launch) {
    let mut assets = Some(assets);
    let looper = unsafe { ndk_sys::ALooper_prepare(0) };

    assert!(
        !looper.is_null(),
        "ALooper_prepare failed on GPUI render thread"
    );

    log::info!("GPUI Android render thread started");

    let dispatcher = AndroidDispatcher::new();

    let mut platform: Option<Rc<AndroidPlatform>> = None;
    let mut touch_tracker = AndroidTouchTracker::default();
    let mut application_handle = None;
    let mut launch = Some(launch);

    loop {
        let pending: Vec<Command> = commands()
            .lock()
            .expect("Android host command queue poisoned")
            .drain(..)
            .collect();

        for command in pending {
            match command {
                Command::SurfaceCreated {
                    window,
                    width,
                    height,
                    density_dpi,
                } => {
                    SURFACE_RELEASED.store(false, Ordering::Release);
                    let incoming = window.ptr().as_ptr();

                    if let Some(existing) = platform.as_ref() {
                        if CURRENT_SURFACE.load(Ordering::Acquire) == incoming {
                            existing.resize_surface(width, height);
                            existing.update_display(width, height, density_dpi);
                            SURFACE_RELEASED.store(true, Ordering::Release);
                            continue;
                        }

                        match existing.attach_surface(window, width, height) {
                            Ok(()) => {
                                existing.update_display(width, height, density_dpi);
                                CURRENT_SURFACE.store(incoming, Ordering::Release);
                                SURFACE_RELEASED.store(true, Ordering::Release);
                            }
                            Err(error) => {
                                log::error!("Android surface reattach failed: {error:#}");
                                SURFACE_RELEASED.store(true, Ordering::Release);
                            }
                        }
                        continue;
                    }

                    let created =
                        AndroidPlatform::new(dispatcher.clone(), width, height, density_dpi);

                    match created.attach_surface(window, width, height) {
                        Ok(()) => {
                            let platform_rc = Rc::new(created);
                            let gpui_platform: Rc<dyn Platform> = platform_rc.clone();

                            let application = Application::with_platform(gpui_platform)
                                .with_assets(assets.take().expect("assets already consumed"));

                            let handle = application
                                .run_embedded(launch.take().expect("GPUI launch already consumed"));

                            application_handle = Some(handle);
                            CURRENT_SURFACE.store(incoming, Ordering::Release);
                            platform = Some(platform_rc);

                            log::info!("GPUI Android application launched");
                        }
                        Err(error) => {
                            log::error!("Initial Android surface attach failed: {error:#}");
                            SURFACE_RELEASED.store(true, Ordering::Release);
                        }
                    }
                }

                Command::SurfaceDestroyed => {
                    if let Some(platform) = platform.as_ref() {
                        let events = touch_tracker.process(
                            super::touch::ACTION_CANCEL,
                            0,
                            &[],
                            platform.scale_factor(),
                        );

                        for event in events {
                            platform.dispatch_input(event);
                        }

                        platform.detach_surface();
                    }

                    CURRENT_SURFACE.store(std::ptr::null_mut(), Ordering::Release);
                    SURFACE_RELEASED.store(true, Ordering::Release);
                }

                Command::Touch {
                    action,
                    action_index,
                    pointers,
                } => {
                    if let Some(platform) = platform.as_ref() {
                        let events = touch_tracker.process(
                            action,
                            action_index,
                            &pointers,
                            platform.scale_factor(),
                        );

                        for event in events {
                            let released = match &event {
                                PlatformInput::Touch(touch) if touch.phase == TouchPhase::Ended => {
                                    Some(touch.position)
                                }
                                _ => None,
                            };
                            platform.dispatch_input(event);
                            if let Some(position) = released {
                                platform.tapped(position);
                            }
                        }
                    }
                }

                Command::Text(event) => {
                    if let Some(platform) = platform.as_ref() {
                        platform.handle_text(event);
                    }
                }
            }
        }

        dispatcher.tick();
        dispatcher.flush_main_thread_tasks();

        if let Some(platform) = platform.as_ref() {
            platform.request_frame();
        }

        unsafe {
            ndk_sys::ALooper_pollOnce(
                16,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
        }

        // Keep the GPUI ApplicationHandle alive for the lifetime of this thread.
        let _ = &application_handle;
    }
}

pub fn surface_created(window: NativeWindow, width: i32, height: i32, density_dpi: i32) {
    post(Command::SurfaceCreated {
        window,
        width,
        height,
        density_dpi,
    });
}

pub fn surface_destroyed() -> bool {
    SURFACE_RELEASED.store(false, Ordering::Release);
    post(Command::SurfaceDestroyed);

    let deadline = Instant::now() + Duration::from_secs(2);

    while !SURFACE_RELEASED.load(Ordering::Acquire) {
        if Instant::now() >= deadline {
            log::error!("Timed out waiting for Android surface release");
            return false;
        }

        thread::sleep(Duration::from_micros(200));
    }

    true
}

/// Queue Android motion-event data for processing on the GPUI render thread.
pub fn motion_event(action: u32, action_index: usize, pointers: Vec<AndroidPointer>) {
    post(Command::Touch {
        action,
        action_index,
        pointers,
    });
}

/// Queue keyboard input for processing on the GPUI render thread.
pub fn text_event(event: TextEvent) {
    post(Command::Text(event));
}
