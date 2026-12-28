//! Every calendar that the page knows: where it comes from, whether it shows
//! and what keeps its meetings away.
use super::{ServicePanel, calendar_job, calendar_report};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use togle_native_terminal::pages::accounts::account;
use togle_native_terminal::{
    pages::{
        recover::{CHECKING, Recovery, Retry},
        route::{Agent, Issue, Route},
    },
    ui::AgentMark,
};
use togle_session::{
    AgentProfile, JobState, Provider, ScheduledJob, Service, group_reports::CheckStatus,
    planner::Keeper, reading::access,
};

/// Where a calendar comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// Meetings that only this computer has.
    Local,
    /// This computer is signed in to it.
    Direct(Keeper),
    /// An agent of this computer reads it.
    Agent(u64),
    /// A paired computer shares it, with the number that it has there.
    Shared { scope: String, id: u64 },
    /// An agent of a paired computer, before one of its events arrived.
    Paired,
}

pub(crate) struct ListedCalendar {
    pub source: Source,
    /// Its short name, as beside each of its meetings.
    pub account: String,
    /// Its address, or where it is.
    pub place: String,
    pub hidden: bool,
    /// The agent that reads it.
    pub route: Option<Route>,
    /// What keeps its meetings away now, such as "Work · VEGA is offline".
    pub trouble: Option<String>,
    /// The buttons of its failed check on this computer.
    pub recover: Option<Recovery>,
    pub synced: Option<i64>,
    pub checking: bool,
    /// The computer that shares it.
    pub host: Option<String>,
}

impl ListedCalendar {
    fn new(source: Source, account: String, place: String, hidden: bool) -> Self {
        Self {
            source,
            account,
            place,
            hidden,
            route: None,
            trouble: None,
            recover: None,
            synced: None,
            checking: false,
            host: None,
        }
    }
}

/// How the last check went when it needs a look.
fn problem(check: &CheckStatus) -> Option<&'static str> {
    match check.state {
        Some(JobState::Failed) => Some("Last check failed"),
        Some(JobState::Interrupted) => Some("Last check interrupted"),
        Some(JobState::Skipped) => Some("Last check skipped"),
        _ if check.partial => Some("Partial calendar"),
        _ => None,
    }
}

/// What the calendar of each agent is called. Two agents with the same
/// account keep their whole titles.
pub(super) fn names<'a>(jobs: impl Iterator<Item = &'a ScheduledJob>) -> BTreeMap<u64, String> {
    let jobs: Vec<_> = jobs.collect();
    let short = |job: &ScheduledJob| account(&job.schedule.title, Some(Service::Calendar));
    let mut counts = BTreeMap::<String, usize>::new();
    for job in &jobs {
        *counts.entry(short(job)).or_default() += 1;
    }
    let mut taken = BTreeSet::new();
    let named = jobs.iter().map(|job| {
        let mut name = short(job);
        if counts.get(&name).is_some_and(|count| *count > 1) {
            name = super::calendar_label(job).to_owned();
        }
        let first = name.clone();
        let mut number = 2;
        while !taken.insert(name.clone()) {
            name = format!("{first} {number}");
            number += 1;
        }
        (job.id, name)
    });
    named.collect()
}

/// The agent behind a profile, also when it is no longer set up here.
fn agent(key: &str, workers: &[&AgentProfile], host: &str) -> Agent {
    let worker = workers.iter().find(|worker| worker.schedule_key() == key);
    let provider = worker.map(|worker| worker.provider).or_else(|| {
        let (first, _) = key.split_once(':')?;
        let mut all = Provider::ALL.into_iter();
        all.find(|provider| provider.key() == first)
    });
    let provider = provider.unwrap_or(Provider::Codex);
    Agent {
        mark: AgentMark::of(provider.key(), provider.label()),
        name: provider.label().to_owned(),
        host: host.to_owned(),
    }
}

impl ServicePanel {
    /// This computer, as its paired ones know it.
    pub(crate) fn computer(&self) -> &str {
        self.here.as_deref().unwrap_or("This computer")
    }

    /// The way to the calendar that an agent of this computer reads.
    fn calendar_route(&self, job: &ScheduledJob, workers: &[&AgentProfile]) -> Route {
        let key = &job.schedule.profile;
        let known = workers.iter().any(|worker| worker.schedule_key() == *key);
        let check = self.check(job);
        let issue = if self.offline {
            Some(Issue::Offline)
        } else if !known && !workers.is_empty() {
            Some(Issue::Said("Its profile is gone from this computer".into()))
        } else {
            let problem = check.as_ref().and_then(problem);
            let said = || problem.map(|words| Issue::Said(words.into()));
            self.access(job).or_else(said)
        };
        Route {
            agent: Some(agent(key, workers, self.computer())),
            service: "Calendar".into(),
            tool: "Calendar".into(),
            access: access(self.holds(job)).into(),
            issue,
        }
    }

    fn check(&self, job: &ScheduledJob) -> Option<CheckStatus> {
        let cached = self.calendar.reports.get(&job.id);
        let report = cached.and_then(|cache| cache.report.as_ref());
        CheckStatus::from_job(job, job.schedule.title.clone(), report)
    }

    /// The agents that read a calendar, on this computer.
    pub(super) fn calendar_jobs(&self) -> impl Iterator<Item = &ScheduledJob> {
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        jobs.filter(|job| calendar_job(job))
    }

