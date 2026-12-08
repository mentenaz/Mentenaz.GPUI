//! JNI bridge between the Activity's soft keyboard and GPUI.

use std::ffi::c_void;

use gpui_android::android::{
    host,
    keyboard::{self, TextEvent},
};
use jni_sys::{JNI_OK, JNIEnv, JavaVM, jclass, jint, jstring, jvalue};

// `android.view.KeyEvent` codes forwarded by the Activity.
const KEY_UP: jint = 19;
const KEY_DOWN: jint = 20;
const KEY_LEFT: jint = 21;
const KEY_RIGHT: jint = 22;
const KEY_TAB: jint = 61;
const KEY_ENTER: jint = 66;
const KEY_BACKSPACE: jint = 67;
const KEY_ESCAPE: jint = 111;
const KEY_FORWARD_DELETE: jint = 112;

/// Let GPUI show and hide the keyboard through
/// `GpuiActivity.setKeyboardVisible`.
///
/// # Safety
///
/// `env` and `class` must be the ones JNI passed for `GpuiActivity`.
pub unsafe fn register(env: *mut JNIEnv, class: jclass) {
    let registration = unsafe {
        let jni = &**env;
        let mut vm: *mut JavaVM = std::ptr::null_mut();
        let (Some(get_vm), Some(new_global_ref), Some(get_method)) =
            (jni.GetJavaVM, jni.NewGlobalRef, jni.GetStaticMethodID)
        else {
            log::error!("JNI functions needed for the keyboard are unavailable");
            return;
        };
        if get_vm(env, &mut vm) != JNI_OK {
            log::error!("Could not get the Java VM");
            return;
        }
        let method = get_method(env, class, c"setKeyboardVisible".as_ptr(), c"(Z)V".as_ptr());
        let class = new_global_ref(env, class);
        if method.is_null() || class.is_null() {
            log::error!("Could not find GpuiActivity.setKeyboardVisible");
            return;
        }
        // Raw pointers are not `Send`. These three stay valid for the life of
        // the process, so carry them as addresses.
        (vm as usize, class as usize, method as usize)
    };

    keyboard::set_visibility_listener(move |visible| {
        let (vm, class, method) = registration;
        let vm = vm as *mut JavaVM;
        // SAFETY: the VM, global class reference and method ID were obtained
        // above and are never released. The render thread stays attached
        // because it runs for as long as the process does.
        unsafe {
            let mut env: *mut c_void = std::ptr::null_mut();
            let Some(attach) = (**vm).AttachCurrentThread else {
                return;
            };
            if attach(vm, &mut env, std::ptr::null_mut()) != JNI_OK {
                log::error!("Could not attach the render thread to the Java VM");
                return;
            }
            let env = env.cast::<JNIEnv>();
            if let Some(call) = (**env).CallStaticVoidMethodA {
                let argument = [jvalue {
                    z: u8::from(visible),
                }];
                call(env, class as jclass, method as _, argument.as_ptr());
            }
        }
    });
}

/// # Safety
///
/// `env` must be a valid JNI environment and `text` a non-null Java string.
unsafe fn to_string(env: *mut JNIEnv, text: jstring) -> Option<String> {
    unsafe {
        let jni = &**env;
        let length = (jni.GetStringLength?)(env, text);
        let mut units = vec![0u16; usize::try_from(length).ok()?];
        (jni.GetStringRegion?)(env, text, 0, length, units.as_mut_ptr());
        Some(String::from_utf16_lossy(&units))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeImeCommit(
    env: *mut JNIEnv,
    _class: jclass,
    text: jstring,
) {
    // SAFETY: JNI passes a valid environment and the Activity a non-null string.
    if let Some(text) = unsafe { to_string(env, text) } {
        host::text_event(TextEvent::Commit(text));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeImeCompose(
    env: *mut JNIEnv,
    _class: jclass,
    text: jstring,
) {
    // SAFETY: JNI passes a valid environment and the Activity a non-null string.
    if let Some(text) = unsafe { to_string(env, text) } {
        host::text_event(TextEvent::Compose(text));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeImeFinishComposing(
    _env: *mut JNIEnv,
    _class: jclass,
) {
    host::text_event(TextEvent::FinishComposing);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeImeDelete(
    _env: *mut JNIEnv,
    _class: jclass,
    before: jint,
    after: jint,
) {
    host::text_event(TextEvent::Delete {
        before: usize::try_from(before).unwrap_or(0),
        after: usize::try_from(after).unwrap_or(0),
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeKey(
    _env: *mut JNIEnv,
    _class: jclass,
    key_code: jint,
) {
    let key = match key_code {
        KEY_UP => "up",
        KEY_DOWN => "down",
        KEY_LEFT => "left",
        KEY_RIGHT => "right",
        KEY_TAB => "tab",
        KEY_ENTER => "enter",
        KEY_BACKSPACE => "backspace",
        KEY_ESCAPE => "escape",
        KEY_FORWARD_DELETE => "delete",
        _ => return,
    };
    host::text_event(TextEvent::Key(key));
}
