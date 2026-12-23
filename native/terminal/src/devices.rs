use eframe::egui;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{agent_setup::AgentSetup, ui as shared};
use togle_session::{
    Action, DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup, PairedChat, PairedChatAction,
    PairedChatMessage, PairedDraftEdit, PairedDraftRequest, PairedHost, Reply, SharedSession,
};

mod catalog;
pub(crate) use catalog::UsageAccess;
mod chat;
mod directory;
pub(crate) use directory::Selection as PairedSelection;
mod dev_reload;
mod invitation;
mod project_tasks;
pub(crate) use dev_reload::PairedView;
mod scope;
pub(crate) use scope::{FilteredFolds, Scope};
mod settings_roster;
mod setup;
pub(crate) use setup::Devices;
mod terminal;
mod terminal_views;

use chat::{ChatControls, LocalChat};
pub(crate) use project_tasks::{News, PairedTasks, TaskReference};

const CHAT_REFRESH: Duration = Duration::from_secs(5);
const CHAT_ACCESS_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) enum PairedPage {
    Local,
    Shared,
    Task(String, u64),
}

#[derive(Default)]
pub struct PairedSessions {
    catalog: catalog::Catalog,
    computer: Option<String>,
    resume: Option<(PairedView, Instant)>,
    listed: Option<Instant>,
    checked: Option<Instant>,
    device: Option<String>,
    sessions: Vec<SharedSession>,
    selected: Option<(String, String)>,
    chat: ChatControls,
    terminals: terminal::Terminals,
    layouts: terminal_views::Layouts,
    departing: Option<terminal_views::Departing>,
    show_terminal: bool,
    reset_terminal: bool,
    drafts: BTreeMap<(String, String), LocalChat>,
    chat_requested: Option<Instant>,
    chat_confirmed: Option<Instant>,
    ticket: Option<u64>,
    notice: Option<String>,
    can_setup: bool,
    new_session: bool,
    setup: Option<DeviceAgentSetup>,
    setup_form: AgentSetup,
    started: Option<String>,
    goal_terminal: Option<bool>,
}

impl PairedSessions {
    pub fn reveal(&mut self, client: &mut Client, device: String, task: String) {
        self.reset_view();
        self.checked = None;
        self.device = Some(device);
        self.started = Some(task);
        self.read(client);
    }

    pub fn reveal_master(
        &mut self,
        client: &mut Client,
        device: String,
        session: u64,
        terminal: bool,
    ) {
        self.reveal(client, device, session.to_string());
        self.goal_terminal = Some(terminal);
    }

    fn setup_in_progress(&self) -> bool {
        self.new_session && (self.setup_form.has_unsaved_profile() || self.ticket.is_some())
    }

    fn finishing_input(&self) -> bool {
        self.departing.is_some() || self.terminals.input_pending() || self.chat.sending
    }

    pub fn has_unfinished_input(&self) -> bool {
        let unfinished = LocalChat::unsaved;
        self.finishing_input()
            || self.setup_in_progress()
            || unfinished(&self.chat.local)
            || self.drafts.values().any(unfinished)
    }

    /// A hidden draft belongs only to its original device and conversation.
    /// Never request terminal input or send a draft just to reveal it.
    pub(crate) fn reveal_edit(&mut self, client: &mut Client) {
        if self.departing.is_some()
            || self.terminals.input_pending()
            || self.new_session
            || self.chat.sending
        {
            return;
        }
        if self.chat.local.unsaved() {
            self.show_terminal = false;
            return;
        }
        if self.ticket.is_some() {
            return;
        }
        let Some((device, key)) = self.pending_draft(Instant::now()) else {
            return;
        };
        self.choose(client, PairedSelection::Open(device.clone(), key.clone()));
        if self.device.as_ref() == Some(&device)
            && self.selected.as_ref().is_some_and(|row| row.0 == key)
        {
            self.show_terminal = false;
        }
    }

