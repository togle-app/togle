//! A phone uses one authenticated reader at a time. Keep independent short-lived
//! reports per computer and never route a write through a newly selected host.
use super::{Operation, ProjectInboxItem, ProjectTasks, checks::Listed};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use togle_native_terminal::pages::jobs::older::Older;
use togle_session::{PairedProjectTask, ProjectTaskChange, schedules};

pub(super) enum Edit {
    /// A to-do that the phone puts on a computer.
    Add(Box<togle_session::ProjectTaskAdd>),
    Task(ProjectTaskChange),
    Schedule(schedules::Change),
    Create(Box<schedules::Create>),
    Manage(schedules::Manage),
    Start {
        target: togle_session::task_launch::Start,
        text: String,
    },
}
impl From<ProjectTaskChange> for Edit {
    fn from(change: ProjectTaskChange) -> Self {
        Self::Task(change)
    }
}

impl Edit {
    fn current(&self, report: &ProjectTasks) -> bool {
        match self {
            Self::Add(add) => report
                .task_add
                .as_ref()
                .is_some_and(|offer| offer.grant == add.grant),
            Self::Task(change) => report
                .tasks
                .iter()
                .find(|task| task.id == change.id)
                .is_some_and(|task| task.revision.as_ref() == Some(&change.revision)),
            Self::Start { target, text } => {
                report
                    .task_start
                    .as_ref()
                    .is_some_and(|offer| target.current(offer))
                    && togle_session::task_launch::valid_prompt(text)
            }
            Self::Manage(request) => report
                .schedule_setup
                .as_ref()
                .is_some_and(|setup| request.check(setup).is_ok()),
            Self::Create(create) => report
                .schedule_setup
                .as_ref()
                .is_some_and(|offer| create.check(offer).is_ok()),
            Self::Schedule(change) => change.current(&report.scheduled),
        }
    }
    fn stale(&self) -> &'static str {
        match self {
            Self::Add(_) => "Check the computer and access, then add the task again.",
            Self::Task(_) => "The task changed. Check the latest version before saving.",
            Self::Start { .. } => "Check the computer, agent and access before starting this task.",
            Self::Create(_) => {
                "Check the computer, agent and allowance before scheduling this task."
            }
            Self::Manage(_) | Self::Schedule(_) => {
                "The schedule changed. Check its current settings before trying again."
            }
        }
    }
}

/// What a change says that nobody confirmed, and one that never went out.
pub(super) const UNCONFIRMED: &str =
    "Togle did not confirm the change. Check the list before you try again.";
const UNSENT: &str = "The change was not sent. Check the connection and try again.";

pub(super) const REFRESH: Duration = Duration::from_secs(8);
const LIFETIME: Duration = Duration::from_secs(24);
const NEXT_DEVICE: Duration = Duration::from_millis(350);

#[derive(Default)]
struct Source {
    name: String,
    server: bool,
    checked: Option<Instant>,
    /// Someone looks at it now, or changed something there.
    due: bool,
    /// What it said last. It stays to look at while the next one comes.
    report: Option<ProjectTasks>,
    offline: bool,
    suggestions: Vec<ProjectInboxItem>,
    suggestions_due: bool,
    suggestions_failed: bool,
}

pub(super) struct Report<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub tasks: &'a ProjectTasks,
    pub server: bool,
    /// Its computer did not answer the last time.
    pub offline: bool,
    pub suggestions: &'a [ProjectInboxItem],
    pub suggestions_due: bool,
    pub suggestions_failed: bool,
}

/// An agent that a Geni session leads, or that session itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Led {
    pub device: String,
    pub agent: String,
    pub lead: u64,
    /// It is the Geni session.
    pub own: bool,
}

