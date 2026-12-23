//! A local session opens a program directly in a PTY. Remote choices hand
//! off to the shared phone/desktop setup form on the selected host.
use super::{Action, Launcher, PathBuf, Provider, install_lines};
use crate::devices::PairedSelection;
use eframe::egui::{self, Button, RichText, Ui};
use togle_native_terminal::{
    theme::{display, palette, semibold},
    ui::{
        AgentMark, Density, Icon, agent_button,
        page::{SmallStyle, Words, small_button},
    },
};

fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(10.);
    ui.label(RichText::new(title).font(semibold(14.)));
}

fn path_editor(ui: &mut Ui, field: &mut String, folder: bool) {
    ui.push_id(if folder { "folder" } else { "executable" }, |ui| {
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() - 86.).max(64.);
            let editor = egui::TextEdit::singleline(field)
                .vertical_align(egui::Align::Center)
                .margin(egui::Margin::symmetric(8, 2));
            ui.add_sized([width, 32.], editor);
            if ui.add_sized([74., 32.], Button::new("Browse")).clicked() {
                let picker = rfd::FileDialog::new();
                let path = if folder {
                    picker.pick_folder()
                } else {
                    picker.pick_file()
                };
                if let Some(path) = path {
                    *field = path.display().to_string();
                }
            }
        });
    });
}

fn open_button(ui: &mut Ui, title: &str, enabled: bool) -> bool {
    let colors = palette(ui.visuals());
    let ink = if ui.visuals().dark_mode {
        colors.bg
    } else {
        colors.surface
    };
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(title).font(semibold(13.)).color(ink))
            .min_size(egui::vec2(0., 35.))
            .fill(colors.accent)
            .corner_radius(8),
    )
    .clicked()
}