    fn pending_draft(&self, now: Instant) -> Option<(String, String)> {
        self.drafts.iter().find_map(|((device, key), draft)| {
            if !draft.unsaved() {
                return None;
            }
            let current = self.catalog.entries.get(device)?.current(now)?;
            current
                .rows
                .iter()
                .any(|row| row.key == *key && row.can_read)
                .then(|| (device.clone(), key.clone()))
        })
    }

    pub fn show_local(&mut self) {
        self.reset_view();
        self.device = None;
    }

    fn reset_view(&mut self) {
        self.resume = None;
        self.listed = None;
        self.reset_chat();
        self.sessions.clear();
        self.selected = None;
        self.ticket = None;
        self.notice = None;
        self.can_setup = false;
        self.new_session = false;
        self.setup = None;
        self.setup_form = AgentSetup::default();
        self.started = None;
        self.goal_terminal = None;
    }

    fn clear_chat(&mut self) {
        self.chat.withdraw();
        self.chat_confirmed = None;
    }

    fn reset_chat(&mut self) {
        self.leave_terminal_view();
        if let Some(local) = self.chat.leave()
            && let (Some(device), Some((task, _))) = (&self.device, &self.selected)
        {
            self.drafts.insert((device.clone(), task.clone()), local);
        }
        self.chat_confirmed = None;
        self.chat_requested = None;
        self.notice = None;
        self.reset_terminal = true;
        self.show_terminal = false;
    }

    fn select(&mut self, selection: (String, String)) {
        self.reset_chat();
        if let Some(device) = &self.device {
            self.chat.local = self
                .drafts
                .remove(&(device.clone(), selection.0.clone()))
                .unwrap_or_default();
        }
        self.selected = Some(selection);
    }

    fn confirm_chat(&mut self, view: PairedChat, now: Instant) {
        if let Some(requested) = self.chat_requested
            && self.selected.is_some()
            && now.duration_since(requested) < CHAT_ACCESS_TIMEOUT
        {
            if let Some((task, _)) = &self.selected
                && let Some(row) = self.sessions.iter_mut().find(|row| &row.key == task)
            {
                if let Some(terminal) = view.terminal {
                    row.terminal = terminal;
                }
                if let Some(state) = &view.state {
                    row.state.clone_from(state);
                    row.waiting = state == "waiting" || !view.pending.is_empty();
                }
                row.can_send = view.can_send;
            }
            self.chat.confirm(view);
            self.chat_confirmed = Some(requested);
            self.ticket = None;
            self.notice = None;
        } else {
            self.read_error("The paired conversation needs to reconnect".into());
        }
    }

    fn chat_access_remaining(&mut self, now: Instant) -> Option<Duration> {
        let confirmed = self.chat_confirmed?;
        let remaining = CHAT_ACCESS_TIMEOUT.saturating_sub(now.duration_since(confirmed));
        if remaining.is_zero() {
            self.clear_chat();
            return None;
        }
        Some(remaining)
    }

    fn refresh_chat(&mut self, ctx: &egui::Context, client: &mut Client) {
        if self.selected.is_none() {
            return;
        }
        if let Some(remaining) = self.chat_access_remaining(Instant::now()) {
            ctx.request_repaint_after(remaining);
        }
        self.poll_earlier(ctx, client);
        if self.ticket.is_some() {
            return;
        }
        let remaining = self.chat_requested.map_or(Duration::ZERO, |requested| {
            CHAT_REFRESH.saturating_sub(requested.elapsed())
        });
        if remaining.is_zero() {
            self.read(client);
            ctx.request_repaint_after(Duration::from_millis(350));
        } else {
            ctx.request_repaint_after(remaining);
        }
    }

    fn read(&mut self, client: &mut Client) {
        let Some(device) = self.device.clone() else {
            return;
        };
        let task = self.selected.as_ref().map(|(key, _)| key.clone());
        if task.is_some() {
            self.chat_requested = Some(Instant::now());
        } else if let Some(entry) = self.catalog.entries.get(&device) {
            let focus = self.started.as_deref().and_then(|key| key.parse().ok());
            self.issue(client, entry.request(focus));
            return;
        }
        self.issue(
            client,
            Action::StartDeviceRead {
                device,
                task,
                include_setup: true,
                rich_chat: true,
            },
        );
    }

