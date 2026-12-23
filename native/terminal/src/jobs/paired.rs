//! Schedules are owned by their execution host. Only use a current report
//! from that exact pairing, and never resubmit a write after a disconnect.
use super::{
    Standing,
    menu::{Can, Choice},
    removal,
};
use crate::devices::PairedSessions;
use crate::tasks::{self, Tag, TaskDevice};
use eframe::egui;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    Answer, Answers, Density, Icon, dialog,
    page::{ButtonStyle, Words},
    schedule::{
        date_label, local_stamp,
        paired::{self, Event, Schedules, schedule_caption},
        repeat_label, timing,
    },
    task_list::Sign,
};
use togle_session::{
    Action, JobState, Repeat, Reply, group_reports,
    schedules::{
        Action as Command, ManagedReply, Management, Outcome, ScheduleRef,
        remote::{Report, Request, Response},
    },
};

const REFRESH: Duration = Duration::from_secs(8);
const TTL: Duration = Duration::from_secs(24);
const IN_FLIGHT: usize = 3;
const CHANGED: &str = "Schedule access changed. Check the original device before trying again.";
const UNKNOWN: &str =
    "Could not confirm this change. Check Scheduled on the original device before trying again.";

#[derive(Default)]
struct Member {
    device: String,
    name: String,
    server: bool,
    checked: Option<Instant>,
    report: Option<Report>,
    /// What it sent before. The rows stay with it until the next answer. No
    /// request ever uses it.
    last: Option<Report>,
    ticket: Option<u64>,
    offline: bool,
}

impl Member {
    fn fresh(&self, now: Instant) -> Option<&Report> {
        self.checked
            .filter(|at| now.saturating_duration_since(*at) < TTL)?;
        self.report.as_ref()
    }

    /// The report for the list, and whether it is a current one.
    fn shown(&self, now: Instant) -> Option<(&Report, bool)> {
        let current = self.fresh(now).map(|report| (report, true));
        current.or_else(|| Some((self.report.as_ref().or(self.last.as_ref())?, false)))
    }

    fn expire(&mut self) {
        if let Some(report) = self.report.take() {
            self.last = Some(report);
        }
    }

    fn refresh(&mut self) {
        self.ticket = None;
        self.checked = None;
        self.expire();
    }

    fn answered(&mut self, report: Option<Report>, offline: bool) {
        self.report = report;
        self.last = None;
        self.offline = offline;
    }
}

/// A schedule of a paired device in the list and on its page.
pub(super) struct Shown<'a> {
    pub entry: paired::Entry<'a>,
    pub can: Can,
    /// A change waits for the answer of the device.
    saving: bool,
}

impl<'a> Shown<'a> {
    /// `ready` says that the report is current and no other change waits.
    fn new(entry: paired::Entry<'a>, ready: bool, saving: bool) -> Self {
        let Some(details) = &entry.job.details else {
            return Self {
                entry,
                can: Can::default(),
                saving,
            };
        };
        let state = details.availability(entry.job.enabled, entry.job.next);
        let free = ready && !state.busy;
        let next = if state.enabled {
            Command::Pause
        } else {
            Command::Resume
        };
        let can = Can {
            run: (!state.consumed).then_some(ready && entry.allows(Command::Run)),
            turn: (!state.consumed).then_some((!state.enabled, ready && entry.allows(next))),
            edit: (entry.managed() && !state.consumed).then_some(free),
            remove: entry.managed().then_some(("Remove schedule", free)),
        };
        Self { entry, can, saving }
    }

    pub fn target(&self) -> Option<&ScheduleRef> {
        Some(&self.entry.job.details.as_ref()?.target)
    }

    pub fn id(&self) -> Option<u64> {
        Some(self.target()?.id)
    }

    fn latest(&self) -> Option<JobState> {
        let details = self.entry.job.details.as_ref()?;
        details.history.first().map(|run| run.state)
    }

    pub fn sign(&self) -> Sign {
        Sign::Icon(if self.entry.recent {
            Icon::History
        } else if self.entry.job.enabled {
            Icon::Clock
        } else {
            Icon::Pause
        })
    }

