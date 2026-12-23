//! The view controller that shows a page of the system above Togle.
use anyhow::{Context, Result, ensure};
use objc2::rc::Retained;
use objc2_ui_kit::{UIView, UIViewController};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// `busy` says what to do while another page of the system is open.
pub(super) fn presenter(
    frame: &eframe::Frame,
    busy: &'static str,
) -> Result<Retained<UIViewController>> {
    let handle = frame
        .window_handle()
        .context("The Togle window is unavailable")?;
    let RawWindowHandle::UiKit(view) = handle.as_raw() else {
        anyhow::bail!("Togle needs an iOS window for this");
    };
    // SAFETY: The borrowed Winit handle identifies its live UIView on this main thread.
    let view = unsafe { view.ui_view.cast::<UIView>().as_ref() };
    let presenter = view
        .window()
        .and_then(|window| window.rootViewController())
        .context("The Togle window is unavailable")?;
    ensure!(
        presenter.presentedViewController().is_none() && !presenter.isBeingDismissed(),
        busy
    );
    Ok(presenter)
}
