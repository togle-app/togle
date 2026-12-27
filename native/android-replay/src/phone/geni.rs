use super::{services, vault::Record};
use eframe::egui::{self, Id, Ui, UiBuilder};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};
use togle_native_terminal::ui::{
    Density,
    assistant::{self, Checks, Conversation, Named, OpenPages, PromptDraft, Skills},
};
use togle_session::{DeviceGeniRequest as Request, DeviceGeniResult as Reply, DeviceGeniScope};

pub(super) use about::Access;
pub(super) use togle_native_terminal::ui::assistant::Page;
#[path = "geni/about.rs"]
mod about;
#[path = "geni/commands.rs"]
mod commands;
#[path = "geni/discovery.rs"]
mod discovery;
#[path = "geni/host.rs"]
mod host;
use host::Availability;
#[path = "geni/navigation.rs"]
mod navigation;
#[path = "geni/notices.rs"]
mod notices;
#[path = "geni/page.rs"]
mod page;
pub(super) use page::{Around, Connection};
#[path = "geni/server.rs"]
mod server;
pub(super) use server::{Press as ServerPress, Server};

#[path = "geni/conversation.rs"]
mod conversation;
#[cfg(test)]
#[path = "geni/screen_tests.rs"]
mod screen_tests;
#[path = "geni/todos.rs"]
mod todos;
#[path = "geni/work.rs"]
mod work;

// One at a time, and only until the phone sends it.
#[allow(clippy::large_enum_variant)]
pub(super) enum Command {
    Discover(String),
    Navigate(String, Page),
    Setup(togle_native_terminal::ui::assistant::setup::Query),
    Review(String, togle_session::AttentionId),
    Master(
        String,
        togle_native_terminal::ui::assistant::SessionLocation,
    ),
    Request(String, Request),
    /// Words with a time, which this phone saves on their computer itself.
    Schedule(String),
    ViewSchedule,
    /// A task of the computer that answers.
    OpenTask(u64),
    /// Shows Decisions, or Activity.
    Overview {
        activity: bool,
    },
    /// Back to the page below.
    Close,
    /// The settings of this phone, or its computers there.
    Settings {
        devices: bool,
    },
    /// The Geni sessions and the conversations with the agents.
    Sessions,
    /// Tells in the chat which tools reach the inbox and the calendar.
    Tools,
    /// The form of a new task.
    NewTask {
        request: assistant::Request,
        /// The whole sentence. It comes back when the form can't open.
        words: String,
    },
    /// The tasks that agents suggest.
    Suggested,
    /// The checks of GitHub, or why there are none.
    Github,
    /// The review of a new goal, with these words to start from.
    PlanGoal(String),
    /// A session that an answer lists.
    Session {
        device: String,
        key: String,
        /// It is a Geni session, which has a page of its own.
        geni: bool,
    },
}

/// A sentence with a time, until a computer has its schedule.
pub(super) enum Scheduling {
    /// Every computer is read once more, since this time.
    Reading { words: String, since: Instant },
    Saving {
        words: String,
        receipt: assistant::Receipt,
    },
}

const TOUCH: Density = Density::Touch;

/// The design centers the page on a wide screen.
const WIDEST: f32 = 700.;