    /// When it runs, as for a schedule on this computer.
    pub fn detail(&self) -> String {
        let job = self.entry.job;
        let now = chrono::Utc::now();
        let Some(details) = &job.details else {
            if !job.enabled {
                return String::new();
            }
            let state = job.state.as_deref();
            return schedule_caption(true, job.next, state, now.timestamp());
        };
        if self.entry.recent {
            let last = details.history.first();
            return last.map_or_else(String::new, |run| date_label(run.at, &details.timezone));
        }
        let timing = if details.repeat == Repeat::Every30Minutes {
            repeat_label(details.repeat).to_owned()
        } else {
            timing(details.repeat, &details.time)
        };
        let next = job.next.filter(|_| job.enabled);
        let Some(next) = next.and_then(|at| local_stamp(at, &details.timezone)) else {
            return timing;
        };
        let today = now.with_timezone(&next.timezone()).date_naive();
        let next = super::soon(next, details.repeat, Some(today));
        format!("{timing} · {next}")
    }

    pub fn standing(&self) -> Option<Standing> {
        if self.saving {
            return Some(Standing::Saving);
        }
        Standing::schedule(self.entry.job.enabled, self.entry.recent, self.latest())
    }
}

struct Submission {
    id: u64,
    scope: String,
    request: Request,
}
#[derive(Default)]
pub(super) struct Group {
    /// This computer's own name.
    pub computer: String,
    generation: u64,
    members: BTreeMap<String, Member>,
    pub panel: Schedules,
    pub filter: Option<TaskDevice>,
    action: Option<Submission>,
    error: Option<String>,
    queued: Option<(String, Request)>,
    /// The one that someone wants to remove, in the version that they saw.
    removing: Option<(String, ScheduleRef)>,
}

/// The reports that the list shows, each with whether it is a current one.
fn reports<'a>(
    members: &'a BTreeMap<String, Member>,
    filter: Option<&TaskDevice>,
    now: Instant,
) -> Vec<(paired::Report<'a>, bool)> {
    let wanted = |key: &str| match filter {
        Some(TaskDevice::Shared(selected)) => selected == key,
        Some(TaskDevice::Local) => false,
        None => true,
    };
    let members = members.iter().filter(|(key, _)| wanted(key));
    let reports = members.filter_map(|(key, member)| {
        let (report, current) = member.shown(now)?;
        let shown = paired::Report {
            device: key,
            name: &member.name,
            server: member.server,
            scheduled: &report.scheduled,
            schedule_setup: report.schedule_setup.as_ref().filter(|_| current),
        };
        Some((shown, current))
    });
    reports.collect()
}

fn target(request: &Request) -> Option<&ScheduleRef> {
    match request {
        Request::Change(change) => Some(&change.target),
        Request::Manage(manage) => Some(&manage.job.target),
        _ => None,
    }
}

fn result(reply: Option<Reply>, device: &str, scope: &str, request: &Request) -> Option<Response> {
    match reply? {
        Reply::PairedService {
            device: id,
            scope: pair,
            response: group_reports::Response::Schedule(response),
        } if device == id && scope == pair && request.accepts(&response) => Some(response),
        _ => None,
    }
}
fn start(client: &mut Client, device: &str, scope: &str, request: &Request) -> Option<u64> {
    let Reply::DeviceReadTicket(id) = client
        .call(Action::StartPairedService {
            device: device.into(),
            scope: scope.into(),
            request: group_reports::Request::Schedule(request.clone()),
        })
        .ok()?
    else {
        return None;
    };
    Some(id)
}

impl Group {
    pub fn editing(&self) -> bool {
        self.panel.editing() || self.action.is_some() || self.queued.is_some()
    }

