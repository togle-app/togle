use crate::{
    theme::{display, palette, semibold},
    ui::{Density, provider_button},
};
use egui::{Button, TextEdit, Ui};
use std::time::{Duration, Instant};
use togle_session::{CODEX_DEVICE_PAGE, DeviceSignIn, DeviceSignInState, Provider};
pub use togle_session::{DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup};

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

#[derive(Default)]
pub struct AgentSetup {
    provider: Option<Provider>,
    name: String,
    sign_in: Option<DeviceSignIn>,
    checked: Option<Instant>,
    inventory_checked: Option<Instant>,
    interaction: Option<Instant>,
}

impl AgentSetup {
    pub fn has_unsaved_profile(&self) -> bool {
        !self.name.is_empty()
    }

    pub fn inventory_received(&mut self) {
        self.inventory_checked = Some(Instant::now());
    }

    pub fn update_sign_in(&mut self, sign_in: DeviceSignIn) {
        self.sign_in = Some(sign_in);
        self.checked = Some(Instant::now());
    }

    pub fn clear_sign_in(&mut self) {
        self.sign_in = None;
    }

    pub fn show(&mut self, ui: &mut Ui, setup: &DeviceAgentSetup) -> Option<DeviceAgentRequest> {
        self.show_at(ui, setup, Density::Desktop)
    }

