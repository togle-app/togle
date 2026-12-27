//! Let users with a missing or unreliable GPU driver select a CPU adapter.
//! Only the desktop window uses this path. The session host stays headless.
use eframe::{
    egui_wgpu::{RenderState, WgpuConfiguration, WgpuSetup},
    wgpu::{DeviceType, Error},
};
use std::{
    ffi::{OsStr, OsString},
    iter::Peekable,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

/// So many graphics errors are written down. One that comes with every frame
/// would fill the disk.
const TOLD: u32 = 20;

pub(super) fn software_requested(
    args: &mut Peekable<impl Iterator<Item = OsString>>,
    setting: Option<&OsStr>,
) -> bool {
    args.next_if(|arg| arg == "--software").is_some() || setting == Some(OsStr::new("1"))
}

pub(super) fn options(software: bool) -> WgpuConfiguration {
    let mut options = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup else {
        return options;
    };
    // egui asks for 8192 pixels. A window across two screens can be wider, and
    // an old adapter can have less.
    let usual = Arc::clone(&setup.device_descriptor);
    setup.device_descriptor = Arc::new(move |adapter| {
        let mut device = usual(adapter);
        let most = adapter.limits().max_texture_dimension_2d;
        device.required_limits.max_texture_dimension_2d = most;
        device
    });
    if software {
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

/// Without this, wgpu ends the program with the first error that it finds. One
/// picture is missing then, and the next frame draws a new one.
pub(super) fn outlive_errors(state: &RenderState) {
    let seen = AtomicU32::new(0);
    state
        .device
        .on_uncaptured_error(Arc::new(move |error: Error| {
            let nth = seen.fetch_add(1, Ordering::Relaxed);
            if nth < TOLD {
                eprintln!("Togle graphics: {}", kind(&error));
            }
        }));
}

fn kind(error: &Error) -> &'static str {
    match error {
        Error::OutOfMemory { .. } => "out of memory",
        Error::Validation { .. } => "a step that the graphics library refused",
        Error::Internal { .. } => "an error inside the graphics library",
    }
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
