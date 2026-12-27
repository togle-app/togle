use crate::{
    launcher::refresh,
    notes::{self, Tone},
};
use eframe::egui;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use terminal::Line;
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{computers::Place, session::nothing, team::Room},
    ui as shared, view,
};
use togle_session::{Action, PairedChat, PairedChatMessage, PairedHost, Reply, SharedSession};

mod away;
mod catalog;
pub(crate) use catalog::UsageAccess;
mod chat;
mod computers;
pub(crate) use computers::Computer as PairedComputer;
mod directory;
pub(crate) use directory::{Listed, Reach, Selection as PairedSelection, Told};
mod dev_reload;
mod drafts;
mod entry;
mod invitation;
mod opened;
mod output;
mod project_tasks;
pub(crate) use dev_reload::PairedView;
mod settings_roster;
mod setup;
pub(crate) use setup::{Devices, Press as DevicePress, Wish as DeviceWish};
mod terminal;
mod terminal_views;
mod waits;

use crate::{enter::Wish, session_header::Heading};
use chat::{ChatControls, LocalChat};
pub(crate) use project_tasks::{News, PairedTasks, TaskReference};

const CHAT_REFRESH: Duration = Duration::from_secs(5);
const CHAT_ACCESS_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) enum PairedPage {
    Local,
    Shared,
}

#[derive(Default)]
pub struct PairedSessions {
    catalog: catalog::Catalog,
    computer: Option<String>,
    phones: Vec<togle_session::PairedPhone>,
    resume: Option<(PairedView, Instant)>,
    listed: Option<Instant>,
    checked: Option<Instant>,
    device_read: crate::launcher::refresh::Pending,
    device: Option<String>,
    sessions: Vec<SharedSession>,
    selected: Option<(String, String)>,
    /// The session in front, while its computer does not answer.
    away: Option<away::Away>,
    chat: ChatControls,
    terminals: terminal::Terminals,
    /// The terminals of the agents that were in front before.
    kept: terminal_views::Kept,
    departing: Vec<terminal_views::Departing>,
    show_terminal: bool,
    reset_terminal: bool,
    entry: entry::Entry,
    review: waits::Review,
    /// What the Sessions page shows, while a task has its own agent here. None
    /// inside is this computer.
    home: Option<Option<PairedSelection>>,
    /// This frame has the agent in it, and the last one had it.
    drawn: bool,
    shown: bool,
    drafts: BTreeMap<(String, String), LocalChat>,
    chat_requested: Option<Instant>,
    chat_confirmed: Option<Instant>,
    ticket: Option<u64>,
    notice: Option<String>,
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

    fn finishing_input(&self) -> bool {
        !self.departing.is_empty() || self.terminals.input_pending() || self.chat.sending
    }

    pub fn has_unfinished_input(&self) -> bool {
        let unfinished = LocalChat::unsaved;
        self.finishing_input()
            || self.changing()
            || self.terminals.help.writes()
            || unfinished(&self.chat.local)
            || self.drafts.values().any(unfinished)
    }

    /// A hidden draft belongs only to its original device and conversation.
    /// Never request terminal input or send a draft just to reveal it.
    pub(crate) fn reveal_edit(&mut self, client: &mut Client) {
        if !self.departing.is_empty()
            || self.terminals.input_pending()
            || self.chat.sending
            || self.chat.local.changing()
        {
            return;
        }
        if self.chat.local.unsaved() {
            self.read_chat();
            return;
        }
        if self.ticket.is_some() {
            return;
        }
        let Some((device, key)) = self.pending_draft(Instant::now()) else {
            return;
        };
        self.choose(client, PairedSelection::of(device.as_str(), key.as_str()));
        if self.device.as_ref() == Some(&device)
            && self.selected.as_ref().is_some_and(|row| row.0 == key)
        {
            self.read_chat();
        }
    }