impl Launcher {
    pub(super) fn form(&mut self, ui: &mut Ui) -> Option<Action> {
        let margin = (ui.available_width() * 0.04).clamp(4., 26.);
        egui::Frame::NONE
            .inner_margin(margin)
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(620.));
                ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
                ui.spacing_mut().button_padding = egui::vec2(10., 6.);
                ui.label(RichText::new("New session").font(display(23.)));
                self.new_session(ui)
            })
            .inner
    }

    fn new_session(&mut self, ui: &mut Ui) -> Option<Action> {
        heading(ui, "Device");
        let mut selected = None;
        ui.horizontal_wrapped(|ui| {
            let hosts = self.paired.session_hosts();
            if hosts.is_empty() {
                self.local = true;
            }
            if device_button(ui, Icon::Computer, "This computer", self.local) {
                self.local = true;
            }
            for (id, name, icon) in hosts {
                ui.push_id(id, |ui| {
                    if device_button(ui, icon, name, false) {
                        selected = Some(PairedSelection::Start(id.to_owned()));
                    }
                });
            }
        });
        if let Some(selection) = selected {
            self.paired.choose(&mut self.client, selection);
            self.error = None;
            ui.ctx().request_repaint();
            return None;
        }
        if !self.local {
            return None;
        }

        heading(ui, "Project folder");
        path_editor(ui, &mut self.folder, true);
        let folder = PathBuf::from(self.folder.trim());
        let valid = folder.is_absolute();
        if !valid {
            ui.weak("Choose a project folder or enter its full path.");
        }
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Agent").font(semibold(14.)));
            if ui.small_button("Refresh installed agents").clicked() {
                self.error = self.reload_setup().err().map(|error| error.to_string());
            }
        });
        self.agent_picker(ui);
        let nothing = self
            .setup
            .agents
            .iter()
            .all(|agent| agent.executable.is_none())
            && !self.directory.programs.iter().any(|agent| agent.installed);
        if nothing && self.provider.is_none() && self.terminal_agent.is_none() {
            install_lines::show(ui, self.setup.agents.iter().map(|agent| agent.provider));
        }
        if self.terminal_agent.is_some() {
            return self.terminal_agent(ui, &folder);
        }
        self.agent_profile(ui, &folder)
    }

    /// An agent without a Chat has one way to start and no profiles.
    fn terminal_agent(&mut self, ui: &mut Ui, folder: &std::path::Path) -> Option<Action> {
        let id = self.terminal_agent.as_deref()?;
        let Some(agent) = self.directory.program(id) else {
            self.terminal_agent = None;
            return None;
        };
        let desk = Density::Desktop;
        let name = &agent.name;
        ui.add_space(4.);
        Words::Note.show(
            ui,
            desk,
            format!("{name} runs in a terminal of its own. It asks there, and you answer there."),
        );
        Words::Small.show(ui, desk, format!("Starts with: {}", agent.command));
        if !agent.installed {
            let program = agent.command.split_whitespace().next().unwrap_or_default();
            let line = format!("{name} is not on this computer: {program} was not found.");
            Words::Problem.show(ui, desk, line);
        }
        let ready = folder.is_absolute() && agent.installed;
        open_button(ui, "Open in Terminal", ready).then(|| Action::StartAgentProgram {
            id: agent.id.clone(),
            folder: folder.to_owned(),
            task: String::new(),
        })
    }

    // Plain programs, sign-in prompts and diagnostic shells never acquire
    // an agent card. Keep a separate way to return to them.
    pub(super) fn local_terminals(&mut self, ui: &mut Ui, reveal: bool) {
        egui::CollapsingHeader::new("Local terminals")
            .open(reveal.then_some(true))
            .show(ui, |ui| {
                let mut open = None;
                for row in self.sessions.iter().filter(|s| {
                    s.parent.is_none() && !s.ended && s.background_job.is_none() && !s.agent_item()
                }) {
                    let title = row.label.as_deref().unwrap_or(if row.sign_in {
                        "Sign in"
                    } else {
                        "Terminal"
                    });
                    ui.push_id(row.id, |ui| {
                        if ui
                            .button(format!("{title} · {}", row.folder.display()))
                            .clicked()
                        {
                            open = Some(row.id);
                        }
                    });
                }
                if let Some(id) = open {
                    match self.enter(ui.ctx(), id) {
                        Ok(()) => {
                            self.page = super::Page::Agents;
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error.to_string()),
                    }
                    ui.ctx().request_repaint();
                    return;
                }
                heading(ui, "Project folder");
                path_editor(ui, &mut self.folder, true);
                let folder = PathBuf::from(self.folder.trim());
                let action = if ui
                    .add_enabled(folder.is_absolute(), Button::new("Open project shell"))
                    .clicked()
                {
                    Some(Action::StartProjectShell { folder })
                } else {
                    ui.checkbox(&mut self.custom_program, "Other program");
                    if self.custom_program {
                        self.other_program(ui, &folder)
                    } else {
                        None
                    }
                };
                if let Some(action) = action {
                    let custom = matches!(action, Action::Start { .. });
                    match self.request(action) {
                        Ok(()) => {
                            if custom {
                                self.program.clear();
                                self.arguments.clear();
                                self.custom_program = false;
                            }
                            self.page = super::Page::Agents;
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error.to_string()),
                    }
                    ui.ctx().request_repaint();
                }
                if (!self.program.is_empty() || !self.arguments.is_empty())
                    && ui.button("Clear program and arguments").clicked()
                {
                    self.program.clear();
                    self.arguments.clear();
                }
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
    }

    fn agent_picker(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for agent in &self.setup.agents {
                let provider = agent.provider;
                let label = provider.label();
                let label = if agent.executable.is_some() {
                    label.to_owned()
                } else {
                    format!("{label} · Setup")
                };
                if togle_native_terminal::ui::provider_button(
                    ui,
                    Density::Desktop,
                    provider,
                    self.provider == Some(provider),
                    &label,
                )
                .clicked()
                {
                    self.provider = Some(provider);
                    self.terminal_agent = None;
                    self.profile = self
                        .setup
                        .profiles
                        .iter()
                        .find(|profile| profile.provider == provider)
                        .map(|profile| profile.id.clone());
                    self.edit = None;
                    self.error = None;
                }
            }
            for agent in &self.directory.programs {
                let chosen = self.terminal_agent.as_deref() == Some(&agent.id);
                let label = if agent.installed {
                    agent.name.clone()
                } else {
                    format!("{} · Not found", agent.name)
                };
                let mark = AgentMark::of(&agent.id, &agent.name);
                let button = agent_button(ui, Density::Desktop, mark, chosen, &label);
                let button = if agent.description.is_empty() {
                    button
                } else {
                    button.on_hover_text(&agent.description)
                };
                if button.clicked() {
                    self.terminal_agent = Some(agent.id.clone());
                    self.provider = None;
                    self.edit = None;
                    self.error = None;
                }
            }
        });
        if self.client.supports_agent_directory()
            && small_button(
                ui,
                Density::Desktop,
                "Add another agent",
                SmallStyle::Quiet,
                true,
            )
            .clicked()
        {
            self.add_agent();
        }
    }

    fn other_program(&mut self, ui: &mut Ui, folder: &std::path::Path) -> Option<Action> {
        heading(ui, "Executable");
        path_editor(ui, &mut self.program, false);
        ui.add(
            egui::TextEdit::multiline(&mut self.arguments)
                .hint_text("Optional arguments, one per line")
                .desired_width(ui.available_width())
                .desired_rows(3)
                .char_limit(8192),
        );
        let program = PathBuf::from(self.program.trim());
        if open_button(
            ui,
            "Run in Terminal",
            program.is_absolute() && folder.is_absolute(),
        ) {
            let args = self.arguments.lines().map(str::to_owned).collect();
            return Some(Action::Start {
                program,
                args,
                folder: folder.to_owned(),
            });
        }
        None
    }

    fn agent_profile(&mut self, ui: &mut Ui, folder: &std::path::Path) -> Option<Action> {
        let provider = self.provider?;
        let agent = self
            .setup
            .agents
            .iter()
            .find(|agent| agent.provider == provider)?;
        if agent.executable.is_none() {
            if agent.installing {
                togle_native_terminal::agent_setup::install_status(
                    ui,
                    provider,
                    agent.install_progress,
                );
                return None;
            }
            if let Some(error) = &agent.install_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if agent.can_install && ui.button(format!("Install {}", provider.label())).clicked() {
                return Some(Action::InstallAgent { provider });
            }
            ui.label(format!(
                "Install {} on this computer, then refresh.",
                provider.label()
            ));
            install_lines::install_line(ui, provider);
            return None;
        }
        heading(ui, "Profile");
        let selected = self.setup.profiles.iter().find(|profile| {
            profile.provider == provider && Some(&profile.id) == self.profile.as_ref()
        });
        let current_name = selected.map(|profile| profile.name.clone());
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("agent-profile")
                .selected_text(current_name.as_deref().unwrap_or("Choose a profile"))
                .show_ui(ui, |ui| {
                    for profile in self
                        .setup
                        .profiles
                        .iter()
                        .filter(|profile| profile.provider == provider)
                    {
                        if ui
                            .selectable_value(
                                &mut self.profile,
                                Some(profile.id.clone()),
                                &profile.name,
                            )
                            .clicked()
                        {
                            self.edit = None;
                            self.error = None;
                        }
                    }
                });
            if ui.button("Add profile").clicked() {
                self.edit = Some((None, String::new()));
            }
            if let Some(name) = current_name
                && ui.button("Rename").clicked()
            {
                self.edit = Some((self.profile.clone(), name));
            }
        });
        if let Some((id, name)) = &mut self.edit {
            let mut action = None;
            let mut cancel = false;
            ui.horizontal_wrapped(|ui| {
                ui.label("Profile name");
                ui.add(
                    egui::TextEdit::singleline(name)
                        .desired_width((ui.available_width() - 135.).clamp(80., 240.))
                        .char_limit(80),
                );
                if ui
                    .add_enabled(!name.trim().is_empty(), egui::Button::new("Save"))
                    .clicked()
                {
                    action = Some(Action::SaveProfile {
                        provider,
                        id: id.clone(),
                        name: name.clone(),
                    });
                }
                cancel = ui.button("Cancel").clicked();
            });
            if cancel {
                self.edit = None;
            }
            return action;
        }
        let id = self
            .setup
            .profiles
            .iter()
            .find(|p| p.provider == provider && Some(&p.id) == self.profile.as_ref())?
            .id
            .clone();
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if provider == Provider::Codex {
                if ui.button("Sign in with ChatGPT").clicked() {
                    action = Some(Action::SignInCodex {
                        id: id.clone(),
                        device_code: false,
                    });
                }
                if ui.button("Use a device code").clicked() {
                    action = Some(Action::SignInCodex {
                        id: id.clone(),
                        device_code: true,
                    });
                }
            } else if ui
                .button(if provider == Provider::Hermes {
                    "Set up Hermes"
                } else {
                    "Sign in to Claude"
                })
                .clicked()
            {
                action = Some(Action::SignInProfile {
                    provider,
                    id: id.clone(),
                });
            }
            if open_button(ui, "Open in Terminal", folder.is_absolute()) {
                action = Some(Action::LaunchProfile {
                    provider,
                    id,
                    folder: folder.to_owned(),
                });
            }
        });
        action
    }
}

fn device_button(ui: &mut Ui, icon: Icon, name: &str, selected: bool) -> bool {
    togle_native_terminal::ui::choice_button(ui, Density::Desktop, icon, selected, name)
        .on_hover_text(name)
        .clicked()
}
