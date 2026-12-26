//! Schedules and background agents, on this computer and on paired ones.
mod brief;
mod form;
pub(crate) mod menu;
mod page;
mod paired;
mod plans;
pub(crate) mod removal;
mod report;
pub(crate) use report::RunSession;

use crate::launcher::refresh::{Course, Pending, Query};
use crate::tasks::{Folds, Front, TaskDevice};
use chrono::NaiveDate;
use eframe::egui;
use menu::{Can, Choice};
use std::{
    io,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        computers::routine,
        jobs::{Plan, PlanKey},
        tasks::Further,
    },
    ui::{
        self as components, Symbol,
        schedule::{self, date_label, local_stamp, state_label},
    },
    view::State,
};
use togle_session::{
    Action, AgentProfile, JobState, Reply, ScheduledJob, ScheduledJobs, Service, TaskAccount,
};

const BUSY: &str = "Finish the open schedule before starting another one.";

/// What can run a schedule on this computer.
#[derive(Clone, Copy)]
pub(crate) struct Workers<'a> {
    pub profiles: &'a [&'a AgentProfile],
    /// Where new work starts.
    pub folder: &'a str,
}

/// An account in the words that every page beside a list has for it.
pub(crate) fn account_name(profile: &AgentProfile) -> String {
    components::agent_caption(profile.provider, Some(&profile.name))
}

impl Workers<'_> {
    /// For finding the agent that a request names. The profile comes first.
    fn names(&self) -> Vec<String> {
        let profiles = self.profiles.iter();
        profiles.map(|profile| profile.label()).collect()
    }

    /// For people to read.
    fn accounts(&self) -> Vec<String> {
        let profiles = self.profiles.iter();
        profiles.map(|profile| account_name(profile)).collect()
    }

    /// For the list of agents in a form.
    fn offered(&self) -> Vec<schedule::form::Worker> {
        let names = self.accounts().into_iter();
        let agents = names.map(|name| schedule::form::Worker {
            name,
            note: String::new(),
            free: true,
        });
        agents.collect()
    }

    /// Its place in the list.
    fn place(&self, key: &str) -> Option<usize> {
        let mut profiles = self.profiles.iter();
        profiles.position(|profile| profile.schedule_key() == key)
    }

    fn find(&self, key: &str) -> Option<&AgentProfile> {
        Some(self.profiles[self.place(key)?])
    }

    /// Who works on it, with the words that the page of a task has.
    fn account(&self, key: &str) -> String {
        self.find(key)
            .map_or_else(|| "Profile unavailable".into(), account_name)
    }
}

/// What the page beside the list shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    /// A schedule that nobody saved yet.
    New,
    Here(u64),
    /// The pairing of a device, and the number that the schedule has there.
    Paired(String, u64),
}

pub(crate) const WAIT: &str = "Wait for the last change of a schedule, then try again.";
const FAILED: &str = "Could not update the scheduled task.";
const UNSENT: &str = "Togle did not answer, so nothing changed. Try again.";
const UNCONFIRMED: &str = "Togle did not confirm the change. Check the list before you try again.";

/// What the host still does for a schedule of this computer. Every schedule
/// has one change at a time.
struct Sent {
    course: Course<io::Result<Reply>>,
    target: Target,
    ends: Ends,
    says: &'static str,
}

/// What follows once the host did it.
enum Ends {
    /// The list shows it.
    Change,
    /// The form that it came from closes.
    Form,
    /// Someone asked for it in words. They hear about it where they asked.
    Words(Asker, String),
    Removal,
}

/// Where someone asked for a schedule in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asker {
    /// The box over the list.
    List,
    NewTask,
    Geni,
    /// The box that changes a schedule.
    Edit,
}

/// A schedule that someone asks for in words.
pub(crate) struct Wish {
    pub asker: Asker,
    pub words: String,
    /// Notes that belong to the instructions.
    pub details: String,
    pub account: TaskAccount,
    /// The computer that gets it when the words name none.
    pub on: Option<TaskDevice>,
}

/// What became of the words. Without a key they are on their way to a paired
/// computer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Made {
    asker: Asker,
    pub words: String,
    pub result: Result<Option<PlanKey>, String>,
}

