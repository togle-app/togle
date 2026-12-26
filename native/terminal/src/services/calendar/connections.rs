//! The dialogs about calendars: which ones show, how to add one, and the
//! agent that reads one of them.
use super::{ListedCalendar, ServicePanel, Source, calendar_job, zone};
use crate::{
    jobs::{account_name, removal},
    services::{
        ConnectionDraft, ServiceDestination,
        changes::{CONNECTS, Order, REMOVING, Step},
        repair::{Repair, Repairing},
    },
};
use chrono::DateTime;
use chrono_tz::Tz;
use eframe::egui::{self, Id};
use std::path::PathBuf;
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        accounts::account,
        calendar::{Account, AddCalendar, Connection, Connections, ConnectionsAction, connections},
        limits::Limits,
        route::{
            AgentRoute, Fix, RouteAction, RouteTool, agent_note, agent_route, unassign_question,
        },
    },
    theme::palette,
    ui::{Symbol, assistant::setup::Suggestion},
    view,
};
use togle_session::{Action, AgentProfile, JobState, ScheduledJob, Service, reading::access};

const REMOVE: &str = "This agent stops reading the calendar, and its events leave Togle. Saved meetings and notes stay on this computer.";

/// The calendar whose agent shows.
#[derive(Clone, Copy)]
pub(super) struct Shown {
    job: u64,
    /// The job as it was when someone asked to remove it.
    removes: Option<u64>,
    /// The list of all calendars is not behind it.
    alone: bool,
}

/// What a press on one of the tools does.
enum Tool {
    Ask(Box<Action>),
    Go(ServiceDestination),
}

impl ServicePanel {
    /// Someone without an agent for calendars gets the form for one.
    pub fn open_calendar_settings(&mut self) {
        let jobs = self.jobs.as_ref();
        let first = jobs.is_some_and(|jobs| !jobs.jobs.iter().any(calendar_job));
        if first && self.editor.is_none() {
            self.configure(Service::Calendar);
        }
        self.calendar.settings_open = true;
        self.calendar.agent = None;
        self.error = None;
    }

    /// Opens "Check status" on the account of a calendar, or on all of them.
    /// False while no calendar is read by checks.
    pub(crate) fn open_calendar_status(&mut self, listed: Option<&ListedCalendar>) -> bool {
        let mut paired = self.group.known.values().flat_map(|known| &known.checks);
        if self.calendar_jobs().next().is_none()
            && !paired.any(|check| check.service == Service::Calendar)
        {
            return false;
        }
        let chosen = listed.and_then(|listed| match &listed.source {
            Source::Agent(id) => {
                let job = self.calendar_jobs().find(|job| job.id == *id)?;
                Some(account(&job.schedule.title, Some(Service::Calendar)))
            }
            Source::Shared { .. } | Source::Paired => {
                let host = listed.host.as_deref()?;
                let name = listed.account.strip_suffix(&format!(" · {host}"))?;
                Some(name.to_owned())
            }
            Source::Direct(_) | Source::Local => None,
        });
        self.open_status(true, chosen);
        true
    }

    /// Shows the agent that reads a calendar.
    pub(crate) fn open_calendar_agent(&mut self, job: u64) {
        self.calendar.settings_open = true;
        self.calendar.agent = Some(Shown {
            job,
            removes: None,
            alone: true,
        });
        self.error = None;
    }

    /// Nothing stays behind a closed dialog. A form that nobody sees would keep the window from taking a new version.
    pub(super) fn close_calendar_settings(&mut self) {
        self.calendar.settings_open = false;
        self.calendar.agent = None;
        self.editor = None;
        self.error = None;
    }

    pub fn show_calendar_settings(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        workers: &[&AgentProfile],
        folder: &str,
    ) -> Option<ServiceDestination> {
        if !self.calendar.settings_open {
            return None;
        }
        self.refresh_calendar(ctx, client);
        let exists = |job: u64| {
            let mut jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
            jobs.any(|row| row.id == job && calendar_job(row))
        };
        if let Some(shown) = self.calendar.agent {
            if exists(shown.job) {
                return self.show_calendar_agent(ctx, client, workers, shown);
            }
            // Someone else removed it.
            self.leave_agent(shown);
            ctx.request_repaint();
            return None;
        }
        self.show_list(ctx, client, workers, folder)
    }

