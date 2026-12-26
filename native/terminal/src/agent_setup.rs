//! Words about the agents of a computer that is set up from here.
use egui::Ui;
pub use togle_session::{DeviceAgentResult, DeviceAgentSetup};
use togle_session::{DeviceSignInState, Provider};

pub fn install_status(
    ui: &mut Ui,
    provider: Provider,
    progress: Option<togle_session::InstallProgress>,
) {
    let label = format!("Installing {}…", provider.label());
    let Some(progress) = progress.filter(|value| value.received > 0) else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(label);
        });
        return;
    };
    let mb = progress.received as f64 / 1_000_000.;
    if let Some(total) = progress.total.filter(|n| *n >= progress.received) {
        let ratio = progress.received as f32 / total as f32;
        ui.label(format!(
            "{label} {mb:.1} / {:.1} MB",
            total as f64 / 1_000_000.
        ));
        ui.add(
            egui::ProgressBar::new(ratio)
                .desired_width(ui.available_width())
                .desired_height(5.),
        );
    } else {
        ui.label(format!("{label} {mb:.1} MB"));
    }
}

/// How far a sign-in is that someone confirms in the browser.
pub fn sign_in_words(state: DeviceSignInState) -> &'static str {
    match state {
        DeviceSignInState::Starting => "Requesting a sign-in code…",
        DeviceSignInState::Waiting => "Enter this code in ChatGPT and approve the sign-in.",
        DeviceSignInState::Canceling => "Canceling sign-in…",
        DeviceSignInState::Canceled => "Sign-in canceled.",
        DeviceSignInState::Connected => "Signed in. You can start a session with this profile.",
        DeviceSignInState::Failed => {
            "Codex could not verify the sign-in. Check the account on the computer, then try again."
        }
        DeviceSignInState::Expired => "The sign-in code expired. Request a new code.",
    }
}

/// How much of an agent arrived, as "12.3 / 40.0 MB".
pub fn megabytes(progress: Option<togle_session::InstallProgress>) -> String {
    let Some(progress) = progress.filter(|progress| progress.received > 0) else {
        return String::new();
    };
    let mb = |bytes: u64| bytes as f64 / 1_000_000.;
    let received = mb(progress.received);
    match progress.total.filter(|total| *total >= progress.received) {
        Some(total) => format!("{received:.1} / {:.1} MB", mb(total)),
        None => format!("{received:.1} MB"),
    }
}
