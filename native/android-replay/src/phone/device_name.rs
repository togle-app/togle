//! This installation’s name, before the owner chooses a different one.
use std::sync::OnceLock;
#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;

static NAME: OnceLock<String> = OnceLock::new();

pub(super) fn name() -> &'static str {
    NAME.get()
        .map(String::as_str)
        .unwrap_or(if cfg!(target_os = "ios") {
            "iPhone"
        } else {
            "Android"
        })
}

pub(super) fn detect(#[cfg(target_os = "android")] android: &AndroidApp) {
    #[cfg(target_os = "ios")]
    let value = {
        use objc2::MainThreadMarker;
        use objc2_ui_kit::UIDevice;
        let system =
            || MainThreadMarker::new().map(|mtm| UIDevice::currentDevice(mtm).name().to_string());
        #[cfg(target_abi = "sim")]
        let found = std::env::var("SIMULATOR_DEVICE_NAME").ok().or_else(system);
        #[cfg(not(target_abi = "sim"))]
        let found = system();
        found
    };
    #[cfg(target_os = "android")]
    let value: Option<String> = crate::activity::call(android, |env, activity| {
        let name = env
            .call_method(activity, "pairingDeviceName", "()Ljava/lang/String;", &[])?
            .l()?;
        let name = jni::objects::JString::from(name);
        let value = env.get_string(&name)?.into();
        Ok(value)
    })
    .ok();
    if let Some(value) = value {
        let value = value
            .trim()
            .chars()
            .take(togle_session::DEVICE_NAME)
            .collect::<String>();
        if togle_session::device_name_problem(&value, []).is_none() {
            let _ = NAME.set(value);
        }
    }
}