    fn leave_agent(&mut self, shown: Shown) {
        self.calendar.agent = None;
        if shown.alone {
            self.close_calendar_settings();
        }
    }

    fn show_calendar_agent(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        workers: &[&AgentProfile],
        shown: Shown,
    ) -> Option<ServiceDestination> {
        let zone = zone(self.jobs.as_ref());
        let row = self.listed_calendars(workers).into_iter();
        let mut row = row.filter(|row| row.source == Source::Agent(shown.job));
        let (row, jobs) = (row.next()?, self.jobs.as_ref()?);
        let job = &jobs.jobs.iter().find(|job| job.id == shown.job)?.clone();
        // While the host works on a change, nothing else can start one.
        let waits = self.changes.waits(job.id);
        let free = !self.offline && waits.is_none();
        let mut removal = removal::request(jobs, job).filter(|_| free);
        let mut tools = tools(job, self.offline);
        for (look, tool) in &mut tools {
            look.enabled &= waits.is_none() || !matches!(tool, Tool::Ask(_));
        }
        let (tools, mut acts): (Vec<_>, Vec<_>) = tools.into_iter().unzip();
        let route = row.route.clone()?;
        match self.show_repair(ctx, client, job, route.clone()) {
            Repairing::Done => {}
            Repairing::Open => return None,
            Repairing::Closed => {
                self.error = None;
                self.leave_agent(shown);
                return None;
            }
            Repairing::Go(place) => {
                self.close_calendar_settings();
                return Some(place);
            }
        }
        let mut notes = Vec::new();
        notes.extend(waits.map(|words| (Symbol::Clock, words.to_owned())));
        let access = self.access(job);
        if let Some(run) = job.latest.as_ref().filter(|_| access.is_none()) {
            let words = run.notice.clone();
            let words = words.unwrap_or_else(|| ran(run.state).to_owned());
            let bad = matches!(run.state, JobState::Failed | JobState::Interrupted);
            notes.push((if bad { Symbol::Alert } else { Symbol::Clock }, words));
        }
        let recurring = AgentProfile::supports_recurring_checks(&job.schedule.profile);
        if !recurring && !job.enabled && !job.enable_on_success {
            let words = "This agent checks the calendar only when you ask.";
            notes.push((Symbol::Info, words.to_owned()));
        }
        if let Some(error) = &self.error {
            notes.push((Symbol::Alert, error.clone()));
        }
        let service = Some(Service::Calendar);
        notes.push(agent_note(service));
        let page = AgentRoute {
            title: format!("{} · Calendar agent", row.account),
            address: String::new(),
            agents: vec![route.label()],
            chosen: Some(0),
            facts: facts(job, &row, workers, zone, self.holds(job)),
            route,
            tools,
            notes,
            unassign: removal.is_some() && !removal::busy(job),
            saved: true,
            question: (shown.removes).map(|_| unassign_question(REMOVE, service)),
        };
        let p = palette(&ctx.style().visuals);
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = Id::new("calendar-agent");
        let seen = view::dialog(ctx, id, narrow, agent_route(p, &page, app));
        let version = job.version;
        let mut shown = shown;
        let mut next = None;
        for action in seen.actions {
            match action {
                RouteAction::Tool(at) if at < acts.len() => match acts.swap_remove(at) {
                    Tool::Ask(action) => {
                        self.apply(client, Order::of(shown.job, *action));
                    }
                    Tool::Go(place) => next = Some(place),
                },
                RouteAction::AskUnassign => {
                    shown.removes = Some(version);
                    self.calendar.agent = Some(shown);
                }
                RouteAction::Back => {
                    shown.removes = None;
                    self.calendar.agent = Some(shown);
                }
                RouteAction::Unassign => {
                    // Whoever asked saw the job as it was then.
                    let same = shown.removes == Some(version);
                    let answer = removal.take().filter(|_| same);
                    self.remove_calendar(client, shown, answer);
                }
                RouteAction::Save | RouteAction::Close => {
                    self.error = None;
                    self.leave_agent(shown);
                }
                RouteAction::Fix(Fix::Setup) => {
                    self.repair = Some(Repair {
                        job: shown.job,
                        opened: false,
                    });
                }
                _ => {}
            }
            ctx.request_repaint();
        }
        if next.is_some() {
            self.close_calendar_settings();
        }
        next
    }