/// How a schedule or a run stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    /// It has a run now.
    Runs(JobState),
    Failed,
    Paused,
    Saving,
    Ended(JobState),
}

impl Standing {
    fn of(run: JobState) -> Self {
        match run {
            JobState::Failed => Self::Failed,
            state if state.active() => Self::Runs(state),
            state => Self::Ended(state),
        }
    }

    /// None for one that only waits for its time.
    fn schedule(enabled: bool, recent: bool, latest: Option<JobState>) -> Option<Self> {
        let run = latest.map(Self::of);
        match run {
            Some(Self::Runs(_)) => run,
            _ if recent => run,
            _ if !enabled => Some(Self::Paused),
            Some(Self::Failed) => run,
            _ => None,
        }
    }

    fn shown(self) -> (State, &'static str) {
        match self {
            Self::Runs(state) => (State::Working, state_label(state)),
            Self::Failed => (State::Waiting, state_label(JobState::Failed)),
            Self::Paused => (State::Idle, "Paused"),
            Self::Saving => (State::Working, "Saving…"),
            Self::Ended(state @ JobState::Finished) => (State::Done, state_label(state)),
            Self::Ended(state) => (State::Idle, state_label(state)),
        }
    }

    /// Someone has to know it before they open the schedule.
    fn stands_out(self) -> bool {
        matches!(self, Self::Runs(_) | Self::Failed | Self::Saving)
    }
}

/// The groups of the list, in their order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Schedules,
    /// They read the Inbox and the calendars.
    Agents,
    Recent,
}

impl Group {
    const ALL: [Self; 3] = [Self::Schedules, Self::Agents, Self::Recent];

    fn name(self) -> &'static str {
        match self {
            Self::Schedules => "Routines",
            Self::Agents => "Background agents",
            Self::Recent => "Recent runs",
        }
    }
}

struct Row<'a> {
    group: Group,
    /// The next run, or the last one of a recent row, so it comes first. An
    /// agent runs often, so it keeps the place that it began with.
    order: i64,
    /// A paired device can share only how something stands. Nothing opens
    /// then.
    target: Option<Target>,
    symbol: Symbol,
    title: &'a str,
    state: Option<Standing>,
    /// When it runs, or how it ended.
    detail: String,
    /// The paired device that has it.
    device: Option<&'a str>,
    can: Can,
}

#[derive(Default)]
pub struct JobPanel {
    report: Option<ScheduledJobs>,
    refreshed: Option<Instant>,
    reads: Pending,
    /// Why the last read failed.
    unread: Option<String>,
    front: Front,
    enabled: Option<bool>,
    folds: Folds,
    further: Further,
    selected: Option<Target>,
    /// A narrow window shows the page of the selected one.
    open: bool,
    /// Scrolls the list to the selected one once.
    reveal: bool,
    /// It stays while someone looks at another schedule.
    editor: Option<form::Editor>,
    /// The run whose result shows.
    result: Option<report::Report>,
    removing: Option<removal::Question>,
    /// What someone asked for in this frame.
    asked: Option<Action>,
    sent: Vec<Sent>,
    /// It goes out as soon as the list is there.
    wish: Option<Wish>,
    /// What the places that asked in words have to hear.
    made: Vec<Made>,
    /// The host took this one from the form.
    saved: Option<u64>,
    /// The host removed this one.
    gone: Option<u64>,
    group: paired::Group,
    /// The background agents of paired computers, from the Inbox and the
    /// calendar.
    pub(crate) away: Vec<Plan>,
    error: Option<String>,
    /// What the schedules need beside their report.
    cache: plans::Cache,
}

impl JobPanel {
    pub(crate) fn sync(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        directory: &crate::devices::PairedSessions,
        active: bool,
    ) {
        self.group.sync(ctx, client, directory, active);
        self.leave_empty_page();
    }

    /// A narrow window goes back to the list when its page has nothing left
    /// to show. The row stays selected in case its schedule returns.
    fn leave_empty_page(&mut self) {
        self.open = self.open && self.shown().is_some();
    }

