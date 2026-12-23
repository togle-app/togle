//! A phone uses one authenticated reader at a time. Keep independent short-lived
//! reports per computer and never route a write through a newly selected host.
use super::{Operation, ProjectInboxItem, ProjectTasks};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use togle_session::{PairedProjectTask, ProjectTaskChange, schedules};

pub(super) enum Edit {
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

const REFRESH: Duration = Duration::from_secs(8);
const LIFETIME: Duration = Duration::from_secs(24);
const NEXT_DEVICE: Duration = Duration::from_millis(350);

#[derive(Default)]
struct Source {
    name: String,
    server: bool,
    checked: Option<Instant>,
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
    pub suggestions: &'a [ProjectInboxItem],
    pub suggestions_due: bool,
    pub suggestions_failed: bool,
}

#[derive(Default)]
pub(super) struct Feeds {
    sources: BTreeMap<String, Source>,
    pending: Option<(String, bool)>,
    last: Option<Instant>,
    queued: Option<(String, Edit)>,
    pub error: Option<String>,
    suggestions: bool,
    pending_suggestions: bool,
}

impl Feeds {
    #[cfg(test)]
    pub fn fixture(report: ProjectTasks) -> Self {
        let mut feeds = Self::default();
        feeds.sources.insert(
            "desktop".into(),
            Source {
                name: "Desktop".into(),
                report: Some(report),
                checked: Some(Instant::now()),
                ..Source::default()
            },
        );
        feeds
    }

    pub fn reset(&mut self) {
        *self = Self::default();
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

    /// Older hosts only report whether a link exists. A fresh Tasks feed
    /// can distinguish completed tasks from ones still waiting for a reply.
    pub(super) fn has_open_link(&self, host: &str, key: &str, now: Instant) -> bool {
        self.sources
            .get(host)
            .and_then(|source| source.fresh(now))
            .is_some_and(|report| {
                report
                    .tasks
                    .iter()
                    .any(|task| !task.done && task.agents.iter().any(|id| id == key))
            })
    }

    pub fn roles(&mut self, server: impl Fn(&str) -> bool) {
        for (device, source) in &mut self.sources {
            source.server = server(device);
        }
    }

    pub fn locating_hosts(&self) -> bool {
        self.sources.values().any(|source| source.checked.is_none())
    }

    pub fn reports(&self) -> Vec<Report<'_>> {
        let now = Instant::now();
        self.sources
            .iter()
            .filter_map(|(device, source)| {
                let tasks = source.fresh(now)?;
                Some(Report {
                    device,
                    name: &source.name,
                    server: source.server,
                    tasks,
                    suggestions: &source.suggestions,
                    suggestions_due: source.suggestions_due,
                    suggestions_failed: source.suggestions_failed,
                })
            })
            .collect()
    }

    pub fn offline(&self) -> impl Iterator<Item = &str> {
        self.sources
            .values()
            .filter(|s| s.offline)
            .map(|s| s.name.as_str())
    }

    pub fn queue(&mut self, device: String, change: impl Into<Edit>) {
        if !self.saving() {
            self.queued = Some((device, change.into()));
            self.error = None;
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

    pub fn refresh(&mut self) {
        for source in self.sources.values_mut() {
            source.checked = None;
            source.report = None;
            source.suggestions.clear();
        }
        self.last = None;
    }

    #[cfg(test)]
    fn next(
        &mut self,
        devices: &[(String, String)],
        active: Option<&str>,
        now: Instant,
    ) -> Option<Operation> {
        self.next_for_review(devices, active, now, |_, _, _, _| false)
    }

    pub fn next_for_review(
        &mut self,
        devices: &[(String, String)],
        active: Option<&str>,
        now: Instant,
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
            if source.fresh(now).is_none() {
                source.report = None;
                source.suggestions.clear();
            }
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
                    REFRESH
                };
                if !source.suggestions_due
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
            .min_by_key(|(device, source, _)| (source.checked, Some(device.as_str()) != active))?;
        self.pending = Some((device.clone(), false));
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
        source.offline = false;
        source.report = report;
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
                source.report = None;
                source.suggestions.clear();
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
            source.report = None;
            source.suggestions.clear();
            source.suggestions_due = false;
            source.suggestions_failed = false;
            source.offline = !write;
            source.checked = (!write).then_some(now);
        }
        true
    }
}

impl Source {
    fn fresh(&self, now: Instant) -> Option<&ProjectTasks> {
        (now.saturating_duration_since(self.checked?) < LIFETIME)
            .then_some(self.report.as_ref())
            .flatten()
    }
}

pub(super) struct SharedRow<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub server: bool,
    pub task: &'a PairedProjectTask,
}

impl<'a> Report<'a> {
    pub fn rows(&self) -> impl Iterator<Item = SharedRow<'a>> + 'a {
        let (device, name, server) = (self.device, self.name, self.server);
        self.tasks.tasks.iter().map(move |task| SharedRow {
            device,
            name,
            server,
            task,
        })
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
            checked_at: None,
            title: "Old".into(),
            next: "Old".into(),
            urgent: false,
            handled: false,
            source: "Old".into(),
            access: None,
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
    fn no_report_or_write_survives_expiry_or_removed_membership() {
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
        assert!(feeds.error.is_some() && feeds.reports().is_empty());
        feeds.received("one", None, None, now);
        feeds.next(&[], None, now);
        assert!(feeds.sources.is_empty());
    }
}
