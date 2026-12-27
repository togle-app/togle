//! What waits on this phone and on its computers, the way Today lists it.
use super::super::{
    DeviceTask,
    agents::{Agents, program},
    inbox::your_turn,
    projects::Services,
    task_feeds::Feeds,
    task_list::{PersonalTasks, Review},
};
use std::{
    cmp::Reverse,
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
    time::Instant,
};
use togle_native_terminal::{
    pages::{
        accounts::{account, due, trouble},
        computers::Place,
        today::{
            attention::{Letter, Pending, Problem},
            day::Coming,
        },
    },
    ui::{
        TaskActivity, TaskHistory, TaskStatus, agent_caption,
        group::{Calendar, EventKey, Feed, Row},
        provider_for,
        roster::DeviceLink,
    },
};
use togle_session::{
    InboxAccess, Service,
    group_reports::{Page, Report},
    planner::agenda::Clock,
};

/// An update in the Inbox of one computer.
#[derive(Clone)]
pub(super) struct LetterKey {
    pub host: String,
    /// None when only its computer can open it.
    pub access: Option<InboxAccess>,
}

pub(super) struct Task {
    target: Review,
    title: String,
    computer: Option<String>,
    offline: bool,
    place: Option<Place>,
    /// What the agent and its account are called.
    account: Option<String>,
    activity: TaskActivity,
}

/// The agent that says how a task stands. One that asks comes first, and one
/// with a result before all that still work.
fn speaks<'a>(
    agents: impl Iterator<Item = (&'a str, &'a DeviceTask)>,
) -> Option<(&'a str, &'a DeviceTask)> {
    agents.min_by_key(|(_, row)| match status(row) {
        TaskStatus::NeedsInput => 0,
        TaskStatus::Ready => 1,
        _ => 2,
    })
}

fn status(row: &DeviceTask) -> TaskStatus {
    TaskStatus::linked(&row.state, !row.pending.is_empty()).kept(row.archived)
}

fn activity(done: bool, agent: Option<&DeviceTask>) -> TaskActivity {
    let Some(row) = agent else {
        return TaskActivity::plain(done);
    };
    let status = if done {
        TaskStatus::Resolved
    } else {
        status(row)
    };
    let account = row.profile_label.as_deref();
    TaskActivity::agent(status, row.updated_at, &row.folder, &row.title, account)
}

fn place(device: &str, row: &DeviceTask) -> Place {
    Place::Paired {
        device: device.into(),
        key: row.key.clone(),
    }
}

fn caption(row: &DeviceTask) -> String {
    let nickname = row.profile_label.as_deref();
    provider_for(&row.agent).map_or_else(
        || program(row).to_owned(),
        |provider| agent_caption(provider, nickname),
    )
}

/// The tasks of this phone and those that its computers share.
pub(super) fn tasks(feeds: &Feeds, personal: Option<&PersonalTasks>, agents: &Agents) -> Vec<Task> {
    let mut found = Vec::new();
    for item in personal.into_iter().flat_map(PersonalTasks::items) {
        let link = item.link.as_ref();
        let agent = link.and_then(|link| {
            Some((
                link.host.as_str(),
                agents.task_agent(&link.host, &link.session)?,
            ))
        });
        found.push(Task {
            target: Review::Personal(item.id),
            title: item.title.clone(),
            computer: agent.map(|(host, _)| agents.host(host).name.to_owned()),
            offline: link.is_some_and(|link| agents.is_silent(&link.host)),
            place: agent.map(|(host, row)| place(host, row)),
            account: agent.map(|(_, row)| caption(row)),
            activity: activity(item.done, agent.map(|(_, row)| row)),
        });
    }
    for report in feeds.known() {
        for task in &report.tasks.tasks {
            let keys = task.agents.iter();
            let rows = keys
                .filter_map(|key| Some((report.device, agents.task_agent(report.device, key)?)));
            let agent = speaks(rows);
            found.push(Task {
                target: Review::Shared(report.device.into(), task.id),
                title: task.title.clone(),
                computer: Some(report.name.to_owned()),
                offline: report.offline || agents.is_silent(report.device),
                place: agent.map(|(host, row)| place(host, row)),
                account: agent.map(|(_, row)| caption(row)),
                activity: activity(task.done, agent.map(|(_, row)| row)),
            });
        }
    }
    found
}

