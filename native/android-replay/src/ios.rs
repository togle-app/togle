#[cfg(all(target_os = "ios", not(feature = "workspace-client")))]
mod app;
#[cfg(all(target_os = "ios", feature = "workspace-client"))]
mod foreground;
#[cfg(all(target_os = "ios", feature = "workspace-client"))]
mod phone;

#[cfg(target_os = "ios")]
fn ghostty_library() -> std::io::Result<std::path::PathBuf> {
    Ok(std::env::current_exe()?
        .with_file_name("Frameworks")
        .join("GhosttyVT.framework")
        .join("GhosttyVT"))
}

#[cfg(target_os = "ios")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    #[cfg(feature = "workspace-client")]
    let title = phone::window_name();
    #[cfg(not(feature = "workspace-client"))]
    let title = "Togle Native Dev";
    eframe::run_native(
        title,
        options,
        Box::new(move |context| {
            #[cfg(feature = "workspace-client")]
            {
                context.egui_ctx.set_theme(eframe::egui::Theme::Light);
                togle_native_terminal::theme::apply(&context.egui_ctx);
                foreground::register(&context.egui_ctx);
                Ok(Box::new(phone::Phone::new(&context.egui_ctx)?))
            }
            #[cfg(not(feature = "workspace-client"))]
            {
                let _ = context;
                let library = ghostty_library()?;
                Ok(Box::new(app::Replay::new(library)))
            }
        }),
    )?;
    Ok(())
}

#[cfg(not(target_os = "ios"))]
fn main() {
    eprintln!("Build this replay trial for an iOS simulator target.");
}
