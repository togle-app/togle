//! Schedules are owned by their execution host. Only use a current report
//! from that exact pairing, and never resubmit a write after a disconnect.
use crate::devices::PairedSessions;
use crate::tasks::{self, TaskDevice};
use eframe::egui;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::ui::schedule::paired::{self, Event, Schedules};
use togle_session::{
    Action, Reply, group_reports,
    schedules::{
        ManagedReply, Management, Outcome,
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
    ticket: Option<u64>,
    offline: bool,
}

impl Member {
    fn fresh(&self, now: Instant) -> Option<&Report> {
        self.checked
            .filter(|at| now.saturating_duration_since(*at) < TTL)?;
        self.report.as_ref()
    }
    fn refresh(&mut self) {
        self.ticket = None;
        self.checked = None;
        self.report = None;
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
    pub fn filter_tag(&mut self, ui: &mut egui::Ui) {
        let name = match self.filter.as_ref() {
            Some(TaskDevice::Local) => "This computer",
            Some(TaskDevice::Shared(key)) => self
                .members
                .get(key)
                .map_or("Unavailable device", |m| &m.name),
            None => return,
        };
        if tasks::clear_facet(ui, name, "device") {
            self.filter = None;
        }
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
                member.report = None;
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
                member.report = report;
                member.offline = false;
            } else {
                member.offline = true;
                member.report = None;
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
                    m.report = None;
                    m.offline = true;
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
    pub fn rows(&self) -> bool {
        let now = Instant::now();
        self.members.iter().any(|(key, m)| {
            self.matches(key)
                && m.fresh(now)
                    .is_some_and(|report| !report.scheduled.is_empty())
        })
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        query: &str,
        enabled: Option<bool>,
        local: paired::Local<'_>,
    ) -> Option<String> {
        let now = Instant::now();
        let reports = self
            .members
            .iter()
            .filter(|(key, _)| self.matches(key))
            .filter_map(|(key, m)| {
                let report = m.fresh(now)?;
                Some(paired::Report {
                    device: key,
                    name: &m.name,
                    server: m.server,
                    scheduled: &report.scheduled,
                    schedule_setup: report.schedule_setup.as_ref(),
                })
            })
            .collect::<Vec<_>>();
        if let Some(problem) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        if self.filter.is_none() && self.rows() {
            ui.strong("Other devices");
        }
        if self.action.is_some() {
            ui.weak("Waiting for the original device…");
        }
        let status = paired::Status {
            saving: self.action.is_some(),
            checking: self
                .members
                .iter()
                .any(|(key, m)| self.matches(key) && m.checked.is_none()),
            error: self.error.as_deref(),
            local: Some(local),
        };
        let event = self.panel.show(ui, &reports, query, enabled, &status);
        for (_, m) in self
            .members
            .iter()
            .filter(|(key, m)| self.matches(key) && m.offline)
        {
            ui.weak(format!("{} · Schedules unavailable", m.name));
        }
        match event? {
            Event::Here(prompt) => Some(prompt),
            Event::Change(scope, request) => {
                self.queued = Some((scope, request));
                ui.ctx().request_repaint();
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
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
