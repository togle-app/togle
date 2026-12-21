use anyhow::{Context, Result};

#[cfg(target_os = "android")]
pub struct Clipboard<'a>(pub &'a winit::platform::android::activity::AndroidApp);

#[cfg(target_os = "android")]
impl Clipboard<'_> {
    pub fn copy(&self, text: &str) -> Result<()> {
        use jni::objects::{JObject, JValue};
        self.with_activity(|env, activity| {
            let text = JObject::from(env.new_string(text)?);
            anyhow::ensure!(
                env.call_method(
                    activity,
                    "copyTerminalText",
                    "(Ljava/lang/String;)Z",
                    &[JValue::Object(&text)],
                )?
                .z()?,
                "Android clipboard is unavailable"
            );
            Ok(())
        })
    }

    pub fn paste(&self) -> Result<String> {
        self.with_activity(|env, activity| {
            let text = env
                .call_method(activity, "pasteTerminalText", "()Ljava/lang/String;", &[])?
                .l()?;
            anyhow::ensure!(!text.is_null(), "The clipboard has no terminal text");
            Ok(env.get_string(&jni::objects::JString::from(text))?.into())
        })
    }

    fn with_activity<T>(
        &self,
        action: impl FnOnce(&mut jni::JNIEnv<'_>, jni::objects::JObject<'_>) -> Result<T>,
    ) -> Result<T> {
        // AndroidApp provides the VM and owns the global JNI reference to the Activity.
        let vm = unsafe { jni::JavaVM::from_raw(self.0.vm_as_ptr().cast()) }
            .context("Android VM unavailable")?;
        let mut env = vm.attach_current_thread()?;
        let activity = unsafe { jni::objects::JObject::from_raw(self.0.activity_as_ptr().cast()) };
        let result = env.with_local_frame(8, |env| action(env, activity));
        if env.exception_check()? {
            env.exception_clear()?;
            anyhow::bail!("Android clipboard is unavailable");
        }
        result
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