#[derive(Serialize, Deserialize)]
struct Preference {
    pairing: [String; 3],
    desktop: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Flight {
    #[default]
    Idle,
    Refresh,
    User,
}

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    flight: Flight,
    pending_send: Option<conversation::PendingSend>,
    /// Words that a press sends in place of the draft.
    asked: Option<String>,
    /// The answer that the person stopped, until the connection is free.
    stopping: Option<String>,
    pending_page: Option<navigation::PendingPage>,
    pub(super) setup: togle_native_terminal::ui::assistant::setup::Panel,
    suggestion: Option<togle_native_terminal::ui::assistant::setup::Suggestion>,
    pending_review: Option<togle_session::AttentionId>,
    /// A page asked for something. Geni's own screen holds the words, until
    /// Ask Geni closes.
    from_page: bool,
    /// The computer that someone wants instead. The draft in the box waits
    /// for an answer first.
    switching: Option<String>,
    /// The computer that answers from the next frame on.
    wanted: Option<String>,
    pairing: Option<[String; 3]>,
    chosen: Option<String>,
    hosts: Vec<(String, String)>,
    status: BTreeMap<String, Availability>,
    last_check: Option<Instant>,
    verified: bool,
    ticket: Option<String>,
    previous: Option<String>,
    /// The computer shares its saved history with this phone.
    shared_history: bool,
    live_scope: Option<DeviceGeniScope>,
    messages: Conversation,
    work: assistant::work::Work,
    progress: Option<togle_session::geni_work::Progress>,
    /// Only questions sent with work enabled can offer actions or progress.
    tracking_work: bool,
    watch_next: bool,
    completed: Option<String>,
    submitted: Option<String>,
    /// Someone wrote that question. Nobody misses the words of a press.
    by_hand: bool,
    /// How many letters came before those in the box since it was drawn.
    inserted: usize,
    model: Option<String>,
    draft: PromptDraft,
    skills: Skills,
    assistant: Named,
    server: Server,
    checks: Checks,
    check_grant: Option<String>,
    schedule_grant: Option<String>,
    choose_schedule_host: bool,
    pages: OpenPages,
    skill_scope: Option<DeviceGeniScope>,
    /// The chosen computer has Geni sessions.
    pub(super) team: bool,
    error: Option<String>,
    pub(super) scheduling: Option<Scheduling>,
    pub(super) todos: todos::Todos,
    /// The number beside Decisions, and whether one of them is new.
    decisions: (usize, bool),
    /// Someone is asked whether to clear the turns that were there then.
    clearing: Option<Option<String>>,
    /// A goal that someone wants to review next.
    planning: Option<String>,
    /// Someone asked for the settings of Geni.
    settings: bool,
    /// Someone asked for Decisions, or for Activity.
    overview: Option<bool>,
    dialog: Option<commands::Dialog>,
    /// The earlier answers that show.
    unfolded: HashSet<Id>,
    /// The turn that the page scrolled to last.
    revealed: Option<(usize, Id)>,
    /// The agent of a schedule that waits for a yes, by its place.
    worker: usize,
    /// The last turn, and when it came.
    spoke: Option<(Option<(usize, Id)>, Instant)>,
    /// The tools that the computers share with this phone.
    connections: Vec<Connection>,
}

impl Panel {
    /// Says what became of a sentence with a time. A refused one stays in the
    /// composer.
    pub(super) fn scheduled(&mut self, words: String, outcome: Result<assistant::Receipt, String>) {
        let label = match &outcome {
            Ok(receipt) => format!("Schedule “{}”", receipt.title),
            Err(_) => "Schedule a task".into(),
        };
        // The words stay in the composer until the schedule is saved.
        if outcome.is_ok() && self.draft.text.trim() == words {
            self.draft.text.clear();
        }
        let outcome = outcome.map(Box::new);
        self.messages
            .known(label, assistant::Known::Scheduled(outcome));
    }

    pub(super) fn has_input(&self) -> bool {
        !self.draft.is_empty()
            || self.ticket.is_some()
            || self.pending_send.is_some()
            || self.setup.writing()
            || self.pending_page.is_some()
            || self.pending_review.is_some()
            || self.server.edited()
            || self.checks.dirty()
            || self.work.reload_reason().is_some()
            || self.flight == Flight::User
    }

    pub fn configure(
        &mut self,
        store: &Path,
        pairing: Option<&[String; 3]>,
        hosts: Vec<(String, String)>,
    ) {
        if self.pairing.as_ref() != pairing {
            *self = Self::default();
            self.pairing = pairing.cloned();
            self.chosen = services::vault(store)
                .and_then(|vault| vault.read(Record::GeniDesktop))
                .ok()
                .flatten()
                .and_then(|data| serde_json::from_str::<Preference>(&data).ok())
                .filter(|pref| Some(&pref.pairing) == pairing)
                .map(|pref| pref.desktop);
        }
        if self.hosts != hosts {
            self.reset_discovery();
            self.verified = false;
        }
        self.hosts = hosts;
    }