    pub fn filter_menu(&mut self, ui: &mut egui::Ui) {
        if !self.has_hosts() && self.filter.is_none() {
            return;
        }
        let hosts = self
            .members
            .iter()
            .map(|(key, m)| (key.as_str(), m.name.as_str()));
        tasks::device_menu(ui, &mut self.filter, hosts);
    }
    pub fn filter_tag(&self) -> Option<Tag> {
        let name = match self.filter.as_ref()? {
            TaskDevice::Local => "This computer",
            TaskDevice::Shared(key) => self
                .members
                .get(key)
                .map_or("Unavailable device", |m| &m.name),
        };
        Some((name.to_owned(), "device"))
    }
    pub fn local(&self) -> bool {
        !matches!(self.filter, Some(TaskDevice::Shared(_)))
    }
    fn matches(&self, key: &str) -> bool {
        match &self.filter {
            Some(TaskDevice::Shared(selected)) => selected == key,
            Some(TaskDevice::Local) => false,
            None => true,
        }
    }
    pub fn can_start(&self, local: bool) -> bool {
        match &self.filter {
            Some(TaskDevice::Local) => local,
            Some(TaskDevice::Shared(key)) => self.members.contains_key(key),
            None => local || self.has_hosts(),
        }
    }
    pub fn start(&mut self) {
        let chosen = match self.filter.as_ref() {
            Some(TaskDevice::Shared(key)) => Some(key.clone()),
            _ => None,
        };
        self.panel.propose(chosen, String::new());
    }
    pub fn has_hosts(&self) -> bool {
        !self.members.is_empty()
    }

    fn sync_members(&mut self, directory: &PairedSessions, active: bool) {
        self.members.retain(|scope, member| {
            directory
                .worker_hosts()
                .any(|(host, key)| key == scope && host.device == member.device)
        });
        if active {
            for (host, key) in directory.worker_hosts() {
                let m = self.members.entry(key.to_owned()).or_default();
                m.name.clone_from(&host.name);
                m.device.clone_from(&host.device);
                m.server = host.server;
            }
        }
    }
    fn reset(&mut self, generation: u64) {
        self.generation = generation;
        self.members.clear();
        self.panel.close_menu();
        if self.action.take().is_some() || self.queued.is_some() {
            self.error = Some(UNKNOWN.into());
        }
        self.queued = None;
        self.removing = None;
    }

