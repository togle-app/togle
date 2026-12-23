use anyhow::{Context, Result};
use eframe::egui::{self, OutputCommand};

/// egui-winit falls back to an app-only clipboard on mobile. Consume
/// explicit Copy commands once, leaving URL and image output untouched.
pub(super) fn take_text(ctx: &egui::Context) -> Option<String> {
    ctx.output_mut(|out| {
        let mut last = None;
        out.commands.retain_mut(|command| match command {
            OutputCommand::CopyText(text) => {
                last = Some(std::mem::take(text));
                false
            }
            _ => true,
        });
        last
    })
}

#[cfg(target_os = "android")]
pub struct Clipboard<'a>(pub &'a winit::platform::android::activity::AndroidApp);

#[cfg(target_os = "android")]
impl Clipboard<'_> {
    pub fn copy(&self, text: &str) -> Result<()> {
        use jni::objects::{JObject, JValue};
        let copied = crate::activity::call(self.0, |env, activity| {
            let text = JObject::from(env.new_string(text)?);
            let values = [JValue::Object(&text)];
            env.call_method(
                activity,
                "copyTerminalText",
                "(Ljava/lang/String;)Z",
                &values,
            )?
            .z()
        });
        anyhow::ensure!(
            matches!(copied, Ok(true)),
            "Android clipboard is unavailable"
        );
        Ok(())
    }

    pub fn paste(&self) -> Result<String> {
        let text = crate::activity::call(self.0, |env, activity| {
            let text = env
                .call_method(activity, "pasteTerminalText", "()Ljava/lang/String;", &[])?
                .l()?;
            if text.is_null() {
                return Ok(None);
            }
            let text = env.get_string(&jni::objects::JString::from(text))?.into();
            Ok(Some(text))
        });
        let text = text.context("Android clipboard is unavailable")?;
        text.context("The clipboard has no terminal text")
    }
}

#[cfg(target_os = "ios")]
pub struct Clipboard;

#[cfg(target_os = "ios")]
impl Clipboard {
    pub fn copy(&self, text: &str) -> Result<()> {
        use objc2_foundation::NSString;
        let board = self.board()?;
        let text = NSString::from_str(text);
        // UIPasteboard's string property accepts an NSString on the UIKit main thread.
        let (): () = unsafe { objc2::msg_send![&*board, setString: &*text] };
        Ok(())
    }

    pub fn paste(&self) -> Result<String> {
        use objc2::{msg_send, rc::Retained};
        use objc2_foundation::NSString;
        let board = self.board()?;
        // UIPasteboard's string property contains plain text, or nil.
        let text: Option<Retained<NSString>> = unsafe { msg_send![&*board, string] };
        Ok(text
            .context("The clipboard has no terminal text")?
            .to_string())
    }

    fn board(&self) -> Result<objc2::rc::Retained<objc2::runtime::AnyObject>> {
        use objc2::{MainThreadMarker, class, msg_send};
        let _main = MainThreadMarker::new().context("The clipboard needs the UIKit main thread")?;
        // UIKit returns the system-wide UIPasteboard instance.
        let board: Option<objc2::rc::Retained<objc2::runtime::AnyObject>> =
            unsafe { msg_send![class!(UIPasteboard), generalPasteboard] };
        board.context("The system clipboard is unavailable")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_only_forwards_text_once_and_never_requests_a_browser() {
        let ctx = egui::Context::default();
        let frame = ctx.run(Default::default(), |ctx| {
            assert!(take_text(ctx).is_none());
            ctx.copy_text("https://example.org/".into());
            assert_eq!(take_text(ctx).as_deref(), Some("https://example.org/"));
            assert!(take_text(ctx).is_none());
        });
        assert!(frame.platform_output.commands.is_empty());
        let frame = ctx.run(Default::default(), |ctx| {
            ctx.open_url(egui::OpenUrl::new_tab("https://example.org/"));
            assert!(take_text(ctx).is_none());
        });
        assert!(matches!(
            frame.platform_output.commands.as_slice(),
            [OutputCommand::OpenUrl(_)]
        ));
    }
}