    pub fn available(&self) -> bool {
        !self.hosts.is_empty() || !self.draft.is_empty()
    }

    pub(super) fn begin(&mut self, background: bool) {
        self.flight = if background {
            Flight::Refresh
        } else {
            Flight::User
        };
    }

    pub(super) fn finished(&mut self) {
        self.flight = Flight::Idle;
    }

    pub(super) fn close(&mut self) {
        self.from_page = false;
        self.suggestion = None;
        self.setup.close();
        self.draft.conceal();
        self.work.interrupt();
        self.messages.settle(&self.work.take_settled());
        self.work.close();
        self.skills.interrupt();
        self.server.interrupt();
        self.settings = false;
        self.checks.suspend();
        self.messages.suspend();
        self.pending_page = None;
        self.pending_send = None;
        self.pending_review = None;
        self.asked = None;
        self.open = false;
        self.switching = None;
        self.clearing = None;
        self.dialog = None;
    }

    /// "Geni", or the name that someone gave it.
    pub(super) fn name(&self) -> &str {
        self.assistant.name()
    }

    /// The computer that someone chose for Ask Geni.
    pub(super) fn computer(&self) -> Option<&str> {
        let chosen = self.chosen.as_ref();
        let known = chosen.filter(|id| self.hosts.iter().any(|one| one.0 == **id));
        known.map(String::as_str)
    }

    /// The name of the computer that someone chose, or of the only one, while
    /// it refuses this phone or does not answer.
    pub(super) fn away(&self, agents: &super::agents::Agents) -> Option<&str> {
        let one = match (self.computer(), self.hosts.as_slice()) {
            (Some(id), hosts) => hosts.iter().find(|one| one.0 == id)?,
            (None, [one]) => one,
            _ => return None,
        };
        let refused = matches!(self.status.get(&one.0), Some(Availability::Denied));
        (refused || agents.is_silent(&one.0)).then_some(one.1.as_str())
    }

    /// Something called for Geni's own screen: a setup, a connection to
    /// suggest or an action to review.
    pub(super) fn called_for_something(&self) -> bool {
        self.setup.shown()
            || self.suggestion.is_some()
            || self.pending_review.is_some()
            || self.from_page
    }

    /// A page asks for a connection. Geni's own screen stays while its words
    /// wait in the box.
    pub(super) fn suggest_service(
        &mut self,
        suggestion: togle_native_terminal::ui::assistant::setup::Suggestion,
    ) {
        self.from_page |= self.open;
        if self.open && self.ticket.is_none() && self.draft.is_empty() && !self.has_input() {
            self.suggestion = Some(suggestion);
        }
    }

    /// Someone asked this on another page. It waits in the composer until the
    /// computer that answers says what this phone may ask. Returns whether the
    /// composer took the words. Otherwise this page says why.
    pub(super) fn ask(&mut self, words: String) -> bool {
        self.from_page |= self.open;
        let busy =
            self.ticket.is_some() || self.pending_send.is_some() || self.flight == Flight::User;
        let why = match () {
            () if !self.open => return false,
            () if busy => "Geni still answers. Ask again when it is done.",
            () if !self.draft.is_empty() => {
                "Ask Geni has a draft. Send or clear it before you ask again."
            }
            () if self.has_input() => {
                "You have an edit in Ask Geni. Finish or cancel it before you ask again."
            }
            () => {
                self.error = None;
                self.draft.text = words;
                return true;
            }
        };
        self.refuse(why.to_owned());
        false
    }

    /// Puts words that no page could use back into an empty composer.
    pub(super) fn keep_words(&mut self, words: &str) {
        if self.draft.is_empty() {
            self.draft.text = words.to_owned();
        }
    }

    pub(super) fn set_decisions(&mut self, waiting: usize, new: bool) {
        self.decisions = (waiting, new);
    }

    /// What Geni's computer found, with that computer.
    pub(super) fn findings(
        &self,
    ) -> (
        Option<&str>,
        Vec<&togle_session::geni_work::Insight>,
        Option<&togle_session::geni_work::Overview>,
    ) {
        let insights = self.work.notices(|_| false);
        (self.live_host(), insights, self.work.overview())
    }

