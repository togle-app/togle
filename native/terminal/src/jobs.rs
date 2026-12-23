//! Schedules and background agents, on this computer and on paired ones.
mod form;
pub(crate) mod menu;
mod page;
mod paired;
pub(crate) mod removal;
mod report;
pub(crate) use report::RunSession;

use crate::tasks::{Tag, TaskTab};
use chrono::{DateTime, NaiveDate};
use chrono_tz::Tz;
use eframe::egui;
use menu::{Can, Choice};
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::theme::palette;
use togle_native_terminal::ui::schedule::{
    self, date_label, local_stamp, repeat_label, state_label,
};
use togle_native_terminal::ui::{
    self as components, Icon, MenuItem, TaskStatus,
    task_list::{
        ListFolds, ListRow, ListSearch, RowAction, Sign, list_button, list_note, list_rows,
    },
};
use togle_session::{Action, AgentProfile, JobState, Repeat, Reply, ScheduledJob, ScheduledJobs};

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

    fn icon(self) -> Icon {
        match self {
            Self::Failed => Icon::Alert,
            Self::Ended(JobState::Finished) => Icon::Check,
            Self::Ended(_) => Icon::History,
            Self::Runs(_) | Self::Paused | Self::Saving => Icon::Clock,
        }
    }

    fn shown(self, ui: &egui::Ui) -> (&'static str, egui::Color32) {
        let colors = palette(ui.visuals());
        match self {
            Self::Runs(state) => (state_label(state), TaskStatus::Working.color(ui)),
            Self::Failed => (state_label(JobState::Failed), colors.danger),
            Self::Paused => ("Paused", colors.muted),
            Self::Saving => ("Saving…", colors.muted),
            Self::Ended(state) => (state_label(state), colors.muted),
        }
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
            Self::Schedules => "Schedules",
            Self::Agents => "Background agents",
            Self::Recent => "Recent runs",
        }
    }

    fn holds(self) -> &'static str {
        match self {
            Self::Schedules => "schedules",
            Self::Agents => "agents",
            Self::Recent => "runs",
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
    sign: Sign,
    title: &'a str,
    state: Option<Standing>,
    detail: String,
    /// The paired device that has it.
    device: Option<&'a str>,
    can: Can,
}

#[derive(Default)]
pub struct JobPanel {
    report: Option<ScheduledJobs>,
    refreshed: Option<Instant>,
    /// Why the last read failed.
    unread: Option<String>,
    search: ListSearch,
    enabled: Option<bool>,
    folds: ListFolds,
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
    group: paired::Group,
    error: Option<String>,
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

    pub(crate) fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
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
        self.search.close();
        self.enabled = None;
        self.group.filter = None;
        self.folds = ListFolds::default();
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
        self.group.editing() || self.changed()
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
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_some_and(|last| last.elapsed() < interval) {
            return;
        }
        self.refreshed = Some(Instant::now());
        self.unread = match client.call(Action::ScheduledJobs) {
            Ok(Reply::ScheduledJobs(report)) => {
                self.take(report);
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not read scheduled tasks.".into()),
        };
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
        self.report = Some(report);
    }

    /// Returns the tab that someone wants.
    pub(crate) fn list(&mut self, ui: &mut egui::Ui, workers: Workers<'_>) -> Option<TaskTab> {
        let status = self.enabled.map(|enabled| {
            let name = if enabled { "Active" } else { "Paused" };
            (name.to_owned(), "status")
        });
        let tags: Vec<Tag> = self.group.filter_tag().into_iter().chain(status).collect();
        let ready = self.unread.is_none() && self.group.can_start(!workers.profiles.is_empty());
        let header = TaskTab::Scheduled.header("schedules", &tags);
        let head = header.show(ui, &mut self.search, |ui| {
            list_button(ui, "Schedule a task", ready).clicked()
        });
        components::menu(&head.filter, |ui| {
            for (enabled, label) in [
                (None, "All statuses"),
                (Some(true), "Active"),
                (Some(false), "Paused"),
            ] {
                let item = MenuItem::new(label).checked(self.enabled == enabled);
                if item.show(ui, true) {
                    self.enabled = enabled;
                }
            }
            self.group.filter_menu(ui);
        });
        match head.cleared.map(|index| tags[index].1) {
            Some("device") => self.group.filter = None,
            Some(_) => self.enabled = None,
            None => {}
        }
        if head.entry == Some(true) {
            self.start();
        }
        list_rows(ui, "scheduled", |ui| self.entries(ui, workers));
        head.tab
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
        let query = self.search.text().trim();
        let device = &self.group.filter;
        let filtered = self.enabled.is_some() || device.is_some() || !query.is_empty();
        filtered.then(|| egui::Id::new((self.enabled, device, query)))
    }