    fn read_earlier(&mut self, client: &mut Client) {
        let (Some(device), Some((task, _))) = (&self.device, &self.selected) else {
            return;
        };
        let Some(before) = self.chat.earlier_than() else {
            return;
        };
        let reply = client.call(Action::StartEarlierPairedChat {
            device: device.clone(),
            task: task.clone(),
            before: before.to_owned(),
        });
        self.chat.earlier_asked(match reply {
            Ok(Reply::DeviceReadTicket(ticket)) => Some(ticket),
            _ => None,
        });
    }

    fn poll_earlier(&mut self, ctx: &egui::Context, client: &mut Client) {
        let Some(ticket) = self.chat.earlier_ticket() else {
            return;
        };
        match client.call(Action::DeviceRead { ticket }) {
            Ok(Reply::DeviceReadPending) => {
                ctx.request_repaint_after(Duration::from_millis(350));
            }
            Ok(Reply::PairedChatPage(page)) => self.chat.earlier_answered(Some(page)),
            _ => self.chat.earlier_answered(None),
        }
    }

    fn chat_action(&mut self, client: &mut Client, request: PairedChatAction) {
        let (Some(device), Some((task, _))) = (&self.device, &self.selected) else {
            return;
        };
        if self.chat.sending {
            return;
        }
        // It takes the place of a refresh that happens to run. The next one
        // follows its answer.
        if let PairedChatAction::Send { text, quote } = &request {
            if text != &self.chat.local.draft
                || quote != &self.chat.local.quote
                || (quote.is_some()
                    && (!client.supports_chat_quotes() || !self.chat.view.accepts_quotes))
            {
                self.chat.notice = Some("Check the current draft before sending.".into());
                return;
            }
            if self.chat.waiting_for_receipt()
                || self.chat.draft_unsaved()
                || self.chat.local.changed_scope
                || self.chat.check_send
            {
                return;
            }
            if let Some(action) = self.draft_request(PairedDraftEdit::Send) {
                match client.call(action) {
                    Ok(Reply::PairedChatDraftTicket {
                        draft,
                        ticket,
                        notice,
                    }) => {
                        self.ticket = ticket;
                        self.chat.durable_send_started(draft, ticket.is_some());
                        self.chat.notice = notice;
                    }
                    result => {
                        self.chat.check_send = true;
                        self.chat.notice = Some(match result {
                            Ok(Reply::Error(error)) => error,
                            _ => "The computer did not confirm this message. Check the conversation before sending it again.".into(),
                        });
                        self.read(client);
                    }
                }
                return;
            }
        }
        match client.call(Action::StartDeviceChatAction {
            device: device.clone(),
            task: task.clone(),
            request: request.clone(),
        }) {
            Ok(Reply::DeviceChatTicket { ticket, message_id }) => {
                self.ticket = Some(ticket);
                self.chat.started(&request, message_id);
            }
            Ok(Reply::Error(error)) => self.chat.notice = Some(error),
            _ => {
                self.chat.started(&request, None);
                self.chat_action_finished(
                    client,
                    Some(
                        "The computer did not confirm this action. Check the conversation before trying again."
                            .into(),
                    ),
                );
            }
        }
    }

    fn draft_request(&self, edit: PairedDraftEdit) -> Option<Action> {
        let saved = self.chat.local.saved.as_ref()?;
        Some(Action::EditPairedChatDraft {
            request: PairedDraftRequest {
                device: self.device.clone()?,
                task: self.selected.as_ref()?.0.clone(),
                runner: saved.runner.clone(),
                conversation: saved.conversation.clone(),
                scope: saved.scope.clone(),
                version: saved.version,
                edit,
            },
        })
    }