    /// What Geni's computer found that can wait.
    pub(super) fn suggestions(&self) -> Vec<&togle_session::geni_work::Insight> {
        self.work.suggestions().collect()
    }

    /// These findings were on the screen.
    pub(super) fn saw_findings(&mut self, ids: Vec<String>) {
        if !ids.is_empty() {
            self.work.read(ids);
        }
    }

    pub fn open(&mut self) {
        self.open = true;
        self.reset_discovery();
        self.verified = false;
    }

    // Rechecking the same denied grant must leave a local draft review
    // open. Conceal it on navigation, suspension or an actual scope change.
    fn clear_conversation(&mut self) {
        self.setup.close();
        self.previous = None;
        self.pending_page = None;
        self.pending_send = None;
        self.pending_review = None;
        self.asked = None;
        self.clearing = None;
        self.planning = None;
        self.settings = false;
        self.overview = None;
        self.dialog = None;
        self.unfolded.clear();
        self.worker = 0;
        self.messages.clear();
        self.scheduling = None;
        self.todos = Default::default();
        self.work = Default::default();
        self.progress = None;
        self.tracking_work = false;
        self.watch_next = false;
        self.completed = None;
        self.model = None;
        self.submitted = None;
    }

    pub fn suspend(&mut self) {
        self.suggestion = None;
        self.restore_question();
        self.draft.conceal();
        self.skills.interrupt();
        self.server.interrupt();
        self.checks.suspend();
        self.reset_discovery();
        self.live_scope = None;
        self.clear_conversation();
        self.ticket = None;
        self.last_check = None;
        self.finished();
        self.verified = false;
    }

    pub fn next(&self) -> Option<Command> {
        if !self.open || self.flight != Flight::Idle {
            return None;
        }
        if let Some(host) = self.chosen.as_ref()
            && self.hosts.iter().any(|(id, _)| id == host)
        {
            if let Some(page) = self.wanted_page() {
                return Some(Command::Navigate(host.clone(), page.clone()));
            }
            let interval = if self.ticket.is_some() {
                Duration::from_millis(if self.tracking_work { 375 } else { 750 })
            } else if matches!(self.status.get(host), Some(Availability::Offline)) {
                // Retry only a status read, never a question or confirmation.
                Duration::from_secs(15)
            } else {
                Duration::from_secs(6)
            };
            if self.last_check.is_none_or(|at| at.elapsed() >= interval) {
                let request = match (&self.ticket, &self.live_scope) {
                    (Some(ticket), Some(scope)) if self.watch_next && self.work.available() => {
                        Request::Work {
                            scope: scope.clone(),
                            request: togle_session::geni_work::Request::Watch {
                                ticket: ticket.clone(),
                            },
                        }
                    }
                    (Some(ticket), Some(scope)) => Request::Answer {
                        ticket: ticket.clone(),
                        scope: scope.clone(),
                    },
                    _ => Request::Status,
                };
                return Some(Command::Request(host.clone(), request));
            }
        } else if self.last_check.is_none() {
            return self.discover();
        }
        None
    }

    fn select(&mut self, store: &Path, host: String) {
        if self.chosen.as_ref() != Some(&host) {
            self.draft = PromptDraft::default();
            self.error = None;
            self.skills = Skills::default();
            self.server.disconnect(true);
            self.assistant = Named::default();
            self.checks.interrupt();
            self.check_grant = None;
            self.skill_scope = None;
            self.clear_conversation();
            self.ticket = None;
            self.live_scope = None;
        }
        if let Some(pairing) = self.pairing.clone()
            && serde_json::to_string(&Preference {
                pairing,
                desktop: host.clone(),
            })
            .map_err(anyhow::Error::from)
            .and_then(|record| services::vault(store)?.save(Record::GeniDesktop, &record))
            .is_err()
        {
            self.error = Some("Could not save the computer for Geni".into());
        }
        self.chosen = Some(host);
        self.switching = None;
        self.last_check = None;
        self.verified = false;
    }