    /// The dialog says that the agent leaves, and closes when it is gone.
    fn remove_calendar(&mut self, client: &mut Client, shown: Shown, request: Option<Action>) {
        self.calendar.agent = Some(Shown {
            removes: None,
            ..shown
        });
        match request {
            Some(request) => {
                self.apply(client, Order::remove(shown.job, request, None));
            }
            None => {
                self.refreshed = None;
                self.error = Some(removal::CHANGED.into());
            }
        }
    }

    fn show_list(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        workers: &[&AgentProfile],
        folder: &str,
    ) -> Option<ServiceDestination> {
        let p = palette(&ctx.style().visuals);
        let zone = zone(self.jobs.as_ref());
        let listed = self.listed_calendars(workers);
        let limited = self.limited();
        let sent = self.editor.as_ref().and_then(|draft| draft.sent);
        // What goes to the host stays as it is.
        let waits = self.changes.sends(sent);
        let free = !self.changes.connects();
        let adding = self.editor.as_mut();
        let adding = adding.map(|draft| {
            let mut form = form(draft, workers, zone, limited);
            form.ready &= free;
            if waits {
                form.detail = CONNECTS.into();
            }
            form
        });
        let help = |host: &String| Suggestion::manage(Service::Calendar, Some(host));
        let problem = self.error.clone().or_else(|| {
            let failed = self.calendar.unavailable;
            failed.then(|| "Could not read your calendars. Trying again.".into())
        });
        let page = Connections {
            calendars: listed
                .iter()
                .map(|row| Connection {
                    account: Account {
                        name: row.account.clone(),
                        color: view::account_color(p, &row.account),
                    },
                    shown: (row.source != Source::Paired).then_some(!row.hidden),
                    detail: match row.source {
                        Source::Agent(job) if self.changes.removes(job) => REMOVING.into(),
                        _ => detail(row, zone),
                    },
                    trouble: row.trouble.clone(),
                    route: row.route.clone(),
                    geni: row.host.as_ref().is_some_and(|host| help(host).is_some()),
                })
                .collect(),
            adding,
            ready: Some(!self.offline),
            problem,
        };
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = Id::new("calendar-connections");
        let seen = view::dialog(ctx, id, narrow, connections(p, &page, app));
        if let Some(draft) = &mut self.editor {
            let names: Vec<_> = workers.iter().map(|worker| account_name(worker)).collect();
            let place = |worker: &&AgentProfile| worker.schedule_key() == draft.profile;
            let chosen = workers.iter().position(place);
            let taken = view::pick(seen.answer("profile"), &names, chosen).filter(|_| !waits);
            if let Some(worker) = taken.and_then(|at| workers.get(at)) {
                draft.profile = worker.schedule_key();
                ctx.request_repaint();
            }
        }
        let mut next = None;
        for action in seen.actions {
            match action {
                ConnectionsAction::Show(at) => {
                    if let Some(row) = listed.get(at) {
                        self.show_calendar(&row.source, row.hidden);
                    }
                }
                ConnectionsAction::Agent(at) => {
                    if let Some(Source::Agent(job)) = listed.get(at).map(|row| &row.source) {
                        self.calendar.agent = Some(Shown {
                            job: *job,
                            removes: None,
                            alone: false,
                        });
                    }
                }
                ConnectionsAction::Geni(at) => {
                    let host = listed.get(at).and_then(|row| row.host.as_ref());
                    next = host.and_then(help).map(ServiceDestination::AskGeni);
                }
                ConnectionsAction::Add => self.configure(Service::Calendar),
                ConnectionsAction::Repeat | ConnectionsAction::Check if waits => {}
                ConnectionsAction::Repeat => {
                    if let Some(draft) = &mut self.editor {
                        draft.recurring = !draft.recurring;
                    }
                }
                ConnectionsAction::Check => {
                    let draft = self
                        .editor
                        .as_ref()
                        .filter(|draft| !draft.profile.is_empty());
                    if let Some(action) = draft.map(|draft| Action::ConnectService {
                        service: Service::Calendar,
                        profile: draft.profile.clone(),
                        folder: PathBuf::from(folder),
                        recurring: draft.recurring,
                    }) {
                        let order = Order {
                            steps: vec![Step::Ask(action)],
                            job: None,
                            says: CONNECTS,
                            done: None,
                        };
                        let sent = self.apply(client, order);
                        if let Some(draft) = &mut self.editor {
                            draft.sent = sent;
                        }
                    }
                }
                ConnectionsAction::Agents => next = Some(ServiceDestination::Profiles),
                ConnectionsAction::Back => self.editor = None,
                ConnectionsAction::Close => self.close_calendar_settings(),
            }
            ctx.request_repaint();
        }
        let sent = self.editor.as_ref().and_then(|draft| draft.sent);
        if let Some(end) = self.changes.end(sent)
            && (end.connected || end.error.is_none())
        {
            self.editor = None;
        }
        if next.is_some() {
            self.close_calendar_settings();
        }
        next
    }