    pub fn show_at(
        &mut self,
        ui: &mut Ui,
        setup: &DeviceAgentSetup,
        density: Density,
    ) -> Option<DeviceAgentRequest> {
        let touch = density == Density::Touch;
        let action = ui
            .scope(|ui| {
                ui.spacing_mut().interact_size.y = if touch { 44. } else { 30. };
                ui.spacing_mut().item_spacing.y = if touch { 10. } else { 7. };
                self.form(ui, setup, density)
            })
            .inner;
        if action.is_some()
            || self
                .sign_in
                .as_ref()
                .is_some_and(|login| login.state.is_pending())
        {
            return action;
        }
        // Inventory uses the same connection as Start. Do not disable the
        // profile between a pointer press and release, or immediately after
        // the user picked a provider and is reaching for its profile.
        let active = ui.input(|input| {
            input.pointer.any_down()
                || input.pointer.any_released()
                || input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Text(_)
                            | egui::Event::Paste(_)
                            | egui::Event::Key { pressed: true, .. }
                            | egui::Event::Ime(_)
                    )
                })
        });
        let now = Instant::now();
        let delay = self.inventory_delay(now, active);
        if delay.is_zero() && ui.is_enabled() {
            self.inventory_checked = Some(now);
            Some(DeviceAgentRequest::Inventory)
        } else {
            ui.ctx()
                .request_repaint_after(delay.max(Duration::from_millis(200)));
            None
        }
    }

    fn inventory_delay(&mut self, now: Instant, active: bool) -> Duration {
        if active {
            self.interaction = Some(now);
        }
        let remaining = |at: Option<Instant>, interval: Duration| {
            at.map_or(Duration::ZERO, |at| {
                interval.saturating_sub(now.saturating_duration_since(at))
            })
        };
        remaining(self.inventory_checked, Duration::from_secs(5))
            .max(remaining(self.interaction, Duration::from_millis(2800)))
    }

    fn form(
        &mut self,
        ui: &mut Ui,
        setup: &DeviceAgentSetup,
        density: Density,
    ) -> Option<DeviceAgentRequest> {
        let touch = density == Density::Touch;
        let colors = palette(ui.visuals());
        ui.label(egui::RichText::new("New session").font(display(if touch { 24. } else { 18. })));
        ui.label(egui::RichText::new(&setup.folder).color(colors.muted));
        if self.provider.is_none() {
            let mut installed = setup.agents.iter().filter(|agent| agent.installed);
            if let (Some(agent), None) = (installed.next(), installed.next()) {
                self.provider = Some(agent.provider);
            }
        }
        if let Some(sign_in) = &self.sign_in {
            if let Some(profile) = setup.profiles.iter().find(|profile| {
                profile.id == sign_in.profile && profile.provider == Provider::Codex
            }) {
                ui.label(format!("Codex · {}", profile.name));
            }
            ui.label(match sign_in.state {
                DeviceSignInState::Starting => "Requesting a sign-in code…",
                DeviceSignInState::Waiting => "Enter this code in ChatGPT and approve the sign-in.",
                DeviceSignInState::Canceling => "Canceling sign-in…",
                DeviceSignInState::Canceled => "Sign-in canceled.",
                DeviceSignInState::Connected => "Signed in. You can start a session with this profile.",
                DeviceSignInState::Failed => "Codex could not verify the sign-in. Check the account on the host, then try again.",
                DeviceSignInState::Expired => "The sign-in code expired. Request a new code.",
            });
            if let Some(code) = &sign_in.code {
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(&code.0);
                    if ui.button("Copy code").clicked() {
                        ui.ctx().copy_text(code.0.clone());
                    }
                    ui.hyperlink_to("Continue in ChatGPT", CODEX_DEVICE_PAGE);
                });
            }
            if sign_in.state.is_pending() {
                if sign_in.state != DeviceSignInState::Canceling
                    && ui.button("Cancel sign-in").clicked()
                {
                    return Some(DeviceAgentRequest::CancelSignIn {
                        profile: sign_in.profile.clone(),
                    });
                }
                let interval = Duration::from_secs(2);
                ui.ctx().request_repaint_after(interval);
                if ui.is_enabled() && self.checked.is_none_or(|at| at.elapsed() >= interval) {
                    self.checked = Some(Instant::now());
                    return Some(DeviceAgentRequest::SignInStatus {
                        profile: sign_in.profile.clone(),
                    });
                }
                return None;
            }
            ui.separator();
        }
        if setup.agents.iter().any(|agent| agent.installing) {
            for agent in setup.agents.iter().filter(|agent| agent.installing) {
                install_status(ui, agent.provider, agent.install_progress);
            }
            if ui.button("Check installation").clicked() {
                return Some(DeviceAgentRequest::Inventory);
            }
        }
        ui.label(egui::RichText::new("Agent").font(semibold(14.)));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            for agent in &setup.agents {
                let provider = agent.provider;
                let label = if agent.installed {
                    provider.label().to_owned()
                } else {
                    format!(
                        "{} · {}",
                        provider.label(),
                        if agent.installing {
                            "Installing"
                        } else if agent.can_install {
                            "Install"
                        } else {
                            "Unavailable"
                        }
                    )
                };
                if provider_button(
                    ui,
                    density,
                    provider,
                    self.provider == Some(provider),
                    &label,
                )
                .clicked()
                {
                    self.provider = Some(provider);
                    self.interaction = Some(Instant::now());
                }
            }
        });
        let provider = self.provider?;
        let agent = setup
            .agents
            .iter()
            .find(|agent| agent.provider == provider)?;
        if !agent.installed {
            if let Some(error) = &agent.install_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if agent.can_install
                && !agent.installing
                && ui.button(format!("Install {}", provider.label())).clicked()
            {
                return Some(DeviceAgentRequest::Install { provider });
            }
            if !agent.can_install && !agent.installing {
                ui.label("Install this CLI on the selected device.");
            }
            return None;
        }
        ui.separator();
        ui.label(egui::RichText::new("Profile").font(semibold(14.)));
        for profile in setup
            .profiles
            .iter()
            .filter(|profile| profile.provider == provider)
        {
            let request = ui
                .horizontal_wrapped(|ui| {
                    if ui
                        .button(format!("Open {} in Terminal", profile.name))
                        .clicked()
                    {
                        return Some(DeviceAgentRequest::Start {
                            provider,
                            profile: profile.id.clone(),
                            folder: String::new(),
                        });
                    }
                    if provider == Provider::Codex
                        && ui
                            .push_id(&profile.id, |ui| ui.button("Sign in"))
                            .inner
                            .clicked()
                    {
                        return Some(DeviceAgentRequest::SignIn {
                            profile: profile.id.clone(),
                        });
                    }
                    None
                })
                .inner;
            if request.is_some() {
                return request;
            }
        }
        ui.add(
            TextEdit::singleline(&mut self.name)
                .char_limit(60)
                .desired_width(if touch { ui.available_width() } else { 280.0 })
                .hint_text("New profile name"),
        );
        if ui
            .add_enabled(!self.name.trim().is_empty(), Button::new("Add profile"))
            .clicked()
        {
            return Some(DeviceAgentRequest::AddProfile {
                provider,
                name: std::mem::take(&mut self.name),
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passive_refresh_does_not_compete_with_an_active_profile_choice() {
        let mut form = AgentSetup::default();
        let start = Instant::now();
        form.inventory_checked = Some(start);
        let due = start + Duration::from_secs(5);
        assert_eq!(form.inventory_delay(due, false), Duration::ZERO);
        assert!(!form.inventory_delay(due, true).is_zero());
        assert!(
            !form
                .inventory_delay(due + Duration::from_secs(2), false)
                .is_zero()
        );
        assert_eq!(
            form.inventory_delay(due + Duration::from_secs(3), false),
            Duration::ZERO
        );
        let later = due + Duration::from_secs(20);
        assert!(!form.inventory_delay(later, true).is_zero());
        assert!(
            !form
                .inventory_delay(later + Duration::from_secs(9), true)
                .is_zero()
        );
    }
}
