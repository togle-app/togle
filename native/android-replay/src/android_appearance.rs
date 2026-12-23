use eframe::egui;
use std::sync::{
    Mutex,
    atomic::{AtomicU8, Ordering},
};

const REDUCE_MOTION: u8 = 4;
static CURRENT: AtomicU8 = AtomicU8::new(0);
static CONTEXT: Mutex<Option<egui::Context>> = Mutex::new(None);

#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_TogleActivity_updateAppearance(
    _: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    dark: jni::sys::jboolean,
    reduced_motion: jni::sys::jboolean,
) {
    let mut value = if dark == 0 { 1 } else { 2 };
    if reduced_motion != 0 {
        value |= REDUCE_MOTION;
    }
    if CURRENT.swap(value, Ordering::AcqRel) != value {
        wake();
    }
}

/// Draws the next frame soon. Returns false before the app has a page.
pub fn wake() -> bool {
    let context = CONTEXT.lock().unwrap().clone();
    if let Some(context) = &context {
        context.request_repaint();
    }
    context.is_some()
}

#[cfg(feature = "workspace-client")]
pub fn register(context: &egui::Context) {
    *CONTEXT.lock().unwrap() = Some(context.clone());
}

#[cfg(feature = "workspace-client")]
pub fn reduced_motion() -> bool {
    CURRENT.load(Ordering::Acquire) & REDUCE_MOTION != 0
}

#[cfg(feature = "workspace-client")]
pub fn theme() -> Option<egui::Theme> {
    match CURRENT.load(Ordering::Acquire) & !REDUCE_MOTION {
        1 => Some(egui::Theme::Light),
        2 => Some(egui::Theme::Dark),
        _ => None,
    }
}
