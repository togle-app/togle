mod checks;
mod commands;
mod connection;
mod dialogs;
mod dock;
#[cfg(windows)]
mod earlier;
mod facts;
mod library;
pub(crate) use library::Agents;
use library::Turns;
mod page;
mod panel;
mod question;
mod setup;
mod start;
mod talks;
mod todos;
mod work;
mod workspace;
pub(crate) use facts::{Around, Beside, Facts, Item, Opened, Thing, symbol};
pub use page::Tab;
pub(crate) use panel::Space;
pub use panel::Surroundings;

use crate::launcher::refresh::{Errand, Line, Pending as Read, Watch};
use crate::services::LetterKey;
use eframe::egui;
use question::Pending;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::pages::accounts::Area;
use togle_native_terminal::{
    pages::settings::accounts::Connections,
    theme,
    ui::{
        Density, GeniMark,
        assistant::{self, Checks, Conversation, Goals, Skills},
    },
};
use togle_session::{
    Action, Attention, AttentionId, GeniConnection, GeniScreen, Reply, Service, geni_history::View,
    geni_manage, geni_threads::Asked,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Destination {
    /// Something that the window knows by itself.
    Thing(Thing),
    /// The tools that agents reach, in the settings.
    Accounts,
    /// The sessions that Geni leads, and the conversations with it.
    Sessions,
    Agents,
    Usage,
    Tasks,
    /// The page with the day.
    Today,
    /// One list of the Tasks page.
    TaskList(assistant::TaskList),
    /// The form of a new task.
    NewTask(assistant::Request),
    /// The next meeting, asked for in these words.
    NextMeeting(String),
    /// The review of a new goal, with these words to start from.
    PlanGoal(String),
    /// A reply to someone with this name, asked for in these words.
    ReplyTo(String, String),
    /// Puts a reply that Geni wrote into the box of its letter.
    UseReply(LetterKey, String),
    Scheduled,
    ScheduleTask(String),
    /// Work with a time, to schedule at once.
    ScheduleWords(String),
    Inbox,
    Meetings,
    Meeting(u64),
    NewMeeting(String),
    Calendars,
    Review(AttentionId),
    Master(assistant::SessionLocation),
    AiConnection,
    /// The page of the settings about Geni.
    Assistant,
    /// The same page with what Geni learned.
    Remembered,
    /// The same page at the skills.
    Skills,
    Preferences(togle_session::geni_work::Place),
    Devices,
    Profiles,
    Service(Service),
    /// The dialog with what waits for a decision, or with what runs.
    Overview {
        activity: bool,
    },
    /// The agents of the area's accounts, to talk to one of them.
    #[allow(dead_code)]
    AccountAgents(Area),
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

#[derive(Default)]
pub struct Geni {
    pub open: bool,
    /// Another page takes the panel now. See [`Geni::lend`].
    pub(crate) lent: bool,
    dock: dock::Dock,
    sight: panel::Sight,
    talks: talks::Talks,
    library: library::Library,
    start: start::Start,
    #[cfg(windows)]
    earlier: earlier::Earlier,
    attention: Vec<Attention>,
    /// Sessions that someone archived. Their questions stay out of it.
    archived: std::collections::BTreeSet<u64>,
    attention_read: Read,
    /// What someone saw, while the host still notes it, and what it did not
    /// note.
    seen_sent: Vec<(Errand, Vec<AttentionId>)>,
    seen_lost: Vec<AttentionId>,
    /// How many decisions wait, and whether one of them is new. The window
    /// counts them.
    decisions: (usize, bool),
    messages: Conversation,
    work: assistant::work::Work,
    completed: Option<String>,
    draft: assistant::PromptDraft,
    /// What another page asked, until the next frame can send it.
    asked: Option<String>,
    skills: Skills,
    goals: Goals,
    assistant: assistant::Named,
    checks: Checks,
    todos: todos::Todos,
    pages: page::Pages,
    service_setup: assistant::setup::Panel,
    enrollment: setup::Enrollment,
    servers: setup::Servers,
    /// A check that another computer still works on, and one of this computer.
    setup_ticket: Option<(u64, assistant::setup::Query)>,
    setup_sent: Option<(Errand, assistant::setup::Query)>,
    check_folder: Option<std::path::PathBuf>,
    /// The dialog for another one.
    check_choosing: crate::file_dialog::Choosing,
    /// What the panel asks in place of the conversation.
    asks: Option<panel::Asks>,
    /// What lies over the window.
    dialog: Option<dialogs::Dialog>,
    /// A few words that go away by themselves.
    said: Option<(String, Instant)>,
    focus_after_send: Option<egui::Id>,
    /// The composer takes the focus when the panel opens.
    take_focus: bool,
    was_open: bool,
    prompt_error: Option<String>,
    refreshed: Option<Instant>,
    error: Option<String>,
    connection: Option<GeniConnection>,
    connection_read: Watch,
    /// Nothing while the host still reads the first connection.
    connection_error: Option<String>,
    /// The host says that Geni is turned off here.
    off: bool,
    off_read: Watch,
    /// It is off because the host could not read what someone chose.
    settings_unread: bool,
    pending: Option<Pending>,
    /// Everything that belongs to one question goes out over this.
    line: Line,
    /// What the host still does for each part of the panel. The next request
    /// of a part follows once its last one is answered.
    history_sent: Option<library::Sent>,
    goals_sent: Option<Errand>,
    /// And whether it changes the saved skills.
    skills_sent: Option<(Errand, bool)>,
    work_sent: Option<Errand>,
    located: Option<(Errand, togle_session::goals::GoalCommand)>,
    /// Whether it saves the automatic tasks.
    checks_sent: Option<(Errand, bool)>,
    /// Whether it saves the preference of the dialog.
    memory_sent: Option<(Errand, bool)>,
    /// The meeting that someone wants to see, if the host still has it.
    meeting_sent: Option<(Errand, u64)>,
    /// A new name for the assistant and the account that it is for, and how
    /// the last one ended.
    rename_sent: Option<(Errand, String)>,
    renamed: Option<Result<togle_session::assistant::Identity, String>>,
    /// A saved skill whose words someone sent.
    expansion: Option<commands::Expansion>,
    offered_screen: Option<GeniScreen>,
    /// The request whose form of a new task is open.
    task_request: Option<String>,
    accounts: Connections,
    /// What the host still does for the accounts.
    accounts_sent: Option<Errand>,
    /// The panel manages the tasks of the page beside it.
    manage: bool,
    /// Inbox or Calendar as a whole, and the accounts' own agents.
    pub(crate) areas: togle_native_terminal::areas::Areas,
}

impl Geni {
    pub(crate) fn suggest_service(&mut self, suggestion: assistant::setup::Suggestion) {
        self.open = true;
        self.turn_live(false);
        if self.pending.is_none()
            && self.messages.schedule_ticket().is_none()
            && assistant::setup::prefill(&mut self.draft, suggestion)
        {
            self.prompt_error = None;
            self.skills.edited(&self.draft.text);
        }
    }

    /// Opens the panel with a request from another page and sends it in the
    /// main conversation. A draft in the box stays there. While Geni still
    /// answers, the words go into an empty box.
    pub(crate) fn ask(&mut self, words: String) {
        self.open = true;
        self.end_launch();
        self.turn_live(false);
        if !words.trim().is_empty() {
            self.asked = Some(words);
            self.ask_main();
        }
    }

    /// Puts words that could not be used back into an empty box.
    pub(crate) fn keep_words(&mut self, words: &str) {
        if self.draft.is_empty() {
            self.draft.text = words.to_owned();
            self.skills.edited(&self.draft.text);
        }
    }

    /// What another page asked, when it can go out now.
    fn take_asked(&mut self) -> Option<String> {
        let words = self.asked.take()?;
        if self.off || self.missing() {
            self.keep_words(&words);
            return None;
        }
        // The answer to a schedule review has to be one of its choices.
        let free = self.pending.is_none() && self.expansion.is_none();
        if free && self.messages.schedule_ticket().is_none() {
            self.prompt_error = None;
            return Some(words);
        }
        if self.draft.is_empty() {
            self.prompt_error = None;
            self.draft.text = words;
            self.skills.edited(&self.draft.text);
        } else {
            self.prompt_error = Some("Geni still answers. Ask again when it is done.".into());
        }
        None
    }

    /// Shows what holds back an update: a page, or the draft in the panel.
    pub(crate) fn reveal_edit(&mut self) {
        if !self.reveal_page_edit() {
            self.open = true;
            self.turn_live(false);
            self.turn_to_draft();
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
        } else if self.dialog.as_ref().is_some_and(dialogs::Dialog::edited) {
            Some("Save or close the dialog of Ask Geni")
        } else if self.draft.needs_review() {
            Some("Review or discard the unsent draft in Ask Geni")
        } else if !self.draft.is_empty() || self.talks.has_drafts() {
            Some("Finish or clear the draft in Ask Geni")
        } else if self.goals.waiting_for_plan()
            || self.pending.is_some()
            || self.expansion.is_some()
            || self.asked.is_some()
        {
            Some("Wait for the answer in Ask Geni")
        } else if self.start.waits() {
            Some("Wait for the setup in Ask Geni")
        } else {
            None
        }
    }

    /// Reads what this computer keeps about the panel.
    pub(crate) fn load_dock(&mut self) {
        self.dock.load();
        self.start.load();
    }

    /// What agents ask, and the conversations that the host keeps.
    pub fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.poll_older(ctx, client);
        self.save_library(client);
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        let query = crate::launcher::refresh::Query::Attention;
        let read = &mut self.attention_read;
        let Some(result) = read.renew(ctx, client, &mut self.refreshed, interval, query) else {
            return;
        };
        self.sync_library(ctx, client);
        let context = self
            .connection
            .as_ref()
            .and_then(|entry| entry.context.as_deref());
        self.todos.refresh(ctx, client, context);
        match result {
            Ok(Reply::Attention(attention)) => {
                self.attention = attention;
                self.leave_out_archived();
                self.show_seen();
                self.error = None;
            }
            _ => {
                self.attention.clear();
                self.error = Some("Could not read agent notices.".into());
            }
        }
    }

    /// Takes the sessions that are archived now. An earlier host still lists
    /// their questions.
    pub(crate) fn put_away(&mut self, archived: &std::collections::BTreeSet<u64>) {
        if self.archived != *archived {
            self.archived.clone_from(archived);
            self.leave_out_archived();
        }
    }

    fn leave_out_archived(&mut self) {
        let archived = &self.archived;
        self.attention
            .retain(|alert| !archived.contains(&alert.id.session));
    }

    /// Returns to the panel after a reload without taking the focus.
    pub(crate) fn restore(&mut self, open: bool) {
        self.open = open;
        self.was_open = open;
    }

    /// What the host found that needs a look.
    pub(crate) fn work_notices(&self) -> Vec<&togle_session::geni_work::Insight> {
        let covered = |target: &togle_session::goals::GoalTarget| {
            target.host.is_none()
                && self
                    .attention
                    .iter()
                    .any(|row| row.id.session == target.session)
        };
        self.work.notices(covered)
    }

    /// What the host found that can wait.
    pub(crate) fn work_suggestions(&self) -> Vec<&togle_session::geni_work::Insight> {
        self.work.suggestions().collect()
    }

    /// What the host knows about runs and past actions.
    pub(crate) fn host_overview(&self) -> Option<&togle_session::geni_work::Overview> {
        self.work.overview()
    }

    /// The agent of this session waits for a permission, not for an answer.
    pub(crate) fn waits_for_permission(&self, session: u64) -> bool {
        let mut own = self
            .attention
            .iter()
            .filter(|row| row.id.session == session);
        own.any(|row| !row.question)
    }

    /// These findings of the host were on the screen.
    pub(crate) fn saw_notices(&mut self, ids: Vec<String>) {
        if !ids.is_empty() {
            self.work.read(ids);
        }
    }

    pub(crate) fn set_decisions(&mut self, waiting: usize, new: bool) {
        self.decisions = (waiting, new);
    }

    pub fn unread(&self) -> usize {
        self.attention.iter().filter(|alert| alert.unread).count()
            + self.work_notices().iter().filter(|row| row.unread).count()
    }

    /// The title of what waits first and nobody has seen.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn first_unread(&self, names: &togle_native_terminal::ui::SessionNames) -> Option<String> {
        let mut agents = self.attention.iter().filter(|alert| alert.unread);
        let agent = agents
            .next()
            .map(|alert| names.display(&alert.id.session.to_string(), &alert.label));
        let title = agent.map(|title| title.trim().to_owned());
        title.or_else(|| {
            let work = self.work_notices().into_iter().find(|row| row.unread);
            work.map(|row| row.title.clone())
        })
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
        self.keeps_history() && !self.missing()
    }

    /// The CLI profile of the conversations is hidden or gone. They wait for
    /// it, and no other one gets their questions.
    fn missing(&self) -> bool {
        let connection = self.connection.as_ref();
        connection.is_some_and(|connection| connection.unavailable)
    }

    /// Someone chose what answers here, so its conversations are known.
    fn keeps_history(&self) -> bool {
        self.connection_error.is_none()
            && self
                .connection
                .as_ref()
                .is_some_and(|connection| connection.available && connection.connected())
    }

    pub fn attention(&self) -> &[Attention] {
        &self.attention
    }

    /// What the panel takes from the page. Nothing while it is closed or
    /// lies over the page.
    pub fn dock_width(&self, ctx: &egui::Context) -> f32 {
        if self.open { self.dock.taken(ctx) } else { 0. }
    }

    /// "Geni", or the name that someone gave it.
    pub fn name(&self) -> &str {
        self.assistant.name()
    }

    /// Takes what the page in view allows the panel beside it.
    pub fn fit(&mut self, room: togle_native_terminal::pages::frame::Panel) {
        self.dock.fit(room);
    }

    /// The width that the panel would have beside the page.
    pub(crate) fn beside_width(&self, ctx: &egui::Context) -> Option<f32> {
        self.dock.beside(ctx)
    }

    pub fn reveal_destination(&mut self, ctx: &egui::Context) {
        self.suppress_navigation();
        self.leave_page();
        if self.dock.over(ctx) {
            self.open = false;
        }
    }

    fn suppress_navigation(&mut self) {
        self.meeting_sent = None;
        if let Some(pending) = &mut self.pending {
            pending.navigate = false;
        }
    }

    pub fn host_reconnected(&mut self) {
        self.line = Line::default();
        self.forget_sent();
        self.skills_sent = None;
        self.library.disconnect();
        self.attention.clear();
        self.attention_read.cancel();
        self.seen_sent.clear();
        self.seen_lost.clear();
        self.refreshed = None;
        self.interrupt_rename();
        self.interrupt_memory();
        self.meeting_sent = None;
        self.put_expansion_back();
        self.connection_read.again();
        self.connection_error = None;
        self.off_read.again();
        self.setup_ticket = None;
        self.setup_sent = None;
        self.service_setup.close();
        self.enrollment.clear();
        self.accounts.interrupt();
        self.accounts_sent = None;
        self.checks.suspend();
        self.skills.interrupt();
        self.goals.interrupt();
        self.work.interrupt();
        self.messages.forget_offers();
        self.completed = None;
        self.offered_screen = None;
        if let Some(pending) = self.pending.take() {
            self.in_talk(pending.about.clone(), |geni| {
                geni.failed_question(
                    pending,
                    "Togle reconnected before Geni answered. Review your question and try again."
                        .into(),
                );
            });
        }
    }

    /// An answer for the last account or the last host says nothing about
    /// this one. A change that is on its way still counts.
    fn forget_sent(&mut self) {
        self.history_sent = None;
        self.goals_sent = None;
        self.work_sent = None;
        self.located = None;
    }

    /// The switch in the settings turns Geni off for this computer.
    fn check_off(&mut self, client: &mut Client) {
        if !client.supports_geni_control() {
            return;
        }
        let command = geni_manage::Command::Status;
        let status = || Action::GeniManage { command };
        let read = self.off_read.read(client, Duration::from_secs(3), status);
        if let Some(Ok(Reply::GeniManage(view))) = read {
            self.off = !view.control.enabled;
            self.settings_unread = view.control.unread.is_some();
        }
    }

    fn history_request(&mut self, client: &mut Client) {
        self.history_answer(client);
        if self.history_sent.is_some() || self.waits_here() || self.connection_error.is_some() {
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
        let turns = Turns::of(&command);
        let action = self.turns_action(context, command);
        let sent = match turns {
            Turns::Cleared => self.line.ask(client, action),
            _ => self.line.look(client, action),
        };
        self.history_sent = Some(library::Sent {
            sent,
            turns,
            about: self.talks.front().cloned(),
        });
        self.history_answer(client);
        if turns == Turns::Cleared && self.history_sent.is_some() {
            self.say_now("Clearing the conversation…".into());
        }
    }

    fn history_answer(&mut self, client: &Client) {
        let sent = self.history_sent.as_ref();
        let Some(reply) = sent.and_then(|one| one.sent.take(client)) else {
            return;
        };
        let Some(library::Sent { turns, about, .. }) = self.history_sent.take() else {
            return;
        };
        // A conversation is read again when someone returns to it.
        if about.as_ref() == self.talks.front() || turns == Turns::Cleared {
            let view = library::view(reply);
            self.in_talk(about, |geni| geni.take_turns(turns, view));
        }
    }

    fn take_turns(&mut self, turns: Turns, view: Result<View, String>) {
        match view {
            Ok(view) if turns == Turns::Earlier => self.messages.receive_earlier(view),
            Ok(view) => {
                self.messages.receive(view, turns == Turns::Cleared);
                if turns == Turns::Cleared {
                    self.offered_screen = None;
                    self.prompt_error = None;
                    self.work.close();
                    self.library.changed();
                }
            }
            Err(message) => self.messages.failed(message),
        }
    }

    fn failed_question(&mut self, pending: Pending, error: String) {
        let same =
            pending.context.as_ref() == self.connection.as_ref().and_then(|c| c.context.as_ref());
        // Someone can write the next question already. These words are nowhere
        // else, because only an answer brings them into the conversation.
        if self.draft.is_empty() || pending.typed {
            match same {
                true => self.put_before(&pending.message),
                false => self.draft.put_before_review(&pending.message),
            }
        }
        if !same || error == togle_session::geni_history::CHANGED {
            self.messages.refresh();
        }
        self.prompt_error = Some(error);
    }

    fn poll_reply(&mut self, client: &mut Client, folder: &str) -> Option<Destination> {
        self.settle_question(client);
        let Some(result) = self.look_for_answer(client) else {
            self.settle_stop(client);
            self.watch_progress(client, folder);
            return None;
        };
        let mut pending = self.pending.take()?;
        let front = self.talks.front().cloned();
        if pending.about != front {
            // Someone looks at another conversation meanwhile.
            pending.navigate = false;
            self.in_talk(pending.about.clone(), |geni| {
                geni.take_reply(client, pending, result);
            });
            return None;
        }
        self.take_reply(client, pending, result)
    }

    fn take_reply(
        &mut self,
        client: &mut Client,
        pending: Pending,
        result: std::io::Result<Reply>,
    ) -> Option<Destination> {
        if pending.context.as_ref() != self.connection.as_ref().and_then(|c| c.context.as_ref()) {
            self.failed_question(
                pending,
                "The AI connection changed before Geni answered.".into(),
            );
            return None;
        }
        // What was read before this answer does not know it.
        if self.history_sent.as_ref().is_some_and(|one| {
            one.turns != Turns::Cleared && one.about.as_ref() == self.talks.front()
        }) {
            self.history_sent = None;
            self.messages.refresh();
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
        if self.talks.front().is_some() {
            self.library.changed();
        }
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
        self.goal_answer(client);
        if self.goals_sent.is_some() {
            return;
        }
        let Some(command) = self.goals.take_request(self.pending.is_none()) else {
            return;
        };
        let context = self
            .connection
            .as_ref()
            .and_then(|connection| connection.context.clone());
        let writes = command.writes();
        let action = Action::GeniGoal { context, command };
        self.goals_sent = Some(match writes {
            true => self.line.ask(client, action),
            false => self.line.look(client, action),
        });
        self.goal_answer(client);
    }

    fn goal_answer(&mut self, client: &Client) {
        let sent = self.goals_sent.as_ref();
        let Some(reply) = sent.and_then(|sent| sent.take(client)) else {
            return;
        };
        self.goals_sent = None;
        match reply {
            Ok(Reply::GeniGoal(reply)) => self.goals.receive(reply),
            Ok(Reply::Error(message)) => {
                self.connection_read.again();
                self.goals.failed(message);
            }
            _ => self
                .goals
                .failed("Could not check the goal on this computer.".into()),
        }
    }

    fn skill_request(&mut self, client: &mut Client) {
        self.skill_answer(client);
        if self.skills_sent.is_none()
            && let Some(command) = self.skills.take_request()
        {
            let writes = command.writes();
            let action = Action::GeniSkills { command };
            let sent = match writes {
                true => self.line.ask(client, action),
                false => self.line.look(client, action),
            };
            self.skills_sent = Some((sent, writes));
            self.skill_answer(client);
        }
    }

    fn skill_answer(&mut self, client: &Client) {
        let sent = self.skills_sent.as_ref();
        let Some(reply) = sent.and_then(|(sent, _)| sent.take(client)) else {
            return;
        };
        let writes = self.skills_sent.take().is_some_and(|(_, writes)| writes);
        match reply {
            Ok(Reply::GeniSkills(reply)) => self.skills.receive(reply),
            Ok(Reply::Error(message)) => self.skills.failed(message),
            Err(_) if writes => self.skills.failed(dialogs::UNSURE_SKILL.into()),
            _ => self
                .skills
                .failed("Could not read or save skills on this desktop.".into()),
        }
    }

    /// Sends what is in the box. `about` tells the model what the question is
    /// about, and only the model reads it.
    fn send(
        &mut self,
        client: &mut Client,
        folder: &str,
        paired: &crate::devices::PairedSessions,
        about: Option<String>,
    ) {
        if self.draft.needs_review() || self.pending.is_some() || self.draft.text.trim().is_empty()
        {
            return;
        }
        self.prompt_error = None;
        self.offered_screen = None;
        if self.draft.text.len() > 8_000 {
            self.prompt_error = Some("Enter a message up to 8 KB.".into());
            return;
        }
        if self.connection.is_none() && self.connection_error.is_none() {
            let words =
                "Togle still reads the AI connection. Send your question again in a moment.";
            self.prompt_error = Some(words.into());
            return;
        }
        let Some(connection) = self.connection.as_ref().filter(|_| self.connected()) else {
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
            self.prompt_error = Some("Update Togle on this computer to use Ask Geni.".into());
            return;
        }
        let topic = self.talks.front().map(|about| about.topic.clone());
        let prompt = match topic {
            // A name after a slash is a skill only in the main conversation.
            Some(_) => self.messages.question(&self.draft.text),
            None => self.messages.prompt(&self.draft.text, &self.skills),
        };
        let mut prompt = match prompt {
            Ok(prompt) => prompt,
            Err(problem) => {
                self.messages.refresh();
                self.prompt_error = Some(problem);
                return;
            }
        };
        let navigate = prompt.skill.is_none();
        if let Some(about) = about.filter(|_| navigate && prompt.review.is_none()) {
            match topic.filter(|_| self.library.available()) {
                Some(topic) => {
                    let about = about.trim_start().to_owned();
                    prompt.thread = Some(Asked { topic, about });
                }
                None => prompt.text.push_str(&about),
            }
        }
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
        self.pending = Some(Pending {
            ticket: None,
            sent: Some(self.line.ask(client, action)),
            looked: None,
            stop: question::Stop::No,
            about: self.talks.front().cloned(),
            model,
            context: Some(context),
            message: std::mem::take(&mut self.draft.text),
            typed: true,
            navigate,
            progress: None,
            watches: None,
            watch_at: None,
            watch,
        });
        self.settle_question(client);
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
        self.keep_near(around.around.open.as_ref());
        self.servers.restore(ctx);
        self.poll_setup(client);
        self.accounts_answer(client);
        self.rename_answer(client);
        self.checks_answer(client);
        self.seen_answer(client);
        self.todos.settle(client);
        // In the order in which they went out over the line.
        self.history_answer(client);
        self.goal_answer(client);
        self.skill_answer(client);
        self.settle_dialog(client);
        let set_up = self.start_answer(client);
        let set_up = self.meeting_answer(client).or(set_up);
        self.enrollment.poll();
        if self.setup_ticket.is_some() || self.enrollment.pending() {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
        let reply_destination = self.poll_reply(client, around.folder).or(set_up);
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
            self.put_expansion_back();
            self.draft.conceal();
            // It opens on the main conversation the next time.
            self.turn_to(None);
            return reply_destination;
        }
        if self.lent {
            return reply_destination;
        }
        let named = self.turn(around.around);
        self.check_off(client);
        self.history_request(client);
        // The connection and the saved conversation are known by now.
        let expanded = self.go_on(client, around);
        let asked = self.take_asked();
        let asked = asked.and_then(|words| {
            if self.talks.front().is_none() && self.areas.holds() {
                self.areas.ask(words);
                None
            } else {
                self.say(client, around, words, named.as_deref())
            }
        });
        let pressed = self.place(ctx, client, around);
        let decided = self.show_dialog(ctx, client, around);
        let answered = asked.or(expanded).or(reply_destination);
        decided.or(pressed).or(answered)
    }

    /// Whether another page has a question, or an item to talk about.
    pub(crate) fn asks(&self) -> bool {
        self.asked.is_some() || self.talks.names_item()
    }
}

fn screen_name(screen: GeniScreen) -> &'static str {
    match screen {
        GeniScreen::Agents => "Sessions",
        GeniScreen::Tasks => "Tasks",
        GeniScreen::Scheduled => "Scheduled jobs",
        GeniScreen::AiConnection => "AI connection",
        GeniScreen::Inbox => "Inbox",
        GeniScreen::Meetings => "Calendar",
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

    #[test]
    fn a_request_of_another_page_never_replaces_a_draft() {
        let mut geni = Geni::default();
        geni.ask("Prepare me for this meeting".into());
        assert!(geni.open && geni.reload_reason().is_some());
        let asked = geni.take_asked();
        assert_eq!(asked.as_deref(), Some("Prepare me for this meeting"));
        assert_eq!(geni.take_asked(), None, "it goes out only once");

        geni.open = false;
        geni.draft.text = "My own words".into();
        geni.ask("Prepare me for this meeting".into());
        assert!(geni.open && geni.take_asked().is_some());
        assert_eq!(geni.draft.text, "My own words");
    }

    #[test]
    fn a_request_waits_in_the_box_while_geni_answers() {
        let mut geni = Geni {
            pending: Some(Pending {
                ticket: Some(1),
                sent: None,
                looked: None,
                stop: question::Stop::No,
                about: None,
                message: "Show my agenda".into(),
                typed: true,
                model: None,
                context: None,
                navigate: true,
                progress: None,
                watches: None,
                watch_at: None,
                watch: false,
            }),
            ..Default::default()
        };
        geni.ask("Summarize this email".into());
        assert_eq!(geni.take_asked(), None);
        assert_eq!(geni.draft.text, "Summarize this email");
        geni.ask("Show my tasks".into());
        assert_eq!(geni.take_asked(), None);
        assert_eq!(geni.draft.text, "Summarize this email");
        assert!(geni.prompt_error.is_some());
    }

    #[test]
    fn closing_the_panel_drops_what_was_not_sent() {
        let mut geni = Geni::default();
        geni.ask("Find a new time".into());
        geni.close();
        assert!(!geni.open && geni.take_asked().is_none());
        assert!(geni.draft.is_empty() && geni.reload_reason().is_none());
    }
}