    /// What the page can show now. A paired device can stop sharing a
    /// schedule, and a new form can go before anyone saves it.
    fn shown(&self) -> Option<&Target> {
        self.selected.as_ref().filter(|target| match target {
            Target::New => self.editor.is_some(),
            Target::Here(_) => true,
            Target::Paired(scope, id) => self.group.entry(scope, *id).is_some(),
        })
    }

    /// Whether a narrow window shows the page instead of the list.
    pub(crate) fn reads(&self) -> bool {
        self.open && self.selected.is_some()
    }

    /// Opens the page of one job and shows its row.
    pub(crate) fn reveal(&mut self, job: u64) {
        self.show_all();
        self.select(Target::Here(job));
        self.reveal = true;
    }

    /// Goes back to the form that someone did not finish.
    pub(crate) fn reveal_edit(&mut self) {
        if let Some(editor) = &self.editor {
            let target = editor.target();
            self.select(target);
        }
    }

    pub(crate) fn propose(&mut self, instructions: String, from_geni: bool) {
        if self.changed() || self.group.editing() || self.group.panel.active() {
            self.error = Some(BUSY.into());
            self.reveal_edit();
            return;
        }
        self.show_all();
        self.editor = None;
        self.removing = None;
        self.refreshed = None;
        self.error = None;
        if from_geni {
            let panel = &mut self.group.panel;
            panel.propose_from_geni("", "this computer", instructions);
        } else {
            self.group.panel.propose(None, instructions);
        }
    }

    /// No filter hides what comes next.
    fn show_all(&mut self) {
        self.front.find.close();
        self.enabled = None;
        self.group.filter = None;
        self.folds = Folds::default();
    }

    fn job(&self, id: u64) -> Option<&ScheduledJob> {
        let mut jobs = self.report.iter().flat_map(|report| &report.jobs);
        jobs.find(|job| job.id == id)
    }

    fn changed(&self) -> bool {
        let editor = self.editor.as_ref();
        editor.is_some_and(|editor| editor.changed(self.report.as_ref()))
    }

    pub fn has_unfinished_input(&self) -> bool {
        self.group.editing() || self.changed() || self.waiting()
    }

    /// The host still has to say what became of something.
    pub(crate) fn waiting(&self) -> bool {
        !self.sent.is_empty() || self.wish.is_some() || self.cache.waits()
    }

    fn select(&mut self, target: Target) {
        if self.selected.as_ref() != Some(&target) {
            self.result = None;
            let leaves = self
                .editor
                .as_ref()
                .is_some_and(|editor| editor.target() != target);
            if leaves && !self.changed() {
                self.editor = None;
            }
        }
        self.selected = Some(target);
        self.open = true;
    }

    /// Reads the schedules. The last ones stay until there are new ones.
    pub(crate) fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.answered(client);
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        let last = &mut self.refreshed;
        let Some(reply) = self.reads.renew(ctx, client, last, interval, Query::Jobs) else {
            return;
        };
        self.unread = match reply {
            Ok(Reply::ScheduledJobs(report)) => {
                self.take(report);
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not read scheduled tasks.".into()),
        };
        self.grant(client);
    }

    /// As while the first answer of the host is still on its way.
    #[cfg(test)]
    pub(crate) fn forget(&mut self) {
        self.report = None;
        self.reads.cancel();
        self.refreshed = Some(std::time::Instant::now());
    }

    fn take(&mut self, report: ScheduledJobs) {
        if let Some(Target::Here(id)) = self.selected {
            let known = report.jobs.iter().any(|job| job.id == id)
                || report.past_jobs.contains_key(&id)
                || self
                    .editor
                    .as_ref()
                    .is_some_and(|editor| editor.target() == Target::Here(id));
            if !known {
                self.selected = None;
                self.result = None;
            }
        }
        self.keep_opened(&report);
        self.report = Some(report);
    }

    /// Opens the form that someone began, or a new one.
    fn start(&mut self) {
        let editor = self.editor.as_ref();
        if editor.is_some_and(|editor| editor.job.is_none()) {
            self.select(Target::New);
        } else if self.changed() {
            self.error = Some(BUSY.into());
            self.reveal_edit();
        } else if !self.group.panel.active() && !self.group.editing() {
            self.editor = None;
            self.group.start();
        }
    }