/// What this phone knows about the tasks from before.
#[derive(Default)]
pub(super) struct Memory {
    history: TaskHistory<Review>,
    /// How each one stood when its computer answered the last time.
    stood: BTreeMap<Review, TaskStatus>,
}

impl Memory {
    /// The tasks that need the person, those with a question first, and what
    /// is done `since` then. Both start with the latest one.
    pub fn follow(
        &mut self,
        mut tasks: Vec<Task>,
        clock: &Clock,
        since: u64,
    ) -> (Vec<Pending<Review>>, Vec<(Review, String)>) {
        let now = u64::try_from(clock.now).unwrap_or_default() * 1000;
        let mut stood = BTreeMap::new();
        for task in &mut tasks {
            // A computer that is away can't take back what it asked.
            if task.offline
                && let Some(before) = self.stood.get(&task.target)
            {
                task.activity.status = *before;
            }
            stood.insert(task.target.clone(), task.activity.status);
        }
        self.stood = stood;
        let rows = tasks.iter_mut();
        self.history.observe(
            rows.map(|task| (task.target.clone(), &mut task.activity)),
            now,
        );

        let done = tasks.iter().filter(|task| {
            task.activity.status == TaskStatus::Resolved && task.activity.updated_at >= since
        });
        let mut done: Vec<_> = done
            .map(|task| {
                (
                    task.activity.updated_at,
                    task.target.clone(),
                    task.title.clone(),
                )
            })
            .collect();
        done.sort_by_key(|(at, ..)| Reverse(*at));

        let mut waiting: Vec<_> = tasks
            .into_iter()
            .filter_map(|task| {
                let waits = match task.activity.status {
                    TaskStatus::NeedsInput => true,
                    TaskStatus::Ready => false,
                    _ => return None,
                };
                Some((waits, task.activity.moved_at, task))
            })
            .collect();
        waiting.sort_by_key(|(waits, at, _)| (!waits, Reverse(*at)));
        let waiting = waiting.into_iter().map(|(waits, _, task)| Pending {
            name: match &task.target {
                Review::Personal(id) => format!("phone-{id}"),
                Review::Shared(device, id) => format!("{device}-{id}"),
            },
            target: task.target,
            title: task.title,
            computer: task.computer,
            offline: task.offline,
            place: task.place,
            account: task.account,
            waits,
            carded: false,
        });
        let done = done.into_iter().map(|(_, target, title)| (target, title));
        (waiting.collect(), done.collect())
    }
}