    pub fn received(&mut self, host: String, request: Request, reply: Reply) {
        if self.chosen.as_ref() != Some(&host) {
            return;
        }
        // A page refresh must never postpone rechecking the grant.
        if !matches!(&request, Request::Work { request, .. } if !matches!(request, togle_session::geni_work::Request::Watch { .. }))
        {
            self.last_check = Some(Instant::now());
        }
        match reply {
            Reply::Ready {
                ref scope,
                ref model,
                goals: _,
                models,
                memory: _,
                history,
                ref checks,
                ref scheduling,
                choose_schedule_host,
                ref assistant,
                skills,
                manage: _,
                work,
                team,
            } => {
                self.team = team;
                if self.live_scope.as_ref() != Some(scope) {
                    // It belongs to the old connection, like the draft.
                    self.restore_question();
                }
                if self.skill_scope.as_ref() != Some(scope) {
                    self.draft.connection_changed();
                    self.error = None;
                    self.skills = Skills::default();
                    self.server.disconnect(false);
                    self.assistant = Named::default();
                    self.checks.interrupt();
                    self.check_grant = None;
                    self.skill_scope = Some(scope.clone());
                }
                self.choose_schedule_host = choose_schedule_host;
                self.skills.configure(skills);
                self.server.models.configure(models);
                if let Some(saved) = assistant {
                    self.server.name.follow(saved);
                }
                self.assistant.refresh(assistant.clone());
                if self.schedule_grant.as_ref() != scheduling.as_ref() {
                    self.messages.cancel_schedule();
                    self.schedule_grant.clone_from(scheduling);
                }
                if self.check_grant.as_ref() != checks.as_ref() {
                    self.checks.interrupt();
                    self.check_grant.clone_from(checks);
                }
                if self.live_scope.as_ref() != Some(scope) {
                    self.clear_conversation();
                    self.ticket = None;
                }
                if history {
                    self.previous = None;
                }
                self.shared_history = history;
                self.messages.configure(history);
                self.work.configure(work);
                if !work {
                    self.tracking_work = false;
                    self.progress = None;
                    self.messages.forget_offers();
                }
                self.model = model.clone();
                self.live_scope = Some(scope.clone());
                self.verified = true;
                self.status.insert(host, Availability::from_reply(reply));
            }
            Reply::Denied | Reply::NoConnection | Reply::Unavailable => {
                // A request issued just before a grant rotation can arrive
                // on a live connection with a stale scope. Recheck access
                // immediately without resubmitting the original request.
                if matches!(reply, Reply::Unavailable) && !matches!(request, Request::Status) {
                    self.last_check = None;
                }
                self.restore_question();
                if self.skill_scope.is_some() {
                    self.draft.connection_changed();
                }
                self.error = None;
                self.skills = Skills::default();
                self.server.disconnect(false);
                self.assistant = Named::default();
                self.checks.interrupt();
                self.check_grant = None;
                self.skill_scope = None;
                self.live_scope = None;
                self.verified = false;
                self.clear_conversation();
                self.ticket = None;
                self.status.insert(host, Availability::from_reply(reply));
            }
            Reply::Started { ticket } => {
                if let Request::Workspace { scope, prompt, .. } = request
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.ticket.is_none()
                {
                    let message = if togle_native_terminal::ui::assistant::display_input(
                        self.draft.text.trim(),
                    ) == prompt.text
                    {
                        std::mem::take(&mut self.draft.text)
                    } else {
                        prompt.text
                    };
                    self.submitted = Some(message);
                    self.tracking_work = prompt.work;
                    self.watch_next = prompt.work;
                    self.progress = None;
                    self.completed = None;
                    self.ticket = Some(ticket);
                    self.error = None;
                }
            }
            Reply::Answer {
                text,
                receipt,
                work,
            } => {
                if let Request::Answer { scope, ticket } = request
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.ticket.as_ref() == Some(&ticket)
                {
                    // The question stays until its answer is in the
                    // conversation.
                    if let Some(prompt) = self.submitted.clone() {
                        self.previous =
                            matches!(self.messages.revision(), Ok(None)).then_some(ticket);
                        self.messages.delivered(
                            prompt.trim().to_owned(),
                            text,
                            self.model.clone(),
                            receipt,
                            work.filter(|_| self.tracking_work && self.work.available()),
                        );
                        self.submitted = None;
                    }
                    self.ticket = None;
                    self.progress = None;
                }
            }
            Reply::Workspace { data } => {
                use togle_native_terminal::ui::assistant::display_input;
                if let Request::Answer { scope, ticket } = request
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.ticket.as_ref() == Some(&ticket)
                {
                    self.ticket = None;
                    self.progress = None;
                    if let Some(prompt) = self.submitted.clone() {
                        let target = self.messages.workspace_answer(
                            display_input(prompt.trim()).into(),
                            data,
                            self.model.clone(),
                        );
                        self.submitted = None;
                        if let Some(target) = target {
                            self.open_requested(scope, target, prompt.trim());
                        }
                    }
                }
            }
            Reply::ConversationExpired => {
                if let Request::Workspace {
                    scope,
                    previous: Some(previous),
                    ..
                } = request
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.previous.as_ref() == Some(&previous)
                {
                    self.previous = None;
                    self.messages.clear();
                    self.error=Some("This conversation expired on the computer. Review your draft before starting a new chat.".into());
                }
            }
            // The page of a Geni session asks for these itself.
            Reply::Activity { .. } | Reply::Team { .. } => {}
            Reply::Canceled => {
                self.progress = None;
                self.restore_question();
                self.ticket = None;
            }
            Reply::Skills { data } => {
                if let Request::Skills { scope, command } = request
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.skill_scope.as_ref() == Some(&scope)
                {
                    self.server.received(&command, data.clone());
                    self.skills.receive(data);
                }
            }
            Reply::Checks { data } => {
                if let Request::Checks { command, .. } = &request
                    && self.todo_reply(command, Ok(data.automatic.clone()))
                {
                    return;
                }
                if let Request::Checks { scope, grant, .. } = request
                    && self.open
                    && self.verified
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.check_grant.as_ref() == Some(&grant)
                    && self.checks.shown()
                {
                    self.checks.receive(data);
                }
            }
            Reply::Renamed { assistant } => {
                if let Request::RenameAssistant { scope, .. } = request
                    && self.open
                    && self.verified
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.skill_scope.as_ref() == Some(&scope)
                {
                    self.assistant.refresh(Some(assistant.clone()));
                    self.server.renamed(assistant);
                }
            }
            Reply::Models { data } => {
                if let Request::Models { scope, .. } = request
                    && self.open
                    && self.verified
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.skill_scope.as_ref() == Some(&scope)
                {
                    self.model = Some(data.current().to_owned());
                    self.server.models.receive(data);
                }
            }
            Reply::Goal { data } => {
                if let Request::Goal { scope, command } = request
                    && self.open
                    && self.verified
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.skill_scope.as_ref() == Some(&scope)
                {
                    self.work.located(&command, Ok(data));
                }
            }
            Reply::Error { message } => {
                if let Request::Work { scope, request } = &request {
                    self.work_reply(&host, scope, request, Err(message));
                    return;
                }
                if let Request::Answer { scope, .. } = &request
                    && message == togle_session::geni_history::CHANGED
                    && self.live_scope.as_ref() == Some(scope)
                {
                    self.restore_question();
                    self.ticket = None;
                    self.progress = None;
                    self.messages.refresh();
                    self.error = Some(message);
                    return;
                }
                if let Request::History { scope, .. } = &request {
                    if self.live_scope.as_ref() == Some(scope) {
                        self.messages.failed(message);
                    }
                    return;
                }
                if let Request::Workspace { .. } = &request {
                    self.messages.refresh();
                }
                if let Request::RenameAssistant { scope, .. } = &request {
                    if self.live_scope.as_ref() == Some(scope) {
                        self.server.failed(message);
                        self.last_check = None;
                    }
                    return;
                }
                if let Request::Checks { command, .. } = &request
                    && self.todo_reply(command, Err(message.clone()))
                {
                    return;
                }
                if let Request::Checks { scope, grant, .. } = &request {
                    if self.live_scope.as_ref() == Some(scope)
                        && self.check_grant.as_ref() == Some(grant)
                        && self.checks.shown()
                    {
                        self.checks.failed(message);
                    }
                    return;
                }
                if let Request::Models { scope, .. } = &request {
                    if self.live_scope.as_ref() == Some(scope) {
                        self.server.models.failed(message);
                    }
                    return;
                }
                if let Request::Goal { scope, command } = &request {
                    if self.live_scope.as_ref() == Some(scope) {
                        self.work.located(command, Err(message));
                    }
                    return;
                }
                if let Request::Skills { .. } = request {
                    self.server.failed(message.clone());
                    self.skills.failed(message);
                    return;
                }
                self.restore_question();
                if matches!(request, Request::Status) {
                    self.draft.conceal();
                    self.live_scope = None;
                    self.verified = false;
                    self.clear_conversation();
                    self.status.insert(host, Availability::Offline);
                }
                self.ticket = None;
                self.progress = None;
                self.error = Some(message);
            }
            Reply::History { data } => {
                if let Request::History { scope, command } = request
                    && self.verified
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.skill_scope.as_ref() == Some(&scope)
                {
                    use togle_session::geni_history::Command;
                    match command {
                        Command::Earlier { .. } => self.messages.receive_earlier(data),
                        Command::Clear { .. } => self.messages.receive(data, true),
                        Command::Open { .. } => self.messages.receive(data, false),
                    }
                }
            }
            // Only the computer itself changes the saved preferences.
            Reply::Memory { .. } => {}
            Reply::Work { data } => {
                if let Request::Work { scope, request } = &request {
                    self.work_reply(&host, scope, request, Ok(data));
                }
            }
            Reply::Pending => {
                if let Request::Answer { scope, ticket } = &request
                    && self.live_scope.as_ref() == Some(scope)
                    && self.ticket.as_ref() == Some(ticket)
                {
                    self.watch_next = self.tracking_work && self.work.available();
                }
            }
            Reply::Manage { .. } | Reply::AttentionRead { .. } => {}
        }
    }