    fn filter_id(&self) -> Option<egui::Id> {
        let query = self.front.find.text().trim();
        let device = &self.group.filter;
        let filtered = self.enabled.is_some() || device.is_some() || !query.is_empty();
        filtered.then(|| egui::Id::new((self.enabled, device, query)))
    }

    fn rows(&self, workers: Workers<'_>) -> Vec<Row<'_>> {
        let query = self.front.find.text().trim().to_lowercase();
        let mut rows = Vec::new();
        for report in self.report.iter().filter(|_| self.group.local()) {
            for job in &report.jobs {
                let recent = completed(job);
                let wanted = job.schedule.meeting.is_none()
                    && self
                        .enabled
                        .is_none_or(|enabled| !recent && job.enabled == enabled);
                if wanted && (query.is_empty() || searched(job, workers).contains(&query)) {
                    let waits = self.waits(job.id).is_some();
                    rows.push(Row::here(report, job, self.unread.is_none(), waits));
                }
            }
            for (&id, title) in &report.past_jobs {
                let last = report.history.get(&id).and_then(|runs| runs.last());
                let Some(last) = last.filter(|_| self.enabled.is_none()) else {
                    continue;
                };
                let state = Standing::of(last.state);
                let detail = date_label(last.at, &report.timezone);
                let words = format!("{title} {} {detail}", state_label(last.state)).to_lowercase();
                if query.is_empty() || words.contains(&query) {
                    rows.push(Row {
                        group: Group::Recent,
                        order: last.at.saturating_neg(),
                        target: Some(Target::Here(id)),
                        symbol: Symbol::History,
                        title,
                        state: Some(state),
                        detail,
                        device: None,
                        can: Can::default(),
                    });
                }
            }
        }
        rows.extend(
            self.group
                .entries(&query, self.enabled)
                .into_iter()
                .map(Row::paired),
        );
        rows.sort_by_key(|row| row.order);
        rows
    }

    fn choose(&mut self, target: Target, choice: Choice) {
        let edits = choice == Choice::Edit;
        if edits && (self.changed() || self.group.editing()) {
            let same = self.editor.as_ref();
            if same.is_none_or(|editor| editor.target() != target) {
                self.error = Some(BUSY.into());
            }
            self.reveal_edit();
            return;
        }
        let id = match target {
            Target::New => return,
            Target::Paired(scope, id) => return self.group.choose(&scope, id, choice),
            Target::Here(id) => id,
        };
        let Some(job) = self.job(id) else {
            return;
        };
        let version = job.version;
        match choice {
            Choice::Run => self.asked = Some(Action::RunScheduledJob { id, version }),
            Choice::Turn(enabled) => {
                self.asked = Some(Action::SetScheduleEnabled {
                    id,
                    version,
                    enabled,
                });
            }
            Choice::Edit => {
                self.editor = Some(form::Editor::change(job));
                self.select(Target::Here(id));
            }
            Choice::Remove => self.removing = Some(removal::Question::new(job)),
        }
    }

    /// Shows the questions of this tab and sends what someone asked for.
    /// Returns what went wrong.
    pub(crate) fn settle(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        workers: Workers<'_>,
    ) -> Option<String> {
        self.learn(client, workers);
        self.steps(ctx, workers);
        self.fill(ctx, workers);
        self.group.confirm(ctx);
        self.group.submit(client);
        if let (Some(question), Some(report)) = (self.removing, &self.report) {
            match question.show(ctx, report, self.unread.is_none()) {
                removal::Asked::Open => {}
                removal::Asked::Kept => self.removing = None,
                removal::Asked::Changed => {
                    self.removing = None;
                    self.error = Some(removal::CHANGED.into());
                }
                removal::Asked::Remove(action) => {
                    self.removing = None;
                    match self.rests(&Target::Here(question.job())) {
                        true => self.error = Some(WAIT.into()),
                        false => self.send_removal(client, question.job(), *action, false),
                    }
                    ctx.request_repaint();
                }
            }
        }
        self.answered(client);
        if let Some(action) = self.asked.take() {
            self.send_next(client, action);
            ctx.request_repaint();
        }
        self.error.take().or_else(|| self.group.take_error())
    }

    /// The way to a new schedule: where it runs, then its form.
    fn steps(&mut self, ctx: &egui::Context, workers: Workers<'_>) {
        let Some(report) = &self.report else {
            return;
        };
        let computer = self.group.computer.clone();
        let local = schedule::paired::Local {
            name: &computer,
            agents: workers.names(),
            alone: !self.group.has_hosts() || self.group.filter.is_some(),
            ready: self.unread.is_none() && !workers.profiles.is_empty(),
            timezone: &report.timezone,
        };
        if let Some(prompt) = self.group.steps(ctx, local) {
            let editor = form::Editor::new(report, workers, prompt, &computer);
            self.editor = Some(editor);
            self.select(Target::New);
            ctx.request_repaint();
        }
    }

    /// The form for a schedule of this computer. It stays over the page until
    /// someone saves or drops it.
    fn fill(&mut self, ctx: &egui::Context, workers: Workers<'_>) {
        let changed = self.changed();
        let Some(editor) = &mut self.editor else {
            return;
        };
        let target = editor.target();
        let mut sent = self.sent.iter();
        let adopts = editor.job.is_some_and(|(id, _)| {
            let mut reports = self.report.iter();
            reports.any(|report| report.phone_jobs.contains(&id))
        });
        let stands = form::Stands {
            saves: sent.any(|sent| matches!(sent.ends, Ends::Form) && sent.target == target),
            adopts,
            changed,
        };
        match editor.show(ctx, workers, stands) {
            Some(form::Edited::Save) => self.asked = Some(editor.save()),
            Some(form::Edited::Cancel) => {
                if editor.job.is_none() {
                    self.selected = None;
                    self.open = false;
                }
                self.editor = None;
            }
            None => {}
        }
    }

    /// The schedule that the form saved, once.
    pub(crate) fn take_saved(&mut self) -> Option<PlanKey> {
        self.saved.take().map(PlanKey::Here)
    }

    /// The schedule that the host removed, once.
    pub(crate) fn take_removed(&mut self) -> Option<PlanKey> {
        self.gone.take().map(PlanKey::Here)
    }

    /// What became of the words from there, once.
    pub(crate) fn take_made(&mut self, asker: Asker) -> Option<Made> {
        let place = self.made.iter().position(|made| made.asker == asker)?;
        Some(self.made.remove(place))
    }

    fn tell(&mut self, asker: Asker, words: String, result: Result<Option<PlanKey>, String>) {
        self.made.push(Made {
            asker,
            words,
            result,
        });
    }

    /// Sends a change of a schedule here. The host can need long to start a
    /// run, so the page goes on, and only this schedule rests.
    fn send(&mut self, client: &mut Client, action: Action) {
        let (target, ends, says) = match &action {
            Action::RunScheduledJob { id, .. } => {
                (Target::Here(*id), Ends::Change, "Starting the run…")
            }
            Action::SaveScheduledJob { id, .. } => {
                let target = id.map_or(Target::New, Target::Here);
                (target, Ends::Form, "Saving the schedule…")
            }
            Action::SetScheduleEnabled { id, .. } => {
                (Target::Here(*id), Ends::Change, "Saving the change…")
            }
            // Nothing else is asked for here.
            _ => return,
        };
        self.start_course(client, target, ends, says, |host| host.call(action));
    }

    /// Ends a schedule. `forgets` takes its history with it.
    fn send_removal(&mut self, client: &mut Client, id: u64, action: Action, forgets: bool) {
        let (target, says) = (Target::Here(id), "Removing the schedule…");
        self.start_course(client, target, Ends::Removal, says, move |host| {
            let reply = host.call(action)?;
            if forgets && matches!(reply, Reply::Ok) {
                // The schedule is gone, whatever becomes of its history.
                let _ = host.call(Action::ForgetSchedule { id });
            }
            Ok(reply)
        });
    }

    fn start_course(
        &mut self,
        client: &mut Client,
        target: Target,
        ends: Ends,
        says: &'static str,
        steps: impl FnOnce(&mut Client) -> io::Result<Reply> + Send + 'static,
    ) {
        self.sent.push(Sent {
            course: Course::start(client, steps),
            target,
            ends,
            says,
        });
        self.answered(client);
    }

    /// Whether the last change of this schedule is still out.
    fn rests(&self, target: &Target) -> bool {
        self.sent.iter().any(|sent| sent.target == *target)
    }

    /// Sends a change unless the last one of its schedule is still out. It
    /// never waits to go out later, when nobody expects it any more.
    fn send_next(&mut self, client: &mut Client, action: Action) {
        let target = match &action {
            Action::SaveScheduledJob { id: None, .. } => Target::New,
            Action::RunScheduledJob { id, .. }
            | Action::SaveScheduledJob { id: Some(id), .. }
            | Action::SetScheduleEnabled { id, .. } => Target::Here(*id),
            _ => return,
        };
        match self.rests(&target) {
            true => self.error = Some(WAIT.into()),
            false => self.send(client, action),
        }
    }

    /// Sends a change and says at once when a quick host refuses it.
    fn try_send(
        &mut self,
        client: &mut Client,
        send: impl FnOnce(&mut Self, &mut Client),
    ) -> Result<(), String> {
        // The page has not shown this one yet.
        let before = self.error.take();
        send(self, client);
        let error = std::mem::replace(&mut self.error, before);
        error.map_or(Ok(()), Err)
    }

    /// What the host still does for this schedule.
    fn waits(&self, id: u64) -> Option<&'static str> {
        let mut sent = self.sent.iter();
        let sent = sent.find(|sent| sent.target == Target::Here(id));
        sent.map(|sent| sent.says)
    }

