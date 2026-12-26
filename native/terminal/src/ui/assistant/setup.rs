//! Shared review for a strictly scoped background check. The phone and
//! desktop drive exactly the same state machine with different transports.
use crate::ui::Density;
use egui::Ui;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_session::{
    Service,
    github::GithubCli,
    group_reports::Page,
    service_agents::{Candidate, Change, Report, Request, Response, State},
};

#[cfg(test)]
mod tests;
mod view;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion(String);
impl From<Page> for Suggestion {
    fn from(page: Page) -> Self {
        Self(
            match page {
                Page::Inbox => "Help me set up an email agent",
                Page::Meetings => "Help me set up my calendar",
            }
            .into(),
        )
    }
}

impl Suggestion {
    /// Propose a service and a display name only. No remote report, worker,
    /// timestamp, private profile name or grant goes into a model prompt.
    pub fn manage(service: Service, host: Option<&str>) -> Option<Self> {
        use togle_session::geni_workspace::commands::{service_host, service_plan};
        let name = host.unwrap_or("this computer");
        if togle_session::credentials::redacted(name, 120) != name {
            return None;
        }
        let text = format!("Manage my {} checks on {name}", service.label());
        let target = service_host(&text)?;
        if togle_session::credentials::contains_secret(name)
            || target.label() != name
            || service_plan(&text)? != [service]
            || (host.is_some()
                && (target.matches("", true, false) || target.matches("", false, true)))
        {
            return None;
        }
        Some(Self(text))
    }
}

impl Suggestion {
    /// The checks of one account on one computer. Geni opens exactly these,
    /// so the words name nothing else.
    pub fn review(service: Service, account: &str, host: &str) -> Option<Self> {
        use togle_session::credentials::{contains_secret, redacted};
        let text = format!("Review {account} {} checks on {host}", service.label());
        let read = super::commands::Source::said(&text)?;
        let same = read.service == service
            && read.account == account
            && read.computer.as_deref() == Some(host);
        let kept = [account, host].iter().all(|name| {
            !name.is_empty() && redacted(name, 120) == **name && !contains_secret(name)
        });
        (same && kept).then_some(Self(text))
    }
}

pub fn prefill(draft: &mut super::PromptDraft, suggestion: impl Into<Suggestion>) -> bool {
    if !draft.is_empty() {
        return false;
    }
    draft.text = suggestion.into().0;
    true
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// The empty ID is reserved for the desktop's local IPC connection.
    pub id: String,
    pub name: String,
    pub server: bool,
    pub scope: String,
}
impl Host {
    pub fn local(folder: &str) -> Self {
        Self {
            id: String::new(),
            name: "This computer".into(),
            server: false,
            scope: folder.into(),
        }
    }
}
#[derive(Debug, Clone)]
pub struct Query {
    pub host: Host,
    pub request: Request,
}
#[derive(Default)]
struct Source {
    retry: bool,
    at: Option<Instant>,
    report: Option<Report>,
    failure: Option<&'static str>,
}
const TTL: Duration = Duration::from_secs(24);
impl Source {
    fn due(&self, now: Instant) -> bool {
        self.at.is_none_or(|at| {
            let urgent = self.report.as_ref().is_some_and(|r| {
                r.reading
                    || r.cli == Some(GithubCli::Looking)
                    || r.choices.iter().any(|c| c.state == State::Checking)
            });
            let refresh = if urgent {
                Duration::from_millis(1200)
            } else {
                Duration::from_secs(15)
            };
            now.saturating_duration_since(at) >= refresh
        })
    }
    fn current(&self, now: Instant) -> Option<&Report> {
        self.at
            .filter(|at| now.saturating_duration_since(*at) < TTL)?;
        self.report.as_ref()
    }
}

