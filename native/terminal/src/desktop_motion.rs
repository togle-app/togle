//! Query the desktop preference at most once a second during normal
//! rendering. Linux receives portal change notifications in desktop_linux.
use eframe::egui;
use std::time::{Duration, Instant};

pub(super) fn refresh(ctx: &egui::Context) {
    let key = egui::Id::new("desktop-motion-check");
    let now = Instant::now();
    if ctx
        .data(|d| d.get_temp::<Instant>(key))
        .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(1))
    {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(key, now));
    if let Some(reduced) = preference() {
        togle_native_terminal::theme::set_reduced_motion(ctx, reduced);
    }
}

#[cfg(windows)]
fn preference() -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled: i32 = 0;
    // SPI_GETCLIENTAREAANIMATION writes one Win32 BOOL to this address.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
    };
    (ok != 0).then_some(enabled == 0)
}

#[cfg(target_os = "macos")]
fn preference() -> Option<bool> {
    Some(objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion())
}

#[cfg(all(test, windows))]
#[test]
fn reads_current_user_animation_preference() {
    assert!(preference().is_some());
}