#[derive(Default)]
pub(super) struct Feeds {
    sources: BTreeMap<String, Source>,
    /// The computer that has not answered yet, and whether it gets a change.
    pub(super) pending: Option<(String, bool)>,
    last: Option<Instant>,
    queued: Option<(String, Edit)>,
    pub error: Option<String>,
    suggestions: bool,
    pending_suggestions: bool,
    led: Vec<Led>,
    /// The computer that answers Geni. "This computer" means it here.
    geni: Option<String>,
    /// The checks of background agents, from the Inbox and the calendars.
    pub checks: Listed,
    /// The schedules of which someone looks at earlier runs.
    older: BTreeMap<(String, u64), Older>,
    /// The next part of these runs is due.
    runs: Option<(String, u64)>,
    /// The schedule whose runs a computer reads now.
    reads: Option<(String, u64)>,
}

fn details(report: Option<&ProjectTasks>, job: u64) -> Option<&schedules::Details> {
    let mut rows = report?
        .scheduled
        .iter()
        .filter_map(|row| row.details.as_ref());
    rows.find(|details| details.target.id == job)
}

impl Feeds {
    pub fn set_led(&mut self, led: Vec<Led>) {
        self.led = led;
    }

    pub fn set_geni(&mut self, device: Option<&str>) {
        if self.geni.as_deref() != device {
            self.geni = device.map(str::to_owned);
        }
    }

    pub fn geni(&self) -> Option<&str> {
        self.geni.as_deref()
    }

    /// The Geni sessions that have this agent. A Geni session has only itself.
    pub fn leads_of(&self, device: &str, agent: &str) -> Vec<u64> {
        let led = self.led.iter();
        let led = led.filter(|one| one.device == device && one.agent == agent);
        if let Some(own) = led.clone().find(|one| one.own) {
            return vec![own.lead];
        }
        led.map(|one| one.lead).collect()
    }

    #[cfg(test)]
    pub fn fixture(report: ProjectTasks) -> Self {
        let mut feeds = Self::default();
        feeds.add_fixture("Desktop", false, report);
        feeds
    }

    /// Adds a computer that just answered. Its ID is its name in small letters.
    #[cfg(test)]
    pub fn add_fixture(&mut self, name: &str, server: bool, report: ProjectTasks) {
        let source = Source {
            name: name.into(),
            server,
            report: Some(report),
            checked: Some(Instant::now()),
            ..Source::default()
        };
        self.sources.insert(name.to_lowercase(), source);
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The app was away. What every computer said last stays to look at, and
    /// nobody changes anything there before it answers once more. A change
    /// that waited or was on its way says so.
    pub fn ask_again(&mut self) {
        if self.pending.take().is_some_and(|(_, write)| write) {
            self.error = Some(UNCONFIRMED.into());
        }
        if self.queued.take().is_some() {
            self.error = Some(UNSENT.into());
        }
        self.pending_suggestions = false;
        self.last = None;
        for source in self.sources.values_mut() {
            source.checked = None;
            source.suggestions.clear();
            source.suggestions_due = self.suggestions;
        }
    }

    pub fn reading_host(&self) -> Option<&str> {
        match &self.pending {
            Some((id, false)) => Some(id),
            _ => None,
        }
    }

    pub fn saving(&self) -> bool {
        self.queued.is_some() || matches!(self.pending, Some((_, true)))
    }

    /// Every computer answered since someone last asked to read them again.
    pub fn settled(&self) -> bool {
        !self.sources.is_empty() && self.sources.values().all(|source| !source.due)
    }

    pub fn roles(&mut self, server: impl Fn(&str) -> bool) {
        for (device, source) in &mut self.sources {
            source.server = server(device);
        }
    }

    pub fn locating_hosts(&self) -> bool {
        self.sources.values().any(|source| source.checked.is_none())
    }

    /// This computer has neither answered nor failed so far.
    pub fn unread(&self, device: &str) -> bool {
        let source = self.sources.get(device);
        source.is_none_or(|source| source.checked.is_none() && source.report.is_none())
    }

    /// What someone can change now.
    pub fn reports(&self) -> Vec<Report<'_>> {
        let now = Instant::now();
        let sources = self.sources.iter();
        sources
            .filter(|(_, source)| source.fresh(now).is_some())
            .filter_map(|(device, source)| source.last(device))
            .collect()
    }