    fn answered(&mut self, client: &Client) {
        let mut place = 0;
        while let Some(sent) = self.sent.get(place) {
            match sent.course.take(client) {
                Some(end) => {
                    let sent = self.sent.remove(place);
                    self.ended(sent, end);
                }
                None => place += 1,
            }
        }
        self.runs_answered(client);
    }

    fn ended(&mut self, sent: Sent, end: io::Result<io::Result<Reply>>) {
        self.refreshed = None;
        let problem = match end {
            Ok(Ok(Reply::ScheduledJob(job))) => {
                let id = job.id;
                match sent.ends {
                    Ends::Form => {
                        // Someone can have another form or page open by now.
                        let form = self.editor.as_ref().map(form::Editor::target);
                        if form.as_ref() == Some(&sent.target) {
                            self.editor = None;
                            self.saved = Some(id);
                        }
                        if self.selected.as_ref() == Some(&sent.target) {
                            self.selected = Some(Target::Here(id));
                        }
                    }
                    Ends::Words(asker, words) => {
                        self.tell(asker, words, Ok(Some(PlanKey::Here(id))));
                    }
                    Ends::Change | Ends::Removal => {}
                }
                self.take_job(job);
                return;
            }
            Ok(Ok(Reply::JobRun(_) | Reply::Ok)) => {
                if let (Ends::Removal, Target::Here(id)) = (&sent.ends, &sent.target) {
                    self.removed(*id);
                    self.gone = Some(*id);
                }
                return;
            }
            Ok(Ok(Reply::Error(error))) => error,
            Ok(Ok(_)) => FAILED.into(),
            Ok(Err(_)) => UNCONFIRMED.into(),
            Err(_) => UNSENT.into(),
        };
        match sent.ends {
            Ends::Words(asker, words) => self.tell(asker, words, Err(problem)),
            _ => self.error = Some(problem),
        }
    }

