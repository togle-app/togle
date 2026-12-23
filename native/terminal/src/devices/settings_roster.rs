use eframe::egui::{self, Align, Layout, Ui, WidgetInfo, WidgetType, vec2};
use togle_session::{Action, DeviceSetup, ManageDevices, PairedHost, PairedPhone, WorkspaceView};

#[derive(Default)]
pub(super) struct Roster {
    options: Option<String>,
    removing: Option<String>,
    reviewing_geni: bool,
    reviewing_history: bool,
    reviewing_checks: bool,
}

#[derive(Clone, Copy)]
enum Peer<'a> {
    Phone(&'a PairedPhone),
    Host(&'a PairedHost),
}

impl Peer<'_> {
    fn id(&self) -> &str {
        match self {
            Self::Phone(peer) => &peer.device,
            Self::Host(peer) => &peer.device,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Phone(peer) => &peer.name,
            Self::Host(peer) => &peer.name,
        }
    }

    fn chat(&self) -> Option<bool> {
        match self {
            Self::Phone(peer) => Some(peer.chat),
            Self::Host(peer) => peer.chat_access,
        }
    }

    fn terminal(&self) -> Option<bool> {
        match self {
            Self::Phone(peer) => Some(peer.terminal),
            Self::Host(peer) => peer.terminal_access,
        }
    }

    fn note(&self) -> String {
        let role = match self {
            Self::Phone(_) => "Phone",
            Self::Host(host) if host.server => "Server",
            Self::Host(_) => "Computer",
        };
        let access = if self.terminal() == Some(true) {
            " · Terminal allowed"
        } else if self.chat() == Some(false) {
            " · View only"
        } else {
            ""
        };
        format!("{role}{access}")
    }

    fn has_options(&self, shared_project: bool) -> bool {
        match self {
            Self::Phone(_) => true,
            Self::Host(host) => shared_project && !host.server,
        }
    }
}

impl Roster {
    pub(super) fn show(&mut self, ui: &mut Ui, status: &DeviceSetup) -> Option<Action> {
        let can_remove = status
            .manager
            .as_ref()
            .is_some_and(|manager| manager.online && manager.invite.is_none());
        let peers = || {
            status
                .phones
                .iter()
                .map(Peer::Phone)
                .chain(status.hosts.iter().map(Peer::Host))
        };
        if self
            .options
            .as_deref()
            .is_some_and(|id| !peers().any(|peer| peer.id() == id))
        {
            self.options = None;
            self.reviewing_geni = false;
            self.reviewing_history = false;
            self.reviewing_checks = false;
        }
        if !can_remove
            || self
                .removing
                .as_deref()
                .is_some_and(|id| !peers().any(|peer| peer.id() == id))
        {
            self.removing = None;
        }

        if status.paired {
            ui.separator();
            ui.strong("This computer");
            ui.weak(match &status.manager {
                Some(manager) if manager.online => "Managing computer · Connected",
                Some(_) => "Managing computer · Connecting",
                None => "Paired computer",
            });
        }
        let mut action = None;
        for peer in peers() {
            ui.separator();
            let request = ui
                .push_id(("settings-device", peer.id()), |ui| {
                    self.show_peer(ui, peer, status.shared_project, can_remove)
                })
                .inner;
            action = request.or(action);
        }
        action
    }