    fn edit_draft(&mut self, client: &mut Client, edit: PairedDraftEdit) {
        let save = matches!(edit, PairedDraftEdit::Save { .. });
        let Some(action) = self.draft_request(edit) else {
            return;
        };
        match client.call(action) {
            Ok(Reply::PairedChatDraft(draft)) => {
                self.chat.use_snapshot(draft, save);
                self.chat.notice = None;
            }
            result => {
                self.chat.notice = Some(match result {
                    Ok(Reply::Error(error)) => error,
                    _ => "Could not confirm the saved draft. Check it before sending.".into(),
                });
                self.chat_requested = None;
            }
        }
    }

    fn chat_action_finished(&mut self, client: &mut Client, error: Option<String>) {
        self.ticket = None;
        self.chat.finished(error);
        self.read(client);
    }

    fn setup_request(&mut self, client: &mut Client, request: DeviceAgentRequest) {
        if let Some(device) = self.device.clone() {
            self.notice = None;
            self.issue(client, Action::StartDeviceAgentRequest { device, request });
        }
    }

    fn issue(&mut self, client: &mut Client, action: Action) {
        match client.call(action) {
            Ok(Reply::DeviceReadTicket(ticket)) => {
                self.ticket = Some(ticket);
            }
            Ok(Reply::Error(error)) => self.read_error(error),
            _ => self.read_error("Could not reach the paired host".into()),
        }
    }

    fn read_error(&mut self, error: String) {
        if error == togle_session::UPDATE_REQUIRED {
            self.reset_view();
        } else {
            self.clear_chat();
        }
        self.notice = Some(error);
        self.ticket = None;
    }

    fn poll_request(&mut self, ctx: &egui::Context, client: &mut Client) {
        if let Some(ticket) = self.ticket {
            match client.call(Action::DeviceRead { ticket }) {
                Ok(Reply::DeviceReadPending) => {
                    ctx.request_repaint_after(Duration::from_millis(350));
                }
                Ok(Reply::DeviceSessions(sessions)) => {
                    self.received_list(sessions, None, false, None, None, None);
                    self.ticket = None;
                }
                Ok(Reply::PairedSessions {
                    sessions,
                    history,
                    can_setup,
                    can_usage,
                    services,
                    group_access,
                }) => {
                    self.received_list(sessions, history, can_setup, can_usage, group_access, services);
                    self.ticket = None;
                    let goal = self.goal_terminal.take();
                    if let Some(id) = self.started.take()
                        && let Some(row) = self.sessions.iter().find(|row| {
                            row.key == id
                                && (row.terminal || row.can_read)
                                && (goal.is_none()
                                    || togle_native_terminal::ui::provider_for(&row.agent)
                                        .is_some())
                        })
                    {
                        let terminal = row.terminal && goal.unwrap_or(true);
                        if goal.is_some() && terminal {
                            for ((device, _, task), layout) in &mut self.layouts {
                                if self.device.as_ref() == Some(device) && task == &id {
                                    layout.focus_master();
                                }
                            }
                        }
                        self.select((row.key.clone(), row.title.clone()));
                        self.show_terminal = terminal;
                        if !terminal {
                            self.read(client);
                        }
                    } else if goal.is_some() {
                        self.notice =
                            Some("This agent is no longer shared. Refresh the goal.".into());
                    }
                }
                Ok(Reply::DeviceAgentResult(result)) => {
                    self.ticket = None;
                    match result {
                        DeviceAgentResult::Arranged => self.read(client),
                        // Only the task box asks about folders.
                        DeviceAgentResult::Folders(_) | DeviceAgentResult::FolderCreated(_) => {}
                        DeviceAgentResult::Setup(setup) => {
                            self.setup = Some(setup);
                            self.setup_form.inventory_received();
                        }
                        DeviceAgentResult::Started(id) => {
                            self.started = Some(id);
                            self.new_session = false;
                            self.read(client);
                        }
                        DeviceAgentResult::SignIn(sign_in) => {
                            self.setup_form.update_sign_in(sign_in)
                        }
                        DeviceAgentResult::Unavailable => {
                            self.setup = None;
                            self.setup_form = AgentSetup::default();
                            self.can_setup = false;
                            self.new_session = false;
                            self.notice =
                                Some("Agent setup access was withdrawn on this host.".into());
                        }
                        DeviceAgentResult::Error(error) => {
                            self.setup_form.clear_sign_in();
                            self.notice = Some(error);
                        }
                    }
                }
                Ok(Reply::SharedChat(messages)) => {
                    let messages = messages
                        .into_iter()
                        .map(|message| PairedChatMessage {
                            meta: Default::default(),
                            user: message.user,
                            text: message.text,
                            cursor: None,
                        })
                        .collect();
                    self.confirm_chat(
                        PairedChat {
                            messages,
                            ..PairedChat::default()
                        },
                        Instant::now(),
                    );
                }
                Ok(Reply::PairedChat(view)) => self.confirm_chat(*view, Instant::now()),
                Ok(Reply::Ok) if self.chat.sending => self.chat_action_finished(client, None),
                Ok(Reply::Error(error)) if self.chat.sending => {
                    self.chat_action_finished(client, Some(error))
                }
                _ if self.chat.sending => self.chat_action_finished(
                    client,
                    Some(
                        "The computer did not confirm this action. Check the conversation before trying again."
                            .into(),
                    ),
                ),
                Ok(Reply::Error(error)) => self.read_error(error),
                _ => self.read_error("The device connection was interrupted".into()),
            }
        }
    }

