mod checks;
mod connection;
mod dock;
#[cfg(windows)]
mod earlier;
mod page;
mod panel;
mod setup;
mod work;
mod workspace;
pub use page::Tab;
pub use panel::Surroundings;

use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    theme,
    ui::{
        Density, GeniMark,
        assistant::{self, Checks, Connections, Conversation, Goals, Models, Skills},
    },
};
use togle_session::{Action, Attention, AttentionId, GeniConnection, GeniScreen, Reply, Service};

#[derive(Clone)]
pub enum Destination {
    Agents,
    Usage,
    Tasks,
    Scheduled,
    ScheduleTask(String),
    Inbox,
    Meetings,
    Meeting(u64),
    NewMeeting(String),
    Calendars,
    Review(AttentionId),
    Master(assistant::SessionLocation),
    AiConnection,
    Preferences(togle_session::geni_work::Place),
    Devices,
    Profiles,
    Service(Service),
}

impl From<GeniScreen> for Destination {
    fn from(screen: GeniScreen) -> Self {
        match screen {
            GeniScreen::Agents => Self::Agents,
            GeniScreen::Tasks => Self::Tasks,
            GeniScreen::Scheduled => Self::Scheduled,
            GeniScreen::AiConnection => Self::AiConnection,
            GeniScreen::Inbox => Self::Inbox,
            GeniScreen::Meetings => Self::Meetings,
            GeniScreen::Profiles => Self::Profiles,
            GeniScreen::EmailSetup => Self::Service(Service::Email),
            GeniScreen::SlackSetup => Self::Service(Service::Slack),
            GeniScreen::JiraSetup => Self::Service(Service::Jira),
            GeniScreen::GithubSetup => Self::Service(Service::Github),
            GeniScreen::CalendarSetup => Self::Service(Service::Calendar),
        }
    }
}

struct Pending {
    ticket: u64,
    message: String,
    model: Option<String>,
    context: Option<String>,
    navigate: bool,
    progress: Option<togle_session::geni_work::Progress>,
    watch_at: Option<Instant>,
    watch: bool,
}

#[derive(Default)]
pub struct Geni {
    pub open: bool,
    dock: dock::Dock,
    #[cfg(windows)]
    earlier: earlier::Earlier,
    attention: Vec<Attention>,
    attention_read: crate::launcher::refresh::Pending,
    messages: Conversation,
    work: assistant::work::Work,
    completed: Option<String>,
    draft: assistant::PromptDraft,
    skills: Skills,
    goals: Goals,
    models: Models,
    assistant: assistant::AssistantSettings,
    checks: Checks,
    pages: page::Pages,
    service_setup: assistant::setup::Panel,
    enrollment: setup::Enrollment,
    servers: setup::Servers,
    setup_ticket: Option<(u64, assistant::setup::Query)>,
    check_folder: Option<std::path::PathBuf>,
    model_checked: Option<Instant>,
    shortcuts: bool,
    focus_after_send: Option<egui::Id>,
    /// The composer takes the focus when the panel opens.
    take_focus: bool,
    was_open: bool,
    prompt_error: Option<String>,
    refreshed: Option<Instant>,
    error: Option<String>,
    connection: Option<GeniConnection>,
    checked_connection: bool,
    connection_error: Option<String>,
    pending: Option<Pending>,
    offered_screen: Option<GeniScreen>,
    accounts: Connections,
}

impl Geni {
    pub(crate) fn suggest_service(&mut self, suggestion: assistant::setup::Suggestion) {
        self.open = true;
        if self.pending.is_none()
            && self.messages.schedule_ticket().is_none()
            && assistant::setup::prefill(&mut self.draft, suggestion)
        {
            self.prompt_error = None;
            self.shortcuts = false;
            self.skills.edited(&self.draft.text);
        }
    }

    /// Shows what holds back an update: a page, or the draft in the panel.
    pub(crate) fn reveal_edit(&mut self) {
        if !self.reveal_page_edit() {
            self.open = true;
        }
    }

    // Returning the caret after Send should not by itself hold a Dev update
    // indefinitely. The first new edit, IME event or click restores the
    // normal editor guard, even if the draft ends up empty again.
    pub(crate) fn idle_after_send(&self, ctx: &egui::Context) -> bool {
        self.open
            && self.draft.is_empty()
            && self.focus_after_send == Some(self.draft.editor())
            && ctx.memory(|m| m.has_focus(self.draft.editor()))
    }