/// Whether a new check can read through the GitHub CLI of this computer.
fn offers_cli(report: &Report) -> bool {
    let mut choices = report.choices.iter();
    choices.any(|one| one.github.is_some() && one.state == State::Available)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pick {
    id: String,
    worker: String,
}
#[derive(Default)]
pub struct Panel {
    service: Option<Service>,
    plan: Vec<Service>,
    guide: bool,
    hosts: Vec<Host>,
    sources: BTreeMap<String, Source>,
    preferred: Option<togle_session::geni_workspace::HostPreference>,
    pending: Option<Query>,
    selection: Option<Pick>,
    choosing: bool,
    // A lost selection can reopen the picker. Only an explicit user action
    // may widen the set of hosts that receive a request for profile details.
    all_hosts: bool,
    status: Option<String>,
    completed: Option<Change>,
    // A tap may coincide with a background read on the phone. Keep the
    // exact request the user approved, never a newly fetched offer.
    reviewed: Option<(Pick, Query, Instant)>,
}

impl Panel {
    pub fn open(&mut self, service: Service, prompt: &str) {
        let plan = togle_session::geni_workspace::commands::service_plan(prompt)
            .filter(|list| list.first() == Some(&service))
            .unwrap_or_else(|| vec![service]);
        *self = Self {
            plan,
            service: Some(service),
            preferred: togle_session::geni_workspace::commands::service_host(prompt),
            ..Self::default()
        };
    }
    fn choose_service(&mut self, service: Service) {
        if self.guide
            || self.writing()
            || self.waiting()
            || self.service == Some(service)
            || !self.plan.contains(&service)
        {
            return;
        }
        // Grants, account identity and pending approvals never carry over to
        // another service, even when both checks run on the same computer.
        self.service = Some(service);
        self.selection = None;
        self.choosing = false;
        self.all_hosts = false;
        self.refresh();
    }
    pub fn guide(&mut self) {
        *self = Self {
            guide: true,
            ..Self::default()
        };
    }
    /// The service that this page connects.
    pub fn service(&self) -> Option<Service> {
        self.service
    }
    pub fn guide_open(&self) -> bool {
        self.guide
    }
    pub fn standalone_guide(&self) -> bool {
        self.service.is_none()
    }
    pub fn go_back(&mut self) {
        if self.writing() {
            return;
        }
        if self.guide && self.service.is_some() {
            self.guide = false
        } else {
            self.close()
        }
    }
    pub fn shown(&self) -> bool {
        self.guide || self.service.is_some()
    }
    pub fn writing(&self) -> bool {
        self.reviewed.is_some()
            || self
                .pending
                .as_ref()
                .is_some_and(|q| q.request.confirm.is_some())
    }
    pub fn close(&mut self) {
        *self = Self::default();
    }
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }
    pub fn roster(&mut self, mut hosts: Vec<Host>) {
        if !self.shown() {
            return;
        }
        let names = togle_session::DisplayNames::devices(hosts.iter().map(|h| (&h.id, &h.name)));
        for host in &mut hosts {
            host.name = names.display(&host.id, &host.name).to_owned();
        }
        hosts.sort_by(|a, b| (!a.server, &a.name, &a.id).cmp(&(!b.server, &b.name, &b.id)));
        if self.hosts == hosts {
            return;
        }
        let same = |id: &str| {
            self.hosts
                .iter()
                .find(|h| h.id == id)
                .is_some_and(|old| hosts.contains(old))
        };
        self.sources.retain(|id, _| same(id));
        if self.selection.as_ref().is_some_and(|p| !same(&p.id)) {
            self.status =
                Some("The selected device changed. Review its access before trying again.".into());
            self.selection = None;
            self.completed = None;
            self.reviewed = None;
            self.choosing = true;
        }
        for host in &hosts {
            self.sources.entry(host.id.clone()).or_default();
        }
        self.hosts = hosts;
    }
    fn option<'a>(
        &'a self,
        pick: &Pick,
        now: Instant,
    ) -> Option<(&'a Host, &'a Report, &'a Candidate)> {
        let host = self.hosts.iter().find(|h| h.id == pick.id)?;
        let report = self.sources.get(&host.id)?.current(now)?;
        let worker = report.choices.iter().find(|c| c.key == pick.worker)?;
        Some((host, report, worker))
    }
    fn requested_host(&self, host: &Host, geni: &str) -> bool {
        self.all_hosts
            || self
                .preferred
                .as_ref()
                .is_none_or(|p| p.matches(&host.name, host.server, host.id == geni))
    }

    fn checking_hosts(&self, geni: &str) -> bool {
        self.hosts
            .iter()
            .filter(|h| self.requested_host(h, geni))
            .any(|h| self.sources.get(&h.id).is_none_or(|s| s.at.is_none()))
    }
    fn show_all(&mut self) {
        self.choosing = true;
        self.all_hosts = true;
    }
    fn recommend(&self, now: Instant, geni: &str) -> Option<Pick> {
        if self.checking_hosts(geni) {
            return None;
        }
        let mut choices = Vec::new();
        // Which source a new check of GitHub reads is a choice of the person.
        let mut sources = false;
        for host in &self.hosts {
            if !self.requested_host(host, geni) {
                continue;
            }
            let Some(report) = self.sources.get(&host.id).and_then(|s| s.current(now)) else {
                continue;
            };
            if report.reading || report.cli == Some(GithubCli::Looking) {
                return None;
            }
            sources |= offers_cli(report);
            for worker in &report.choices {
                if worker.state == State::Available && !worker.ready {
                    continue;
                }
                let priority = match worker.state {
                    State::Available if host.server => 1,
                    State::Available if host.id == geni => 2,
                    State::Available => 3,
                    _ => 0, // Review existing work before creating a second connection.
                };
                choices.push((
                    priority,
                    Pick {
                        id: host.id.clone(),
                        worker: worker.key.clone(),
                    },
                ));
            }
        }
        choices.sort_by_key(|(rank, _)| *rank);
        let first = choices.first()?;
        if sources && first.0 > 0 {
            return None;
        }
        if choices.get(1).is_some_and(|c| c.0 == first.0) {
            return None;
        }
        Some(first.1.clone())
    }
    fn refresh(&mut self) {
        for source in self.sources.values_mut() {
            *source = Source::default();
        }
        self.status = None;
        self.reviewed = None;
        self.completed = None;
    }
    fn next(&mut self, now: Instant, geni: &str) -> Option<Query> {
        if self.waiting() || self.guide || self.reviewed.is_some() {
            return None;
        }
        let service = self.service?;
        let host = self
            .hosts
            .iter()
            .filter_map(|h| {
                // While reviewing one connection, other computers cannot
                // delay its controls or replace it with a recommendation.
                if !self.requested_host(h, geni)
                    || self.selection.as_ref().is_some_and(|p| p.id != h.id)
                {
                    return None;
                }
                let source = self.sources.get(&h.id)?;
                source.due(now).then_some((source.at, h))
            })
            .min_by_key(|(time, _)| *time)?
            .1;
        let query = Query {
            host: host.clone(),
            request: Request::review(service),
        };
        self.pending = Some(query.clone());
        Some(query)
    }
    fn review(&mut self, pick: Pick, offer: &str, change: Change, now: Instant) -> Option<()> {
        if self.writing() || self.selection.as_ref() != Some(&pick) {
            return None;
        }
        let (host, report, worker) = self.option(&pick, now)?;
        if worker.offer != offer {
            return None;
        }
        let query = Query {
            host: host.clone(),
            request: report.confirm(offer, change)?,
        };
        self.status = None;
        self.completed = None;
        self.reviewed = Some((pick, query, now));
        Some(())
    }
    fn send_review(&mut self, now: Instant) -> Option<Query> {
        if self.waiting() {
            return None;
        }
        let (pick, query, at) = self.reviewed.take()?;
        let change = query.request.confirm.as_ref()?.change;
        let current = !self.guide
            && self.selection.as_ref() == Some(&pick)
            && self.service == Some(query.request.service)
            && now.saturating_duration_since(at) < Duration::from_secs(8)
            && self
                .option(&pick, now)
                .is_some_and(|(host, _, worker)| *host == query.host && worker.allows(change));
        if !current {
            self.status = Some("Review the current connection before trying again.".into());
            return None;
        }
        // The host rechecks the original grant, worker and schedule version.
        self.pending = Some(query.clone());
        Some(query)
    }
    fn confirmation(&self, now: Instant) -> Option<&'static str> {
        let (_, _, worker) = self.option(self.selection.as_ref()?, now)?;
        match (worker.state, self.completed?) {
            (State::Scheduled, Change::Schedule) => Some("First check complete."),
            (State::Scheduled | State::Paused | State::Available, Change::CheckOnce) => {
                Some("Check complete.")
            }
            _ => None,
        }
    }
    pub fn failed(&mut self) {
        if let Some(query) = self.pending.clone() {
            self.receive(&query, None);
        }
    }
    pub fn receive(&mut self, query: &Query, response: Option<Response>) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        if pending.host != query.host || pending.request != query.request {
            return;
        }
        self.pending = None;
        let host = &query.host;
        if !self.hosts.contains(host) {
            return;
        }
        let Some(source) = self.sources.get_mut(&host.id) else {
            return;
        };
        let answer = response.filter(|r| query.request.accepts(r));
        let writing = query.request.confirm.is_some();
        let retry_initial =
            host.server && !writing && !source.retry && self.selection.is_none() && !self.choosing;
        *source = Source {
            at: Some(Instant::now()),
            ..Source::default()
        };
        // Only a fresh report from the selected host can display a
        // successful change. A denial or disconnect clears it permanently.
        if let Some(pick) = self.selection.as_ref().filter(|pick| pick.id == host.id) {
            let current = matches!(&answer, Some(Response::Options(report))
                if report.choices.iter().any(|row| row.key == pick.worker));
            if !current {
                self.completed = None;
            }
        }
        match answer {
            Some(Response::Options(report)) => {
                source.report = Some(report);
            }
            Some(Response::Accepted(change)) => {
                source.at = None;
                self.completed = Some(change);
                self.status = None;
            }
            Some(Response::Denied) => source.failure = Some("Setup permission required"),
            Some(Response::Changed) => {
                self.status =
                    Some("The profile, access or schedule changed. Review it again.".into());
                source.at = None;
            }
            None if retry_initial => {
                // Cold device connections can time out. Repeat a read once
                // before proposing a different machine. Never replay a write.
                source.at = None;
                source.retry = true;
                source.failure = Some("Reconnecting to the VPS…");
            }
            _ => {
                source.failure = Some(
                    "Couldn’t reach that computer. Check that Togle runs there and is up to date.",
                );
                if writing {
                    self.status = Some(format!(
                        "Couldn’t confirm the change on {}. Check its current status before trying again.",
                        host.name
                    ));
                }
            }
        }
    }

    /// Only one explicit tap can start a write. A refresh cannot repeat it.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        geni: &str,
        connected: bool,
        ready: bool,
    ) -> Option<Query> {
        let now = Instant::now();
        if !connected {
            self.close();
            return None;
        }
        if !self.shown() {
            return None;
        }
        if self.service.is_some() && self.selection.is_none() && !self.choosing {
            self.selection = self.recommend(now, geni);
        }
        self.render(ui, density, now, geni);
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if self.waiting() {
                200
            } else {
                900
            }));
        if !ready || self.waiting() {
            return None;
        }
        if self.reviewed.is_some() {
            return self.send_review(now);
        }
        if ui
            .ctx()
            .input(|i| i.pointer.any_down() || i.pointer.any_released())
        {
            return None;
        }
        self.next(now, geni)
    }
}