    /// The conversation with the chosen agent. Returns whether someone asked
    /// for the agent's own screen.
    fn chat_body(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        review: Option<&mut project_tasks::Conversation<'_>>,
    ) -> bool {
        let Some((key, _)) = &self.selected else {
            return false;
        };
        let row = self.sessions.iter().find(|row| row.key == *key);
        let Some(row) = row.filter(|row| row.can_read) else {
            return false;
        };
        let provider = togle_native_terminal::ui::provider_for(&row.agent);
        let agent = provider.map_or(row.agent.as_str(), |provider| provider.label());
        let device = self.device.as_deref().unwrap_or_default();
        let host = self.catalog.name(device);
        let server = self.catalog.is_server(device);
        let before = self.chat.local.draft.clone();
        let before_quote = self.chat.local.quote.clone();
        let unsaved = self.chat.draft_unsaved();
        let report = match (&self.notice, self.chat_confirmed) {
            (Some(problem), _) => chat::Report::Unavailable(problem),
            (None, Some(_)) => chat::Report::Current,
            (None, None) => chat::Report::Reading,
        };
        let pane = chat::ChatPane {
            chat: &mut self.chat,
            agent,
            device: host.unwrap_or("the paired device"),
            server,
            report,
            terminal: row.terminal,
            quotes: client.supports_chat_quotes(),
            run_by: match (row.elsewhere, row.mine) {
                (true, _) => chat::RunBy::Person,
                (_, true) => chat::RunBy::Togle,
                _ => chat::RunBy::Nobody,
            },
        };
        let pressed = ui
            .push_id((&self.device, key), |ui| pane.show(ui, review))
            .inner;
        let retry = std::mem::take(&mut self.chat.retry_draft);
        if retry
            || (!unsaved
                && (before != self.chat.local.draft || before_quote != self.chat.local.quote)
                && !self.chat.local.changed_scope)
        {
            self.edit_draft(
                client,
                PairedDraftEdit::Save {
                    text: self.chat.local.draft.clone(),
                    quote: self.chat.local.quote.clone(),
                },
            );
        }
        if let Some(id) = self.chat.clear_reply.take() {
            self.edit_draft(client, PairedDraftEdit::Clear { id });
        }
        if pressed.refresh {
            self.notice = None;
            self.read(client);
        }
        if pressed.earlier {
            self.read_earlier(client);
            ui.ctx().request_repaint();
        }
        if let Some(request) = pressed.action {
            self.chat_action(client, request);
            ui.ctx().request_repaint();
        }
        pressed.terminal
    }