    fn pending_draft(&self, now: Instant) -> Option<(String, String)> {
        self.drafts.iter().find_map(|((device, key), draft)| {
            if draft.changing() || !draft.unsaved() {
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
        self.away = None;
        self.ticket = None;
        self.notice = None;
        self.started = None;
        self.goal_terminal = None;
    }

    fn clear_chat(&mut self) {
        self.chat.withdraw();
        self.chat_confirmed = None;
    }

    fn reset_chat(&mut self) {
        self.forget_live_status();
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
        self.entry = entry::Entry::default();
        self.review = waits::Review::default();
    }

    fn select(&mut self, selection: (String, String)) {
        self.reset_chat();
        if let Some(device) = &self.device {
            self.chat.local = self
                .drafts
                .remove(&(device.clone(), selection.0.clone()))
                .unwrap_or_default();
            self.chat.sending = self.chat.local.leaving();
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
                } else if !view.pending.is_empty() {
                    row.waiting = true;
                }
                row.can_send = view.can_send;
            }
            self.chat.asked_at = Some(requested);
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
        // A request on its way to the host gets a ticket later.
        if self.ticket.is_some() || self.chat.sending {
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
        let action = Action::StartEarlierPairedChat {
            device: device.clone(),
            task: task.clone(),
            before: before.to_owned(),
        };
        let reply = refresh::call(client, action);
        self.chat.earlier_asked(match reply {
            Ok(Reply::DeviceReadTicket(ticket)) => Some(ticket),
            _ => None,
        });
    }

    fn poll_earlier(&mut self, ctx: &egui::Context, client: &mut Client) {
        let Some(ticket) = self.chat.earlier_ticket() else {
            return;
        };
        match refresh::call(client, Action::DeviceRead { ticket }) {
            Ok(Reply::DeviceReadPending) => {
                ctx.request_repaint_after(Duration::from_millis(350));
            }
            Ok(Reply::PairedChatPage(page)) => self.chat.earlier_answered(Some(page)),
            _ => self.chat.earlier_answered(None),
        }
    }

    fn chat_action_finished(&mut self, client: &mut Client, error: Option<String>) {
        self.ticket = None;
        self.chat.finished(error);
        self.read(client);
    }

    fn issue(&mut self, client: &mut Client, action: Action) {
        match refresh::call(client, action) {
            Ok(Reply::DeviceReadTicket(ticket)) => {
                self.ticket = Some(ticket);
            }
            Ok(Reply::Error(error)) => self.read_error(error),
            _ => self.read_error("Could not reach the other computer".into()),
        }
    }

    fn read_error(&mut self, error: String) {
        if error == togle_session::UPDATE_REQUIRED {
            self.chat.local.discard_answers();
            self.reset_view();
        } else {
            self.clear_chat();
        }
        self.notice = Some(error);
        self.ticket = None;
    }

    fn poll_request(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.poll_drafts(client);
        if let Some(ticket) = self.ticket {
            match refresh::call(client, Action::DeviceRead { ticket }) {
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
                    ..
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
                            let device = self.device.as_deref().unwrap_or_default();
                            self.kept.focus_master(device, &id);
                        }
                        self.select((row.key.clone(), row.title.clone()));
                        self.show_terminal = terminal;
                        if terminal {
                            self.entry.keys = Wish::new(ctx);
                        }
                        if !terminal {
                            self.read(client);
                        }
                    } else if goal.is_some() {
                        self.notice =
                            Some("This agent is no longer shared. Refresh the goal.".into());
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
                            sender: None,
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
    fn chat_body(&mut self, ui: &mut egui::Ui, client: &mut Client) -> bool {
        self.talk(ui, client, |ui, pane| (pane.show(ui), ()))
            .is_some_and(|(terminal, ())| terminal)
    }

    /// Draws the conversation with the chosen agent and follows what someone
    /// did there. Returns whether someone asked for the agent's own screen,
    /// and what `show` returned besides.
    fn talk<R>(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        show: impl FnOnce(&mut egui::Ui, chat::ChatPane<'_>) -> (chat::Pressed, R),
    ) -> Option<(bool, R)> {
        let (key, _) = self.selected.as_ref()?;
        let row = self.sessions.iter().find(|row| row.key == *key);
        let row = row.filter(|row| row.can_read)?;
        let provider = togle_native_terminal::ui::provider_for(&row.agent);
        let agent = provider.map_or(row.agent.as_str(), |provider| provider.label());
        let device = self.device.as_deref().unwrap_or_default();
        let host = self.catalog.name(device);
        let server = self.catalog.is_server(device);
        let began = self.chat.began.take();
        let began = began.unwrap_or_else(|| (self.chat.local.written(), self.chat.draft_unsaved()));
        self.chat.began = Some(began.clone());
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
        let shown = ui.push_id((&self.device, key), |ui| show(ui, pane));
        let (pressed, rest) = shown.inner;
        self.chat.began = None;
        let (before, unsaved) = began;
        let retry = std::mem::take(&mut self.chat.retry_draft);
        if retry
            || (!unsaved && before != self.chat.local.written() && !self.chat.local.changed_scope)
        {
            self.save_draft(client);
        }
        if let Some(id) = self.chat.clear_reply.take() {
            self.clear_reply(client, id);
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
        Some((pressed.terminal, rest))
    }

    /// Runs before each frame.
    pub fn next_frame(&mut self) {
        self.shown = std::mem::take(&mut self.drawn);
    }

    /// The agent is on the screen in this frame. After a time out of sight it
    /// takes the keys again, unless someone types elsewhere.
    fn draw(&mut self, ctx: &egui::Context) {
        self.drawn = true;
        if !self.shown {
            self.entry.keys.want(ctx);
        }
    }

    /// The terminal in front is not ready for what someone types.
    pub(crate) fn expects_words(&self, ctx: &egui::Context) -> bool {
        self.entry.keys.waits(ctx)
    }

    /// Another page shows now, see `Desk::wake`.
    pub(crate) fn wake(&mut self) {
        self.shown = false;
    }

    /// What the agent in front asked of its device.
    fn settle(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.poll_request(ctx, client);
        if self.selected.as_ref().is_some_and(|(task, _)| {
            self.sessions
                .iter()
                .any(|row| row.key == *task && row.can_read)
        }) {
            self.refresh_chat(ctx, client);
        }
        self.switch_terminal_view(&mut Line::of(client));
    }

    /// A request made in Sessions can still be in flight after navigation.
    /// Complete it and drain committed keys without opening another terminal.
    pub fn finish_pending(&mut self, ctx: &egui::Context, client: &mut Client, ghostty: &Path) {
        if self.shown
            || !self.reset_terminal
                && self.departing.is_empty()
                && self.ticket.is_none()
                && !self.changing()
                && !self.terminals.input_pending()
        {
            return;
        }
        self.refresh_directory(ctx, client);
        self.poll_request(ctx, client);
        self.switch_terminal_view(&mut Line::of(client));
        self.finish_departure(ctx, &mut Line::of(client), ghostty);
        if self.terminals.input_pending()
            && let (Some(device), Some((task, _))) = (&self.device, &self.selected)
        {
            let line = &mut Line::of(client);
            self.terminals
                .update(ctx, line, ghostty, device, task, false);
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        ghostty: &Path,
        tasks: &mut PairedTasks,
    ) -> PairedPage {
        self.home = None;
        self.switch_terminal_view(&mut Line::of(client));
        self.finish_departure(ctx, &mut Line::of(client), ghostty);
        if self.device.is_none() {
            return PairedPage::Local;
        }
        self.draw(ctx);
        if self.selected.is_some() {
            tasks.refresh(ctx, client);
        }
        self.settle(ctx, client);
        shared::agent_pane(ctx).show(ctx, |ui| {
            if self.away.is_some() {
                self.show_away(ui);
                return;
            }
            if self.agent(ui, client, ghostty) {
                return;
            }
            if let Some(notice) = &self.notice {
                notes::line(ui, Tone::Bad, notice, notes::NONE);
            } else if self.ticket.is_some() {
                notes::line(ui, Tone::Quiet, "Reading the session…", notes::NONE);
            }
            let place = ui.available_rect_before_wrap();
            let room = Room::new(ctx, place.width());
            view::show(ui, place, nothing(view::colors(ui), room, |_| ()));
        });
        PairedPage::Shared
    }

    pub(crate) fn is_server(&self, device: &str) -> bool {
        self.catalog.is_server(device)
    }

    /// The session in front with its computer, for the header over it.
    pub(crate) fn heading(&self, tasks: &PairedTasks) -> Option<(Place, Heading)> {
        let (task, _) = self.selected.as_ref()?;
        let row = self.sessions.iter().find(|row| row.key == *task)?;
        let host = &self.catalog.entries.get(self.device.as_ref()?)?.host;
        let names = togle_native_terminal::ui::SessionNames::paired(&self.sessions);
        let mut heading = Heading::paired(row, host, &names);
        heading.tasks = tasks.linked_to(host, &row.key);
        let place = Place::Paired {
            device: host.device.clone(),
            key: row.key.clone(),
        };
        Some((place, heading))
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
                note: None,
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
                sender: None,
            }],
            can_send: true,
            pending: vec![togle_session::PairedChatRequest {
                id: "request".into(),
                prompt: togle_session::PairedChatPrompt::Question {
                    question: "Continue?".into(),
                    choices: vec!["Yes".into()],
                    answer: None,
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
        paired.read_error("The other computer did not share that conversation".into());
        assert!(paired.chat.view.messages.is_empty());
        assert!(!paired.chat.view.can_send);
        assert!(paired.chat_confirmed.is_none());
        assert!(paired.notice.is_some());
    }
}