    fn track_send_focus(&mut self, ctx: &egui::Context) {
        use egui::Event;
        if self.focus_after_send.is_some()
            && (!self.idle_after_send(ctx)
                || ctx.input(|input| {
                    input.events.iter().any(|event| {
                        matches!(
                            event,
                            Event::Key { pressed: true, .. }
                                | Event::Text(_)
                                | Event::Paste(_)
                                | Event::Cut
                                | Event::Ime(_)
                                | Event::PointerButton { pressed: true, .. }
                                | Event::Touch {
                                    phase: egui::TouchPhase::Start,
                                    ..
                                }
                        )
                    })
                }))
        {
            self.focus_after_send = None;
        }
    }

    pub fn reload_reason(&self) -> Option<&'static str> {
        let mut pages = assistant::OpenPage::ALL.into_iter();
        if let Some(reason) = pages.find_map(|page| self.page_edit(page)) {
            Some(reason)
        } else if self.draft.needs_review() {
            Some("Review or discard the unsent draft in Ask Geni")
        } else if !self.draft.is_empty() {
            Some("Finish or clear the draft in Ask Geni")
        } else if self.goals.waiting_for_plan() || self.pending.is_some() {
            Some("Wait for the answer in Ask Geni")
        } else {
            None
        }
    }

    pub(crate) fn load_dock(&mut self) {
        self.dock.load();
    }

    pub fn refresh(&mut self, ctx: &egui::Context, client: &mut Client, background: bool) {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_some_and(|last| last.elapsed() < interval) {
            return;
        }
        let result = if background && let Some(last) = self.refreshed {
            let Some(result) = self.attention_read.poll(
                ctx,
                client,
                last,
                crate::launcher::refresh::Query::Attention,
            ) else {
                return;
            };
            result
        } else {
            self.attention_read.cancel();
            client.call(Action::Attention)
        };
        self.refreshed = Some(Instant::now());
        match result {
            Ok(Reply::Attention(attention)) => {
                self.attention = attention;
                self.error = None;
            }
            _ => {
                self.attention.clear();
                self.error = Some("Could not read agent notices.".into());
            }
        }
    }

    /// Returns to the panel after a reload without taking the focus.
    pub(crate) fn restore(&mut self, open: bool) {
        self.open = open;
        self.was_open = open;
    }

    fn work_notices(&self) -> Vec<&togle_session::geni_work::Insight> {
        let covered = |target: &togle_session::goals::GoalTarget| {
            target.host.is_none()
                && self
                    .attention
                    .iter()
                    .any(|row| row.id.session == target.session)
        };
        self.work.notices(covered)
    }

    pub fn unread(&self) -> usize {
        self.attention.iter().filter(|alert| alert.unread).count()
            + self.work_notices().iter().filter(|row| row.unread).count()
    }

    /// The connection is first read when the panel opens, so an unread one
    /// is not reported as offline.
    pub fn mark(&self) -> GeniMark {
        let known = self.connection_error.is_some() || self.connection.is_some();
        if known && !self.connected() {
            GeniMark::Offline
        } else {
            GeniMark::Online { turning: self.open }
        }
    }

    fn connected(&self) -> bool {
        self.connection_error.is_none()
            && self
                .connection
                .as_ref()
                .is_some_and(|connection| connection.available && connection.connected())
    }

    pub fn attention(&self) -> &[Attention] {
        &self.attention
    }

    fn overlays_content(ctx: &egui::Context) -> bool {
        ctx.content_rect().width() < 1160.0
    }

    pub fn reveal_destination(&mut self, ctx: &egui::Context) {
        self.suppress_navigation();
        self.leave_page();
        if Self::overlays_content(ctx) {
            self.open = false;
        }
    }

    fn suppress_navigation(&mut self) {
        if let Some(pending) = &mut self.pending {
            pending.navigate = false;
        }
    }

    pub fn host_reconnected(&mut self) {
        self.attention.clear();
        self.attention_read.cancel();
        self.refreshed = None;
        self.checked_connection = false;
        self.connection_error = None;
        self.setup_ticket = None;
        self.service_setup.close();
        self.enrollment.clear();
        self.assistant.suspend();
        self.accounts.interrupt();
        self.models.interrupt();
        self.checks.suspend();
        self.skills.interrupt();
        self.goals.interrupt();
        self.work.interrupt();
        self.messages.forget_offers();
        self.completed = None;
        self.offered_screen = None;
        if let Some(pending) = self.pending.take() {
            self.failed_question(
                pending,
                "The host reconnected before Geni answered. Review your question and try again."
                    .into(),
            );
        }
    }

    fn history_request(&mut self, client: &mut Client) {
        if self.pending.is_some() || self.connection_error.is_some() {
            return;
        }
        let Some(context) = self
            .connection
            .as_ref()
            .and_then(|connection| connection.context.clone())
        else {
            return;
        };
        let Some(command) = self.messages.take_request() else {
            return;
        };
        let clear = matches!(command, togle_session::geni_history::Command::Clear { .. });
        match client.call(Action::GeniHistory { context, command }) {
            Ok(Reply::GeniHistory(view)) => {
                self.messages.receive(view, clear);
                if clear {
                    self.offered_screen = None;
                    self.prompt_error = None;
                    self.work.close();
                }
            }
            Ok(Reply::Error(message)) => self.messages.failed(message),
            _ => self
                .messages
                .failed(togle_session::geni_history::UNAVAILABLE.to_owned()),
        }
    }

    fn failed_question(&mut self, pending: Pending, error: String) {
        let same =
            pending.context.as_ref() == self.connection.as_ref().and_then(|c| c.context.as_ref());
        if self.draft.is_empty() {
            self.draft.text = pending.message;
            if !same {
                self.draft.connection_changed();
            }
        }
        if !same || error == togle_session::geni_history::CHANGED {
            self.messages.refresh();
        }
        self.prompt_error = Some(error);
    }

    fn poll_reply(&mut self, client: &mut Client, folder: &str) -> Option<Destination> {
        let ticket = self.pending.as_ref()?.ticket;
        let result = client.call(Action::GeniAnswer { ticket });
        if matches!(result, Ok(Reply::GeniPending)) {
            self.watch_progress(client, folder);
            return None;
        }
        let pending = self.pending.take()?;
        if pending.context.as_ref() != self.connection.as_ref().and_then(|c| c.context.as_ref()) {
            self.failed_question(
                pending,
                "The AI connection changed before Geni answered.".into(),
            );
            return None;
        }
        let (answer, saved) = match result {
            Ok(Reply::GeniWorkspace(answer)) if !answer.text.trim().is_empty() => {
                return self.workspace_result(client, pending, answer);
            }
            Ok(Reply::GeniSaved { answer, receipt }) => (answer, Some(receipt)),
            Ok(Reply::GeniAnswer(answer)) => (answer, None),
            Ok(Reply::Error(message)) => {
                self.failed_question(pending, message);
                return None;
            }
            _ => {
                self.failed_question(
                    pending,
                    "Could not read the AI response. Check any pending action before trying again."
                        .into(),
                );
                return None;
            }
        };
        let navigate = pending.navigate && self.open;
        self.messages.delivered(
            pending.message,
            answer.text,
            pending.model,
            saved,
            answer.work.filter(|_| pending.watch),
        );
        if !navigate {
            self.offered_screen = answer.screen;
        }
        answer.screen.filter(|_| navigate).map(Destination::from)
    }

    fn goal_request(&mut self, client: &mut Client) {
        let Some(command) = self.goals.take_request(self.pending.is_none()) else {
            return;
        };
        let context = self
            .connection
            .as_ref()
            .and_then(|connection| connection.context.clone());
        match client.call(Action::GeniGoal { context, command }) {
            Ok(Reply::GeniGoal(reply)) => self.goals.receive(reply),
            Ok(Reply::Error(message)) => {
                self.checked_connection = false;
                self.goals.failed(message);
            }
            _ => self
                .goals
                .failed("Could not check the goal on this computer.".into()),
        }
    }

    fn skill_request(&mut self, client: &mut Client) {
        if let Some(command) = self.skills.take_request() {
            match client.call(Action::GeniSkills { command }) {
                Ok(Reply::GeniSkills(reply)) => self.skills.receive(reply),
                Ok(Reply::Error(message)) => self.skills.failed(message),
                _ => self
                    .skills
                    .failed("Could not read or save skills on this desktop.".into()),
            }
        }
    }

    fn send(&mut self, client: &mut Client, folder: &str, paired: &crate::devices::PairedSessions) {
        if self.draft.needs_review() || self.pending.is_some() || self.draft.text.trim().is_empty()
        {
            return;
        }
        self.prompt_error = None;
        self.shortcuts = false;
        self.offered_screen = None;
        if self.draft.text.len() > 8_000 {
            self.prompt_error = Some("Enter a message up to 8 KB.".into());
            return;
        }
        let Some(connection) = self
            .connection
            .as_ref()
            .filter(|c| c.connected() && self.connection_error.is_none())
        else {
            self.prompt_error =
                Some("Connect an AI model in Settings, then send your question.".into());
            return;
        };
        let Some(context) = connection.context.clone() else {
            self.prompt_error = Some("Reconnect to Ask Geni before sending.".into());
            return;
        };
        let model = connection.display_model().map(str::to_owned);
        if !client.supports_geni_workspace() {
            self.prompt_error = Some("Update the desktop host to use Ask Geni.".into());
            return;
        }
        let mut prompt = match self.messages.prompt(&self.draft.text, &self.skills) {
            Ok(prompt) => prompt,
            Err(problem) => {
                self.messages.refresh();
                self.prompt_error = Some(problem);
                return;
            }
        };
        let navigate = prompt.skill.is_none();
        prompt.work = self.work.available() && navigate && prompt.review.is_none();
        let watch = prompt.work;
        let others = togle_session::schedules::chat::Others {
            any: paired.worker_hosts().next().is_some(),
            preferred: paired.worker_hosts().any(|(host, _)| host.server),
        };
        prompt.choose_schedule_host = navigate
            && client.supports_paired_schedules()
            && togle_session::schedules::chat::review_hosts(&prompt.text, others);
        let action = Action::AskGeniWorkspace {
            context: context.clone(),
            folder: folder.into(),
            prompt,
        };
        match client.call(action) {
            Ok(Reply::GeniTicket(ticket)) => {
                self.pending = Some(Pending {
                    ticket,
                    model,
                    context: Some(context),
                    message: std::mem::take(&mut self.draft.text),
                    navigate,
                    progress: None,
                    watch_at: None,
                    watch,
                })
            }
            Ok(Reply::Error(error)) => {
                self.checked_connection = false;
                self.messages.refresh();
                self.prompt_error = Some(error);
            }
            _ => self.prompt_error = Some("Could not start the AI request. Try again.".into()),
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        if self.open != self.was_open {
            self.was_open = self.open;
            self.take_focus = self.open;
        }
        self.track_send_focus(ctx);
        self.servers.restore(ctx);
        self.poll_setup(client);
        self.enrollment.poll();
        if self.setup_ticket.is_some() || self.enrollment.pending() {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
        let reply_destination = self.poll_reply(client, around.folder);
        // A hidden panel must still finish polling a submitted read. It
        // must never start a queued save or send after the user leaves.
        if !self.open && self.goals.waiting_for_plan() {
            self.goal_request(client);
        }
        if self.open || self.page_tab().is_some() {
            self.connect_info(client);
            self.work
                .configure(client.supports_geni_work() && self.connected());
        }
        if self.work.available() && (self.open || self.page_tab().is_some() || self.work.pending())
        {
            self.poll_work(ctx, client, around.folder);
        }
        if !self.open {
            self.draft.conceal();
            return None;
        }
        self.history_request(client);
        self.place(ctx, client, around).or(reply_destination)
    }
}

fn screen_name(screen: GeniScreen) -> &'static str {
    match screen {
        GeniScreen::Agents => "Agents",
        GeniScreen::Tasks => "Tasks",
        GeniScreen::Scheduled => "Scheduled jobs",
        GeniScreen::AiConnection => "AI connection",
        GeniScreen::Inbox => "Inbox",
        GeniScreen::Meetings => "Meetings",
        GeniScreen::Profiles => "Agent profiles",
        GeniScreen::EmailSetup => "Email setup",
        GeniScreen::SlackSetup => "Slack setup",
        GeniScreen::JiraSetup => "Jira setup",
        GeniScreen::GithubSetup => "GitHub setup",
        GeniScreen::CalendarSetup => "Calendar setup",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_passive_focus_after_send_releases_an_update() {
        let ctx = egui::Context::default();
        let mut chat = Geni {
            open: true,
            ..Default::default()
        };
        let editor = chat.draft.editor();
        let frame = |chat: &mut Geni, events| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut field = String::new();
                    let response = ui.add(egui::TextEdit::singleline(&mut field).id(editor));
                    response.request_focus();
                    chat.track_send_focus(ctx);
                });
            });
        };
        frame(&mut chat, vec![]);
        assert!(
            !chat.idle_after_send(&ctx),
            "a deliberate focus is protected"
        );
        chat.focus_after_send = Some(editor);
        frame(&mut chat, vec![]);
        assert!(chat.idle_after_send(&ctx));
        for event in [
            egui::Event::Ime(egui::ImeEvent::Preedit("例".into())),
            egui::Event::Paste("draft".into()),
            egui::Event::PointerButton {
                pos: egui::Pos2::ZERO,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::Text(" ".into()),
        ] {
            chat.focus_after_send = Some(editor);
            frame(&mut chat, vec![event]);
            frame(&mut chat, vec![]);
            assert!(!chat.idle_after_send(&ctx));
        }
        chat.focus_after_send = Some(editor);
        chat.draft.text = " ".into();
        assert!(!chat.idle_after_send(&ctx));
        assert!(chat.reload_reason().is_some());
        chat.draft.connection_changed();
        assert!(chat.draft.needs_review());
        assert!(!chat.idle_after_send(&ctx));
        assert!(chat.reload_reason().is_some());
    }
}