    /// A request made on Agents can still be in flight after navigation.
    /// Complete it and drain committed keys without opening another terminal.
    pub fn finish_pending(&mut self, ctx: &egui::Context, client: &mut Client, ghostty: &Path) {
        if !self.reset_terminal
            && self.departing.is_none()
            && self.ticket.is_none()
            && !self.terminals.input_pending()
        {
            return;
        }
        self.refresh_directory(ctx, client);
        self.poll_request(ctx, client);
        self.switch_terminal_view(client);
        self.finish_departure(ctx, client, ghostty);
        if self.terminals.input_pending()
            && let (Some(device), Some((task, _))) = (&self.device, &self.selected)
        {
            self.terminals
                .update(ctx, client, ghostty, device, task, false);
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        ghostty: &Path,
        tasks: &mut PairedTasks,
    ) -> PairedPage {
        self.switch_terminal_view(client);
        self.finish_departure(ctx, client, ghostty);
        if self.device.is_none() {
            return PairedPage::Local;
        }
        let mut destination = PairedPage::Shared;
        if self.selected.is_some() {
            tasks.refresh(ctx, client);
        }
        self.poll_request(ctx, client);
        if self.selected.as_ref().is_some_and(|(task, _)| {
            self.sessions
                .iter()
                .any(|row| row.key == *task && row.can_read)
        }) {
            self.refresh_chat(ctx, client);
        }
        self.switch_terminal_view(client);
        shared::agent_pane(ctx).show(ctx, |ui| {
            if self.new_session
                && let Some(setup) = &self.setup
            {
                let request = ui
                    .add_enabled_ui(self.ticket.is_none(), |ui| self.setup_form.show(ui, setup))
                    .inner;
                if let Some(request) = request {
                    self.setup_request(client, request);
                }
            }
            if let Some((task, _)) = &self.selected {
                let row = self.sessions.iter().find(|row| row.key == *task);
                if let Some(row) = row
                    && let Some(entry) = self
                        .device
                        .as_ref()
                        .and_then(|id| self.catalog.entries.get(id))
                {
                    let mut heading = crate::session_header::Heading::paired(
                        row,
                        &entry.host,
                        &togle_native_terminal::ui::SessionNames::paired(&self.sessions),
                    );
                    heading.tasks = tasks.linked_to(&entry.host, &row.key);
                    if let Some(id) = heading.show(ui) {
                        destination = PairedPage::Task(entry.host.device.clone(), id);
                    }
                }
                let can_read = row.is_some_and(|row| row.can_read);
                let can_open_terminal = row.is_some_and(|row| row.terminal);
                if self.show_terminal && !can_open_terminal {
                    self.terminals.close(client);
                    self.show_terminal = false;
                    self.notice = Some("Terminal is no longer available on this device.".into());
                }
                // Tasks renders the conversation separately. An old checkpoint
                // or a task review must not hide a newly available agent PTY.
                // Keep an unsaved edit visible when explicitly revealed.
                if can_open_terminal && (!can_read || !self.chat.local.unsaved()) {
                    self.show_terminal = true;
                }
                if self.show_terminal && self.departing.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Finishing the previous terminal request…");
                    });
                    return;
                }
                if can_open_terminal
                    && self.departing.is_none()
                    && let Some(device) = &self.device
                {
                    self.terminals
                        .update(ctx, client, ghostty, device, task, self.show_terminal);
                }
                if self.show_terminal {
                    self.terminals.show(
                        ui,
                        row.and_then(|r| togle_native_terminal::ui::provider_for(&r.agent)),
                    );
                    return;
                }
                if can_read {
                    if self.chat_body(ui, client, None) && can_open_terminal {
                        self.show_terminal = true;
                        ui.ctx().request_repaint();
                    }
                    return;
                }
            }
            if let Some(notice) = &self.notice {
                ui.colored_label(ui.visuals().error_fg_color, notice);
            } else if self.ticket.is_some() {
                ui.spinner();
            } else if !self.new_session && (self.sessions.is_empty() || self.selected.is_none()) {
                let empty = self.sessions.is_empty();
                shared::StartPane {
                    listed: shared::Listed::Agents,
                    title: if empty {
                        "No shared sessions"
                    } else {
                        "Choose an agent session"
                    },
                    text: if empty {
                        "Sessions that this computer shares appear here."
                    } else {
                        "Select an agent to open its session."
                    },
                    action: None,
                }
                .show(ui);
            }
        });
        destination
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::SecretText;

    #[test]
    fn paired_drafts_follow_the_device_and_conversation_without_cached_reports() {
        let mut paired = PairedSessions {
            device: Some("first".into()),
            ..Default::default()
        };
        paired.select(("1".into(), "First conversation".into()));
        paired.chat.local.draft = "draft on first device".into();
        paired.chat.view.can_send = true;
        paired.chat.view.pending = vec![togle_session::PairedChatRequest {
            id: "approval".into(),
            prompt: togle_session::PairedChatPrompt::Command {
                command: "git status".into(),
                folder: "/fixture".into(),
                approval: SecretText("x".repeat(43)),
                danger: None,
                connector: None,
            },
        }];
        paired.select(("2".into(), "Second conversation".into()));
        assert!(paired.chat.local.draft.is_empty());
        assert!(paired.chat.view.pending.is_empty());
        paired.chat.local.draft = "another conversation".into();
        paired.show_local();
        paired.device = Some("second".into());
        paired.select(("1".into(), "Conversation on the other device".into()));
        assert!(paired.chat.local.draft.is_empty());
        paired.show_local();
        paired.device = Some("first".into());
        paired.select(("1".into(), "First conversation".into()));
        assert_eq!(paired.chat.local.draft, "draft on first device");
        assert!(!paired.chat.view.can_send);
        assert!(paired.chat.view.pending.is_empty());
        paired.read_error("Connection temporarily unavailable".into());
        assert_eq!(paired.chat.local.draft, "draft on first device");
        paired.select(("2".into(), "Second conversation".into()));
        assert_eq!(paired.chat.local.draft, "another conversation");
    }

    #[test]
    fn paired_chat_removes_cached_messages_when_access_expires_or_is_withdrawn() {
        let requested = Instant::now();
        let mut paired = PairedSessions {
            selected: Some(("thread".into(), "Fixture Chat".into())),
            chat_requested: Some(requested),
            ..Default::default()
        };
        let snapshot = || PairedChat {
            messages: vec![PairedChatMessage {
                meta: Default::default(),
                user: true,
                text: "Shared draft".into(),
                cursor: None,
            }],
            can_send: true,
            pending: vec![togle_session::PairedChatRequest {
                id: "request".into(),
                prompt: togle_session::PairedChatPrompt::Question {
                    question: "Continue?".into(),
                    choices: vec!["Yes".into()],
                },
            }],
            ..PairedChat::default()
        };
        let answered = requested + Duration::from_secs(2);
        paired.confirm_chat(snapshot(), answered);
        assert_eq!(paired.chat.view.messages.len(), 1);
        assert!(paired.chat.view.can_send);
        assert_eq!(paired.chat.view.pending.len(), 1);
        assert_eq!(
            paired.chat_access_remaining(answered),
            Some(Duration::from_secs(13))
        );

        let expired = requested + CHAT_ACCESS_TIMEOUT;
        assert_eq!(paired.chat_access_remaining(expired), None);
        assert!(paired.chat.view.messages.is_empty());
        assert!(!paired.chat.view.can_send);
        assert!(paired.chat.view.pending.is_empty());
        paired.confirm_chat(snapshot(), expired);
        assert!(paired.chat.view.messages.is_empty());

        paired.chat_requested = Some(expired);
        paired.confirm_chat(snapshot(), expired);
        assert_eq!(paired.chat.view.messages.len(), 1);
        paired.read_error("The host did not share that conversation".into());
        assert!(paired.chat.view.messages.is_empty());
        assert!(!paired.chat.view.can_send);
        assert!(paired.chat_confirmed.is_none());
        assert!(paired.notice.is_some());
    }
}
