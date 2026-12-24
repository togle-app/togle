//! Presentation for the active PTY. All state is derived from list reports.
//! Drawing a heading cannot acquire input, spawn an agent or stop a session.
use eframe::egui::{self, Align, Layout, RichText, Ui};
use std::time::SystemTime;
use togle_native_terminal::{
    theme::{palette, semibold},
    ui::{
        AgentMark, Density, Icon, MenuItem, SessionStatus, ToolbarIcon, age, menu,
        page::{SmallStyle, small_button},
        provider_for, title_without_provider,
    },
};
use togle_session::{AgentGroups, Provider, Session, SharedSession};

pub(crate) enum Intent {
    Task(u64),
    Archive(bool),
    Stop,
    EndCommands,
    HandBack,
}

/// Why someone would end it.
const COMMAND_RUNS: &str = "Stop ended the agent’s turn. The command it started is still running.";

/// What is said after that.
pub(crate) fn ended(commands: usize) -> String {
    match commands {
        0 => "The command had already ended.".into(),
        1 => "Ended the command that was running.".into(),
        _ => format!("Ended {commands} commands that were running."),
    }
}

enum Place {
    Local(String),
    Remote(Icon, Option<(String, String)>),
}

pub(crate) struct Heading {
    place: Place,
    pub archived: Option<bool>,
    title: String,
    project: String,
    location: String,
    provider: Option<Provider>,
    mark: Option<AgentMark>,
    pub(super) detail: String,
    pub(super) model: Option<String>,
    updated: u64,
    status: SessionStatus,
    /// A command goes on after someone stopped the agent.
    pub commands: bool,
    pub tasks: Vec<(u64, String)>,
}

impl Heading {
    pub fn local(
        session: &Session,
        groups: &AgentGroups,
        names: &togle_native_terminal::ui::SessionNames,
    ) -> Self {
        let title = names
            .display(&session.id.to_string(), &groups.title(session))
            .to_owned();
        let location = session.folder.display().to_string();
        let (key, project) = crate::agent_group::breadcrumb(groups, session);
        let provider = session
            .cli
            .as_ref()
            .map(|p| p.provider)
            .or_else(|| session.imported.as_ref().map(|p| p.provider))
            .or_else(|| session.codex_profile.as_ref().map(|_| Provider::Codex));
        let profile = session
            .cli
            .as_ref()
            .map(|p| p.name.as_str())
            .or(session.codex_profile.as_deref());
        let detail = if session.sign_in {
            "Sign in".into()
        } else if let Some(provider) = provider {
            togle_native_terminal::ui::agent_caption(provider, profile)
        } else if let Some(program) = &session.program {
            program.name.clone()
        } else {
            "Terminal".to_owned()
        };
        let program = session.program.as_ref();
        let mark = provider
            .map(AgentMark::from)
            .or_else(|| program.map(|program| AgentMark::of(&program.id, &program.name)));
        Self {
            place: Place::Local(key),
            archived: None,
            title,
            project,
            location,
            provider,
            mark,
            detail,
            model: None,
            updated: session.updated_at,
            status: SessionStatus::from_local(session),
            commands: session.commands_running,
            tasks: Vec::new(),
        }
    }

    pub fn paired(
        row: &SharedSession,
        device: &togle_session::PairedHost,
        names: &togle_native_terminal::ui::SessionNames,
    ) -> Self {
        let provider = provider_for(&row.agent);
        let mark = AgentMark::reported(&row.agent);
        let detail = match (provider, mark) {
            (Some(provider), _) => {
                togle_native_terminal::ui::agent_caption(provider, row.profile_label.as_deref())
            }
            (None, Some(_)) => row.agent.clone(),
            (None, None) => "Terminal".to_owned(),
        };
        Self {
            title: names.display(&row.key, &row.title).to_owned(),
            place: Place::Remote(
                Icon::host(device.server),
                togle_native_terminal::ui::is_agent_report(&row.agent, row.can_read).then(|| {
                    let (key, title) = crate::agent_group::shared(row);
                    (key, title.to_owned())
                }),
            ),
            archived: None,
            project: device.name.clone(),
            location: row.folder.clone(),
            provider,
            mark,
            detail,
            model: None,
            updated: row.updated_at,
            status: SessionStatus::from_report(&row.state, row.waiting),
            commands: false,
            tasks: Vec::new(),
        }
    }

