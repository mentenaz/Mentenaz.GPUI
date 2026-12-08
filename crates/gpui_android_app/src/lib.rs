//! JNI application entry point for the native GPUI Android application.

#[cfg(target_os = "android")]
mod gallery;
#[cfg(target_os = "android")]
mod ime;

#[cfg(target_os = "android")]
mod android {
    use super::{gallery::Gallery, ime};
    use gpui::{App, WindowOptions, prelude::*};
    use gpui_android::android::touch::AndroidPointer;
    use gpui_component::Root;
    use gpui_component_assets::Assets;
    use jni_sys::{JNIEnv, jclass, jfloatArray, jint, jintArray, jobject};
    use ndk::native_window::NativeWindow;

    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeStart(
        env: *mut JNIEnv,
        class: jclass,
        story: jint,
    ) {
        android_logger::init_once(
            android_logger::Config::default().with_max_level(log::LevelFilter::Info),
        );
        // Android discards stderr, so route panics to logcat.
        std::panic::set_hook(Box::new(|info| log::error!("{info}")));

        // SAFETY: these are the arguments JNI passed for GpuiActivity.
        unsafe { ime::register(env, class) };

        let initial = usize::try_from(story).ok();

        gpui_android::android::host::start(Assets, move |cx: &mut App| {
            gpui_component_story::init(cx);

            cx.open_window(WindowOptions::default(), |window, cx| {
                let gallery = cx.new(|cx| Gallery::new(initial, window, cx));
                cx.new(|cx| Root::new(gallery, window, cx))
            })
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
