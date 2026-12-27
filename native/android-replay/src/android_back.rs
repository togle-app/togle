//! The Back button and the Back gesture of Android. The activity reports a
//! press, and the page on the screen decides what it closes.
#[cfg(feature = "workspace-client")]
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};

static PRESSED: AtomicBool = AtomicBool::new(false);

/// Returns whether this app handles the press. The activity leaves the app
/// itself when it does not.
#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_TogleActivity_backPressed(
    _: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
) -> jni::sys::jboolean {
    let handled = crate::android_appearance::wake();
    if handled {
        PRESSED.store(true, Ordering::Release);
    }
    handled.into()
}

/// Hands a press to the page in this frame. Two presses before it count once.
#[cfg(feature = "workspace-client")]
pub fn apply(ctx: &egui::Context, input: &mut egui::RawInput) {
    if PRESSED.swap(false, Ordering::AcqRel) {
        togle_native_terminal::ui::press_back(ctx, input);
    }
}

/// Drops a press that still waits, because its page is gone. Today would leave
/// the app for it.
#[cfg(feature = "workspace-client")]
pub fn forget() {
    PRESSED.store(false, Ordering::Release);
}

/// A press as the activity reports it.
#[cfg(all(test, feature = "workspace-client"))]
pub fn press() {
    PRESSED.store(true, Ordering::Release);
}

/// Puts the app into the background, as Android does on its start page.
#[cfg(feature = "workspace-client")]
pub fn leave_app(app: &winit::platform::android::activity::AndroidApp) {
    let left = crate::activity::call(app, |env, activity| {
        env.call_method(activity, "leaveApp", "()V", &[])?.v()
    });
    if left.is_err() {
        log::warn!("The app could not move to the background");
    }
}