    /// All calendars, the ones of agents first.
    pub(crate) fn listed_calendars(&self, workers: &[&AgentProfile]) -> Vec<ListedCalendar> {
        let hides = self.calendar.visibility.clone().unwrap_or_default();
        let names = names(self.calendar_jobs());
        let mut all = Vec::new();
        for job in self.calendar_jobs() {
            let account = names.get(&job.id).cloned().unwrap_or_default();
            let hidden = hides.hides_agent(job.id);
            let mut row =
                ListedCalendar::new(Source::Agent(job.id), account, String::new(), hidden);
            let check = self.check(job);
            let words = check.as_ref().and_then(problem);
            row.recover = self.recovery_of(job.id);
            let runs = row.recover.as_ref();
            let runs = runs.is_some_and(|one| one.retry == Retry::Checking);
            let words = words.or(runs.then_some(CHECKING));
            let words = row.recover.as_ref().and_then(Recovery::pick).or(words);
            row.trouble = words.map(|words| format!("{} · {words}", row.account));
            row.synced = check.as_ref().and_then(|check| check.checked_at);
            row.checking = job.latest.as_ref().is_some_and(|run| run.state.active());
            row.route = Some(self.calendar_route(job, workers));
            all.push(row);
        }
        for calendar in &self.calendar.direct.calendars {
            if !calendar.state.connected() {
                continue;
            }
            let account = super::short_label(calendar.keeper).to_owned();
            let place = calendar.account.clone();
            let place = place.unwrap_or_else(|| calendar.keeper.label().into());
            let hidden = hides.direct.contains(&calendar.keeper);
            let mut row =
                ListedCalendar::new(Source::Direct(calendar.keeper), account, place, hidden);
            let problem = calendar.problem.as_ref();
            row.trouble = problem.map(|words| format!("{} · {words}", row.account));
            row.synced = calendar.synced_at;
            row.checking = calendar.state == togle_session::planner::direct::DirectState::Syncing;
            all.push(row);
        }
        self.shared_calendars(&hides, &mut all);
        all.push(ListedCalendar::new(
            Source::Local,
            super::short_label(Keeper::Togle).to_owned(),
            "This device".into(),
            hides.hide_local,
        ));
        all
    }

    /// What paired computers share, and what is in the way there.
    fn shared_calendars(&self, hides: &super::CalendarVisibility, all: &mut Vec<ListedCalendar>) {
        let mut rows = Vec::new();
        for row in self.shared_rows() {
            let Some(id) = row.calendar else {
                continue;
            };
            let scope = row.event.scope().to_owned();
            let source = Source::Shared { scope, id };
            if rows
                .iter()
                .any(|known: &ListedCalendar| known.source == source)
            {
                continue;
            }
            let hidden = hides
                .shared
                .get(row.event.scope())
                .is_some_and(|ids| ids.contains(&id));
            let place = format!("Shared by {}", row.host);
            let mut row_ = ListedCalendar::new(source, row.account, place, hidden);
            row_.host = Some(row.host);
            rows.push(row_);
        }
        for known in self.group.known.values() {
            let checks = known.checks.iter();
            for check in checks.filter(|check| check.service == Service::Calendar) {
                let name = account(&check.source, Some(Service::Calendar));
                let name = format!("{name} · {}", known.name);
                let at = rows.iter().position(|row| {
                    let scoped = matches!(&row.source, Source::Shared { scope, .. } if *scope == known.scope);
                    scoped && row.account == name
                });
                let at = at.unwrap_or_else(|| {
                    let place = format!("Shared by {}", known.name);
                    let mut row = ListedCalendar::new(Source::Paired, name, place, false);
                    row.host = Some(known.name.clone());
                    rows.push(row);
                    rows.len() - 1
                });
                let row = &mut rows[at];
                row.trouble = if known.away {
                    Some(format!("{} is offline", row.account))
                } else {
                    problem(check).map(|words| format!("{} · {words}", row.account))
                };
                row.synced = check.checked_at;
                row.checking = check.state.is_some_and(JobState::active);
            }
        }
        all.append(&mut rows);
    }

    /// There is a calendar, or something to show without one.
    pub(crate) fn has_calendars(&self) -> bool {
        let direct = &self.calendar.direct.calendars;
        self.calendar_jobs().next().is_some()
            || direct.iter().any(|calendar| calendar.state.connected())
            || self.group.known.values().any(|known| {
                let mut checks = known.checks.iter();
                checks.any(|check| check.service == Service::Calendar)
            })
            || !self.shared_reports().items.is_empty()
    }

    /// What someone has to know about the last read of all calendars.
    pub(crate) fn calendar_notes(&self) -> Vec<String> {
        let feed = &self.group.feed;
        let mut notes = Vec::new();
        // The list itself says what is in the way of a calendar that it knows,
        // and what a computer said last stays while the next answer comes.
        let known = |name: &str| {
            let mut last = feed.last();
            self.group.known.values().any(|known| known.name == name)
                || last.any(|(host, _)| host.name == name)
        };
        let mut lost = feed.unavailable(Instant::now());
        if let Some(name) = lost.find(|name| !known(name)) {
            notes.push(format!("Couldn’t refresh {name}. Checking again…"));
        } else if feed.checking() && !self.has_calendars() {
            notes.push("Checking shared calendars…".into());
        }
        if self.calendar.unavailable || self.calendar.direct_unavailable {
            notes.push("Could not read all calendars.".into());
        }
        notes
    }

    /// The events that an agent found.
    pub(super) fn agent_events(&self, job: u64) -> &[togle_session::CalendarEvent] {
        let cached = self.calendar.reports.get(&job);
        let report = cached.and_then(calendar_report);
        report.map_or(&[], |(events, _)| events)
    }
}

#[cfg(test)]
mod tests;
