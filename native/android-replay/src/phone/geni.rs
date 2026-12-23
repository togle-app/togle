use super::vault::{Record, Vault};
use eframe::egui::{self, Frame, Margin, ScrollArea, Ui, UiBuilder};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use togle_native_terminal::ui::{
    Density,
    assistant::{
        self, AssistantSettings, Checks, Conversation, Goals, Models, OpenPages, PromptDraft,
        Skills,
    },
};
use togle_session::{DeviceGeniRequest as Request, DeviceGeniResult as Reply, DeviceGeniScope};

pub(super) use togle_native_terminal::ui::assistant::Page;
#[path = "geni/discovery.rs"]
mod discovery;
#[path = "geni/host.rs"]
mod host;
use host::Availability;
#[path = "geni/navigation.rs"]
mod navigation;
#[path = "geni/notices.rs"]
mod notices;

#[path = "geni/conversation.rs"]
mod conversation;
#[cfg(test)]
#[path = "geni/screen_tests.rs"]
mod screen_tests;
#[path = "geni/work.rs"]
mod work;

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
}

const TOUCH: Density = Density::Touch;

/// The design centers the page on a wide screen.
const WIDEST: f32 = 700.;

/// Keeps the space at both sides of the page.
fn margins<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let [side, _] = assistant::sides(ui, TOUCH);
    Frame::NONE
        .inner_margin(Margin::symmetric(side as i8, 0))
        .show(ui, contents)
        .inner
}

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
    /// The answer that the person stopped, until the connection is free.
    stopping: Option<String>,
    pending_page: Option<navigation::PendingPage>,
    pub(super) setup: togle_native_terminal::ui::assistant::setup::Panel,
    suggestion: Option<togle_native_terminal::ui::assistant::setup::Suggestion>,
    pending_review: Option<togle_session::AttentionId>,
    picking: bool,
    switching: Option<String>,
    pairing: Option<[String; 3]>,
    chosen: Option<String>,
    hosts: Vec<(String, String)>,
    status: BTreeMap<String, Availability>,
    last_check: Option<Instant>,
    verified: bool,
    ticket: Option<String>,
    previous: Option<String>,
    live_scope: Option<DeviceGeniScope>,
    messages: Conversation,
    work: assistant::work::Work,
    progress: Option<togle_session::geni_work::Progress>,
    /// Only questions sent with work enabled can offer actions or progress.
    tracking_work: bool,
    watch_next: bool,
    completed: Option<String>,
    submitted: Option<String>,
    model: Option<String>,
    draft: PromptDraft,
    shortcuts: bool,
    skills: Skills,
    models: Models,
    assistant: AssistantSettings,
    checks: Checks,
    check_grant: Option<String>,
    schedule_grant: Option<String>,
    choose_schedule_host: bool,
    goals: Goals,
    pages: OpenPages,
    skill_scope: Option<DeviceGeniScope>,
    error: Option<String>,
}

impl Panel {
    pub(super) fn goal_input(&self) -> bool {
        self.goals.dirty() || (self.open && self.goals.waiting_for_plan())
    }

    pub(super) fn has_input(&self) -> bool {
        !self.draft.is_empty()
            || self.ticket.is_some()
            || self.pending_send.is_some()
            || self.setup.writing()
            || self.pending_page.is_some()
            || self.pending_review.is_some()
            || self.assistant.dirty()
            || self.models.writing()
            || self.checks.dirty()
            || self.skills.dirty()
            || self.goal_input()
            || self.work.reload_reason().is_some()
            || self.flight == Flight::User
    }