    fn show_peer(
        &mut self,
        ui: &mut Ui,
        peer: Peer<'_>,
        shared_project: bool,
        can_remove: bool,
    ) -> Option<Action> {
        let id = peer.id();
        let has_options = peer.has_options(shared_project);
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            let control_width = if peer.chat().is_some() { 102.0 } else { 0.0 }
                + if has_options || can_remove { 66.0 } else { 0.0 };
            let label_width = (ui.available_width() - control_width).max(110.0);
            ui.allocate_ui_with_layout(
                vec2(label_width, 32.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_max_width(label_width);
                    ui.strong(peer.name());
                    ui.weak(peer.note());
                },
            );
            if let Some(mut enabled) = peer.chat() {
                let control = ui.checkbox(&mut enabled, "Allow control");
                control.widget_info(|| {
                    WidgetInfo::selected(
                        WidgetType::Checkbox,
                        true,
                        enabled,
                        format!("Allow control for {}", peer.name()),
                    )
                });
                if control
                    .on_hover_text("Allow Chat replies and approvals on this device")
                    .changed()
                {
                    action = Some(Action::SetDeviceChat {
                        device: id.into(),
                        enabled,
                    });
                }
            }
            if has_options {
                if named_button(ui, "Options", format!("Options for {}", peer.name())).clicked() {
                    self.options = (self.options.as_deref() != Some(id)).then(|| id.into());
                    self.removing = None;
                    self.reviewing_geni = false;
                    self.reviewing_history = false;
                    self.reviewing_checks = false;
                }
            } else if can_remove {
                self.ask_to_remove(ui, peer);
            }
        });
        if self.options.as_deref() == Some(id) && has_options {
            let detail = detail_frame(ui);
            detail.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                action = permissions(ui, peer).or(action.take());
                if let Peer::Phone(phone) = peer {
                    action = self.geni_access(ui, phone).or(action.take());
                    action = self.history_access(ui, phone).or(action.take());
                    action = self.checks_access(ui, phone).or(action.take());
                }
                if can_remove {
                    self.ask_to_remove(ui, peer);
                }
            });
        }
        if self.removing.as_deref() == Some(id) && can_remove {
            let detail = detail_frame(ui);
            detail.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.strong(format!("Remove {}?", peer.name()));
                ui.label("This device will need a new invitation to connect again.");
                ui.horizontal(|ui| {
                    if named_button(ui, "Remove", format!("Confirm removal of {}", peer.name()))
                        .clicked()
                    {
                        self.removing = None;
                        action = Some(Action::ManageDevices {
                            request: ManageDevices::Remove { device: id.into() },
                        });
                    }
                    if ui.small_button("Keep").clicked() {
                        self.removing = None;
                    }
                });
            });
        }
        action
    }

    fn ask_to_remove(&mut self, ui: &mut Ui, peer: Peer<'_>) {
        if named_button(ui, "Remove…", format!("Remove {}", peer.name())).clicked() {
            self.removing = (self.removing.as_deref() != Some(peer.id())).then(|| peer.id().into());
        }
    }

    fn checks_access(&mut self, ui: &mut Ui, phone: &PairedPhone) -> Option<Action> {
        let enabled = phone.task_checks?;
        if phone.geni != Some(true) || !phone.can_start_here || !phone.chat || !phone.project_tasks
        {
            self.reviewing_checks = false;
            return None;
        }
        let change = |enabled| Action::SetDeviceChecks {
            device: phone.device.clone(),
            enabled,
        };
        if enabled {
            self.reviewing_checks = false;
            return ui
                .link("Revoke To-do checks access")
                .clicked()
                .then(|| change(false));
        }
        if !self.reviewing_checks {
            self.reviewing_checks = ui.small_button("Review To-do checks access").clicked();
            return None;
        }
        ui.label(format!(
            "{} can read unassigned desktop task titles and notes, see agent availability and remaining allowance, and start or queue selected tasks in this project. Runs can use your agent plan.",
            phone.name
        ));
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Cancel").clicked() {
                self.reviewing_checks = false;
            }
            if ui.button("Allow To-do checks").clicked() {
                self.reviewing_checks = false;
                Some(change(true))
            } else {
                None
            }
        })
        .inner
    }

    fn history_access(&mut self, ui: &mut Ui, phone: &PairedPhone) -> Option<Action> {
        let Some(enabled) = phone.assistant_history else {
            self.reviewing_history = false;
            return None;
        };
        let change = |enabled| Action::SetDeviceGeniHistory {
            device: phone.device.clone(),
            enabled,
        };
        if enabled {
            self.reviewing_history = false;
            return ui
                .link("Revoke Ask Geni history")
                .clicked()
                .then(|| change(false));
        }
        if !self.reviewing_history {
            self.reviewing_history = ui.small_button("Review Ask Geni history").clicked();
            return None;
        }
        ui.label(format!("{} can read, add to and clear the selected account’s saved Ask Geni conversation. This includes questions and answers from this computer and other approved phones.",phone.name));
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                self.reviewing_history = false;
            }
            if ui.button("Share Ask Geni history").clicked() {
                self.reviewing_history = false;
                Some(change(true))
            } else {
                None
            }
        })
        .inner
    }

    fn geni_access(&mut self, ui: &mut Ui, phone: &PairedPhone) -> Option<Action> {
        let granted = phone.geni?;
        let mut enabled = granted;
        ui.horizontal(|ui| {
            ui.strong("Ask Geni");
            ui.weak(if granted { "Allowed" } else { "Off" });
            if granted {
                if ui.link("Revoke Geni access").clicked() {
                    enabled = false;
                    self.reviewing_geni = false;
                }
            } else if ui.small_button("Review Geni access").clicked() {
                self.reviewing_geni = true;
            }
        });
        if self.reviewing_geni && !granted {
            ui.label(format!(
                "{} can use this computer’s selected Codex subscription or API model. Questions use its allowance. This phone can read and change assistant preferences and habits.",
                phone.name
            ));
            ui.horizontal(|ui| {
                if ui.small_button("Cancel").clicked() {
                    self.reviewing_geni = false;
                }
                if ui.button("Allow access").clicked() {
                    self.reviewing_geni = false;
                    enabled = true;
                }
            });
        }
        (enabled != granted).then(|| Action::SetDeviceGeni {
            device: phone.device.clone(),
            enabled,
        })
    }
}

