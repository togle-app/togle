//! Hands text to another app through the share sheet of the system.
use anyhow::Result;

#[cfg(target_os = "android")]
pub(super) fn text(app: &winit::platform::android::activity::AndroidApp, text: &str) -> Result<()> {
    use anyhow::Context;
    use jni::objects::{JObject, JValue};
    crate::activity::call(app, |env, activity| {
        let text = JObject::from(env.new_string(text)?);
        env.call_method(
            activity,
            "shareText",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&text)],
        )?;
        Ok(())
    })
    .context("Could not open the share sheet.")
}

#[cfg(target_os = "ios")]
pub(super) fn text(frame: &eframe::Frame, text: &str) -> Result<()> {
    use anyhow::Context;
    use objc2::{MainThreadMarker, MainThreadOnly, runtime::AnyObject};
    use objc2_foundation::{NSArray, NSString};
    use objc2_ui_kit::UIActivityViewController;

    let main = MainThreadMarker::new().context("Could not open the share sheet.")?;
    let presenter = super::presenter::presenter(frame, "Close the current window before sharing")?;
    let text = NSString::from_str(text);
    let item: &AnyObject = &text;
    let items = NSArray::from_slice(&[item]);
    // SAFETY: UIActivityViewController takes strings as items, and this runs
    // on the main thread.
    let sheet = unsafe {
        UIActivityViewController::initWithActivityItems_applicationActivities(
            UIActivityViewController::alloc(main),
            &items,
            None,
        )
    };
    // An iPad shows the sheet as a popover, which has to start somewhere.
    if let Some(popover) = sheet.popoverPresentationController()
        && let Some(view) = presenter.view()
    {
        popover.setSourceRect(view.bounds());
        popover.setSourceView(Some(&view));
    }
    presenter.presentViewController_animated_completion(&sheet, true, None);
    Ok(())
}
