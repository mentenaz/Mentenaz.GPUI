//! JNI application entry point for the native GPUI Android application.

#[cfg(target_os = "android")]
mod android {
    use gpui::{App, Context, Window, WindowOptions, div, prelude::*, rgb};
    use gpui_android::android::touch::AndroidPointer;
    use jni_sys::{JNIEnv, jclass, jfloatArray, jint, jintArray, jobject};
    use ndk::native_window::NativeWindow;

    #[derive(Default)]
    struct AndroidHome {
        taps: usize,
    }

    impl Render for AndroidHome {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap_4()
                .bg(rgb(0x0a0a0f))
                .text_color(rgb(0xffffff))
                .child(div().text_2xl().child("Mentenaz GPUI"))
                .child(
                    div()
                        .text_color(rgb(0xa3e635))
                        .child("Native Android renderer"),
                )
                .child(
                    div()
                        .id("tap-button")
                        .mt_8()
                        .px_8()
                        .py_4()
                        .rounded_lg()
                        .bg(rgb(0x27272f))
                        .active(|style| style.bg(rgb(0x4d7c0f)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.taps += 1;
                            log::info!("Tap button clicked: {}", this.taps);
                            cx.notify();
                        }))
                        .child(format!("Taps: {}", self.taps)),
                )
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeStart(
        _env: *mut JNIEnv,
        _class: jclass,
    ) {
        android_logger::init_once(
            android_logger::Config::default().with_max_level(log::LevelFilter::Info),
        );
        // Android discards stderr, so route panics to logcat.
        std::panic::set_hook(Box::new(|info| log::error!("{info}")));

        gpui_android::android::host::start(|cx: &mut App| {
            cx.open_window(
                WindowOptions {
                    titlebar: None,
                    ..Default::default()
                },
                |_, cx| cx.new(|_| AndroidHome::default()),
            )
            .expect("Failed to open initial GPUI Android window");

            cx.activate(true);
        });
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeSurfaceCreated(
        env: *mut JNIEnv,
        _class: jclass,
        surface: jobject,
        width: i32,
        height: i32,
        density_dpi: i32,
    ) {
        let Some(window) = (unsafe { NativeWindow::from_surface(env, surface) }) else {
            log::error!("ANativeWindow_fromSurface returned null");
            return;
        };

        gpui_android::android::host::surface_created(window, width, height, density_dpi);
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeTouch(
        env: *mut JNIEnv,
        _class: jclass,
        action: jint,
        action_index: jint,
        pointer_ids: jintArray,
        coordinates: jfloatArray,
    ) {
        // SAFETY: JNI passes a valid environment and non-null arrays, and the
        // buffers are sized from the pointer ID array's own length.
        let pointers = unsafe {
            let jni = &**env;
            let (Some(array_length), Some(read_ids), Some(read_coordinates)) = (
                jni.GetArrayLength,
                jni.GetIntArrayRegion,
                jni.GetFloatArrayRegion,
            ) else {
                log::error!("JNI array functions are unavailable");
                return;
            };

            let count = array_length(env, pointer_ids);
            let mut ids = vec![0; count as usize];
            let mut positions = vec![0.0; count as usize * 2];
            read_ids(env, pointer_ids, 0, count, ids.as_mut_ptr());
            read_coordinates(env, coordinates, 0, count * 2, positions.as_mut_ptr());

            ids.into_iter()
                .zip(positions.chunks_exact(2))
                .map(|(id, position)| AndroidPointer {
                    id,
                    x: position[0],
                    y: position[1],
                })
                .collect()
        };

        gpui_android::android::host::motion_event(action as u32, action_index as usize, pointers);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeSurfaceDestroyed(
        _env: *mut JNIEnv,
        _class: jclass,
    ) {
        if !gpui_android::android::host::surface_destroyed() {
            log::warn!("Timed out waiting for Android surface release");
        }
    }
}