fn permissions(ui: &mut Ui, peer: Peer<'_>) -> Option<Action> {
    let mut action = None;
    let id = peer.id();
    if let Some(mut terminal) = peer.terminal()
        && ui
            .add_enabled(
                terminal || peer.chat() == Some(true),
                egui::Checkbox::new(&mut terminal, "Allow remote Terminal"),
            )
            .on_disabled_hover_text("Turn on Allow control first")
            .changed()
    {
        action = Some(Action::SetDeviceTerminal {
            device: id.into(),
            enabled: terminal,
        });
    }
    let mut views = vec![(
        WorkspaceView::AgentSetup,
        "Allow agent setup in the shared project",
        match peer {
            Peer::Phone(phone) => phone.can_start_here,
            Peer::Host(host) => host.can_start_here,
        },
    )];
    if let Peer::Host(host) = peer
        && host.can_start_here
        && let Some(enabled) = host.group_changes
    {
        views.push((
            WorkspaceView::GroupChanges,
            "Allow group changes and new tasks in shared subfolders",
            enabled,
        ));
    }
    if let Some(enabled) = match peer {
        Peer::Host(host) => host.agent_usage,
        Peer::Phone(phone) => phone.agent_usage,
    } {
        views.push((
            WorkspaceView::AgentUsage,
            "Share agent profile names, usage totals and account limits",
            enabled,
        ));
    }
    if let Peer::Phone(phone) = peer {
        views.extend([
            (
                WorkspaceView::Tasks,
                "Share project Tasks",
                phone.project_tasks,
            ),
            (WorkspaceView::Inbox, "Share project Inbox", phone.inbox),
            (
                WorkspaceView::Calendar,
                "Share project calendar",
                phone.calendar,
            ),
        ]);
        if phone.project_tasks
            && phone.chat
            && phone.terminal
            && phone.can_start_here
            && let Some(enabled) = phone.task_creation
        {
            views.push((
                WorkspaceView::TaskCreation,
                "Allow a new agent to add its first request to shared Tasks",
                enabled,
            ));
        }
        if phone.inbox
            && let Some(enabled) = phone.inbox_chat
        {
            views.push((
                WorkspaceView::InboxChat,
                "Share private Inbox chats and allow questions and status changes",
                enabled,
            ));
            ui.weak("Inbox chat includes saved replies and drafts. Asking the agent uses its Codex profile. The phone can mark updates handled or reopen them.");
        }
        if phone.terminal {
            let mut yolo = phone.yolo;
            if ui.checkbox(&mut yolo, "Allow session YOLO").changed() {
                action = Some(Action::SetDeviceYolo {
                    device: id.into(),
                    enabled: yolo,
                });
            }
        }
    } else if let Peer::Host(host) = peer
        && let Some(enabled) = host.project_tasks
    {
        views.push((WorkspaceView::Tasks, "Share project Tasks", enabled));
        if enabled
            && host.can_start_here
            && let Some(allow) = host.task_creation
        {
            views.push((
                WorkspaceView::TaskCreation,
                "Allow a new agent to add its first request to shared Tasks",
                allow,
            ));
        }
    }
    if let Peer::Host(host) = peer
        && !host.server
        && let Some(grants) = host.services
    {
        views.push((WorkspaceView::Inbox, "Share project Inbox", grants.inbox));
        views.push((
            WorkspaceView::Calendar,
            "Share project calendar",
            grants.calendar,
        ));
        if grants.inbox {
            views.push((
                WorkspaceView::InboxChat,
                "Share private Inbox chats and allow questions and status changes",
                grants.discussion,
            ));
            ui.weak("Inbox chat includes saved replies and drafts. This computer can ask the source agent questions, mark updates handled or reopen them.");
        }
    }
    let (control, creation) = match peer {
        Peer::Phone(p) if p.project_tasks => (p.schedule_control, p.schedule_creation),
        Peer::Host(h) if !h.server && h.project_tasks == Some(true) => h
            .services
            .map_or((None, None), |g| (g.schedule_control, g.schedule_creation)),
        _ => (None, None),
    };
    if let Some(enabled) = control {
        views.push((
            WorkspaceView::ScheduleControl,
            "Allow viewing run history and running, pausing or resuming project schedules",
            enabled,
        ));
        if enabled && let Some(create) = creation {
            views.push((
                WorkspaceView::ScheduleCreation,
                "Allow scheduling new tasks with shared agent names and remaining allowance",
                create,
            ));
        }
    }
    let (mail, github, calendar) = match peer {
        Peer::Phone(p) => (
            p.inbox.then_some(p.inbox_agents).flatten(),
            p.inbox.then_some(p.github_agents).flatten(),
            p.calendar.then_some(p.calendar_agents).flatten(),
        ),
        Peer::Host(host) if !host.server => host
            .services
            .map(|g| {
                (
                    g.inbox.then_some(g.inbox_agents).flatten(),
                    g.inbox.then_some(g.github_agents).flatten(),
                    g.calendar.then_some(g.calendar_agents).flatten(),
                )
            })
            .unwrap_or_default(),
        _ => (None, None, None),
    };
    if let Some(value) = mail {
        views.push((
            WorkspaceView::InboxAgents,
            "Allow setup of Email, Slack and Jira checks",
            value,
        ));
    }
    if let Some(value) = github {
        views.push((
            WorkspaceView::GithubAgents,
            "Allow setup of GitHub checks",
            value,
        ));
    }
    if let Some(value) = calendar {
        views.push((
            WorkspaceView::CalendarAgents,
            "Allow setup of calendar checks",
            value,
        ));
    }
    if mail.is_some() || github.is_some() || calendar.is_some() {
        ui.weak("Agent setup shares Codex profile names and allowance. This device can start recurring checks using those profiles. Revoking setup pauses its checks.");
    }
    for (view, label, mut enabled) in views {
        if ui.checkbox(&mut enabled, label).changed() {
            action = Some(Action::SetDeviceWorkspace {
                device: id.into(),
                view,
                enabled,
            });
        }
    }
    let (shared, mut changes) = match peer {
        Peer::Phone(phone) => (phone.project_tasks, phone.task_changes),
        Peer::Host(host) => (host.project_tasks == Some(true), host.task_changes),
    };
    if shared
        && ui
            .checkbox(
                &mut changes,
                "Allow renaming, completing and reopening shared tasks",
            )
            .changed()
    {
        action = Some(Action::SetDeviceWorkspace {
            device: id.into(),
            view: WorkspaceView::TaskChanges,
            enabled: changes,
        });
    }
    action
}

