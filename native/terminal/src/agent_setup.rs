use egui::{Button, TextEdit, Ui};
use std::time::{Duration, Instant};
use togle_session::{CODEX_DEVICE_PAGE, DeviceSignIn, DeviceSignInState, Provider};
pub use togle_session::{DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup};

#[derive(Default)]
pub struct AgentSetup {
    provider: Option<Provider>,
    name: String,
    sign_in: Option<DeviceSignIn>,
    checked: Option<Instant>,
    inventory_checked: Option<Instant>,
}

impl AgentSetup {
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
        let action = self.form(ui, setup);
        if action.is_some()
            || self
                .sign_in
                .as_ref()
                .is_some_and(|login| login.state.is_pending())
        {
            return action;
        }
        let interval = Duration::from_secs(5);
        ui.ctx().request_repaint_after(interval);
        if ui.is_enabled()
            && self
                .inventory_checked
                .is_none_or(|at| at.elapsed() >= interval)
        {
            self.inventory_checked = Some(Instant::now());
            return Some(DeviceAgentRequest::Inventory);
        }
        None
    }

    fn form(&mut self, ui: &mut Ui, setup: &DeviceAgentSetup) -> Option<DeviceAgentRequest> {
        ui.heading("New session");
        ui.weak(&setup.folder);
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
            ui.spinner();
            ui.label("Installing on this device");
            if ui.button("Check installation").clicked() {
                return Some(DeviceAgentRequest::Inventory);
            }
        }
        ui.horizontal_wrapped(|ui| {
            for agent in &setup.agents {
                ui.selectable_value(
                    &mut self.provider,
                    Some(agent.provider),
                    if agent.installed {
                        agent.provider.label().to_owned()
                    } else {
                        format!(
                            "{} · {}",
                            agent.provider.label(),
                            if agent.can_install {
                                "Install"
                            } else {
                                "Unavailable"
                            }
                        )
                    },
                );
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
        for profile in setup
            .profiles
            .iter()
            .filter(|profile| profile.provider == provider)
        {
            let request = ui
                .horizontal_wrapped(|ui| {
                    if agent.profile_chat && ui.button(format!("Chat · {}", profile.name)).clicked()
                    {
                        return Some(DeviceAgentRequest::StartChat {
                            provider,
                            profile: profile.id.clone(),
                        });
                    }
                    let terminal = if agent.profile_chat {
                        "Terminal"
                    } else {
                        "Start with"
                    };
                    if ui.button(format!("{terminal} {}", profile.name)).clicked() {
                        return Some(DeviceAgentRequest::Start {
                            provider,
                            profile: profile.id.clone(),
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