    fn rows(&self, workers: Workers<'_>) -> Vec<Row<'_>> {
        let query = self.search.text().trim().to_lowercase();
        let mut rows = Vec::new();
        for report in self.report.iter().filter(|_| self.group.local()) {
            for job in &report.jobs {
                let recent = completed(job);
                let wanted = job.schedule.meeting.is_none()
                    && self
                        .enabled
                        .is_none_or(|enabled| !recent && job.enabled == enabled);
                if wanted && (query.is_empty() || searched(job, workers).contains(&query)) {
                    rows.push(Row::here(report, job, self.unread.is_none()));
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
                        sign: Icon::History.into(),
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

    fn entries(&mut self, ui: &mut egui::Ui, workers: Workers<'_>) {
        let filter = self.filter_id();
        let mut folds = std::mem::take(&mut self.folds);
        let mut reveal = std::mem::take(&mut self.reveal);
        let rows = self.rows(workers);
        // As on All, every row says where it is once there are two places.
        let devices = self.group.filter.is_none() && rows.iter().any(|row| row.device.is_some());
        let (mut opened, mut wanted) = (None, None);
        for group in Group::ALL {
            let count = rows.iter().filter(|row| row.group == group).count();
            if count == 0 || !folds.group(ui, group.name(), (count, group.holds()), filter) {
                continue;
            }
            for row in rows.iter().filter(|row| row.group == group) {
                let selected = row.target.is_some() && row.target == self.selected;
                let shown = row.show(ui, selected, devices);
                if selected && std::mem::take(&mut reveal) {
                    shown.row.scroll_to_me(Some(egui::Align::Center));
                }
                let menu = shown.button.as_ref();
                let choice =
                    menu.and_then(|button| components::menu(button, |ui| row.can.menu(ui)));
                if let Some(choice) = choice.flatten() {
                    wanted = row.target.clone().map(|target| (target, choice));
                } else if shown.row.clicked() {
                    opened = row.target.clone();
                }
            }
            ui.add_space(8.);
        }
        for name in self.group.unavailable() {
            list_note(ui, &format!("{name} · Schedules unavailable"));
        }
        if rows.is_empty() && self.report.is_some() {
            list_note(
                ui,
                if filter.is_some() {
                    "No matching schedules."
                } else if workers.profiles.is_empty() && !self.group.has_hosts() {
                    "Add an agent profile to schedule a task."
                } else {
                    "No schedules yet. Ask Geni to schedule a task."
                },
            );
        }
        drop(rows);
        self.folds = folds;
        if let Some(target) = opened {
            self.select(target);
        }
        if let Some((target, choice)) = wanted {
            self.choose(target, choice);
        }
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
        self.steps(ctx, workers);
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
                    self.error = self.remove(client, question.job(), *action);
                    ctx.request_repaint();
                }
            }
        }
        if let Some(action) = self.asked.take() {
            self.error = self.send(client, action);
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

    fn send(&mut self, client: &mut Client, action: Action) -> Option<String> {
        self.refreshed = None;
        let save = matches!(action, Action::SaveScheduledJob { .. });
        match client.call(action) {
            Ok(Reply::ScheduledJob(job)) => {
                if save {
                    self.editor = None;
                    self.selected = Some(Target::Here(job.id));
                }
                if let Some(report) = &mut self.report {
                    let place = report.jobs.iter().position(|row| row.id == job.id);
                    match place {
                        Some(place) => report.jobs[place] = job,
                        None => report.jobs.push(job),
                    }
                }
                None
            }
            Ok(Reply::JobRun(_) | Reply::Ok) => None,
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not update the scheduled task.".into()),
        }
    }

    fn remove(&mut self, client: &mut Client, id: u64, action: Action) -> Option<String> {
        self.refreshed = None;
        match client.call(action) {
            Ok(Reply::Ok) => {
                self.removed(id);
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not confirm the removal. Check the list before you try again.".into()),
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
    fn here(report: &ScheduledJobs, job: &'a ScheduledJob, online: bool) -> Self {
        let recent = completed(job);
        let latest = job.latest.as_ref();
        let state = standing(job);
        let ran = latest.map_or(0, |run| run.at);
        let detail = if recent {
            date_label(ran, &report.timezone)
        } else if matches!(state, Some(Standing::Runs(_) | Standing::Paused)) {
            timing(job)
        } else {
            format!("{} · {}", timing(job), next_run(job, report, true))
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
            sign: sign(job),
            title: &job.schedule.title,
            state,
            detail,
            device: None,
            can: Can::of(report, job, online),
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
            sign: shown.sign(),
            title: &entry.job.title,
            state: shown.standing(),
            detail: shown.detail(),
            device: Some(entry.name),
            can: shown.can,
        }
    }

    fn show(
        &self,
        ui: &mut egui::Ui,
        selected: bool,
        devices: bool,
    ) -> components::task_list::ShownRow {
        let detail = match (devices, self.device) {
            (false, _) => self.detail.clone(),
            (true, Some(name)) if self.detail.is_empty() => name.to_owned(),
            (true, Some(name)) => format!("{name}  ·  {}", self.detail),
            (true, None) => format!("{}  ·  This computer", self.detail),
        };
        let row = ListRow {
            sign: self.sign,
            title: self.title,
            state: self.state.map(|state| state.shown(ui)),
            detail: &detail,
            selected,
            action: match &self.target {
                None => RowAction::Text,
                Some(_) if self.can.any() => RowAction::Options,
                Some(_) => RowAction::Open,
            },
        };
        let id = match &self.target {
            Some(target) => egui::Id::new(format!("{target:?}")),
            None => egui::Id::new((self.device, self.title)),
        };
        ui.push_id(id, |ui| row.show(ui)).inner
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

fn sign(job: &ScheduledJob) -> Sign {
    match job.schedule.service {
        Some(service) => Sign::Service(service),
        None if completed(job) => Icon::History.into(),
        None if job.enabled => Icon::Clock.into(),
        None => Icon::Pause.into(),
    }
}

/// Everything that a search looks through, in lower case.
fn searched(job: &ScheduledJob, workers: Workers<'_>) -> String {
    let schedule = &job.schedule;
    format!(
        "{} {} {} {} {} this computer",
        schedule.title,
        schedule.instructions,
        timing(job),
        workers.account(&schedule.profile),
        schedule.folder.display()
    )
    .to_lowercase()
}

fn timing(job: &ScheduledJob) -> String {
    let schedule = &job.schedule;
    if schedule.repeat == Repeat::Every30Minutes {
        // The minute that it began at says little.
        return repeat_label(schedule.repeat).to_owned();
    }
    schedule::timing(schedule.repeat, &schedule.time)
}

fn next_run(job: &ScheduledJob, report: &ScheduledJobs, compact: bool) -> String {
    if !job.enabled {
        let words = match (job.enable_on_success, compact) {
            (false, _) => "Paused",
            (true, true) => "after the first check",
            (true, false) => "Starts after the first check",
        };
        return words.into();
    }
    let Some(at) = job.next_at.and_then(|at| local_stamp(at, &report.timezone)) else {
        return "No next run".into();
    };
    let today = NaiveDate::parse_from_str(&report.today, "%Y-%m-%d").ok();
    if compact {
        return soon(at, job.schedule.repeat, today);
    }
    let day = day_name(at.date_naive(), today);
    format!("Next run {day} at {}", at.format("%-I:%M %p"))
}

/// The next run in a word or two, after how often it runs.
fn soon(at: DateTime<Tz>, repeat: Repeat, today: Option<NaiveDate>) -> String {
    let day = day_name(at.date_naive(), today);
    if repeat == Repeat::Every30Minutes && day == "today" {
        // The day would be the same all day long.
        return at.format("%-I:%M %p").to_string();
    }
    day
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