    pub fn sync(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        directory: &PairedSessions,
        active: bool,
    ) {
        self.computer = directory.computer().to_owned();
        if self.generation != client.generation() || !client.supports_paired_schedules() {
            self.reset(client.generation());
        }
        if !client.supports_paired_schedules() || (!active && self.members.is_empty()) {
            return;
        }
        let now = Instant::now();
        self.sync_members(directory, active);
        for (key, member) in &mut self.members {
            if member.fresh(now).is_none() {
                member.expire();
            }
            let Some(id) = member.ticket else { continue };
            let reply = client.call(Action::DeviceRead { ticket: id }).ok();
            if matches!(reply, Some(Reply::DeviceReadPending)) {
                continue;
            }
            member.ticket = None;
            member.checked = Some(now);
            if let Some(Response::Report(report)) =
                result(reply, &member.device, key, &Request::List)
            {
                member.answered(report, false);
            } else {
                member.answered(None, true);
            }
        }
        if let Some(job) = self.action.take() {
            let reply = self
                .members
                .get(&job.scope)
                .and_then(|_| client.call(Action::DeviceRead { ticket: job.id }).ok());
            if matches!(reply, Some(Reply::DeviceReadPending)) {
                self.action = Some(job);
            } else {
                self.finish(job, reply, now);
            }
        }
        if active && self.generation == client.generation() {
            let open = self.members.values().filter(|m| m.ticket.is_some()).count();
            let mut due = self
                .members
                .iter()
                .filter(|(scope, m)| {
                    m.ticket.is_none()
                        && self
                            .action
                            .as_ref()
                            .is_none_or(|a| a.scope.as_str() != scope.as_str())
                })
                .filter_map(|(key, m)| {
                    let offer = m
                        .fresh(now)
                        .and_then(|r| r.schedule_setup.as_ref())
                        .filter(|o| {
                            self.matches(key)
                                && self.panel.reviewing(key, &m.name, m.server, &o.grant)
                        });
                    let interval = if offer.is_some_and(|o| o.can_refresh || o.reading) {
                        Duration::from_secs(1)
                    } else {
                        REFRESH
                    };
                    if m.checked
                        .is_some_and(|at| now.saturating_duration_since(at) < interval)
                    {
                        return None;
                    }
                    let request = offer.filter(|o| o.can_refresh).map_or(Request::List, |o| {
                        Request::Review {
                            grant: o.grant.clone(),
                        }
                    });
                    Some((key.clone(), m.checked, !m.server, request))
                })
                .collect::<Vec<_>>();
            due.sort_by_key(|(_, checked, desktop, _)| (*checked, *desktop));
            for (key, _, _, request) in due.into_iter().take(IN_FLIGHT.saturating_sub(open)) {
                let Some(m) = self.members.get_mut(&key) else {
                    continue;
                };
                m.ticket = start(client, &m.device, &key, &request);
                if m.ticket.is_none() {
                    m.checked = Some(now);
                    m.answered(None, true);
                }
            }
        }
        if self.generation != client.generation() {
            self.reset(client.generation());
        }
        if self.action.is_some() || self.members.values().any(|m| m.ticket.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn finish(&mut self, job: Submission, reply: Option<Reply>, now: Instant) {
        let Some(member) = self.members.get_mut(&job.scope) else {
            self.error = Some(UNKNOWN.into());
            return;
        };
        let response = result(reply, &member.device, &job.scope, &job.request);
        self.error = None;
        match response {
            Some(Response::Managed(ManagedReply::Draft(draft))) => {
                if let Request::Manage(req) = job.request
                    && matches!(req.action, Management::Inspect)
                    && member
                        .fresh(now)
                        .and_then(|r| r.schedule_setup.as_ref())
                        .is_some_and(|offer| req.job.current(offer) && draft.check(offer).is_ok())
                    && self.panel.edit(job.scope, req.job, *draft)
                {
                    return;
                }
                self.error = Some(CHANGED.into());
            }
            Some(Response::Changed(status) | Response::Managed(ManagedReply::Done(status))) => {
                if let Err(message) = status.check() {
                    self.error = Some(message.into());
                } else if status == Outcome::Saved {
                    self.panel.saved(&job.scope);
                }
            }
            _ => self.error = Some(UNKNOWN.into()),
        }
        member.refresh();
    }

    pub fn submit(&mut self, client: &mut Client) {
        let Some((scope, request)) = self.queued.take() else {
            return;
        };
        if self.action.is_some()
            || self.generation != client.generation()
            || !client.supports_paired_schedules()
        {
            self.error = Some(CHANGED.into());
            return;
        }
        let Some(m) = self.members.get_mut(&scope) else {
            self.error = Some(CHANGED.into());
            return;
        };
        if !m
            .fresh(Instant::now())
            .is_some_and(|r| request.current(&r.scheduled, r.schedule_setup.as_ref()))
        {
            self.error = Some(CHANGED.into());
            m.refresh();
            return;
        }
        // A list requested before this click cannot publish after the receipt.
        m.ticket = None;
        if let Some(id) = start(client, &m.device, &scope, &request) {
            self.action = Some(Submission { id, scope, request });
            self.error = None;
        } else {
            m.refresh();
            self.error = Some(UNKNOWN.into());
        }
    }

    fn found(
        &self,
        filter: Option<&TaskDevice>,
        query: &str,
        enabled: Option<bool>,
    ) -> Vec<Shown<'_>> {
        let waiting = self.action.is_some() || self.queued.is_some();
        let changes = |entry: &paired::Entry<'_>| {
            let details = entry.job.details.as_ref();
            let request = match (&self.action, &self.queued) {
                (Some(sent), _) => Some((&sent.scope, &sent.request)),
                (None, Some((scope, request))) => Some((scope, request)),
                (None, None) => None,
            };
            details.is_some_and(|details| {
                request.is_some_and(|(scope, request)| {
                    scope == entry.device && target(request) == Some(&details.target)
                })
            })
        };
        let mut rows = Vec::new();
        for (report, current) in reports(&self.members, filter, Instant::now()) {
            let ready = current && !waiting;
            for entry in paired::entries(&[report], query, enabled) {
                let saving = changes(&entry);
                rows.push(Shown::new(entry, ready, saving));
            }
        }
        rows
    }