    pub fn configure(
        &mut self,
        vault: &Vault,
        pairing: Option<&[String; 3]>,
        hosts: Vec<(String, String)>,
    ) {
        if self.pairing.as_ref() != pairing {
            *self = Self::default();
            self.pairing = pairing.cloned();
            self.chosen = vault
                .read(Record::GeniDesktop)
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
        self.suggestion = None;
        self.setup.close();
        self.draft.conceal();
        self.goals.interrupt();
        self.work.interrupt();
        self.messages.settle(&self.work.take_settled());
        self.work.close();
        self.skills.interrupt();
        self.models.interrupt();
        self.checks.suspend();
        self.assistant.suspend();
        self.messages.suspend();
        self.pending_page = None;
        self.pending_send = None;
        self.pending_review = None;
        self.open = false;
        self.switching = None;
    }

    pub(super) fn suggest_service(
        &mut self,
        suggestion: togle_native_terminal::ui::assistant::setup::Suggestion,
    ) {
        if self.open && self.ticket.is_none() && self.draft.is_empty() && !self.has_input() {
            self.suggestion = Some(suggestion);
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
        self.messages.clear();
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
        self.goals.interrupt();
        self.skills.interrupt();
        self.models.interrupt();
        self.checks.suspend();
        self.assistant.suspend();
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
            && !self.picking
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

    fn select(&mut self, vault: &Vault, host: String) {
        if self.chosen.as_ref() != Some(&host) {
            self.draft = PromptDraft::default();
            self.error = None;
            self.shortcuts = false;
            self.skills = Skills::default();
            self.models = Models::default();
            self.assistant = AssistantSettings::default();
            self.checks.interrupt();
            self.check_grant = None;
            self.goals = Goals::default();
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
            .and_then(|record| vault.save(Record::GeniDesktop, &record))
            .is_err()
        {
            self.error = Some("Could not save your Geni host".into());
        }
        self.chosen = Some(host);
        self.switching = None;
        self.picking = false;
        self.last_check = None;
        self.verified = false;
    }

    pub fn received(&mut self, host: String, request: Request, reply: Reply) {
        if self.chosen.as_ref() != Some(&host) {
            return;
        }
        // A background response can arrive just after Choose desktop.
        // The picker still needs its own discovery request in that case.
        // A page refresh must never postpone rechecking the grant.
        if !matches!(&request, Request::Work { request, .. } if !matches!(request, togle_session::geni_work::Request::Watch { .. }))
        {
            self.last_check = (!self.picking).then(Instant::now);
        }
        match reply {
            Reply::Ready {
                ref scope,
                ref model,
                goals,
                models,
                memory,
                history,
                ref checks,
                ref scheduling,
                choose_schedule_host,
                ref assistant,
                skills,
                manage: _,
                work,
            } => {
                if self.skill_scope.as_ref() != Some(scope) {
                    self.draft.connection_changed();
                    self.shortcuts = false;
                    self.error = None;
                    self.skills = Skills::default();
                    self.models = Models::default();
                    self.assistant = AssistantSettings::default();
                    self.checks.interrupt();
                    self.check_grant = None;
                    self.goals = Goals::default();
                    self.skill_scope = Some(scope.clone());
                }
                self.choose_schedule_host = choose_schedule_host;
                self.skills.configure(skills);
                self.models.configure(models);
                self.assistant.refresh(assistant.clone());
                self.assistant
                    .memory
                    .configure(memory && assistant.is_some());
                if self.schedule_grant.as_ref() != scheduling.as_ref() {
                    self.messages.cancel_schedule();
                    self.schedule_grant.clone_from(scheduling);
                }
                if self.check_grant.as_ref() != checks.as_ref() {
                    self.checks.interrupt();
                    self.check_grant.clone_from(checks);
                }
                self.goals.configure(goals);
                if self.live_scope.as_ref() != Some(scope) {
                    self.restore_question();
                    self.clear_conversation();
                    self.ticket = None;
                }
                if history {
                    self.previous = None;
                }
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
                self.shortcuts = false;
                self.error = None;
                self.goals = Goals::default();
                self.skills = Skills::default();
                self.models = Models::default();
                self.assistant = AssistantSettings::default();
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
                    if let Some(prompt) = self.submitted.take() {
                        self.previous =
                            matches!(self.messages.revision(), Ok(None)).then_some(ticket);
                        self.messages.delivered(
                            prompt.trim().to_owned(),
                            text,
                            self.model.clone(),
                            receipt,
                            work.filter(|_| self.tracking_work && self.work.available()),
                        );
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
                    if let Some(prompt) = self.submitted.take() {
                        let target = self.messages.workspace_answer(
                            display_input(prompt.trim()).into(),
                            data,
                            self.model.clone(),
                        );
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
                    self.error=Some("This conversation expired on the host. Review your draft before starting a new chat.".into());
                }
            }
            Reply::Activity { .. } => {}
            Reply::Canceled => {
                self.progress = None;
                if let Some(prompt) = self.submitted.take()
                    && self.draft.is_empty()
                {
                    self.draft.text = prompt;
                }
                self.ticket = None;
            }
            Reply::Skills { data } => {
                if let Request::Skills { scope, .. } = request
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.skill_scope.as_ref() == Some(&scope)
                {
                    self.skills.receive(data);
                }
            }
            Reply::Checks { data } => {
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
                    && self.assistant.shown()
                {
                    self.assistant.saved(assistant);
                }
            }
            Reply::Models { data } => {
                if let Request::Models { scope, .. } = request
                    && self.open
                    && self.verified
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.skill_scope.as_ref() == Some(&scope)
                    && self.models.shown()
                {
                    self.model = Some(data.current().to_owned());
                    self.models.receive(data);
                }
            }
            Reply::Goal { data } => {
                if let Request::Goal { scope, command } = request
                    && self.open
                    && self.verified
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.skill_scope.as_ref() == Some(&scope)
                {
                    if self.work.locating(&command) {
                        self.work.located(&command, Ok(data));
                    } else {
                        self.goals.receive(data);
                    }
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
                    self.submitted = None;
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
                    if self.live_scope.as_ref() == Some(scope) && self.assistant.shown() {
                        self.assistant.failed(message);
                        self.last_check = None;
                    }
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
                if let Request::Memory { scope, .. } = &request {
                    if self.live_scope.as_ref() == Some(scope) && self.assistant.memory.shown() {
                        self.assistant.memory.failed(message);
                        self.last_check = None;
                    }
                    return;
                }
                if let Request::Models { scope, .. } = &request {
                    if self.live_scope.as_ref() == Some(scope) && self.models.shown() {
                        self.models.failed(message);
                    }
                    return;
                }
                if let Request::Goal { scope, command } = &request {
                    if self.live_scope.as_ref() == Some(scope) {
                        if self.work.locating(command) {
                            self.work.located(command, Err(message));
                        } else {
                            self.goals.failed(message);
                        }
                    }
                    return;
                }
                if let Request::Skills { .. } = request {
                    self.skills.failed(message);
                    return;
                }
                if let Some(prompt) = self.submitted.take()
                    && self.draft.is_empty()
                {
                    self.draft.text = prompt;
                }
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
                    self.messages.receive(
                        data,
                        matches!(command, togle_session::geni_history::Command::Clear { .. }),
                    );
                }
            }
            Reply::Memory { data } => {
                if let Request::Memory { scope, .. } = request
                    && self.open
                    && self.verified
                    && self.live_scope.as_ref() == Some(&scope)
                    && self.skill_scope.as_ref() == Some(&scope)
                    && self.assistant.memory.shown()
                {
                    self.assistant.receive_memory(data, &mut self.skills);
                }
            }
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

    fn restore_question(&mut self) {
        if let Some(prompt) = self.submitted.take()
            && self.draft.is_empty()
        {
            self.draft.text = prompt;
        }
    }
    pub fn failed(&mut self) {
        self.restore_question();
        self.draft.conceal();
        self.finished();
        self.goals.interrupt();
        self.skills.interrupt();
        self.models.interrupt();
        self.checks.suspend();
        self.assistant.suspend();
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

    pub fn show(
        &mut self,
        ui: &mut Ui,
        vault: &Vault,
        agents: &super::agents::Agents,
        working: bool,
    ) -> Option<Command> {
        let page = ui.available_rect_before_wrap();
        let width = page.width().min(WIDEST);
        let left = page.center().x - width / 2.;
        let column = egui::Rect::from_x_y_ranges(left..=left + width, page.top()..=page.bottom());
        ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
            self.contents(ui, vault, agents, working)
        })
        .inner
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        vault: &Vault,
        agents: &super::agents::Agents,
        working: bool,
    ) -> Option<Command> {
        let free = !working || self.flight == Flight::Refresh || agents.reading();
        let selected = self.selected();
        let still = free && self.ticket.is_none() && !self.covered();
        ui.spacing_mut().item_spacing.y = 0.;
        if margins(ui, |ui| self.heading(ui, agents, selected.as_ref(), still)) {
            self.choose_host();
            ui.ctx().request_repaint();
            return None;
        }
        if let Some(text) = &self.error
            && assistant::flash(ui, TOUCH, ui.id().with("geni-notice"), text, true)
        {
            self.error = None;
        }
        if let Some(text) = &self.completed
            && assistant::flash(ui, TOUCH, ui.id().with("geni-completed"), text, false)
        {
            self.completed = None;
        }
        let Some(host) = selected.filter(|_| !self.picking) else {
            return ScrollArea::vertical()
                .id_salt("geni-desktops")
                .show(ui, |ui| {
                    margins(ui, |ui| self.chooser(ui, vault, agents, working))
                })
                .inner;
        };
        let Some(scope) = self.live_scope.clone().filter(|_| self.verified) else {
            return margins(ui, |ui| self.unavailable(ui, agents, &host, working));
        };
        let (desktop, _) = &host;
        if self.setup.shown() {
            let hosts = self
                .hosts
                .iter()
                .map(|(id, name)| assistant::setup::Host {
                    id: id.clone(),
                    name: name.clone(),
                    server: agents.is_server(id),
                    scope: scope.grant.clone(),
                })
                .collect();
            self.setup.roster(hosts);
            ui.reset_style();
            let query = self.setup.show(ui, TOUCH, desktop, true, !working);
            return query.map(Command::Setup);
        }
        if let Some(suggestion) = self.suggestion.take()
            && !self.has_input()
            && assistant::setup::prefill(&mut self.draft, suggestion)
        {
            self.shortcuts = false;
            self.skills.edited(&self.draft.text);
        }
        self.connected(ui, agents, desktop, scope, working)
    }
}
