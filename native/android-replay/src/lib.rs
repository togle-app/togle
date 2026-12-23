#[cfg(all(target_os = "android", feature = "workspace-client"))]
mod activity;
#[cfg(target_os = "android")]
mod android_appearance;
#[cfg(target_os = "android")]
mod android_back;
#[cfg(target_os = "android")]
mod android_ime;
#[cfg(all(target_os = "android", not(feature = "workspace-client")))]
mod app;
#[cfg(target_os = "android")]
mod foreground;
#[cfg(all(target_os = "android", feature = "workspace-client"))]
mod phone;

#[cfg(target_os = "android")]
fn android_options(app: winit::platform::android::activity::AndroidApp) -> eframe::NativeOptions {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetupCreateNew};
    use std::sync::Arc;

    let mut setup = WgpuSetupCreateNew::default();
    let standard_descriptor = setup.device_descriptor;
    setup.device_descriptor = Arc::new(move |adapter| {
        let mut descriptor = standard_descriptor(adapter);
        let supported = adapter.limits();
        if !descriptor.required_limits.check_limits(&supported) {
            // egui uses the basic drawing pipeline on adapters with smaller uniform buffers.
            descriptor.required_limits = wgpu::Limits::downlevel_webgl2_defaults()
                .using_resolution(supported.clone())
                .using_alignment(supported);
        }
        descriptor
    });
    eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        android_app: Some(app),
        wgpu_options: WgpuConfiguration {
            wgpu_setup: setup.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}