    /// Shows a schedule as the host has it now.
    fn take_job(&mut self, job: ScheduledJob) {
        if let Some(report) = &mut self.report {
            let place = report.jobs.iter().position(|row| row.id == job.id);
            match place {
                Some(place) => report.jobs[place] = job,
                None => report.jobs.push(job),
            }
        }
    }

    /// Nothing of a removed job stays on the screen until the next report.
    fn removed(&mut self, id: u64) {
        if let Some(report) = &mut self.report {
            report.jobs.retain(|job| job.id != id);
        }
        let gone = Target::Here(id);
        if self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.target() == gone)
        {
            self.editor = None;
        }
        if self.selected.as_ref() == Some(&gone) {
            self.selected = None;
            self.open = false;
            self.result = None;
        }
    }
}

impl<'a> Row<'a> {
    fn here(report: &ScheduledJobs, job: &'a ScheduledJob, online: bool, waits: bool) -> Self {
        let recent = completed(job);
        let latest = job.latest.as_ref();
        let state = match waits {
            true => Some(Standing::Saving),
            false => standing(job),
        };
        let ran = latest.map_or(0, |run| run.at);
        let schedule = &job.schedule;
        let detail = if recent {
            date_label(ran, &report.timezone)
        } else if state == Some(Standing::Paused) {
            "Paused".into()
        } else {
            routine(schedule.repeat, &schedule.time)
        };
        Self {
            group: match job.schedule.service {
                Some(_) => Group::Agents,
                None if recent => Group::Recent,
                None => Group::Schedules,
            },
            order: if job.schedule.service.is_some() {
                i64::try_from(job.id).unwrap_or(i64::MAX)
            } else if recent {
                ran.saturating_neg()
            } else {
                job.next_at.unwrap_or(i64::MAX)
            },
            target: Some(Target::Here(job.id)),
            symbol: symbol(job),
            title: &job.schedule.title,
            state,
            detail,
            device: None,
            can: Can::of(report, job, online && !waits),
        }
    }