    /// What each computer said last, also while it does not answer.
    pub fn known(&self) -> impl Iterator<Item = Report<'_>> {
        let sources = self.sources.iter();
        sources.filter_map(|(device, source)| source.last(device))
    }

    /// Every paired computer with what it said last.
    pub fn members(&self) -> impl Iterator<Item = Member<'_>> {
        self.sources.iter().map(|(device, source)| Member {
            device,
            name: &source.name,
            server: source.server,
            offline: source.offline,
            report: source.report.as_ref(),
        })
    }

    pub fn offline(&self) -> impl Iterator<Item = &str> {
        self.sources
            .values()
            .filter(|s| s.offline)
            .map(|s| s.name.as_str())
    }

    /// The runs of a schedule, once someone asked for earlier ones.
    pub fn older(&self, device: &str, job: u64) -> Option<&Older> {
        self.older.get(&(device.to_owned(), job))
    }

    /// Whether the next part of these runs is due or on its way.
    pub fn reading_runs(&self, device: &str, job: u64) -> bool {
        let these = |one: &(String, u64)| one.0 == device && one.1 == job;
        self.runs.as_ref().is_some_and(these)
            || self.reading_host() == Some(device) && self.reads.as_ref().is_some_and(these)
    }

    /// Reads the next part of the runs of a schedule.
    pub fn ask_runs(&mut self, device: &str, job: u64) {
        let report = self.sources.get(device).and_then(|s| s.report.as_ref());
        if let Some(details) = details(report, job) {
            let key = (device.to_owned(), job);
            let older = self.older.entry(key.clone());
            let older = older.or_insert_with(|| Older::new(details));
            if older.more(details) {
                self.runs = Some(key);
            }
        }
    }

    pub fn received_runs(&mut self, device: &str, job: u64, runs: Option<schedules::Runs>) {
        if self.reading_host() != Some(device) {
            return;
        }
        self.pending = None;
        let Some(runs) = runs else {
            self.older.remove(&(device.to_owned(), job));
            self.error = Some("This device can no longer read the runs of this schedule.".into());
            return;
        };
        if let Some(older) = self.older.get_mut(&(device.to_owned(), job)) {
            older.receive(&runs);
        }
    }

    pub fn queue(&mut self, device: String, change: impl Into<Edit>) {
        if !self.saving() {
            self.queued = Some((device, change.into()));
            self.error = None;
        }
    }

    /// A computer answered a change of a goal with its goals as they are now.
    pub fn planned(&mut self, device: &str, plans: togle_session::plans::Plans) {
        if let Some(source) = self.sources.get_mut(device)
            && let Some(report) = &mut source.report
        {
            report.plans = Some(plans);
            source.due = true;
        }
    }

    pub fn include_suggestions(&mut self, enabled: bool) {
        if self.suggestions != enabled {
            self.suggestions = enabled;
            // A response from a previous visit is never used for a newly opened tab.
            self.pending_suggestions = false;
            for source in self.sources.values_mut() {
                source.suggestions.clear();
                source.suggestions_failed = false;
                source.suggestions_due = enabled;
            }
        }
    }

    pub fn checked(&self, device: &str) -> bool {
        self.sources
            .get(device)
            .is_some_and(|source| source.checked.is_some())
    }

    /// Reads every computer again as soon as nothing else runs.
    pub fn refresh(&mut self) {
        for source in self.sources.values_mut() {
            source.due = true;
        }
        self.last = None;
    }

    pub fn refresh_host(&mut self, device: &str) {
        if let Some(source) = self.sources.get_mut(device) {
            source.due = true;
        }
    }

    #[cfg(test)]
    fn next(
        &mut self,
        devices: &[(String, String)],
        active: Option<&str>,
        now: Instant,
    ) -> Option<Operation> {
        self.next_for_review(devices, active, now, REFRESH, |_, _, _, _| false)
    }

    pub fn next_for_review(
        &mut self,
        devices: &[(String, String)],
        active: Option<&str>,
        now: Instant,
        every: Duration,
        reviewing: impl Fn(&str, &str, bool, &str) -> bool,
    ) -> Option<Operation> {
        if self.pending.is_some() {
            return None;
        }
        self.sources
            .retain(|device, _| devices.iter().any(|(id, _)| id == device));
        for (device, name) in devices {
            let source = self.sources.entry(device.clone()).or_default();
            source.name.clone_from(name);
        }
        if let Some((device, change)) = self.queued.take() {
            if self
                .sources
                .get(&device)
                .and_then(|s| s.fresh(now))
                .is_some_and(|report| change.current(report))
            {
                self.pending = Some((device.clone(), true));
                return Some(Operation::TaskChange(device, change));
            }
            self.error = Some(change.stale().into());
        }
        if let Some((device, job)) = self.runs.take()
            && let Some(source) = self.sources.get(&device)
            && let Some(details) = details(source.fresh(now), job)
            && let Some(older) = self.older.get(&(device.clone(), job))
        {
            let query = schedules::RunsQuery {
                target: details.target.clone(),
                before: older.next,
            };
            self.pending = Some((device.clone(), false));
            self.reads = Some((device.clone(), job));
            return Some(Operation::EarlierRuns(device, query));
        }
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < NEXT_DEVICE)
        {
            return None;
        }
        let (device, _, review) = self
            .sources
            .iter()
            .filter_map(|(device, source)| {
                let offer = source
                    .fresh(now)
                    .and_then(|r| r.schedule_setup.as_ref())
                    .filter(|o| reviewing(device, &source.name, source.server, &o.grant));
                let interval = if offer.is_some_and(|o| o.can_refresh || o.reading) {
                    Duration::from_secs(1)
                } else {
                    every
                };
                if !source.due
                    && !source.suggestions_due
                    && source
                        .checked
                        .is_some_and(|at| now.saturating_duration_since(at) < interval)
                {
                    return None;
                }
                Some((
                    device,
                    source,
                    offer.filter(|o| o.can_refresh).map(|o| o.grant.clone()),
                ))
            })
            .min_by_key(|(device, source, _)| {
                let first = Some(device.as_str()) == active;
                (!source.due, source.checked, !first)
            })?;
        self.pending = Some((device.clone(), false));
        self.reads = None;
        self.pending_suggestions = self.suggestions;
        Some(Operation::TaskFeed(
            device.clone(),
            self.suggestions,
            review,
        ))
    }

    pub fn received(
        &mut self,
        device: &str,
        report: Option<ProjectTasks>,
        suggestions: Option<Vec<ProjectInboxItem>>,
        now: Instant,
    ) -> bool {
        if !matches!(&self.pending, Some((expected,false)) if expected == device) {
            return false;
        }
        self.pending = None;
        self.last = Some(now);
        let Some(source) = self.sources.get_mut(device) else {
            return false;
        };
        source.checked = Some(now);
        source.due = false;
        source.offline = false;
        source.report = report;
        let known = source.report.as_ref();
        self.older.retain(|(host, job), older| {
            host != device || details(known, *job).is_some_and(|now| older.follow(now))
        });
        let requested = std::mem::take(&mut self.pending_suggestions)
            && self.suggestions
            && source.report.is_some();
        source.suggestions_failed = requested && suggestions.is_none();
        source.suggestions_due = self.suggestions && !requested && source.report.is_some();
        source.suggestions = if requested {
            suggestions.unwrap_or_default()
        } else {
            Vec::new()
        };
        true
    }

    pub fn inspected_schedule(
        &mut self,
        host: &str,
        job: &schedules::Managed,
        report: ProjectTasks,
    ) -> bool {
        if !self.finish_request(host) {
            return false;
        }
        let Some(source) = self.sources.get_mut(host) else {
            return false;
        };
        let current = report
            .schedule_setup
            .as_ref()
            .is_some_and(|setup| job.current(setup));
        source.report = Some(report);
        source.suggestions.clear();
        source.checked = Some(Instant::now());
        source.offline = false;
        if !current {
            self.error = Some("This schedule changed. Open the latest version.".into());
        }
        current
    }
    fn finish_request(&mut self, device: &str) -> bool {
        if matches!(&self.pending, Some((expected,true)) if expected == device) {
            self.pending = None;
            return true;
        }
        false
    }

    pub fn saved(&mut self, device: &str) -> bool {
        if self.finish_request(device) {
            self.last = None;
            if let Some(source) = self.sources.get_mut(device) {
                // Its next answer shows what changed.
                source.checked = None;
            }
            return true;
        }
        false
    }

    /// The computer was slow, and someone needed the connection for another
    /// one. It has its turn again later.
    pub fn gave_way(&mut self) {
        self.pending.take_if(|(_, write)| !*write);
        self.last = Some(Instant::now());
    }

    /// Failed writes are never submitted again by a refresh.
    pub fn failed(&mut self, message: &str) -> bool {
        let Some((device, write)) = self.pending.take() else {
            return false;
        };
        let now = Instant::now();
        self.last = Some(now);
        if write {
            self.error = Some(message.into());
        }
        if let Some(source) = self.sources.get_mut(&device) {
            source.due = false;
            source.suggestions.clear();
            source.suggestions_due = false;
            source.suggestions_failed = false;
            source.offline = !write;
            source.checked = (!write).then_some(now);
        }
        true
    }

    /// This computer did not answer another request.
    pub fn lost(&mut self, device: &str) {
        if let Some(source) = self.sources.get_mut(device) {
            source.offline = true;
            source.checked = Some(Instant::now());
        }
    }
}