/// What the Inbox lists under "Your turn", the latest first. An update whose
/// service nobody names is only in the Inbox.
pub(super) fn letters(feed: &Feed, clock: &Clock) -> Vec<Letter<LetterKey>> {
    let mut found = Vec::new();
    for (host, report) in feed.last() {
        let Report::Inbox(list) = report else {
            continue;
        };
        for item in list.items.iter().filter(|item| your_turn(item)) {
            let row = Row { host, data: item };
            let mut checks = list.checks.iter();
            let check = checks.find(|check| check.source == item.source);
            let Some(service) = row.service().or(check.map(|check| check.service)) else {
                continue;
            };
            let at = row.timestamp();
            let mut name = DefaultHasher::new();
            (host.id, at, &item.source, &item.title).hash(&mut name);
            if let Some(update) = item.access.as_ref().and_then(|access| access.target.update) {
                (update.job, update.published_run, update.index).hash(&mut name);
            }
            let letter = Letter {
                name: format!("{:x}", name.finish()),
                key: LetterKey {
                    host: host.id.into(),
                    access: item.access.clone(),
                },
                title: item.title.clone(),
                who: item.sender.clone(),
                place: item.channel.clone(),
                account: account(&item.source, Some(service)),
                service,
                due: item
                    .due
                    .as_deref()
                    .map(|words| due(words, clock.zone, clock.today())),
                text: item.next.clone(),
            };
            found.push((at, letter));
        }
    }
    found.sort_by_key(|(at, _)| Reverse(*at));
    let mut letters: Vec<Letter<_>> = found.into_iter().map(|(_, letter)| letter).collect();
    // A computer can report two updates that nothing tells apart.
    let mut known = BTreeMap::<String, usize>::new();
    for letter in &mut letters {
        let count = known.entry(letter.name.clone()).or_default();
        *count += 1;
        if *count > 1 {
            letter.name = format!("{}-{count}", letter.name);
        }
    }
    letters
}

/// The accounts that an agent can't read, because its last check failed or
/// its computer does not answer.
pub(super) fn problems(
    devices: &[(String, String)],
    services: &Services,
    agents: &Agents,
    now: Instant,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (id, _) in devices {
        let name = agents.host(id).name;
        let offline = agents.link(id, now) == DeviceLink::Offline;
        let mut lost = BTreeMap::<String, Vec<Service>>::new();
        for page in [Page::Inbox, Page::Meetings] {
            let feed = services.feed(page);
            let checks = feed.last().filter(|(host, _)| host.id == id);
            for check in checks.flat_map(|(_, report)| report.checks()) {
                let Some(text) = trouble(check, name).filter(|_| check.enabled && !offline) else {
                    continue;
                };
                problems.push(Problem {
                    name: format!("{id}/{}", check.source),
                    account: account(&check.source, Some(check.service)),
                    services: vec![check.service],
                    agent: String::new(),
                    host: name.to_owned(),
                    offline: false,
                    text,
                });
            }
            let away = feed.away().filter(|(host, _)| offline && host.id == id);
            for check in away
                .flat_map(|(_, checks)| checks)
                .filter(|check| check.enabled)
            {
                let account = account(&check.source, Some(check.service));
                let services = lost.entry(account).or_default();
                if !services.contains(&check.service) {
                    services.push(check.service);
                }
            }
        }
        problems.extend(lost.into_iter().map(|(account, services)| Problem {
            name: format!("{id}/{account}"),
            account,
            services,
            agent: String::new(),
            host: name.to_owned(),
            offline: true,
            text: format!("{name} is offline. Its updates show again when it is back online."),
        }));
    }
    problems
}

/// The meetings of today that have not ended.
pub(super) fn coming(feed: &Feed, clock: &Clock) -> Vec<(EventKey, Coming)> {
    let lists = feed.last().filter_map(|(host, report)| match report {
        Report::Meetings(list) => Some((host, list)),
        Report::Inbox(_) => None,
    });
    let mut found: Vec<(EventKey, Coming)> = Vec::new();
    for row in &Calendar::collect(lists).items {
        let event = &row.data;
        let Some(start) = event.start.filter(|at| clock.day(*at) == clock.today()) else {
            continue;
        };
        let minutes = event.minutes.unwrap_or_default();
        let minutes = u32::try_from(minutes).unwrap_or(u32::MAX);
        if start.saturating_add(i64::from(minutes) * 60) <= clock.now {
            continue;
        }
        let coming = Coming {
            title: event.title.clone(),
            start,
            minutes,
            account: account(&event.source, Some(Service::Calendar)),
        };
        // Two computers can read the same calendar.
        if found.iter().all(|(_, known)| *known != coming) {
            found.push((EventKey::for_event(row.host.id, event), coming));
        }
    }
    found
}

#[cfg(test)]
mod tests;
