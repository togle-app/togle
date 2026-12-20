use eframe::egui;
#[cfg(target_os = "ios")]
use std::path::PathBuf;
use togle_native_terminal::{Frame, Recording, Terminal, canvas::draw_terminal};
#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;

macro_rules! sample {
    ($name:literal) => {
        include_str!(concat!(
            "../../../mobile/modules/terminal/recordings/terminal/",
            $name,
            ".json"
        ))
    };
}

const SAMPLES: &[(&str, &str)] = &[
    ("Agent · 40 columns", sample!("agent-40")),
    ("Agent · 52 columns", sample!("agent-52")),
    ("Agent · 64 columns", sample!("agent-64")),
    ("Dev output · 40 columns", sample!("dev-40")),
    ("Dev output · 52 columns", sample!("dev-52")),
    ("Dev output · 64 columns", sample!("dev-64")),
    ("Test output · 40 columns", sample!("test-40")),
    ("Test output · 52 columns", sample!("test-52")),
    ("Test output · 64 columns", sample!("test-64")),
];

pub struct Replay {
    #[cfg(target_os = "android")]
    android: AndroidApp,
    #[cfg(target_os = "ios")]
    ghostty: PathBuf,
    sample: usize,
    refused: bool,
    frame: Result<Frame, String>,
}

impl Replay {
    #[cfg(target_os = "android")]
    fn new(android: AndroidApp) -> Self {
        Self {
            android,
            sample: 0,
            refused: false,
            frame: load(0, false),
        }
    }

    #[cfg(target_os = "ios")]
    pub fn new(ghostty: PathBuf) -> Self {
        Self {
            frame: load(&ghostty, 0, false),
            ghostty,
            sample: 0,
            refused: false,
        }
    }
}

impl eframe::App for Replay {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            #[cfg(target_os = "android")]
            {
                // The NativeActivity surface reaches behind the system status bar.
                let top = self.android.content_rect().top as f32 / ctx.pixels_per_point();
                ui.add_space(top.max(24.0));
            }
            #[cfg(target_os = "ios")]
            ui.add_space(64.0);
            let previous = (self.sample, self.refused);
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("recording")
                    .selected_text(SAMPLES[self.sample].0)
                    .show_ui(ui, |ui| {
                        for (i, (label, _)) in SAMPLES.iter().enumerate() {
                            ui.selectable_value(&mut self.sample, i, *label);
                        }
                    });
                if self.sample < 3 {
                    ui.radio_value(&mut self.refused, false, "Allow");
                    ui.radio_value(&mut self.refused, true, "Refuse");
                }
            });
            if previous != (self.sample, self.refused) {
                self.frame = load(
                    #[cfg(target_os = "ios")]
                    &self.ghostty,
                    self.sample,
                    self.refused,
                );
            }
            ui.separator();
            match &self.frame {
                Ok(frame) => {
                    egui::ScrollArea::vertical()
                        .id_salt(self.sample)
                        .show(ui, |ui| {
                            draw_terminal(ui, frame, true);
                        });
                }
                Err(error) => {
                    ui.label(error);
                }
            }
        });
    }
}

fn load(
    #[cfg(target_os = "ios")] ghostty: &std::path::Path,
    sample: usize,
    refused: bool,
) -> Result<Frame, String> {
    let (label, raw) = SAMPLES[sample];
    let recording = Recording::parse(raw).map_err(|error| error.to_string())?;
    #[cfg(target_os = "android")]
    let result = Terminal::load_packaged(recording.cols, recording.rows);
    #[cfg(target_os = "ios")]
    let result = unsafe { Terminal::load(ghostty, recording.cols, recording.rows) };
    let mut terminal = result.map_err(|error| error.to_string())?;
    let answer = if recording.answers.is_empty() {
        None
    } else {
        Some(if refused { "refuse" } else { "allow" })
    };
    recording
        .replay(&mut terminal, answer)
        .map_err(|error| error.to_string())?;
    let frame = terminal.frame().map_err(|error| error.to_string())?;
    #[cfg(target_os = "android")]
    log::info!("Rendered {label} ({})", answer.unwrap_or("output"));
    #[cfg(target_os = "ios")]
    eprintln!("Rendered {label} ({})", answer.unwrap_or("output"));
    Ok(frame)
}

#[unsafe(no_mangle)]
#[cfg(target_os = "android")]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("TogleNative")
            .with_max_level(log::LevelFilter::Info),
    );
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        android_app: Some(app.clone()),
        ..Default::default()
    };
    if let Err(error) = eframe::run_native(
        "Togle Native Dev",
        options,
        Box::new(move |_| Ok(Box::new(Replay::new(app)))),
    ) {
        log::error!("Could not open terminal replay: {error}");
    }
}