    /// The schedules in the list. `query` is in lower case.
    pub fn entries(&self, query: &str, enabled: Option<bool>) -> Vec<Shown<'_>> {
        self.found(self.filter.as_ref(), query, enabled)
    }

    pub fn entry(&self, scope: &str, id: u64) -> Option<Shown<'_>> {
        let device = TaskDevice::Shared(scope.to_owned());
        let mut rows = self.found(Some(&device), "", None).into_iter();
        rows.find(|shown| shown.id() == Some(id))
    }

    /// The devices in the list that do not answer.
    pub fn unavailable(&self) -> impl Iterator<Item = &str> {
        let members = self.members.iter();
        let away = members.filter(|(key, member)| self.matches(key) && member.offline);
        away.map(|(_, member)| member.name.as_str())
    }

    pub fn choose(&mut self, scope: &str, id: u64, choice: Choice) {
        let Some(shown) = self.entry(scope, id) else {
            return;
        };
        let entry = &shown.entry;
        let event = match choice {
            Choice::Run => entry.change(Command::Run),
            Choice::Turn(true) => entry.change(Command::Resume),
            Choice::Turn(false) => entry.change(Command::Pause),
            Choice::Edit => entry.manage(Management::Inspect),
            Choice::Remove => {
                let details = entry.job.details.as_ref();
                let target = details.map(|details| details.target.clone());
                self.removing = target.map(|target| (scope.to_owned(), target));
                return;
            }
        };
        if let Some(Event::Change(scope, request)) = event {
            self.queued = Some((scope, request));
        }
    }

    /// Asks before a schedule leaves its device.
    pub fn confirm(&mut self, ctx: &egui::Context) {
        let Some((scope, target)) = self.removing.clone() else {
            return;
        };
        let shown = self.entry(&scope, target.id);
        let Some(shown) = shown.filter(|shown| shown.target() == Some(&target)) else {
            self.removing = None;
            self.error = Some(removal::CHANGED.into());
            return;
        };
        let density = Density::Desktop;
        let ready = shown.can.remove.is_some_and(|(_, ready)| ready);
        let id = egui::Id::new(("remove-paired-schedule", &scope, target.id, target.version));
        let asked = dialog(ctx, id, density, |ui| {
            Words::Title.show(ui, density, "Remove this schedule?");
            Words::Body.show(ui, density, &shown.entry.job.title);
            let name = shown.entry.name;
            let text = format!("Future runs will stop. {name} keeps earlier results.");
            Words::Note.show(ui, density, text);
            Answers::new("Remove schedule", ButtonStyle::Danger)
                .enabled(ready)
                .show(ui, density)
        });
        let closed = asked.should_close();
        if !closed && asked.inner.is_none() {
            return;
        }
        let confirmed = !closed && asked.inner == Some(Answer::Confirm);
        let event = shown.entry.manage(Management::Remove);
        self.removing = None;
        if let Some(Event::Change(scope, request)) = event.filter(|_| confirmed) {
            self.queued = Some((scope, request));
        }
        ctx.request_repaint();
    }

    /// The steps to a new schedule. Returns the words of one that belongs on
    /// this computer.
    pub fn steps(&mut self, ctx: &egui::Context, local: paired::Local<'_>) -> Option<String> {
        let checking = |(key, m): (&String, &Member)| self.matches(key) && m.checked.is_none();
        let status = paired::Status {
            saving: self.action.is_some(),
            checking: self.members.iter().any(checking),
            error: self.error.as_deref(),
            local: Some(local),
        };
        let reports: Vec<_> = reports(&self.members, self.filter.as_ref(), Instant::now())
            .into_iter()
            .filter(|(_, current)| *current)
            .map(|(report, _)| report)
            .collect();
        match self.panel.steps(ctx, &reports, &status)? {
            Event::Here(prompt) => Some(prompt),
            Event::Change(scope, request) => {
                self.queued = Some((scope, request));
                ctx.request_repaint();
                None
            }
        }
    }

    /// What went wrong. An open draft says it itself.
    pub fn take_error(&mut self) -> Option<String> {
        let error = self.error.take()?;
        (!self.panel.editing()).then_some(error)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{JobPanel, Target};
    use super::*;
    use togle_session::schedules::{Action as Command, Change, ScheduleRef};

    fn reply(device: &str, scope: &str) -> Reply {
        Reply::PairedService {
            device: device.into(),
            scope: scope.into(),
            response: group_reports::Response::Schedule(Response::Changed(Outcome::Saved)),
        }
    }
    fn action() -> Submission {
        Submission {
            id: 5,
            scope: "former".into(),
            request: Request::Change(Change {
                target: ScheduleRef {
                    id: 1,
                    version: 3,
                    grant: "b".repeat(32),
                },
                action: Command::Pause,
            }),
        }
    }
    #[test]
    fn delayed_receipt_must_match_both_the_device_and_its_current_pairing() {
        let req = &action().request;
        for (device, key) in [("lab", "new"), ("pc", "former")] {
            assert!(result(Some(reply(device, key)), "lab", "former", req).is_none());
        }
        assert!(matches!(
            result(Some(reply("lab", "former")), "lab", "former", req),
            Some(Response::Changed(Outcome::Saved))
        ));
        assert!(
            result(
                Some(reply("lab", "former")),
                "lab",
                "former",
                &Request::List
            )
            .is_none()
        );
    }
    #[test]
    fn a_schedule_that_its_device_withdraws_leaves_no_page() {
        let shared = || {
            serde_json::from_value::<Report>(serde_json::json!({
                "scheduled": [{
                    "title": "Check the builds", "enabled": true, "next": 90, "state": null,
                    "details": {
                        "target": { "id": 1, "version": 1, "grant": "b".repeat(32) },
                        "repeat": "weekdays", "time": "09:00", "timezone": "UTC", "history": []
                    }
                }]
            }))
            .unwrap()
        };
        let mut panel = JobPanel::default();
        let member = Member {
            device: "lab".into(),
            name: "Lab".into(),
            checked: Some(Instant::now()),
            report: Some(shared()),
            ..Default::default()
        };
        panel.group.members.insert("pair".into(), member);
        let target = Target::Paired("pair".into(), 1);
        panel.select(target.clone());
        let answer = |panel: &mut JobPanel, report| {
            let member = panel.group.members.get_mut("pair").unwrap();
            member.answered(report, false);
            panel.leave_empty_page();
        };
        // The next read begins, and the last answer stays on the page.
        panel.group.members.get_mut("pair").unwrap().refresh();
        panel.leave_empty_page();
        assert!(panel.reads() && panel.shown() == Some(&target));
        answer(&mut panel, None);
        assert!(!panel.reads() && panel.shown().is_none());
        // It returns to the same row. A narrow window stays with the list.
        let member = panel.group.members.get_mut("pair").unwrap();
        member.checked = Some(Instant::now());
        answer(&mut panel, Some(shared()));
        assert!(!panel.reads() && panel.shown() == Some(&target));
    }

    #[test]
    fn expired_report_and_changed_pairing_cannot_move_a_filter_or_retry_a_write() {
        let now = Instant::now();
        let mut group = Group::default();
        let member = Member {
            device: "lab".into(),
            name: "Work".into(),
            checked: Some(now),
            report: Some(Report {
                scheduled: Vec::new(),
                schedule_setup: None,
            }),
            ..Default::default()
        };
        assert!(member.fresh(now).is_some());
        assert!(member.fresh(now + TTL).is_none());
        group.members.insert("former".into(), member);
        group.filter = Some(TaskDevice::Shared("former".into()));
        group.action = Some(action());
        assert!(group.editing());
        group.reset(7);
        group.members.insert(
            "new".into(),
            Member {
                device: "lab".into(),
                name: "Work".into(),
                ..Default::default()
            },
        );
        assert_eq!(group.error.as_deref(), Some(UNKNOWN));
        assert!(!group.matches("new") && !group.local() && !group.can_start(true));
        assert!(group.queued.is_none() && group.action.is_none());
    }
}
