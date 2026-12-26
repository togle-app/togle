//! One list per service across the current authorized device group.
//! Only the authenticated caller sets the device ID. A title, label or
//! server-local number is never sufficient to route an action.
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_session::group_reports::{
    CheckStatus, Page, ProjectCalendar, ProjectInbox, ProjectInboxAgent, ProjectInboxItem, Report,
};

mod calendar;
mod discussion;
mod status;
pub use calendar::{Calendar, CalendarKey, Event, EventKey};
pub use discussion::PairedInbox;
pub use status::CheckList;

const REFRESH: Duration = Duration::from_secs(5);
const EXPIRE: Duration = Duration::from_secs(24);

#[derive(Default)]
struct Source {
    name: String,
    checked: Option<Instant>,
    refresh: bool,
    failed: bool,
    report: Option<Report>,
    /// How its last checks went, also after it stopped to answer.
    known: Vec<CheckStatus>,
    preparation: bool,
}
impl Source {
    fn origin<'a>(&'a self, id: &'a str) -> Origin<'a> {
        Origin {
            id,
            name: &self.name,
            preparation: self.preparation,
        }
    }
    fn fresh(&self, now: Instant) -> bool {
        self.checked
            .is_some_and(|at| now.saturating_duration_since(at) < EXPIRE)
    }
}
#[derive(Default)]
pub struct Feed {
    sources: BTreeMap<String, Source>,
    page: Option<Page>,
    last: Option<Instant>,
}

#[derive(Debug, Clone, Copy)]
pub struct Origin<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub preparation: bool,
}
pub struct Row<'a, T> {
    pub host: Origin<'a>,
    pub data: &'a T,
}

/// A shared source starts with its service, such as "Email · Work".
pub fn service_named(source: &str) -> Option<togle_session::Service> {
    togle_session::Service::INBOX
        .into_iter()
        .find(|service| source.split(" · ").next() == Some(service.label()))
}

impl Row<'_, ProjectInboxItem> {
    pub fn service(&self) -> Option<togle_session::Service> {
        service_named(&self.data.source)
    }
    pub fn timestamp(&self) -> Option<i64> {
        self.data
            .access
            .as_ref()
            .and_then(|a| a.target.update)
            .map(|u| u.checked_at)
            .or(self.data.checked_at)
    }
    pub fn sort_key(&self) -> (bool, bool, std::cmp::Reverse<Option<i64>>) {
        (
            self.data.handled,
            self.data.handled || !self.data.urgent,
            std::cmp::Reverse(self.timestamp()),
        )
    }
}

#[derive(Default)]
pub struct InboxList<'a> {
    pub checks: CheckList,
    pub items: Vec<Row<'a, ProjectInboxItem>>,
    pub agents: Vec<Row<'a, ProjectInboxAgent>>,
}
impl<'a> InboxList<'a> {
    pub fn collect(sources: impl IntoIterator<Item = (Origin<'a>, &'a ProjectInbox)>) -> Self {
        let mut list = Self::default();
        for (host, inbox) in sources {
            list.checks.shared(host, &inbox.checks);
            list.items
                .extend(inbox.items.iter().map(|data| Row { host, data }));
            list.agents
                .extend(inbox.agents.iter().map(|data| Row { host, data }));
        }
        list.items.sort_by_key(Row::sort_key);
        list.agents
            .sort_by(|a, b| (&a.data.source, a.host.name).cmp(&(&b.data.source, b.host.name)));
        list
    }
}
impl Feed {
    /// The owner must discard this feed whenever group membership changes.
    /// An inaccessible member can never suppress a healthy peer's result.
    pub fn open(&mut self, page: Page, devices: &[(String, String)]) {
        *self = Self {
            page: Some(page),
            ..Self::default()
        };
        let names =
            togle_session::DisplayNames::devices(devices.iter().map(|(id, name)| (id, name)));
        for (id, label) in devices {
            if id.is_empty() || self.sources.contains_key(id) {
                continue;
            }
            let name = names.display(id, label).to_owned();
            self.sources.insert(
                id.clone(),
                Source {
                    name,
                    ..Source::default()
                },
            );
        }
    }
    /// Keep healthy peers when one member is replaced. The caller supplies
    /// exactly the identities with unchanged pairing scopes.
    pub fn reconcile(
        &mut self,
        page: Page,
        devices: &[(String, String)],
        unchanged: impl Fn(&str) -> bool,
    ) {
        let previous = std::mem::take(self);
        self.open(page, devices);
        if previous.page != self.page {
            return;
        }
        for (id, old) in previous.sources {
            if unchanged(&id)
                && let Some(current) = self.sources.get_mut(&id)
            {
                let name = std::mem::take(&mut current.name);
                *current = Source { name, ..old };
            }
        }
    }
    pub fn page(&self) -> Option<Page> {
        self.page
    }
    pub fn refresh(&mut self, id: Option<&str>) {
        for (key, value) in &mut self.sources {
            if id.is_none_or(|id| key == id) {
                value.refresh = true;
            }
        }
        self.last = None;
    }
    /// The app was away. What every computer said last stays to look at until
    /// it answers once more. Nobody acts on it before that.
    pub fn ask_again(&mut self) {
        for source in self.sources.values_mut() {
            source.checked = None;
            source.refresh = false;
        }
        self.last = None;
    }
    /// Nothing of this computer is there to look at.
    pub fn lacks(&self, id: &str) -> bool {
        self.sources
            .get(id)
            .is_some_and(|source| source.report.is_none())
    }
    /// This computer answered that it shares none of it with this device.
    pub fn withheld(&self, id: &str) -> bool {
        self.lacks(id) && !self.sources[id].failed && !self.unread(id)
    }
    /// This computer has neither answered nor failed so far.
    pub fn unread(&self, id: &str) -> bool {
        self.lacks(id) && self.sources[id].checked.is_none()
    }

