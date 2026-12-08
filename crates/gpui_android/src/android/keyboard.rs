//! Soft keyboard support.
//!
//! The Activity owns the keyboard. It reports typing as [`TextEvent`]s and is
//! told when to show or hide it through the visibility listener.

use std::sync::OnceLock;

/// Text input reported by Android's input method or a hardware keyboard.
#[derive(Debug)]
pub enum TextEvent {
    /// Final text, replacing the composing text or the selection.
    Commit(String),
    /// Text still being composed by the input method.
    Compose(String),
    /// Keep the composing text as it is and stop composing.
    FinishComposing,
    /// Delete characters around the caret.
    Delete { before: usize, after: usize },
    /// A non-text key, named as in GPUI key bindings, e.g. `enter` or `left`.
    Key(&'static str),
}

type VisibilityListener = Box<dyn Fn(bool) + Send + Sync>;

static VISIBILITY_LISTENER: OnceLock<VisibilityListener> = OnceLock::new();

/// Register how to show or hide the soft keyboard. Only the first call counts.
///
/// The listener runs on the GPUI render thread and must not block on the
/// Android UI thread.
pub fn set_visibility_listener(listener: impl Fn(bool) + Send + Sync + 'static) {
    if VISIBILITY_LISTENER.set(Box::new(listener)).is_err() {
        log::warn!("Android keyboard listener was already registered");
    }
}

pub(crate) fn set_visible(visible: bool) {
    if let Some(listener) = VISIBILITY_LISTENER.get() {
        listener(visible);
    }
}