    /// Shows a calendar, or leaves its meetings out. The choice stays on this
    /// computer.
    fn show_calendar(&mut self, source: &Source, shows: bool) {
        let saved = self.calendar.visibility.clone().unwrap_or_default();
        let mut visibility = saved.clone();
        match source {
            Source::Local => visibility.hide_local = !shows,
            Source::Direct(keeper) => visibility.hide_direct(*keeper, !shows),
            Source::Agent(job) => visibility.hide_agent(*job, !shows),
            Source::Shared { scope, id } => visibility.hide_shared(scope, *id, !shows),
            Source::Paired => {}
        }
        if !visibility.differs(&saved) {
            return;
        }
        if visibility.save() {
            self.calendar.visibility = Some(visibility);
            self.error = None;
        } else {
            self.error = Some("Could not save calendar visibility.".into());
        }
    }
}

fn form(
    draft: &mut ConnectionDraft,
    workers: &[&AgentProfile],
    zone: Tz,
    limited: Option<bool>,
) -> AddCalendar {
    if draft.profile.is_empty()
        && let [worker] = workers
    {
        draft.profile = worker.schedule_key();
    }
    let chosen = workers
        .iter()
        .find(|worker| worker.schedule_key() == draft.profile);
    let able = AgentProfile::supports_recurring_checks(&draft.profile);
    draft.recurring &= able;
    let limits = chosen.zip(limited);
    let limits =
        limits.map(|(worker, limited)| Limits::of(worker.provider, [Service::Calendar], limited));
    let detail = match chosen {
        None => String::new(),
        Some(_) if able => format!("{zone} · Uses the model and the billing of this agent"),
        Some(_) => {
            "This agent checks once. Automatic checks need a Codex profile with a verified allowance."
                .into()
        }
    };
    let name = chosen.map_or_else(|| "Choose an agent".into(), |worker| account_name(worker));
    AddCalendar {
        agent: (!workers.is_empty()).then_some(name),
        repeat: able.then_some(draft.recurring),
        detail,
        limits,
        ready: chosen.is_some(),
    }
}

