//! Schedules are owned by their execution host. Only use a current report
//! from that exact pairing, and never resubmit a write after a disconnect.
use super::{
    Standing,
    menu::{Can, Choice},
    removal,
};
use crate::devices::PairedSessions;
use crate::launcher::refresh;
use crate::tasks::{self, HERE, TaskDevice};
use eframe::egui;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::computers::routine,
    pages::jobs::{
        Change,
        older::Older,
        rules::{self, Resolved},
    },
    ui::{
        Symbol, menu_divider,
        schedule::{
            date_label,
            paired::{self, Event, Schedules, schedule_caption},
        },
    },
};
use togle_session::{
    Action, JobState, Reply, TaskAccount, group_reports,
    schedules::{
        Action as Command, Create, Details, Manage, Managed, ManagedReply, Management, Outcome,
        RunsQuery, ScheduleRef, Setup,
        remote::{Report, Request, Response},
    },
};

const REFRESH: Duration = Duration::from_secs(8);
const TTL: Duration = Duration::from_secs(24);
const IN_FLIGHT: usize = 3;
const CHANGED: &str = "Schedule access changed. Check the original device before trying again.";
const UNKNOWN: &str =
    "Could not confirm this change. Check Scheduled on the original device before trying again.";

const UNREAD_RUNS: &str = "Could not read the earlier runs. Try again.";
const NO_RUNS: &str = "This computer can no longer read the runs of this schedule.";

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

    /// The device answered. Without a report it shares no schedules any more.
    fn answered(&mut self, report: Option<Report>) {
        self.report = report;
        self.last = None;
        self.offline = false;
    }

    /// No answer came. The last rows stay and say so.
    fn lost(&mut self) {
        self.expire();
        self.offline = true;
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

    pub fn symbol(&self) -> Symbol {
        if self.entry.recent {
            Symbol::History
        } else if self.entry.job.details.is_none() {
            Symbol::Bot
        } else {
            Symbol::Clock
        }
    }

    /// When it runs, as for a schedule on this computer.
    pub fn detail(&self) -> String {
        let job = self.entry.job;
        let Some(details) = &job.details else {
            if !job.enabled {
                return "Paused".into();
            }
            let now = chrono::Utc::now().timestamp();
            return schedule_caption(true, job.next, job.state.as_deref(), now);
        };
        if self.entry.recent {
            let last = details.history.first();
            return last.map_or_else(String::new, |run| date_label(run.at, &details.timezone));
        }
        if !job.enabled {
            return "Paused".into();
        }
        routine(details.repeat, &details.time)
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
    /// What a computer keeps of the schedule that someone edits.
    draft: Option<(String, Managed, Option<Box<Create>>)>,
    /// The schedules of which someone looks at earlier runs, by the pairing
    /// and their number.
    older: BTreeMap<(String, u64), Past>,
}

/// The runs of one schedule as far back as someone looked.
struct Past {
    older: Older,
    /// The question for the next part, by its ticket.
    asked: Option<(u64, Request)>,
}

fn details(report: Option<&Report>, id: u64) -> Option<&Details> {
    let mut rows = report?
        .scheduled
        .iter()
        .filter_map(|job| job.details.as_ref());
    rows.find(|details| details.target.id == id)
}

/// A paired computer as a new schedule sees it.
pub(super) struct HostRow<'a> {
    pub pairing: &'a str,
    pub name: &'a str,
    /// It is a server, not another desktop.
    pub server: bool,
    pub offline: bool,
    /// None while it shares no way to make a schedule.
    pub setup: Option<&'a Setup>,
    pub schedules: usize,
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

/// Why a computer would refuse a schedule, in its words.
fn why(outcome: Outcome) -> String {
    outcome.check().err().unwrap_or(CHANGED).to_owned()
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
    let action = Action::StartPairedService {
        device: device.into(),
        scope: scope.into(),
        request: group_reports::Request::Schedule(request.clone()),
    };
    let Reply::DeviceReadTicket(id) = refresh::call(client, action).ok()? else {
        return None;
    };
    Some(id)
}

/// The name of this computer, when someone gave it one.
fn here(name: &str) -> &str {
    match name.trim() {
        "" => HERE,
        name => name,
    }
}

impl Group {
    pub fn editing(&self) -> bool {
        self.panel.editing() || self.action.is_some() || self.queued.is_some()
    }

    /// The computers that the list can be limited to, when there are several.
    pub fn filter_menu(&mut self, ui: &mut egui::Ui) {
        if !self.has_hosts() && self.filter.is_none() {
            return;
        }
        let hosts = self
            .members
            .iter()
            .map(|(key, m)| (key.as_str(), m.name.as_str()));
        let here = here(&self.computer);
        tasks::device_menu(ui, &mut self.filter, here, hosts);
        menu_divider(ui);
    }
    pub fn filter_name(&self) -> String {
        let name = match &self.filter {
            None => "All devices",
            Some(TaskDevice::Local) => here(&self.computer),
            Some(TaskDevice::Shared(key)) => match self.members.get(key) {
                Some(member) if member.offline => return format!("{} · Offline", member.name),
                Some(member) => &member.name,
                None => "Unavailable device",
            },
        };
        name.to_owned()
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
        let members = &self.members;
        self.older
            .retain(|(scope, _), _| members.contains_key(scope));
    }
    fn reset(&mut self, generation: u64) {
        self.generation = generation;
        self.members.clear();
        self.older.clear();
        if self.action.take().is_some() || self.queued.is_some() {
            self.error = Some(UNKNOWN.into());
        }
        self.queued = None;
        self.removing = None;
        self.draft = None;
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
            let reply = refresh::call(client, Action::DeviceRead { ticket: id }).ok();
            if matches!(reply, Some(Reply::DeviceReadPending)) {
                continue;
            }
            member.ticket = None;
            member.checked = Some(now);
            if let Some(Response::Report(report)) =
                result(reply, &member.device, key, &Request::List)
            {
                // What this computer may no longer see goes with the report.
                self.older.retain(|(scope, id), past| {
                    let now = details(report.as_ref(), *id);
                    scope != key || now.is_some_and(|now| past.older.follow(now))
                });
                member.answered(report);
            } else {
                member.lost();
            }
        }
        self.read_older(client);
        if let Some(job) = self.action.take() {
            let reply = self
                .members
                .get(&job.scope)
                .and_then(|_| refresh::call(client, Action::DeviceRead { ticket: job.id }).ok());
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
                    m.lost();
                }
            }
        }
        if self.generation != client.generation() {
            self.reset(client.generation());
        }
        if self.action.is_some()
            || self.members.values().any(|m| m.ticket.is_some())
            || self.older.values().any(|past| past.asked.is_some())
        {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// Asks a computer for the next part of the runs of a schedule.
    pub fn show_earlier(
        &mut self,
        client: &mut Client,
        scope: &str,
        id: u64,
    ) -> Result<(), String> {
        let member = self.members.get(scope).ok_or(CHANGED)?;
        let now = details(member.fresh(Instant::now()), id).ok_or(CHANGED)?;
        let past = self.older.entry((scope.to_owned(), id));
        let past = past.or_insert_with(|| Past {
            older: Older::new(now),
            asked: None,
        });
        if past.asked.is_some() || !past.older.more(now) {
            return Ok(());
        }
        let request = Request::Earlier(RunsQuery {
            target: now.target.clone(),
            before: past.older.next,
        });
        let ticket = start(client, &member.device, scope, &request).ok_or(UNREAD_RUNS)?;
        past.asked = Some((ticket, request));
        Ok(())
    }

    fn read_older(&mut self, client: &mut Client) {
        let asked = self.older.iter();
        let asked: Vec<_> = asked
            .filter_map(|(key, past)| Some((key.clone(), past.asked.as_ref()?.0)))
            .collect();
        for (key, ticket) in asked {
            let reply = refresh::call(client, Action::DeviceRead { ticket }).ok();
            if !matches!(reply, Some(Reply::DeviceReadPending)) {
                self.older_came(key, reply);
            }
        }
    }

    fn older_came(&mut self, key: (String, u64), reply: Option<Reply>) {
        let Some(past) = self.older.get_mut(&key) else {
            return;
        };
        let Some((_, request)) = past.asked.take() else {
            return;
        };
        let member = self.members.get(&key.0);
        match member.and_then(|member| result(reply, &member.device, &key.0, &request)) {
            Some(Response::Earlier(Some(runs))) => past.older.receive(&runs),
            Some(Response::Earlier(None)) => {
                self.older.remove(&key);
                self.error = Some(NO_RUNS.into());
            }
            _ => self.error = Some(UNREAD_RUNS.into()),
        }
    }

    /// The runs of a schedule once someone looks further back, and whether the
    /// next part is on its way.
    pub fn older(&self, scope: &str, id: u64) -> Option<(&Older, bool)> {
        let past = self.older.get(&(scope.to_owned(), id))?;
        Some((&past.older, past.asked.is_some()))
    }

    fn finish(&mut self, job: Submission, reply: Option<Reply>, now: Instant) {
        let Some(member) = self.members.get_mut(&job.scope) else {
            self.error = Some(UNKNOWN.into());
            return;
        };
        let response = result(reply, &member.device, &job.scope, &job.request);
        self.error = None;
        match response {
            // The page of the schedule asked for it, so no form opens.
            Some(Response::Managed(ManagedReply::Draft(draft)))
                if matches!(&self.draft, Some((scope, kept, None))
                    if *scope == job.scope
                        && matches!(&job.request, Request::Manage(req) if req.job.target == kept.target)) =>
            {
                if let Some((_, _, kept)) = &mut self.draft {
                    *kept = Some(draft);
                }
                return;
            }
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

    /// The computer behind a pairing.
    pub fn device_of(&self, pairing: &str) -> Option<&str> {
        let member = self.members.get(pairing)?;
        Some(&member.device)
    }

    pub fn is_server(&self, device: &str) -> bool {
        self.members
            .values()
            .any(|member| member.device == device && member.server)
    }

    /// The schedules of every paired computer, each with whether its report
    /// is a current one.
    pub fn all(&self) -> Vec<(Shown<'_>, bool)> {
        let waiting = self.action.is_some() || self.queued.is_some();
        let mut rows = Vec::new();
        for (report, current) in reports(&self.members, None, Instant::now()) {
            let ready = current && !waiting;
            for entry in paired::entries(&[report], "", None) {
                rows.push((Shown::new(entry, ready, false), current));
            }
        }
        rows
    }

    /// The paired computers, for a new schedule.
    pub fn hosts(&self) -> Vec<HostRow<'_>> {
        let now = Instant::now();
        let members = self.members.iter();
        members
            .map(|(pairing, member)| {
                let report = member.fresh(now);
                HostRow {
                    pairing,
                    name: &member.name,
                    server: member.server,
                    offline: member.offline,
                    setup: report.and_then(|report| report.schedule_setup.as_ref()),
                    schedules: report.map_or(0, |report| report.scheduled.len()),
                }
            })
            .collect()
    }

    fn setup(&self, scope: &str) -> Option<&Setup> {
        let report = self.members.get(scope)?.fresh(Instant::now())?;
        report.schedule_setup.as_ref()
    }

    /// Sends one request to a computer in the next frame.
    fn queue(&mut self, scope: &str, request: Request) -> Result<(), String> {
        if self.action.is_some() || self.queued.is_some() {
            return Err("Wait for the last change to finish.".into());
        }
        self.queued = Some((scope.to_owned(), request));
        Ok(())
    }

    /// Pauses, resumes, runs or removes one of a paired computer.
    pub fn act(&mut self, scope: &str, id: u64, change: &Change) -> Result<(), String> {
        const GONE: &str = "This task changed. Please try again.";
        let shown = self.entry(scope, id).ok_or(GONE)?;
        let entry = &shown.entry;
        let event = match change {
            Change::Run => entry.change(Command::Run),
            Change::Pause => entry.change(Command::Pause),
            Change::Resume => entry.change(Command::Resume),
            Change::Remove => entry.manage(Management::Remove),
            Change::Edit(_) | Change::FollowUp(_) => None,
        };
        let Some(Event::Change(scope, request)) = event else {
            return Err(CHANGED.into());
        };
        self.queue(&scope, request)
    }

    /// Asks a computer for what it keeps of one schedule.
    pub fn inspect(&mut self, scope: &str, id: u64) {
        let managed =
            self.entry(scope, id)
                .and_then(|shown| match shown.entry.manage(Management::Inspect) {
                    Some(Event::Change(_, Request::Manage(manage))) => Some(manage),
                    _ => None,
                });
        let Some(manage) = managed else {
            return;
        };
        let job = manage.job.clone();
        if self.queue(scope, Request::Manage(manage)).is_ok() {
            self.draft = Some((scope.to_owned(), job, None));
        }
    }

    /// What the computer said it keeps of this schedule.
    pub fn draft(&self, scope: &str, id: u64) -> Option<&Create> {
        let (kept, job, draft) = self.draft.as_ref()?;
        (kept == scope && job.target.id == id).then_some(draft.as_deref()?)
    }

    /// Saves new words and a new time for a schedule of a paired computer.
    pub fn save(&mut self, scope: &str, id: u64, found: &Resolved) -> Result<(), String> {
        const READING: &str = "Reading the schedule. Try again in a moment.";
        let (kept, job, draft) = self.draft.as_ref().ok_or(READING)?;
        if kept != scope || job.target.id != id {
            return Err(READING.into());
        }
        let mut save = draft.as_ref().ok_or(READING)?.as_ref().clone();
        save.title.clone_from(&found.title);
        save.instructions.clone_from(&found.instructions);
        save.first_day.clone_from(&found.day);
        save.time.clone_from(&found.at);
        save.repeat = found.repeat;
        let job = job.clone();
        let setup = self.setup(scope).ok_or(CHANGED)?;
        let manage = Manage {
            job,
            action: Management::Save(Box::new(save)),
        };
        manage.check(setup).map_err(why)?;
        self.queue(scope, Request::Manage(Box::new(manage)))?;
        self.draft = None;
        Ok(())
    }

    /// A new schedule on a paired computer.
    pub fn create(
        &mut self,
        scope: &str,
        found: &Resolved,
        account: TaskAccount,
    ) -> Result<(), String> {
        let setup = self.setup(scope).ok_or(CHANGED)?;
        let create = rules::paired_create(found, setup, account).ok_or(CHANGED)?;
        create.check(setup).map_err(why)?;
        self.queue(scope, Request::Create(Box::new(create)))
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
        let id = egui::Id::new(("remove-paired-schedule", &scope, target.id, target.version));
        let name = shown.entry.name;
        let words = format!("Future runs will stop. {name} keeps earlier results.");
        let question = removal::Removal {
            title: "Remove this schedule?",
            about: &shown.entry.job.title,
            words: &words,
            yes: "Remove schedule",
            ready: shown.can.remove.is_some_and(|(_, ready)| ready),
        };
        let Some(confirmed) = question.ask(ctx, id) else {
            return;
        };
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
    /// The list of tasks names a computer by its device, a schedule by the
    /// pairing with it.
    #[test]
    fn a_pairing_belongs_to_its_device() {
        let mut panel = JobPanel::default();
        let member = Member {
            device: "vps".into(),
            server: true,
            ..Member::default()
        };
        panel.group.members.insert("pairing".into(), member);
        let device = |name: &str| TaskDevice::Shared(name.into());
        assert!(panel.is_at(Some("pairing"), &device("vps")));
        assert!(!panel.is_at(Some("pairing"), &device("pairing")));
        assert!(!panel.is_at(Some("pairing"), &TaskDevice::Local));
        assert!(!panel.is_at(Some("former"), &device("vps")));
        assert!(panel.is_at(None, &TaskDevice::Local));
        assert!(!panel.is_at(None, &device("vps")));
        assert!(panel.group.is_server("vps") && !panel.group.is_server("pairing"));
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
            member.answered(report);
            panel.leave_empty_page();
        };
        // The next read begins, and the last answer stays on the page.
        panel.group.members.get_mut("pair").unwrap().refresh();
        panel.leave_empty_page();
        assert!(panel.reads() && panel.shown() == Some(&target));
        // JOB-08: the computer is away. Its schedule stays, and nobody can
        // change it until the next answer.
        let member = panel.group.members.get_mut("pair").unwrap();
        (member.checked, member.offline) = (Some(Instant::now()), false);
        member.lost();
        panel.leave_empty_page();
        assert_eq!(panel.shown(), Some(&target));
        let rows = reports(&panel.group.members, None, Instant::now());
        assert!(matches!(rows.as_slice(), [(report, false)] if report.scheduled.len() == 1));
        answer(&mut panel, None);
        assert!(!panel.reads() && panel.shown().is_none());
        // It returns to the same row. A narrow window stays with the list.
        let member = panel.group.members.get_mut("pair").unwrap();
        member.checked = Some(Instant::now());
        answer(&mut panel, Some(shared()));
        assert!(!panel.reads() && panel.shown() == Some(&target));
    }

    #[test]
    fn earlier_runs_of_a_paired_computer_come_in_parts_and_go_with_the_right() {
        use togle_session::schedules::{RunSummary, Runs};
        let run = |at| RunSummary {
            at,
            state: JobState::Finished,
        };
        let report = |runs: std::ops::Range<i64>| {
            let history: Vec<_> = runs.rev().map(run).collect();
            serde_json::from_value::<Report>(serde_json::json!({
                "scheduled": [{
                    "title": "Check the builds", "enabled": true, "next": 90, "state": null,
                    "details": {
                        "target": { "id": 1, "version": 1, "grant": "b".repeat(32) },
                        "repeat": "weekdays", "time": "09:00", "timezone": "UTC",
                        "history": history, "earlier": true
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
            report: Some(report(20..32)),
            ..Default::default()
        };
        panel.group.members.insert("pair".into(), member);
        let seen = |panel: &JobPanel| {
            let plan = panel.plans().pop().unwrap();
            (plan.runs.len(), plan.earlier, plan.reading)
        };
        assert_eq!(seen(&panel), (12, true, false));
        let key = || ("pair".to_owned(), 1);
        let ask = |panel: &mut JobPanel| {
            let member = &panel.group.members["pair"];
            let now = details(member.report.as_ref(), 1).unwrap();
            let past = panel.group.older.entry(key()).or_insert_with(|| Past {
                older: Older::new(now),
                asked: None,
            });
            let query = RunsQuery {
                target: now.target.clone(),
                before: past.older.next,
            };
            past.asked = Some((5, Request::Earlier(query)));
        };
        let part = |device: &str, runs| {
            Some(Reply::PairedService {
                device: device.into(),
                scope: "pair".into(),
                response: group_reports::Response::Schedule(Response::Earlier(runs)),
            })
        };
        let runs = |runs: std::ops::Range<i64>, next| {
            Some(Runs {
                runs: runs.rev().map(run).collect(),
                next,
            })
        };
        ask(&mut panel);
        assert_eq!(seen(&panel), (12, true, true));
        let came = part("lab", runs(8..20, Some(8)));
        panel.group.older_came(key(), came);
        assert_eq!(seen(&panel), (24, true, false));
        // Another computer can't answer for this one.
        ask(&mut panel);
        let came = part("other", runs(0..8, None));
        panel.group.older_came(key(), came);
        assert_eq!(seen(&panel), (24, true, false));
        assert_eq!(panel.group.error.take().as_deref(), Some(UNREAD_RUNS));
        ask(&mut panel);
        let came = part("lab", runs(0..8, None));
        panel.group.older_came(key(), came);
        assert_eq!(seen(&panel), (32, false, false));
        // Out of reach, the runs stay and nobody can ask for more.
        panel.group.older.get_mut(&key()).unwrap().older.next = Some(3);
        assert!(seen(&panel).1);
        panel.group.members.get_mut("pair").unwrap().lost();
        assert_eq!(seen(&panel), (32, false, false));
        // The right to read them is gone.
        let member = panel.group.members.get_mut("pair").unwrap();
        member.answered(Some(report(20..32)));
        ask(&mut panel);
        panel.group.older_came(key(), part("lab", None));
        assert!(panel.group.older.is_empty());
        assert_eq!(panel.group.error.as_deref(), Some(NO_RUNS));
    }

    /// CHK-09. The same number stands for another schedule on every computer.
    #[test]
    fn a_pause_goes_to_the_computer_of_the_schedule_and_to_no_other() {
        use togle_native_terminal::pages::jobs::Change;
        let report = |title: &str, grant: &str, version: u64, enabled: bool| {
            serde_json::from_value::<Report>(serde_json::json!({
                "scheduled": [{
                    "title": title, "enabled": enabled, "next": 90, "state": null,
                    "details": {
                        "target": { "id": 1, "version": version, "grant": grant.repeat(32) },
                        "repeat": "weekdays", "time": "16:30", "timezone": "Europe/Berlin",
                        "history": []
                    }
                }]
            }))
            .unwrap()
        };
        let mut group = Group::default();
        let mut pair = |scope: &str, name: &str, report| {
            let member = Member {
                device: name.to_lowercase(),
                name: name.into(),
                checked: Some(Instant::now()),
                report: Some(report),
                ..Default::default()
            };
            group.members.insert(scope.into(), member);
        };
        let remote = "Summarize release changes";
        pair("lab", "Lab", report("Check the builds", "a", 4, true));
        pair("remote", "Remote PC", report(remote, "b", 7, true));
        let seen = |group: &Group, scope: &str| {
            let shown = group.entry(scope, 1).unwrap();
            let entry = &shown.entry;
            let words = (entry.name.to_owned(), entry.job.title.clone());
            (words, shown.detail(), shown.can.turn)
        };
        let lab = seen(&group, "lab");
        let before = seen(&group, "remote");
        assert_eq!(before.0, ("Remote PC".to_owned(), remote.to_owned()));
        assert_eq!(before.2, Some((false, true)));
        for (change, action, version) in [
            (Change::Pause, Command::Pause, 7),
            (Change::Resume, Command::Resume, 8),
        ] {
            group.act("remote", 1, &change).unwrap();
            // Another change waits until its computer confirmed this one.
            assert!(group.act("lab", 1, &Change::Pause).is_err());
            let (scope, request) = group.queued.take().unwrap();
            assert_eq!(scope, "remote");
            let Request::Change(sent) = &request else {
                panic!("expected a change")
            };
            assert_eq!(sent.action, action);
            let target = (sent.target.id, sent.target.version, &*sent.target.grant);
            assert_eq!(target, (1, version, &*"b".repeat(32)));
            let job = Submission {
                id: 5,
                scope,
                request,
            };
            group.finish(job, Some(reply("remote pc", "remote")), Instant::now());
            assert!(group.error.is_none());
            // The confirmed state comes from that computer, not from here.
            assert!(!group.entry("remote", 1).unwrap().can.turn.unwrap().1);
            let paused = action == Command::Pause;
            let member = group.members.get_mut("remote").unwrap();
            member.checked = Some(Instant::now());
            member.answered(Some(report(remote, "b", version + 1, !paused)));
            let now = seen(&group, "remote");
            assert_eq!(now.0, before.0);
            assert_eq!(now.2, Some((paused, true)));
            if paused {
                assert_eq!(now.1, "Paused");
            } else {
                assert_eq!(now.1, before.1, "the time stays");
            }
            assert_eq!(seen(&group, "lab"), lab);
        }
        // Someone changed it there meanwhile, so an old page changes nothing.
        let old = Request::Change(togle_session::schedules::Change {
            target: ScheduleRef {
                id: 1,
                version: 7,
                grant: "b".repeat(32),
            },
            action: Command::Pause,
        });
        let member = &group.members["remote"];
        let rows = &member.report.as_ref().unwrap().scheduled;
        assert!(!old.current(rows, None));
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
