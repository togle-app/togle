//! A shared event has no local meeting ID, recording controls or editable
//! private sources. Only the present host grant can authorize preparation.
use super::ServicePanel;
use std::time::Instant;
use togle_native_host::Client;
use togle_native_terminal::pages::accounts::account;
use togle_native_terminal::ui::group::{Calendar, EventKey};
use togle_session::{
    Service,
    group_reports::{ProjectEvent, Report, Request},
};

#[derive(Clone, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SharedEvent {
    key: Box<EventKey>,
    scope: String,
}

pub(crate) struct SharedRow {
    pub(crate) event: SharedEvent,
    pub(crate) title: String,
    /// The calendar and its computer, and the words for its time when it has
    /// no start.
    pub(crate) label: String,
    /// The calendar and its computer, as beside each of its meetings.
    pub(crate) account: String,
    /// The computer that shares it.
    pub(crate) host: String,
    pub(crate) calendar: Option<u64>,
    pub(crate) start: Option<i64>,
    pub(crate) minutes: Option<i64>,
    pub(crate) ready: bool,
    /// Opaque provider occurrence. Only used for display grouping, never authority.
    pub(crate) occurrence: Option<String>,
}

/// One event as far as its computer shares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SharedMeeting {
    pub title: String,
    pub account: String,
    pub host: String,
    pub start: Option<i64>,
    pub minutes: Option<u32>,
    /// The words for its time when it has no start.
    pub when: String,
    pub preparation: Option<String>,
    pub step: SharedStep,
    /// Its computer listens to it now.
    pub live: bool,
}

/// What its computer can do for it now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SharedStep {
    /// It takes no requests from here.
    Nothing,
    /// It would prepare the meeting.
    Able,
    /// A brief waits there for its owner.
    Review,
    Failed,
    Working,
    /// The request is on its way.
    Asking,
}

impl SharedStep {
    fn of(event: &ProjectEvent, able: bool) -> Self {
        let offer = event.prepare.as_ref().filter(|_| able);
        match offer.filter(|offer| offer.target().is_some()) {
            None => Self::Nothing,
            Some(offer) if offer.working => Self::Working,
            Some(offer) if offer.failed => Self::Failed,
            Some(offer) if offer.ready_for_review => Self::Review,
            Some(_) => Self::Able,
        }
    }
}

impl SharedEvent {
    pub(super) fn scope(&self) -> &str {
        &self.scope
    }

    /// Its name in a saved conversation.
    pub(crate) fn name(&self) -> String {
        format!("{}/{}", self.scope, self.key.name())
    }

    #[cfg(test)]
    pub(crate) fn sample(host: &str, scope: &str, event: &ProjectEvent) -> Self {
        Self {
            key: Box::new(EventKey::for_event(host, event)),
            scope: scope.into(),
        }
    }
}

/// "Work · VEGA"
fn named(source: &str, host: &str) -> String {
    format!("{} · {host}", account(source, Some(Service::Calendar)))
}

impl ServicePanel {
    /// What the paired computers said last. Whoever asks one of them for
    /// something needs a fresh report.
    pub(super) fn shared_reports(&self) -> Calendar<'_> {
        let reports = self.group.feed.last();
        Calendar::collect(reports.filter_map(|(host, report)| match report {
            Report::Meetings(list) => Some((host, list)),
            _ => None,
        }))
    }

    pub(super) fn shared_rows(&self) -> Vec<SharedRow> {
        self.shared_reports()
            .items
            .iter()
            .filter_map(|row| {
                let scope = self.group.scope(row.host.id)?.to_string();
                let item = &row.data;
                let name = item
                    .source
                    .strip_prefix("Calendar · ")
                    .unwrap_or(&item.source);
                let mut label = format!("{name} · {}", row.host.name);
                if item.start.is_none() {
                    label.push_str(" · ");
                    label.push_str(&item.when);
                }
                Some(SharedRow {
                    event: SharedEvent {
                        key: Box::new(EventKey::for_event(row.host.id, item)),
                        scope,
                    },
                    occurrence: item.key.clone().filter(|key| !key.is_empty()),
                    title: item.title.clone(),
                    label,
                    account: named(&item.source, row.host.name),
                    host: row.host.name.to_owned(),
                    calendar: item.calendar,
                    start: item.start,
                    minutes: item.minutes.and_then(|n| i64::try_from(n).ok()),
                    ready: item.preparation.is_some(),
                })
            })
            .collect()
    }

    /// It is still there, its computer still shares it, and its calendar shows.
    pub fn current_shared(&self, selection: &SharedEvent) -> bool {
        self.group.scope(selection.key.device()) == Some(selection.scope.as_str())
            && selection
                .key
                .resolve(&self.shared_reports())
                .is_some_and(|row| {
                    let hidden = self
                        .calendar
                        .visibility
                        .as_ref()
                        .and_then(|v| v.shared.get(&selection.scope));
                    !row.data
                        .calendar
                        .is_some_and(|key| hidden.is_some_and(|ids| ids.contains(&key)))
                })
    }

    pub(crate) fn shared_meeting(&self, selection: &SharedEvent) -> Option<SharedMeeting> {
        let report = self.shared_reports();
        let row = self
            .group
            .scope(selection.key.device())
            .filter(|scope| *scope == selection.scope)
            .and_then(|_| selection.key.resolve(&report))?;
        let (item, host) = (&row.data, row.host.name);
        let step = if self.group.ready() {
            SharedStep::of(item, row.host.preparation)
        } else {
            SharedStep::Asking
        };
        Some(SharedMeeting {
            title: item.title.clone(),
            account: named(&item.source, host),
            host: host.to_owned(),
            start: item.start,
            minutes: item.minutes.and_then(|n| u32::try_from(n).ok()),
            when: item.when.clone(),
            preparation: item.preparation.clone(),
            step,
            live: item.live,
        })
    }

    /// Asks its computer to prepare it, with the grant that it gives now.
    pub(crate) fn prepare_shared(&mut self, client: &mut Client, selection: &SharedEvent) {
        let request = {
            let report = Calendar::collect(self.group.feed.calendars(Instant::now()));
            let current = self.group.scope(selection.key.device()) == Some(&selection.scope);
            let row = selection.key.resolve(&report).filter(|_| current);
            row.filter(|row| row.host.preparation).and_then(|row| {
                let offer = row.data.prepare.as_ref()?;
                let target = offer.target().filter(|_| !offer.working)?;
                Some((row.host.id.to_owned(), Request::Prepare(target)))
            })
        };
        if !self.group.ready() {
            return;
        }
        if let Some((device, request)) = request {
            self.group.submit(client, &device, request);
        } else {
            self.group.feed.refresh(Some(selection.key.device()));
            self.group.error =
                Some("Its computer hasn’t answered for a while. Checking again…".into());
        }
    }

    /// What went wrong with the last request to a paired computer.
    pub(crate) fn shared_problem(&self) -> Option<&str> {
        self.group.error.as_deref()
    }

    pub(crate) fn forget_shared_problem(&mut self) {
        self.group.error = None;
    }
}