fn detail_frame(ui: &Ui) -> egui::Frame {
    let colors = togle_native_terminal::theme::palette(ui.visuals());
    egui::Frame::NONE
        .fill(colors.surface)
        .stroke(egui::Stroke::new(1.0_f32, colors.line))
        .corner_radius(8)
        .inner_margin(8)
}

fn named_button(ui: &mut Ui, visible: &str, label: String) -> egui::Response {
    let response = ui.small_button(visible);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label.as_str()));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Action as AccessAction, ActionRequest, Node, NodeId};
    use togle_session::DeviceManager;

    fn snapshot(
        roster: &mut Roster,
        ctx: &egui::Context,
        status: &DeviceSetup,
        click: Option<NodeId>,
    ) -> (Option<Action>, Vec<(NodeId, Node)>) {
        let mut action = None;
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(480.0, 760.0),
            )),
            ..Default::default()
        };
        if let Some(target) = click {
            input
                .events
                .push(egui::Event::AccessKitActionRequest(ActionRequest {
                    action: AccessAction::Click,
                    target,
                    data: None,
                }));
        }
        let output = ctx.run(input, |ctx| {
            action = egui::CentralPanel::default()
                .show(ctx, |ui| roster.show(ui, status))
                .inner;
        });
        (
            action,
            output.platform_output.accesskit_update.unwrap().nodes,
        )
    }

    fn node(nodes: &[(NodeId, Node)], text: &str) -> Option<NodeId> {
        nodes
            .iter()
            .find(|(_, node)| node.label() == Some(text) || node.value() == Some(text))
            .map(|(id, _)| *id)
    }

    fn host(id: &str, name: &str, server: bool) -> PairedHost {
        PairedHost {
            device: id.into(),
            name: name.into(),
            server,
            can_start_here: false,
            group_changes: None,
            task_creation: None,
            chat_access: None,
            terminal_access: None,
            project_tasks: None,
            services: None,
            task_changes: false,
            agent_usage: (!server).then_some(false),
            project_task_scope: None,
        }
    }

    #[test]
    fn roster_lists_server_and_other_computer_without_a_shared_project() {
        let mut status = DeviceSetup {
            paired: true,
            hosts: vec![
                host("desktop", "Office desktop", false),
                host("server", "Build host", true),
            ],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut roster = Roster::default();
        let (_, nodes) = snapshot(&mut roster, &ctx, &status, None);
        for text in [
            "This computer",
            "Office desktop",
            "Computer",
            "Build host",
            "Server",
        ] {
            assert!(node(&nodes, text).is_some(), "Missing device text {text:?}");
        }
        assert!(node(&nodes, "Options for Office desktop").is_none());
        assert!(node(&nodes, "Remove Build host").is_none());

        status.manager = Some(DeviceManager {
            online: true,
            invite: None,
        });
        let (_, nodes) = snapshot(&mut roster, &ctx, &status, None);
        let remove = node(&nodes, "Remove Build host").unwrap();
        let (action, nodes) = snapshot(&mut roster, &ctx, &status, Some(remove));
        assert!(action.is_none());
        let confirm = node(&nodes, "Confirm removal of Build host").unwrap();
        let (action, _) = snapshot(&mut roster, &ctx, &status, Some(confirm));
        assert!(
            matches!(action, Some(Action::ManageDevices { request: ManageDevices::Remove { device } }) if device == "server")
        );
    }

    #[test]
    fn options_keep_the_correct_computer_when_the_roster_reorders() {
        let mut desktop = host("desktop", "Office desktop", false);
        desktop.chat_access = Some(true);
        desktop.terminal_access = Some(false);
        desktop.project_tasks = Some(false);
        desktop.services = Some(Default::default());
        let other = host("server", "Build host", true);
        let mut status = DeviceSetup {
            paired: true,
            shared_project: true,
            hosts: vec![desktop, other],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut roster = Roster::default();
        let (_, nodes) = snapshot(&mut roster, &ctx, &status, None);
        let options = node(&nodes, "Options for Office desktop").unwrap();
        snapshot(&mut roster, &ctx, &status, Some(options));
        status.hosts.reverse();
        let (_, nodes) = snapshot(&mut roster, &ctx, &status, None);
        let terminal = node(&nodes, "Allow remote Terminal").unwrap();
        let (action, _) = snapshot(&mut roster, &ctx, &status, Some(terminal));
        assert!(
            matches!(action, Some(Action::SetDeviceTerminal { device, enabled: true }) if device == "desktop")
        );
        let (_, nodes) = snapshot(&mut roster, &ctx, &status, None);
        assert!(
            node(
                &nodes,
                "Share private Inbox chats and allow questions and status changes"
            )
            .is_none()
        );
        let inbox = node(&nodes, "Share project Inbox").unwrap();
        let (action, _) = snapshot(&mut roster, &ctx, &status, Some(inbox));
        assert!(
            matches!(action,Some(Action::SetDeviceWorkspace{device,view:WorkspaceView::Inbox,enabled:true}) if device=="desktop")
        );
        let (_, nodes) = snapshot(&mut roster, &ctx, &status, None);
        let tasks = node(&nodes, "Share project Tasks").unwrap();
        let (action, _) = snapshot(&mut roster, &ctx, &status, Some(tasks));
        assert!(
            matches!(action, Some(Action::SetDeviceWorkspace { device, view: WorkspaceView::Tasks, enabled: true }) if device == "desktop")
        );
    }
}
