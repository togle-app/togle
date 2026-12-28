//! The accounts as a device knows them that has only the summaries which
//! computers share with it: their messages and events can be asked about, and
//! none of their agents or checks can be reached.

use super::World;
use crate::{
    pages::{
        accounts::{
            Area, account,
            reply::{Event, Message, Results},
            scope::{Access, Reader, Recipient, Source, Sources, recipients},
        },
        route::Issue,
    },
    ui::group::{Calendar, EventKey, Feed, Origin},
};
use chrono::{Local, NaiveDate, TimeZone, Timelike};
use std::collections::{BTreeMap, BTreeSet};
use togle_session::{
    InboxAccess, JobState, Service,
    group_reports::{CheckStatus, ProjectCalendar, ProjectInbox, Report},
};

/// The world of such a device, and what each name in an answer opens.
pub struct Shared {
    pub world: World,
    /// The computer of each message, and how to open it there. Only its
    /// summary is shared when there is no access.
    pub letters: BTreeMap<String, (String, Option<InboxAccess>)>,
    pub events: BTreeMap<String, EventKey>,
    /// The agents that computers let this device talk to, by computer,
    /// account and name of the source.
    pub agents: BTreeMap<(String, String, &'static str), InboxAccess>,
}

/// The service and the account that a shared source names, as in
/// "Email · Work".
fn named(source: &str) -> Option<(Service, String)> {
    let first = source.split(" · ").next()?;
    let service = Service::INBOX
        .into_iter()
        .chain([Service::Calendar])
        .find(|service| service.label() == first)?;
    Some((service, account(source, Some(service))))
}

#[derive(Default)]
struct Accounts {
    sources: Vec<Source>,
    /// Computers that stopped to answer.
    away: BTreeSet<String>,
    /// Accounts of which only a part of the calendar was read.
    partial: Vec<String>,
}

impl Accounts {
    fn source(&mut self, host: Origin<'_>, service: Service, name: String) -> &mut Source {
        let found = self.sources.iter().position(|one| {
            one.reader.host == host.id && one.service == service && one.account == name
        });
        let place = found.unwrap_or_else(|| {
            self.sources.push(Source {
                account: name,
                service,
                reader: Reader {
                    host: host.id.to_owned(),
                    host_name: host.name.to_owned(),
                    provider: None,
                    profile: String::new(),
                    label: String::new(),
                    folder: String::new(),
                },
                version: service.label().to_owned(),
                access: Access::Summary,
                online: !self.away.contains(host.id),
                issue: None,
                stale: false,
            });
            self.sources.len() - 1
        });
        &mut self.sources[place]
    }

    fn check(&mut self, host: Origin<'_>, check: &CheckStatus) {
        let name = account(&check.source, Some(check.service));
        if check.partial && check.service == Service::Calendar && !self.partial.contains(&name) {
            self.partial.push(name.clone());
        }
        let failed = matches!(
            check.state,
            Some(JobState::Failed | JobState::Interrupted | JobState::Skipped)
        );
        let source = self.source(host, check.service, name);
        if failed {
            // What an earlier check found stays, and it is old now. With no
            // earlier result there is nothing to answer from.
            match check.checked_at {
                Some(_) => source.stale = true,
                None => source.issue = Some(Issue::Said("Last check failed".to_owned())),
            }
        }
    }
}

fn inboxes(feed: &Feed) -> impl Iterator<Item = (Origin<'_>, &ProjectInbox)> {
    feed.last().filter_map(|(host, report)| match report {
        Report::Inbox(list) => Some((host, list)),
        Report::Meetings(_) => None,
    })
}

fn calendars(feed: &Feed) -> impl Iterator<Item = (Origin<'_>, &ProjectCalendar)> {
    feed.last().filter_map(|(host, report)| match report {
        Report::Meetings(list) => Some((host, list)),
        Report::Inbox(_) => None,
    })
}

impl Shared {
    /// The agent that this access opens, as the lists of the accounts have it.
    /// None once its computer does not share exactly that any more.
    pub fn agent(&self, host: &str, access: &InboxAccess) -> Option<Recipient> {
        let mut agents = self.agents.iter();
        let ((_, account, service), _) =
            agents.find(|((device, ..), one)| device == host && *one == access)?;
        let mut found = recipients(&self.world.sources, Area::Inbox).into_iter();
        found.find(|one| {
            let reads = one.services().iter().any(|one| one.label() == *service);
            one.reader.host == host && one.account == *account && reads
        })
    }