impl Source {
    fn fresh(&self, now: Instant) -> Option<&ProjectTasks> {
        let current = now.saturating_duration_since(self.checked?) < LIFETIME;
        self.report.as_ref().filter(|_| current && !self.offline)
    }

    fn last<'a>(&'a self, device: &'a str) -> Option<Report<'a>> {
        Some(Report {
            device,
            name: &self.name,
            server: self.server,
            offline: self.offline,
            tasks: self.report.as_ref()?,
            suggestions: &self.suggestions,
            suggestions_due: self.suggestions_due,
            suggestions_failed: self.suggestions_failed,
        })
    }
}

/// A paired computer, also one that said nothing so far.
pub(super) struct Member<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub server: bool,
    pub offline: bool,
    pub report: Option<&'a ProjectTasks>,
}

pub(super) struct SharedRow<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub task: &'a PairedProjectTask,
}

impl<'a> Report<'a> {
    pub fn rows(&self) -> impl Iterator<Item = SharedRow<'a>> + 'a {
        let (device, name) = (self.device, self.name);
        self.tasks
            .tasks
            .iter()
            .map(move |task| SharedRow { device, name, task })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{ProjectTaskEdit, ProjectTaskRevision};

    fn tasks(title: &str) -> ProjectTasks {
        ProjectTasks {
            tasks: vec![PairedProjectTask {
                agents: Vec::new(),
                id: 1,
                title: title.into(),
                done: false,
                revision: Some(ProjectTaskRevision {
                    version: 1,
                    links: 1,
                    grant: "a".repeat(32),
                    can_rename: true,
                }),
            }],
            scheduled: vec![],
            task_start: None,
            schedule_setup: None,
            plans: None,
            task_add: None,
        }
    }

    #[test]
    fn schedule_actions_need_the_original_host_and_an_unchanged_fresh_report() {
        use schedules::{Action, Change, Details, RunSummary, ScheduleRef};
        use togle_session::{JobState, Repeat};
        let target = ScheduleRef {
            id: 1,
            version: 12,
            grant: "b".repeat(32),
        };
        let mut data = tasks("Release");
        data.scheduled.push(togle_native_reach::ProjectSchedule {
            title: "Build".into(),
            enabled: true,
            next: Some(1_980_000_000),
            state: None,
            details: Some(Details {
                target: target.clone(),
                repeat: Repeat::Daily,
                time: "10:05".into(),
                timezone: "UTC".into(),
                history: vec![],
                earlier: false,
                reasons: Vec::new(),
            }),
        });
        let devices = vec![
            ("desktop".to_owned(), "Main".to_owned()),
            ("second".to_owned(), "Other".to_owned()),
        ];
        let run = || {
            Edit::Schedule(Change {
                target: target.clone(),
                action: Action::Run,
            })
        };
        let mut feeds = Feeds::fixture(data.clone());
        let now = Instant::now();
        feeds.queue("desktop".into(), run());
        assert!(
            matches!(feeds.next(&devices,Some("second"),now),Some(Operation::TaskChange(id,Edit::Schedule(_))) if id=="desktop")
        );
        assert!(feeds.failed("Could not confirm the change"));
        assert!(!feeds.saving());
        assert!(!matches!(
            feeds.next(&devices, None, now + NEXT_DEVICE),
            Some(Operation::TaskChange(..))
        ));
        for case in 0..7 {
            let mut data = data.clone();
            let details = data.scheduled[0].details.as_mut().unwrap();
            match case {
                0 => details.target.grant = "a".repeat(32),
                1 => details.target.version += 1,
                2 => details.history.push(RunSummary {
                    at: 3,
                    state: JobState::Starting,
                }),
                3 => data.scheduled[0].details = None,
                4 => details.target.id += 1,
                _ => {}
            }
            let mut feeds = Feeds::fixture(data);
            feeds.queue(if case == 5 { "second" } else { "desktop" }.into(), run());
            let now = Instant::now() + if case == 6 { LIFETIME } else { Duration::ZERO };
            assert!(!matches!(
                feeds.next(&devices, None, now),
                Some(Operation::TaskChange(..))
            ));
            assert!(
                !feeds.saving()
                    && feeds
                        .error
                        .as_deref()
                        .is_some_and(|e| e.contains("schedule"))
            );
        }
    }

    #[test]
    fn a_change_that_the_app_gave_up_is_never_taken_for_a_saved_one() {
        let add = || {
            Edit::Add(Box::new(togle_session::ProjectTaskAdd {
                grant: "a".repeat(32),
                key: "b".repeat(32),
                title: "Check the labels".into(),
                notes: String::new(),
                account: Default::default(),
                source: None,
            }))
        };
        let mut feeds = Feeds::fixture(tasks("Release"));
        feeds.queue("desktop".into(), add());
        feeds.ask_again();
        assert!(!feeds.saving());
        assert_eq!(feeds.error.as_deref(), Some(UNSENT));
        // This one went out before the app lost the front.
        feeds.pending = Some(("desktop".into(), true));
        feeds.ask_again();
        assert!(!feeds.saving() && !feeds.saved("desktop"));
        assert_eq!(feeds.error.as_deref(), Some(UNCONFIRMED));
        // Coming back asks again too, and what happened stays readable.
        feeds.ask_again();
        assert_eq!(feeds.error.as_deref(), Some(UNCONFIRMED));
        // Nobody changed anything while this one was read.
        feeds.error = None;
        feeds.pending = Some(("desktop".into(), false));
        feeds.ask_again();
        assert_eq!(feeds.error, None);
    }

    #[test]
    fn earlier_runs_come_in_parts_and_stay_while_new_ones_start() {
        use schedules::{Details, RunSummary, Runs, ScheduleRef};
        use togle_session::{JobState, Repeat};
        let run = |at| RunSummary {
            at,
            state: JobState::Finished,
        };
        let report = |history: std::ops::Range<i64>, earlier| {
            let mut data = tasks("Release");
            data.scheduled.push(togle_native_reach::ProjectSchedule {
                title: "Build".into(),
                enabled: true,
                next: Some(1_980_000_000),
                state: None,
                details: Some(Details {
                    target: ScheduleRef {
                        id: 1,
                        version: 12,
                        grant: "b".repeat(32),
                    },
                    repeat: Repeat::Daily,
                    time: "10:05".into(),
                    timezone: "UTC".into(),
                    history: history.rev().map(run).collect(),
                    earlier,
                    reasons: Vec::new(),
                }),
            });
            data
        };
        let devices = vec![("desktop".to_owned(), "Main".to_owned())];
        let now = Instant::now();
        // A computer that says nothing about earlier runs is not asked.
        let mut feeds = Feeds::fixture(report(20..32, false));
        feeds.ask_runs("desktop", 1);
        assert!(!matches!(
            feeds.next(&devices, None, now),
            Some(Operation::EarlierRuns(..))
        ));
        let mut feeds = Feeds::fixture(report(20..32, true));
        let ask = |feeds: &mut Feeds| {
            feeds.ask_runs("desktop", 1);
            match feeds.next(&devices, None, now) {
                Some(Operation::EarlierRuns(host, query)) if host == "desktop" => query.before,
                _ => panic!("It asks for the runs."),
            }
        };
        let shown = |feeds: &Feeds| {
            let older = feeds.older("desktop", 1).expect("Someone asked.");
            older.runs.iter().map(|run| run.at).collect::<Vec<_>>()
        };
        assert_eq!(ask(&mut feeds), None);
        assert!(feeds.reading_runs("desktop", 1) && !feeds.reading_runs("desktop", 2));
        let part = |runs: std::ops::Range<i64>, next| {
            Some(Runs {
                runs: runs.rev().map(run).collect(),
                next,
            })
        };
        feeds.received_runs("desktop", 1, part(8..20, Some(8)));
        assert!(!feeds.reading_runs("desktop", 1));
        assert_eq!(shown(&feeds), (8..32).rev().collect::<Vec<_>>());
        assert_eq!(ask(&mut feeds), Some(8));
        feeds.received_runs("desktop", 1, part(0..8, None));
        // A new run pushes one out of the report, and it stays on the page.
        feeds.refresh_host("desktop");
        assert!(matches!(
            feeds.next(&devices, None, now),
            Some(Operation::TaskFeed(..))
        ));
        assert!(feeds.received("desktop", Some(report(21..33, true)), None, now));
        assert_eq!(shown(&feeds), (0..33).rev().collect::<Vec<_>>());
        feeds.ask_runs("desktop", 1);
        assert!(
            feeds.next(&devices, None, now).is_none(),
            "there are no more"
        );
        // After a long time away runs are missing in between.
        let later = now + REFRESH;
        assert!(feeds.next(&devices, None, later).is_some());
        assert!(feeds.received("desktop", Some(report(60..72, true)), None, later));
        assert!(feeds.older("desktop", 1).is_none());
        // Without the right, nothing stays and the page says why.
        feeds.ask_runs("desktop", 1);
        assert!(feeds.next(&devices, None, later).is_some());
        feeds.received_runs("desktop", 1, None);
        assert!(feeds.older("desktop", 1).is_none() && feeds.error.is_some());
    }

    #[test]
    fn delayed_read_and_device_switch_never_redirect_same_numbered_edits() {
        let mut feeds = Feeds::default();
        let devices = vec![("one".into(), "A".into()), ("two".into(), "B".into())];
        let now = Instant::now();
        assert!(
            matches!(feeds.next(&devices, Some("two"), now), Some(Operation::TaskFeed(id, ..)) if id=="two")
        );
        assert!(!feeds.received("one", Some(tasks("Wrong device")), None, now));
        assert!(feeds.received("two", Some(tasks("Second")), None, now));
        let later = now + NEXT_DEVICE;
        assert!(
            matches!(feeds.next(&devices, Some("one"), later), Some(Operation::TaskFeed(id, ..)) if id=="one")
        );
        let change = feeds.reports()[0].tasks.tasks[0]
            .change(ProjectTaskEdit::SetDone { done: true })
            .unwrap();
        feeds.queue("two".into(), change);
        feeds.received("one", Some(tasks("First")), None, later);
        assert_eq!(feeds.reports().len(), 2);
        assert!(
            matches!(feeds.next(&devices, Some("one"), later), Some(Operation::TaskChange(id, _)) if id=="two")
        );
        assert!(feeds.failed("Rejected"));
        assert!(!feeds.saving());
        assert_eq!(feeds.reports()[0].tasks.tasks[0].title, "First");
        assert!(matches!(
            feeds.next(&devices, Some("one"), later + REFRESH),
            Some(Operation::TaskFeed(..))
        ));
        feeds.reset();
        assert!(!feeds.received("two", Some(tasks("Stale after suspend")), None, now));
        assert!(feeds.reports().is_empty());
    }

    #[test]
    fn switching_suggestions_and_failed_inbox_reads_keep_fresh_tasks() {
        let mut feeds = Feeds::default();
        let devices = vec![("one".into(), "A".into())];
        let now = Instant::now();
        feeds.next(&devices, None, now);
        feeds.received("one", Some(tasks("Shared")), None, now);
        feeds.include_suggestions(true);
        assert_eq!(feeds.reports()[0].tasks.tasks.len(), 1);
        assert!(feeds.reports()[0].suggestions_due);
        let later = now + NEXT_DEVICE;
        assert!(matches!(
            feeds.next(&devices, None, later),
            Some(Operation::TaskFeed(_, true, None))
        ));
        feeds.include_suggestions(false);
        feeds.include_suggestions(true);
        let stale = ProjectInboxItem {
            title: "Old".into(),
            next: "Old".into(),
            source: "Old".into(),
            ..ProjectInboxItem::default()
        };
        feeds.received("one", Some(tasks("New")), Some(vec![stale]), later);
        assert!(feeds.reports()[0].suggestions.is_empty());
        let later = later + NEXT_DEVICE;
        assert!(matches!(
            feeds.next(&devices, None, later),
            Some(Operation::TaskFeed(_, true, None))
        ));
        feeds.received("one", Some(tasks("New")), None, later);
        assert_eq!(feeds.reports()[0].tasks.tasks[0].title, "New");
        assert!(feeds.reports()[0].suggestions_failed);
        assert!(feeds.next(&devices, None, later + NEXT_DEVICE).is_none());
        feeds.include_suggestions(false);
        assert!(!feeds.reports()[0].suggestions_failed);
        assert_eq!(feeds.reports().len(), 1);
    }

    #[test]
    fn an_old_report_grants_nothing_and_goes_with_its_grant() {
        let mut feeds = Feeds::default();
        let devices = vec![("one".into(), "A".into())];
        let now = Instant::now();
        feeds.next(&devices, None, now);
        feeds.received("one", Some(tasks("Private")), None, now);
        let change = feeds.reports()[0].tasks.tasks[0]
            .change(ProjectTaskEdit::SetDone { done: true })
            .unwrap();
        feeds.queue("one".into(), change);
        assert!(matches!(
            feeds.next(&devices, None, now + LIFETIME),
            Some(Operation::TaskFeed(..))
        ));
        assert!(feeds.error.is_some() && !feeds.saving());
        assert_eq!(feeds.known().count(), 1);
        feeds.received("one", None, None, now);
        assert_eq!(feeds.known().count(), 0);
        feeds.next(&[], None, now);
        assert!(feeds.sources.is_empty());
    }

    #[test]
    fn the_last_report_stays_to_look_at_until_its_computer_answers() {
        let mut feeds = Feeds::default();
        let devices = vec![("one".into(), "A".into())];
        let now = Instant::now();
        assert!(feeds.unread("one"));
        feeds.next(&devices, None, now);
        assert!(feeds.unread("one"));
        feeds.received("one", Some(tasks("Shared")), None, now);
        // Someone opens the page again. The computer is asked at once.
        let later = now + NEXT_DEVICE;
        assert!(feeds.next(&devices, None, later).is_none());
        feeds.refresh();
        assert_eq!(feeds.reports().len(), 1);
        assert!(feeds.next(&devices, None, later).is_some());
        // The app was away, so an answer from before does not count.
        feeds.ask_again();
        assert!(!feeds.received("one", Some(tasks("Late")), None, later));
        assert!(feeds.reports().is_empty() && !feeds.unread("one"));
        assert_eq!(feeds.known().next().unwrap().tasks.tasks[0].title, "Shared");
        assert!(feeds.next(&devices, None, later).is_some());
        feeds.failed("No answer");
        let known = feeds.known().next().unwrap();
        assert!(known.offline && known.tasks.tasks[0].title == "Shared");
        assert!(feeds.reports().is_empty());
        assert!(feeds.next(&devices, None, later + REFRESH * 2).is_some());
        feeds.received("one", Some(tasks("Back")), None, Instant::now());
        assert!(!feeds.known().next().unwrap().offline);
        assert_eq!(feeds.reports()[0].tasks.tasks[0].title, "Back");
        feeds.lost("one");
        assert!(feeds.reports().is_empty() && feeds.known().next().unwrap().offline);
    }
}