    /// A question without an answer returns to the box. It stands before what
    /// someone writes there already.
    fn restore_question(&mut self) {
        let Some(question) = self.submitted.take() else {
            return;
        };
        if self.draft.is_empty() {
            self.draft.text = question;
        } else if self.by_hand && !self.draft.text.contains(question.trim()) {
            let first = format!("{}\n\n", question.trim_end());
            self.inserted += first.chars().count();
            self.draft.text.insert_str(0, &first);
        }
    }

    pub fn failed(&mut self) {
        self.restore_question();
        self.draft.conceal();
        self.finished();
        self.skills.interrupt();
        self.server.interrupt();
        self.checks.suspend();
        self.last_check = Some(Instant::now());
        self.live_scope = None;
        self.verified = false;
        self.clear_conversation();
        self.ticket = None;
        if let Some(host) = &self.chosen {
            self.status.insert(host.clone(), Availability::Offline);
        }
        self.error = Some("Could not reach Geni on the selected computer or VPS.".into());
    }

    /// Says above the box why something can't be done.
    pub(super) fn refuse(&mut self, why: String) {
        self.error = Some(why);
    }

    /// The tools that the computers share with this phone, as an answer.
    pub(super) fn show_connections(&mut self, connections: Vec<Connection>) {
        self.connections = connections;
        let question = "Which tools are connected to Inbox and Calendar?";
        self.messages
            .known(question.to_owned(), assistant::Known::Tools);
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        store: &Path,
        agents: &super::agents::Agents,
        working: bool,
        around: Around,
    ) -> Option<Command> {
        let page = ui.available_rect_before_wrap();
        let width = page.width().min(WIDEST);
        let left = page.center().x - width / 2.;
        let column = egui::Rect::from_x_y_ranges(left..=left + width, page.top()..=page.bottom());
        let command = ui
            .scope_builder(UiBuilder::new().max_rect(column), |ui| {
                self.contents(ui, agents, working, around)
            })
            .inner;
        if let Some(host) = self.wanted.take() {
            self.select(store, host);
            ui.ctx().request_repaint();
        }
        command
    }
}
