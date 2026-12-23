//! Calls into the Android activity.
use anyhow::Result;
use jni::{JNIEnv, JavaVM, errors::Result as JniResult, objects::JObject};
use winit::platform::android::activity::AndroidApp;

/// Runs `act` with the activity. A Java exception becomes an error, so the
/// next call starts without it.
pub fn call<T>(
    app: &AndroidApp,
    act: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> JniResult<T>,
) -> Result<T> {
    // SAFETY: AndroidApp owns the VM and the global reference to its activity
    // for as long as the app runs.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }?;
    let mut env = vm.attach_current_thread_permanently()?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    let result = env.with_local_frame(8, |env| act(env, &activity));
    if env.exception_check()? {
        env.exception_clear()?;
    }
    Ok(result?)
}