    /// Reads what the computers last said. `grant` names the account that
    /// this device is signed in to.
    pub fn read(inbox: &Feed, calendar: &Feed, grant: String) -> Self {
        let now = Local::now();
        let today = now.date_naive();
        let mut accounts = Accounts::default();
        for feed in [inbox, calendar] {
            accounts
                .away
                .extend(feed.away().map(|(host, _)| host.id.to_owned()));
        }
        let mut letters = BTreeMap::new();
        let mut messages = Vec::new();
        let mut agents = BTreeMap::new();
        for (host, list) in inboxes(inbox) {
            for check in &list.checks {
                accounts.check(host, check);
            }
            for agent in &list.agents {
                if let Some((service, name)) = named(&agent.source) {
                    let key = (host.id.to_owned(), name.clone(), service.label());
                    agents.insert(key, agent.access.clone());
                    let source = accounts.source(host, service, name);
                    source.access = Access::Full;
                    // Each shared source has an agent of its own.
                    service.label().clone_into(&mut source.reader.profile);
                }
            }
            for item in &list.items {
                let Some((service, name)) = named(&item.source) else {
                    continue;
                };
                accounts.source(host, service, name.clone());
                let mut id = format!("{}/{}/{}", host.id, item.source, item.title);
                while letters.contains_key(&id) {
                    id.push('+');
                }
                letters.insert(id.clone(), (host.id.to_owned(), item.access.clone()));
                messages.push(Message {
                    id,
                    account: name,
                    service: Some(service),
                    sender: item.sender.clone(),
                    channel: item.channel.clone(),
                    title: item.title.clone(),
                    asks: (item.urgent || item.due.is_some()) && !item.handled,
                    handled: item.handled,
                    snoozed: item.snoozed.is_some_and(|until| until > now.timestamp()),
                    seen: item.handled,
                    summary_only: item.access.is_none(),
                });
            }
        }
        for (host, list) in calendars(calendar) {
            for check in &list.checks {
                accounts.check(host, check);
            }
        }
        let collected = Calendar::collect(calendars(calendar));
        let mut events = Vec::new();
        let mut keys = BTreeMap::new();
        for row in &collected.items {
            let Some((service, name)) = named(&row.data.source) else {
                continue;
            };
            accounts.source(row.host, service, name.clone());
            let day = row.data.day.parse::<NaiveDate>().ok();
            let day = day.and_then(|day| u32::try_from((day - today).num_days()).ok());
            let start = row
                .data
                .start
                .and_then(|at| Local.timestamp_opt(at, 0).single());
            let (Some(day), Some(start)) = (day, start) else {
                continue;
            };
            let key = EventKey::for_event(row.host.id, &row.data);
            let id = key.name();
            keys.insert(id.clone(), key);
            events.push(Event {
                id,
                account: name,
                day,
                at: start.hour() * 60 + start.minute(),
                minutes: row
                    .data
                    .minutes
                    .and_then(|minutes| u32::try_from(minutes).ok())
                    .unwrap_or(30),
                title: row.data.title.clone(),
            });
        }
        Self {
            world: World {
                computer: String::new(),
                page: None,
                filter: (None, None),
                sources: Sources {
                    sources: accounts.sources,
                    grant,
                    temporary: true,
                },
                results: Results {
                    messages,
                    events,
                    partial: accounts.partial,
                    today,
                    now: now.hour() * 60 + now.minute(),
                },
                checks: Vec::new(),
                city: String::new(),
                shared_only: true,
                past: None,
                // A phone has no profile or folder of a computer's check.
                recover: Vec::new(),
            },
            letters,
            events: keys,
            agents,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Instant;
    use togle_session::group_reports::Page;

    #[test]
    fn an_access_opens_only_the_agent_that_its_computer_shares() {
        let agent = |source: &str, job: u64| {
            let target = json!({"job": job, "version": 1});
            json!({"source": source, "access": {"grant": "shared", "target": target}})
        };
        let list = json!({
            "items": [],
            "agents": [agent("Email · Work", 1), agent("Slack · Work", 2)],
        });
        let list: ProjectInbox = serde_json::from_value(list).unwrap();
        let slack = list.agents[1].access.clone();
        let mut inbox = Feed::default();
        inbox.open(Page::Inbox, &[("desk".into(), "Studio PC".into())]);
        inbox.received("desk", Some(Report::Inbox(list)), false, Instant::now());
        let shared = Shared::read(&inbox, &Feed::default(), "me".into());
        let found = shared.agent("desk", &slack).unwrap();
        assert_eq!(found.title(), "Work Inbox agent");
        assert_eq!(found.sources_words(), "Slack");
        assert_eq!(found.reader.name(), "Studio PC");
        // The panel of the accounts finds it by the same name.
        let listed = recipients(&shared.world.sources, Area::Inbox);
        assert!(listed.iter().any(|one| one.ticket == found.ticket));
        assert!(shared.agent("vps", &slack).is_none());
        let mut other = slack;
        other.target.version = 2;
        assert!(shared.agent("desk", &other).is_none());
    }
}
