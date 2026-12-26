//! Everything that the agents found, on this computer and on the paired ones,
//! in the order of the Inbox.
use super::{InboxItem, InboxUpdate, LetterKey, ServicePanel, page::Change};
use chrono::Utc;
use std::{cmp::Reverse, collections::BTreeMap};
use togle_native_terminal::{
    pages::accounts::account,
    ui::group::{Origin, Row},
};
use togle_session::{
    InboxUpdateRef, ScheduledJob, Service,
    group_reports::{CheckStatus, ProjectInboxItem, Report},
    planner::MeetingRequest,
};

/// The name of a source on a paired computer. Another agent there makes it
/// another source, so nothing about the earlier one belongs to it.
fn source_name(host: &str, source: &str, assignment: u64) -> String {
    match assignment {
        0 => format!("{host}/{source}"),
        times => format!("{host}/{source}@{times}"),
    }
}

/// Which agents report the sources of the paired computers now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Assignments(Vec<(String, u64)>);

impl Assignments {
    /// Whether something with this key can still come from the agent that
    /// found it. Nobody knows that about a computer without a report.
    pub(crate) fn have(&self, key: &str) -> bool {
        let of = |(source, now): &(String, u64)| {
            let rest = key.strip_prefix(source.as_str())?;
            let times = match rest.strip_prefix('@') {
                Some(rest) => rest.split_once('/')?.0.parse().ok()?,
                None => rest.starts_with('/').then_some(0)?,
            };
            Some((source.len(), times == *now))
        };
        let found = self.0.iter().filter_map(of).max_by_key(|(name, _)| *name);
        found.is_none_or(|(_, current)| current)
    }
}

/// Where the list puts an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Part {
    /// It is urgent, has a deadline or comes with the draft of an answer.
    Turn,
    Know,
    /// Someone wants to see it later.
    Later,
    Handled,
}

pub(super) enum Place<'a> {
    Here(&'a ScheduledJob, InboxUpdate, &'a InboxItem),
    Paired(Origin<'a>, &'a ProjectInboxItem),
}

impl<'a> Found<'a> {
    /// The meeting that the letter asks for. Another computer doesn't say.
    pub(super) fn meeting(&self) -> Option<&'a MeetingRequest> {
        match &self.place {
            Place::Here(_, _, item) => item.meeting.as_ref(),
            Place::Paired(..) => None,
        }
    }
}

pub(super) struct Found<'a> {
    pub key: LetterKey,
    pub part: Part,
    pub title: &'a str,
    /// What the agent says about it.
    pub next: &'a str,
    pub who: Option<&'a str>,
    /// The Slack channel or the key of a Jira issue.
    pub channel: Option<&'a str>,
    pub due: Option<&'a str>,
    /// A reply that its agent wrote.
    pub draft: Option<&'a str>,
    /// How a reply starts that someone wrote and nobody sent.
    pub reply: Option<&'a str>,
    /// The task that someone made of it on this computer.
    pub task: Option<u64>,
    /// Unknown when another computer does not name it.
    pub service: Option<Service>,
    pub account: String,
    pub urgent: bool,
    /// It needs something from the person while it is open.
    asks: bool,
    /// Someone opened it.
    pub seen: bool,
    pub handled: bool,
    /// Until when it waits, while that is still to come.
    pub snoozed: Option<i64>,
    /// When it came, or else when the agent found it.
    pub at: Option<i64>,
    pub place: Place<'a>,
}

impl<'a> Found<'a> {
    fn here(job: &'a ScheduledJob, update: InboxUpdate, item: &'a InboxItem) -> Self {
        let service = job.schedule.service;
        let asks = item.urgent || item.due.is_some() || item.draft.is_some();
        let named = InboxUpdateRef {
            job: job.id,
            checked_at: update.checked_at,
            published_run: update.published_run,
            index: update.index,
            version: item.state_version,
        };
        Self {
            key: LetterKey::here(item.thread.as_deref(), &named),
            part: Part::Know,
            title: &item.title,
            next: &item.next,
            who: item.sender.as_deref(),
            channel: item.channel.as_deref(),
            due: item.due.as_deref(),
            draft: item.draft.as_deref(),
            reply: item.reply.as_deref(),
            task: item.task,
            service,
            account: account(&job.schedule.title, service),
            urgent: item.urgent,
            asks,
            seen: item.seen,
            handled: item.handled,
            snoozed: item.snoozed,
            at: item.received.or(Some(update.checked_at)),
            place: Place::Here(job, update, item),
        }
    }