    pub fn stopped(&mut self) {
        if self.status != SessionStatus::Failed {
            self.status = SessionStatus::Stopped;
        }
    }

    pub fn terminal_title(&self) -> Option<&'static str> {
        self.provider.map(Provider::label)
    }

    pub fn show(&self, ui: &mut Ui) -> Option<u64> {
        let permissions = self.provider.map(|_| {
            |ui: &mut Ui| {
                use togle_native_terminal::ui::{
                    CLI_PERMISSIONS, STOPPED_PERMISSIONS, YoloControl, YoloMode,
                };
                let reason = if self.status == SessionStatus::Stopped {
                    STOPPED_PERMISSIONS
                } else {
                    CLI_PERMISSIONS
                };
                YoloControl::<()>::default().show(
                    ui,
                    Density::Desktop,
                    YoloMode::unavailable(reason),
                    &self.title,
                );
            }
        });
        match self.managed(ui, false, false, permissions) {
            Some(Intent::Task(id)) => Some(id),
            _ => None,
        }
    }

    pub(super) fn managed(
        &self,
        ui: &mut Ui,
        stop: bool,
        hand_back: bool,
        permission: Option<impl FnOnce(&mut Ui)>,
    ) -> Option<Intent> {
        let mut intent = None;
        let manage = self.archived.is_some() || stop;
        let action_width = if manage { 38. } else { 0. }
            + if hand_back { 94. } else { 0. }
            + if self.commands { 176. } else { 0. };
        let wrap = ui.available_width() < action_width + 134.;
        let width = (ui.available_width() - if wrap { 0. } else { action_width }).max(1.);
        let actions = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if manage {
                let more = ToolbarIcon::More.show(ui, Density::Desktop, false, "Manage session");
                let chosen = menu(&more, |ui| {
                    if let Some(archived) = self.archived {
                        let label = if archived {
                            "Restore to Agents"
                        } else {
                            "Archive session"
                        };
                        if MenuItem::new(label).show(ui, true) {
                            return Some(Intent::Archive(!archived));
                        }
                    }
                    let end = stop && MenuItem::new("Stop agent").danger().show(ui, true);
                    end.then_some(Intent::Stop)
                });
                if let Some(Some(intent)) = chosen {
                    return Some(intent);
                }
            }
            if self.commands {
                let label = "End the running command";
                let end = egui::Button::new(RichText::new(label).font(semibold(12.)));
                if ui.add(end).on_hover_text(COMMAND_RUNS).clicked() {
                    return Some(Intent::EndCommands);
                }
            }
            if hand_back
                && ui
                    .button("Hand back")
                    .on_hover_text("Use this same running agent in your own terminal.")
                    .clicked()
            {
                return Some(Intent::HandBack);
            }
            None
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.allocate_ui_with_layout(
                egui::vec2(width, 29.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    self.breadcrumb(ui)
                },
            );
            if !wrap {
                intent = actions(ui);
            }
        });
        if wrap {
            intent = ui.horizontal_wrapped(actions).inner;
        }
        ui.add_space(3.);
        let task_width = if self.tasks.is_empty() { 0. } else { 99. };
        let mode_width = if permission.is_some() { 80. } else { 0. };
        let controls_width = task_width + mode_width;
        let inline = ui.available_width() >= controls_width + 290.;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            self.status
                .pill_fitting(ui, Density::Desktop, ui.available_width());
            if inline {
                let width = (ui.available_rect_before_wrap().width() - controls_width - 8.).max(1.);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 24.),
                    Layout::left_to_right(Align::Center),
                    |ui| self.provider_line(ui),
                );
            }
            // A wrapping layout reports the full row in available_width(),
            // including the space already occupied by the status pill.
            let remaining = ui.available_rect_before_wrap().width();
            if controls_width > 0. && remaining > controls_width {
                ui.add_space(remaining - controls_width);
            }
            if let Some(permission) = permission {
                permission(ui);
            }
            if !self.tasks.is_empty()
                && let Some(id) = self.task_link(ui)
            {
                intent = Some(Intent::Task(id));
            }
        });
        if !inline {
            ui.horizontal(|ui| self.provider_line(ui));
        }
        ui.add_space(3.);
        intent
    }

    fn breadcrumb(&self, ui: &mut Ui) {
        let colors = palette(ui.visuals());
        ui.spacing_mut().item_spacing.x = 6.;
        if ui.available_width() > 120. {
            // Match the project mark in the sidebar even when both labels
            // coincide. The group's name and the agent's name are independent.
            let available = ui.available_width();
            let label = |ui: &mut Ui, ink: egui::Color32| {
                ui.spacing_mut().item_spacing.x = 5.;
                match &self.place {
                    Place::Local(key) => {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(15., 15.), egui::Sense::hover());
                        crate::agent_group::mark(ui, rect, key, &self.project);
                    }
                    Place::Remote(icon, _) => {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(13., 13.), egui::Sense::hover());
                        icon.paint(ui, rect, ink);
                    }
                }
                ui.scope(|ui| {
                    ui.set_max_width((available * 0.35).min(144.));
                    ui.add(
                        egui::Label::new(RichText::new(&self.project).size(12.5).color(ink))
                            .truncate(),
                    )
                    .on_hover_text(&self.location);
                });
            };
            match self.place {
                Place::Remote(..) => {
                    egui::Frame::new()
                        .corner_radius(7)
                        .inner_margin(egui::Margin::symmetric(7, 2))
                        .fill(colors.accent_soft)
                        .show(ui, |ui| label(ui, colors.accent));
                }
                Place::Local(_) => label(ui, colors.muted),
            }
            ui.label(RichText::new("›").size(16.).color(colors.muted));
            if let Place::Remote(_, Some((key, name))) = &self.place
                && ui.available_width() >= 180.
            {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(15., 15.), egui::Sense::hover());
                crate::agent_group::mark(ui, rect, key, name);
                ui.scope(|ui| {
                    ui.set_max_width((ui.available_width() * 0.36).min(143.));
                    ui.add(
                        egui::Label::new(RichText::new(name).size(12.5).color(colors.muted))
                            .truncate(),
                    )
                    .on_hover_text(name);
                });
                ui.label(RichText::new("›").size(16.).color(colors.muted));
            }
        }
        ui.add(
            egui::Label::new(
                RichText::new(title_without_provider(&self.title, self.provider))
                    .font(semibold(15.))
                    .color(colors.ink),
            )
            .truncate(),
        )
        .on_hover_text(&self.title);
    }

    fn task_link(&self, ui: &mut Ui) -> Option<u64> {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let colors = palette(ui.visuals());
            if let [(id, title)] = self.tasks.as_slice() {
                let link = egui::Button::new(
                    RichText::new("Open task")
                        .font(semibold(12.))
                        .color(colors.accent),
                )
                .fill(colors.accent_soft);
                ui.add_sized([91., 26.], link)
                    .on_hover_text(title)
                    .clicked()
                    .then_some(*id)
            } else {
                let open = small_button(ui, Density::Desktop, "Open task", SmallStyle::Plain, true);
                menu(&open, |ui| {
                    let mut chosen = None;
                    for (id, title) in &self.tasks {
                        if MenuItem::new(title).show(ui, true) {
                            chosen = Some(*id);
                        }
                    }
                    chosen
                })
                .flatten()
            }
        })
        .inner
    }

    fn provider_line(&self, ui: &mut Ui) {
        let colors = palette(ui.visuals());
        ui.spacing_mut().item_spacing.x = 5.;
        if let Some(mark) = self.mark {
            let (place, _) = ui.allocate_exact_size(egui::vec2(15., 15.), egui::Sense::hover());
            mark.paint(ui, place, colors.ink);
        }
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |value| value.as_millis() as u64);
        let age = age(self.updated, now);
        let caption = match &self.model {
            Some(model) => format!("{} · {model}", self.detail),
            None => self.detail.clone(),
        };
        let mut tooltip = caption.clone();
        if !age.is_empty() {
            tooltip.push_str(" · ");
            tooltip.push_str(&age);
        }
        if !self.location.is_empty() {
            tooltip.push_str(" · ");
            tooltip.push_str(&self.location);
        }
        let shown = if matches!(self.place, Place::Remote(..)) && !age.is_empty() {
            format!("{caption} · {age}")
        } else {
            caption
        };
        let response = ui
            .add(egui::Label::new(RichText::new(shown).color(colors.muted).size(12.)).truncate())
            .on_hover_text(&tooltip);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_description(tooltip.as_str()));
    }
}