    fn paired(shown: paired::Shown<'a>) -> Self {
        let entry = &shown.entry;
        let last = entry.job.details.as_ref();
        let last = last.and_then(|details| details.history.first());
        let id = shown.id();
        let group = if entry.recent {
            Group::Recent
        } else if entry.job.details.is_none() {
            // It shares no more of an agent than how that one stands.
            Group::Agents
        } else {
            Group::Schedules
        };
        Self {
            group,
            order: match group {
                Group::Schedules => entry.job.next.unwrap_or(i64::MAX),
                Group::Agents => i64::MAX,
                Group::Recent => last.map_or(0, |run| run.at.saturating_neg()),
            },
            target: id.map(|id| Target::Paired(entry.device.to_owned(), id)),
            symbol: shown.symbol(),
            title: &entry.job.title,
            state: shown.standing(),
            detail: shown.detail(),
            device: Some(entry.name),
            can: shown.can,
        }
    }
}

fn completed(job: &ScheduledJob) -> bool {
    job.next_at.is_none() && job.latest.as_ref().is_some_and(|run| !run.state.active())
}

fn standing(job: &ScheduledJob) -> Option<Standing> {
    let latest = job.latest.as_ref().map(|run| run.state);
    let goes = job.enabled || job.enable_on_success;
    Standing::schedule(goes, completed(job), latest)
}

fn symbol(job: &ScheduledJob) -> Symbol {
    match job.schedule.service {
        Some(Service::Email) => Symbol::Mail,
        Some(Service::Slack) => Symbol::Slack,
        Some(Service::Jira) => Symbol::Jira,
        Some(Service::Github) => Symbol::Branch,
        Some(Service::Calendar) => Symbol::Calendar2,
        None if completed(job) => Symbol::History,
        None => Symbol::Clock,
    }
}

/// Everything that a search looks through, in lower case.
fn searched(job: &ScheduledJob, workers: Workers<'_>) -> String {
    let schedule = &job.schedule;
    format!(
        "{} {} {} {} {} this computer",
        schedule.title,
        schedule.instructions,
        routine(schedule.repeat, &schedule.time),
        workers.account(&schedule.profile),
        schedule.folder.display()
    )
    .to_lowercase()
}

fn next_run(job: &ScheduledJob, report: &ScheduledJobs) -> String {
    if !job.enabled {
        let words = if job.enable_on_success {
            "Starts after the first check"
        } else {
            "Paused"
        };
        return words.into();
    }
    let Some(at) = job.next_at.and_then(|at| local_stamp(at, &report.timezone)) else {
        return "No next run".into();
    };
    let today = NaiveDate::parse_from_str(&report.today, "%Y-%m-%d").ok();
    let day = day_name(at.date_naive(), today);
    format!("Next run {day} at {}", at.format("%-I:%M %p"))
}

fn day_name(day: NaiveDate, today: Option<NaiveDate>) -> String {
    match today {
        Some(today) if day == today => "today".into(),
        Some(today) if today.succ_opt() == Some(day) => "tomorrow".into(),
        _ => day.format("%b %-d").to_string(),
    }
}

#[cfg(test)]
mod tests;