/// Where a calendar is and when it was read last.
fn detail(row: &ListedCalendar, zone: Tz) -> String {
    let synced = if row.checking {
        Some("Checking…".to_owned())
    } else {
        row.synced
            .and_then(|at| DateTime::from_timestamp(at, 0))
            .map(|at| {
                let at = at.with_timezone(&zone);
                at.format("Synced %-I:%M %p").to_string()
            })
    };
    let quiet = match row.source {
        Source::Local => Some("This device · Without invitations".to_owned()),
        Source::Agent(_) if synced.is_none() => Some("Not checked yet".into()),
        _ => (!row.place.is_empty()).then(|| row.place.clone()),
    };
    let parts: Vec<_> = quiet.into_iter().chain(synced).collect();
    parts.join(" · ")
}

fn ran(state: JobState) -> &'static str {
    match state {
        JobState::Starting => "The check starts.",
        JobState::Working => "The agent checks the calendar.",
        JobState::Finished => "The last check finished.",
        JobState::Failed => "The last check failed.",
        JobState::Interrupted => "The last check was interrupted.",
        JobState::Skipped => "The last check was skipped.",
    }
}

/// What someone can do with the checks of this calendar now.
fn tools(job: &ScheduledJob, offline: bool) -> Vec<(RouteTool, Tool)> {
    let busy = removal::busy(job);
    let (id, version) = (job.id, job.version);
    let mut tools = Vec::new();
    let mut add = |symbol, words: &str, enabled: bool, tool| {
        let words = words.to_owned();
        let look = RouteTool {
            symbol,
            words,
            enabled,
        };
        tools.push((look, tool));
    };
    let check = if busy { "Checking…" } else { "Check now" };
    let run = Tool::Ask(Box::new(Action::RunScheduledJob { id, version }));
    add(Symbol::Refresh, check, !busy && !offline, run);
    let on = job.enabled || job.enable_on_success;
    let set = Tool::Ask(Box::new(Action::SetScheduleEnabled {
        id,
        version,
        enabled: !on,
    }));
    if job.enable_on_success {
        add(Symbol::Pause, "Cancel recurring setup", !offline, set);
    } else if job.enabled {
        add(Symbol::Pause, "Pause checks", !offline, set);
    } else if AgentProfile::supports_recurring_checks(&job.schedule.profile) {
        add(Symbol::Clock, "Check every 30 minutes", !offline, set);
    }
    if let Some(session) = job.latest.as_ref().and_then(|run| run.session) {
        let open = Tool::Go(ServiceDestination::Run(session));
        add(Symbol::ArrowNe, "Open check", true, open);
    }
    if let Some(ask) = Suggestion::manage(Service::Calendar, None) {
        let ask = Tool::Go(ServiceDestination::AskGeni(ask));
        add(Symbol::GeniSpark, "Manage with Geni", true, ask);
    }
    tools
}

fn facts(
    job: &ScheduledJob,
    row: &ListedCalendar,
    workers: &[&AgentProfile],
    zone: Tz,
    held: bool,
) -> Vec<(String, String)> {
    let worker = workers
        .iter()
        .find(|worker| worker.schedule_key() == job.schedule.profile);
    let when = |at: i64| {
        let at = DateTime::from_timestamp(at, 0)?.with_timezone(&zone);
        Some(at.format("%a, %b %-d · %-I:%M %p").to_string())
    };
    let next = match (job.enabled, job.next_at.and_then(when)) {
        (true, Some(at)) => at,
        (true, None) => "Every 30 minutes".into(),
        (false, _) if job.enable_on_success => "Every 30 minutes after this one".into(),
        (false, _) => "Only when you ask".into(),
    };
    let mut facts = vec![
        (
            "Profile".to_owned(),
            worker.map_or_else(|| "Gone".into(), |worker| worker.name.clone()),
        ),
        ("Access".to_owned(), access(held).to_owned()),
        (
            "Last update".to_owned(),
            row.synced
                .and_then(when)
                .unwrap_or_else(|| "None yet".into()),
        ),
        ("Next check".to_owned(), next),
    ];
    if row.hidden {
        facts.push(("Calendar".into(), "Hidden in Togle".into()));
    }
    facts
}