    fn paired(row: Row<'a, ProjectInboxItem>, checks: &[(Origin<'_>, &[CheckStatus])]) -> Self {
        let item = row.data;
        let named = |host: &str| {
            let checks = checks.iter().filter(|(origin, _)| origin.id == host);
            let mut checks = checks.flat_map(|(_, checks)| *checks);
            checks.find(|check| check.source == item.source)
        };
        let service = row.service().or_else(|| Some(named(row.host.id)?.service));
        let assignment = named(row.host.id).map_or(0, |check| check.assignment);
        let source = source_name(row.host.id, &item.source, assignment);
        let at = row.timestamp();
        let access = item.access.as_ref();
        let id = match (&item.id, access.and_then(|access| access.target.update)) {
            // It stays the same when the next check there finds it again.
            (Some(id), _) => format!("{source}/{id}"),
            (None, Some(update)) => format!(
                "{}/{}/{}/{:?}/{}",
                row.host.id, update.job, update.checked_at, update.published_run, update.index
            ),
            (None, None) => format!("{source}/{at:?}/{}", item.title),
        };
        Self {
            key: LetterKey(id),
            part: Part::Know,
            title: &item.title,
            next: &item.next,
            who: item.sender.as_deref(),
            channel: item.channel.as_deref(),
            due: item.due.as_deref(),
            draft: None,
            reply: item.reply.as_deref(),
            task: None,
            service,
            account: account(&item.source, service),
            urgent: item.urgent,
            asks: item.urgent || item.due.is_some(),
            seen: item.seen,
            handled: item.handled,
            snoozed: item.snoozed,
            at: item.received.or(at),
            place: Place::Paired(row.host, item),
        }
    }
}

impl Found<'_> {
    /// Finds its part of the list. It comes back by itself after its time.
    fn sort(&mut self, now: i64) {
        self.snoozed = self.snoozed.filter(|until| *until > now);
        self.part = match (self.handled, self.snoozed, self.asks) {
            (true, ..) => Part::Handled,
            (false, Some(_), _) => Part::Later,
            (false, None, true) => Part::Turn,
            (false, None, false) => Part::Know,
        };
    }

    /// Someone still has to look at it.
    pub fn unread(&self) -> bool {
        !self.seen && matches!(self.part, Part::Turn | Part::Know)
    }

    /// Marks it the way that someone wants it.
    fn change(&mut self, change: Change) {
        (self.handled, self.snoozed) = match change {
            Change::Handled(handled) => (handled, None),
            Change::Later(until) => (false, until),
        };
        self.seen = true;
    }

    fn order(&self) -> (Part, bool, Reverse<Option<i64>>) {
        let urgent = self.urgent && self.part == Part::Turn;
        (self.part, !urgent, Reverse(self.at))
    }
}

impl ServicePanel {
    /// The agents of this computer that read a service for the Inbox.
    pub(super) fn sources(&self) -> impl Iterator<Item = &ScheduledJob> {
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        jobs.filter(|job| super::inbox_source(job))
    }

    /// Everything that the agents found, with what someone just marked.
    pub(super) fn found(&self) -> Vec<Found<'_>> {
        let mut found = self.reported();
        let now = Utc::now().timestamp();
        for one in &mut found {
            one.seen |= self.desk.has_seen(&one.key);
            if let Some(change) = self.desk.wished(&one.key) {
                one.change(change);
                one.sort(now);
            }
        }
        found.sort_by_key(Found::order);
        found
    }

    /// The agents that report the sources of the paired computers.
    pub(crate) fn assignments(&self) -> Assignments {
        let reports = self.group.feed.last();
        let checks = reports.filter_map(|(host, report)| match report {
            Report::Inbox(list) => Some((host.id, &list.checks[..])),
            Report::Meetings(_) => None,
        });
        let rows = checks.flat_map(|(host, checks)| {
            let name = move |one: &CheckStatus| source_name(host, &one.source, 0);
            checks.iter().map(move |one| (name(one), one.assignment))
        });
        Assignments(rows.collect())
    }

    /// The same as the reports have it.
    pub(super) fn reported(&self) -> Vec<Found<'_>> {
        let mut found = Vec::new();
        for job in self.sources() {
            let Some((report, items)) = self.inbox.report(job.id) else {
                continue;
            };
            let published_run = self.inbox.published_run(job.id);
            found.extend(items.iter().enumerate().map(|(index, item)| {
                let update = InboxUpdate {
                    job: job.id,
                    checked_at: report.updated_at,
                    published_run,
                    index,
                };
                Found::here(job, update, item)
            }));
        }
        let reports = self.group.feed.last();
        let checks = reports.filter_map(|(host, report)| match report {
            Report::Inbox(list) => Some((host, &list.checks[..])),
            Report::Meetings(_) => None,
        });
        let checks: Vec<_> = checks.collect();
        let shared = self.shared().items.into_iter();
        found.extend(shared.map(|row| Found::paired(row, &checks)));
        let now = Utc::now().timestamp();
        for one in &mut found {
            one.sort(now);
        }
        found.sort_by_key(Found::order);
        // Another computer can report two updates that nothing tells apart.
        let mut known = BTreeMap::<String, usize>::new();
        for row in &mut found {
            let count = known.entry(row.key.0.clone()).or_default();
            *count += 1;
            if *count > 1 {
                row.key.0 = format!("{}/{count}", row.key.0);
            }
        }
        found
    }
}

#[cfg(test)]
pub(super) mod tests;