    pub fn next_available(
        &self,
        now: Instant,
        preferred: Option<&str>,
        available: impl Fn(&str) -> bool,
    ) -> Option<&str> {
        self.next_after(now, REFRESH, preferred, available)
    }
    /// A feed behind another page is read less often, so `every` says how long
    /// a report lasts.
    pub fn next_after(
        &self,
        now: Instant,
        every: Duration,
        preferred: Option<&str>,
        available: impl Fn(&str) -> bool,
    ) -> Option<&str> {
        if self
            .last
            .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(250))
        {
            return None;
        }
        self.sources
            .iter()
            .filter(|(id, _)| available(id))
            .filter(|(_, source)| {
                source.refresh
                    || source
                        .checked
                        .is_none_or(|at| now.saturating_duration_since(at) >= every)
            })
            .min_by_key(|(id, source)| {
                (
                    !source.refresh,
                    source.checked,
                    Some(id.as_str()) != preferred,
                )
            })
            .map(|(id, _)| id.as_str())
    }
    pub fn received(
        &mut self,
        id: &str,
        report: Option<Report>,
        preparation: bool,
        now: Instant,
    ) -> bool {
        if report
            .as_ref()
            .is_some_and(|r| Some(r.page()) != self.page || !r.valid())
        {
            self.failed(id, now);
            return false;
        }
        let Some(source) = self.sources.get_mut(id) else {
            return false;
        };
        source.known = report
            .as_ref()
            .map(Report::checks)
            .unwrap_or_default()
            .to_vec();
        source.report = report;
        source.checked = Some(now);
        source.refresh = false;
        source.failed = false;
        source.preparation = preparation;
        self.last = Some(now);
        true
    }
    pub fn failed(&mut self, id: &str, now: Instant) {
        if let Some(row) = self.sources.get_mut(id) {
            row.report = None;
            row.checked = Some(now);
            row.failed = true;
            row.refresh = false;
            row.preparation = false;
            self.last = Some(now);
        }
    }
    pub fn checking(&self) -> bool {
        self.sources.values().any(|s| s.checked.is_none())
    }
    pub fn available(&self, now: Instant) -> bool {
        self.sources
            .values()
            .any(|s| s.report.is_some() && s.fresh(now))
    }
    pub fn unavailable(&self, now: Instant) -> impl Iterator<Item = &str> {
        self.sources
            .values()
            .filter(move |s| s.failed || s.checked.is_some() && !s.fresh(now))
            .map(|s| s.name.as_str())
    }
    fn live(&self, now: Instant) -> impl Iterator<Item = (Origin<'_>, &Report)> {
        self.sources
            .iter()
            .filter(move |(_, source)| source.fresh(now))
            .filter_map(|(id, source)| Some((source.origin(id), source.report.as_ref()?)))
    }
    /// What each computer said last. It is there to look at while the next
    /// answer is on its way. Whoever does something with it needs a fresh one.
    pub fn last(&self) -> impl Iterator<Item = (Origin<'_>, &Report)> {
        let sources = self.sources.iter();
        sources.filter_map(|(id, source)| Some((source.origin(id), source.report.as_ref()?)))
    }
    /// The computers that stopped to answer, with how their last checks went.
    pub fn away(&self) -> impl Iterator<Item = (Origin<'_>, &[CheckStatus])> {
        let sources = self.sources.iter();
        sources
            .filter(|(_, source)| source.failed && !source.known.is_empty())
            .map(|(id, source)| (source.origin(id), &source.known[..]))
    }
    pub fn inbox(&self, now: Instant) -> InboxList<'_> {
        InboxList::collect(self.live(now).filter_map(|(host, report)| {
            if let Report::Inbox(list) = report {
                Some((host, list))
            } else {
                None
            }
        }))
    }
    /// How the last check of every agent went, by computer.
    pub fn checks(&self, now: Instant) -> impl Iterator<Item = (Origin<'_>, &[CheckStatus])> {
        self.live(now).map(|(host, report)| (host, report.checks()))
    }
    pub fn calendars(&self, now: Instant) -> impl Iterator<Item = (Origin<'_>, &ProjectCalendar)> {
        self.live(now).filter_map(|(host, report)| {
            if let Report::Meetings(list) = report {
                Some((host, list))
            } else {
                None
            }
        })
    }
}

#[cfg(test)]
mod tests;
