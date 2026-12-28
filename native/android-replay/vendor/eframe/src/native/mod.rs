mod app_icon;
mod epi_integration;
mod event_loop_context;
mod pace;
pub mod run;

/// File storage which can be used by native backends.
#[cfg(feature = "persistence")]
pub mod file_storage;

pub(crate) mod winit_integration;

#[cfg(feature = "glow")]
mod glow_integration;

#[cfg(feature = "wgpu")]
mod lost_device;
#[cfg(feature = "wgpu")]
mod painter;
#[cfg(feature = "wgpu")]
mod shown;
#[cfg(feature = "wgpu")]
mod triangles;
#[cfg(feature = "wgpu")]
mod wgpu_integration;

#[cfg(all(target_os = "ios", feature = "wgpu", feature = "accesskit"))]
mod ios_accesskit;
