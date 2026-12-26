//! Let users with a missing or unreliable GPU driver select a CPU adapter.
//! Only the desktop window uses this path. The session host stays headless.
use eframe::{
    egui_wgpu::{WgpuConfiguration, WgpuSetup},
    wgpu::DeviceType,
};
use std::{
    ffi::{OsStr, OsString},
    iter::Peekable,
    sync::Arc,
};

pub(super) fn software_requested(
    args: &mut Peekable<impl Iterator<Item = OsString>>,
    setting: Option<&OsStr>,
) -> bool {
    args.next_if(|arg| arg == "--software").is_some() || setting == Some(OsStr::new("1"))
}

pub(super) fn options(software: bool) -> WgpuConfiguration {
    let mut options = WgpuConfiguration::default();
    if software && let WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
        setup.native_adapter_selector = Some(Arc::new(|adapters, surface| {
            adapters
                .iter()
                .find(|adapter| {
                    adapter.get_info().device_type == DeviceType::Cpu
                        && surface.is_none_or(|surface| adapter.is_surface_supported(surface))
                })
                .cloned()
                .ok_or_else(|| "No compatible CPU graphics adapter. Start without --software and clear TOGLE_SOFTWARE_RENDERING.".to_owned())
        }));
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_is_an_explicit_launch_option() {
        let mut args = ["--software", "--check-renderer"]
            .map(OsString::from)
            .into_iter()
            .peekable();
        assert!(software_requested(&mut args, None));
        assert_eq!(args.next().unwrap(), "--check-renderer");
        let mut args = ["ghostty", "replay", "--software"]
            .map(OsString::from)
            .into_iter()
            .peekable();
        assert!(!software_requested(&mut args, Some(OsStr::new("0"))));
        assert!(software_requested(&mut args, Some(OsStr::new("1"))));
        assert_eq!(
            args.collect::<Vec<_>>(),
            ["ghostty", "replay", "--software"]
        );
    }

    #[test]
    fn normal_selection_keeps_all_adapters_and_forced_mode_requires_a_cpu() {
        let WgpuSetup::CreateNew(normal) = options(false).wgpu_setup else {
            unreachable!()
        };
        let WgpuSetup::CreateNew(forced) = options(true).wgpu_setup else {
            unreachable!()
        };
        assert!(normal.native_adapter_selector.is_none());
        assert!(forced.native_adapter_selector.unwrap()(&[], None).is_err());
    }
}
