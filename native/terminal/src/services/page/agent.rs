//! The dialog of the agent that reads one tool of an account: what it does
//! now, how it leaves and how another one takes its place.
use super::{AgentDialog, ServicePanel, letter::moment};
use crate::{
    jobs::{account_name, removal},
    services::{
        ServiceDestination,
        changes::{Order, Step},
        repair::{Repair, Repairing},
    },
};
use chrono_tz::Tz;
use eframe::egui::{self, Id};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        accounts::{Area, account},
        route::{
            AgentRoute, Fix, RouteAction, RouteTool, agent_note, agent_route, unassign_question,
        },
    },
    theme::palette,
    ui::{Symbol, assistant::setup::Suggestion},
    view,
};
use togle_session::{Action, AgentProfile, JobState, ScheduledJob, Service, reading::access};

const REMOVE: &str =
    "This agent stops checking. Its updates and chat leave the Inbox. Tasks made from them stay.";
const FRESH: &str = "Another agent starts fresh. The updates, drafts and chat of this one leave the Inbox after you confirm.";

const MOVE: &str =
    "To move this tool, set it up on the other computer first. Then unassign this agent.";

/// The agent whose dialog is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    pub job: u64,
    /// The profile that someone chose instead of the one it has.
    chosen: Option<String>,
    /// The version of the job when someone asked to remove it.
    removes: Option<u64>,
    /// The number of the change that takes it away or gives it to another
    /// agent.
    sent: Option<u64>,
}

/// What a press on one of the tools does.
pub(super) enum Tool {
    Ask(Box<Action>),
    Go(ServiceDestination),
    /// Opens the conversation with the agent.
    Talk(Area),
}

impl ServicePanel {
    /// Shows the agent that reads an account.
    pub(crate) fn open_agent(&mut self, job: u64) {
        self.error = None;
        self.desk.agent = Some(Shown {
            job,
            chosen: None,
            removes: None,
            sent: None,
        });
    }

    pub(super) fn show_agent(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        mut shown: Shown,
        workers: &[&AgentProfile],
        computers: bool,
    ) -> Option<AgentDialog> {
        let zone = self.zone();
        let jobs = self.jobs.as_ref()?;
        // Someone else can remove it while the dialog is open.
        let job = jobs.jobs.iter().find(|job| job.id == shown.job)?.clone();
        // While the host works on a change, nothing else can start one.
        let waits = self.changes.waits(job.id);
        let hands_over = self.changes.sends(shown.sent);
        let free = !self.offline && waits.is_none();
        let mut removal = removal::request(jobs, &job).filter(|_| free);
        let route = self.route(&job, workers);
        match self.show_repair(ctx, client, &job, route) {
            Repairing::Done => {}
            Repairing::Open => {
                self.desk.agent = Some(shown);
                return None;
            }
            Repairing::Closed => return Some(AgentDialog::Closed),
            Repairing::Go(place) => return Some(AgentDialog::Go(place)),
        }
        let service = job.schedule.service;
        let label = service.map_or("Inbox", Service::label);
        let busy = removal::busy(&job);

        let keys: Vec<_> = workers.iter().map(|worker| worker.schedule_key()).collect();
        let current = keys.iter().position(|key| *key == job.schedule.profile);
        let chosen = shown.chosen.as_ref();
        let chosen = chosen.and_then(|chosen| keys.iter().position(|key| key == chosen));
        let changes = chosen.is_some() && chosen != current;
        let place = chosen.or(current);
        let mut route = self.route(&job, workers);
        if changes && let Some(worker) = chosen.and_then(|at| workers.get(at)) {
            let mut other = job.clone();
            other.schedule.profile = worker.schedule_key();
            other.latest = None;
            route = self.route(&other, workers);
        }
        // An agent whose last check failed can still stay or leave. One that
        // has no access to its tool needs its setup first.
        let access = self.access(&job).filter(|_| !changes);
        let standing = route
            .issue
            .take_if(|_| !self.offline && place.is_some() && access.is_none());
        let host = self.here();
        let agents = workers.iter();
        let agents: Vec<_> = agents
            .map(|worker| format!("{} · {host}", account_name(worker)))
            .collect();

        let (tools, mut acts): (Vec<_>, Vec<_>) = if changes {
            Default::default()
        } else {
            let reported = self.inbox.report(job.id).is_some();
            let mut tools = tools(&job, self.offline, reported);
            for (look, tool) in &mut tools {
                look.enabled &= waits.is_none() || !matches!(tool, Tool::Ask(_));
            }
            if let Some(service) = service.filter(|_| computers) {
                let look = RouteTool {
                    symbol: Symbol::Monitor,
                    words: "Use another computer".into(),
                    enabled: !self.offline,
                };
                tools.push((look, Tool::Go(ServiceDestination::Computers(service))));
            }
            tools.into_iter().unzip()
        };
        let mut notes = Vec::new();
        notes.extend(waits.map(|words| (Symbol::Clock, words.to_owned())));
        if changes {
            notes.push((Symbol::Info, FRESH.to_owned()));
        } else if let Some(run) = job.latest.as_ref().filter(|_| access.is_none()) {
            let bad = matches!(run.state, JobState::Failed | JobState::Interrupted);
            let words = run.notice.clone();
            let words = words.unwrap_or_else(|| ran(run.state).to_owned());
            notes.push((if bad { Symbol::Alert } else { Symbol::Clock }, words));
        } else if let Some(issue) = standing {
            let agent = route.agent.clone();
            let words = togle_native_terminal::pages::route::Route {
                issue: Some(issue),
                agent,
                ..route.clone()
            };
            notes.push((Symbol::Alert, words.standing()));
        }
        let checks = AgentProfile::supports_recurring_checks(&job.schedule.profile);
        if !changes && !checks && !job.enabled && !job.enable_on_success {
            let words = "This agent checks only when you ask.";
            notes.push((Symbol::Info, words.to_owned()));
        }
        if let Some(error) = &self.error {
            notes.push((Symbol::Alert, error.clone()));
        }
        if computers && !changes {
            notes.push((Symbol::Info, MOVE.to_owned()));
        }
        notes.push(agent_note(service));
        let page = AgentRoute {
            title: format!("{} · {label} agent", account(&job.schedule.title, service)),
            address: String::new(),
            agents,
            chosen: place,
            route,
            facts: if changes {
                Vec::new()
            } else {
                self.facts(&job, workers, zone, access.is_none())
            },
            tools,
            notes,
            unassign: !changes && removal.is_some() && !busy,
            // The press is out, so there is nothing left to press.
            saved: !changes || hands_over,
            question: (shown.removes).map(|_| unassign_question(REMOVE, service)),
        };
        let p = palette(&ctx.style().visuals);
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let seen = view::dialog(
            ctx,
            Id::new("inbox-agent"),
            narrow,
            agent_route(p, &page, app),
        );
        let taken = view::pick(seen.answer("agents"), &page.agents, place);
        let taken = taken.filter(|_| !hands_over);
        if let Some(key) = taken.and_then(|at| keys.get(at)) {
            shown.chosen = (*key != job.schedule.profile).then(|| key.clone());
            self.error = None;
            ctx.request_repaint();
        }
        let mut open = true;
        let mut next = None;
        for action in seen.actions {
            match action {
                RouteAction::Tool(at) if at < acts.len() => match acts.swap_remove(at) {
                    Tool::Ask(action) => {
                        self.apply(client, Order::of(job.id, *action));
                    }
                    Tool::Go(place) => {
                        next = Some(AgentDialog::Go(place));
                        open = false;
                    }
                    Tool::Talk(area) => {
                        next = Some(AgentDialog::Talk(area));
                        open = false;
                    }
                },
                RouteAction::AskUnassign => shown.removes = Some(job.version),
                RouteAction::Back => shown.removes = None,
                RouteAction::Unassign => {
                    // Whoever asked saw the job as it was then.
                    let same = shown.removes.take() == Some(job.version);
                    let request = removal.take().filter(|_| same);
                    shown.sent = self.remove(client, job.id, request);
                }
                RouteAction::Save if changes && !hands_over => {
                    if let Some(worker) = place.and_then(|at| workers.get(at)) {
                        shown.sent = self.replace(client, &job, worker);
                    }
                }
                RouteAction::Save | RouteAction::Close => open = false,
                RouteAction::Fix(Fix::Setup) => {
                    self.repair = Some(Repair {
                        job: job.id,
                        opened: false,
                    });
                }
                RouteAction::Fix(_) => {
                    next = Some(AgentDialog::Go(ServiceDestination::Profiles));
                    open = false;
                }
                _ => {}
            }
            ctx.request_repaint();
        }
        if let Some(end) = self.changes.end(shown.sent) {
            open &= end.error.is_some();
        }
        if open {
            self.desk.agent = Some(shown);
        } else {
            self.error = None;
        }
        next
    }

    /// Takes the agent away. Returns the number of the change once it is out.
    fn remove(&mut self, client: &mut Client, job: u64, request: Option<Action>) -> Option<u64> {
        let Some(request) = request else {
            self.refreshed = None;
            self.error = Some(removal::CHANGED.into());
            return None;
        };
        let done = Some("Agent removed".into());
        self.apply(client, Order::remove(job, request, done))
    }

    /// Gives the account to another agent, which looks right away. Returns the
    /// number of the change once it is out.
    fn replace(
        &mut self,
        client: &mut Client,
        job: &ScheduledJob,
        worker: &AgentProfile,
    ) -> Option<u64> {
        let save = match self.replacement(job, worker) {
            Ok(save) => save,
            Err(words) => {
                self.error = Some(words);
                return None;
            }
        };
        let recurring = job.enabled || job.enable_on_success;
        let repeats = AgentProfile::supports_recurring_checks(&worker.schedule_key());
        let words = if recurring && repeats {
            "Agent saved. It checks now. Turn its schedule on after the first check."
        } else {
            "Agent saved. It checks now."
        };
        let order = Order {
            steps: vec![Step::Replace(save)],
            job: Some(job.id),
            says: "Giving the tool to this agent…",
            done: Some(words.into()),
        };
        self.apply(client, order)
    }

    /// The change that gives what a job reads to another agent.
    pub(super) fn replacement(
        &self,
        job: &ScheduledJob,
        worker: &AgentProfile,
    ) -> Result<Action, String> {
        let mut schedule = job.schedule.clone();
        let label = schedule.service.map_or("Inbox", Service::label);
        if self.reads_too(job, &worker.schedule_key()) {
            return Err(format!(
                "This agent already reads {label} here. Choose another one."
            ));
        }
        schedule.profile = worker.schedule_key();
        // The title of a connection names its profile, which can lead to
        // another account.
        if schedule.title.split(" · ").next() == Some(label) {
            schedule.title = format!("{label} · {}", worker.label());
        }
        Ok(Action::SaveScheduledJob {
            id: Some(job.id),
            version: Some(job.version),
            schedule,
        })
    }

    /// Another agent of this computer reads the same service with this
    /// profile in the same folder.
    fn reads_too(&self, job: &ScheduledJob, profile: &str) -> bool {
        let (service, folder) = (job.schedule.service, &job.schedule.folder);
        self.sources().any(|other| {
            other.id != job.id
                && other.schedule.profile == profile
                && other.schedule.service == service
                && other.schedule.folder == *folder
        })
    }

    fn facts(
        &self,
        job: &ScheduledJob,
        workers: &[&AgentProfile],
        zone: Tz,
        reaches: bool,
    ) -> Vec<(String, String)> {
        let mut workers = workers.iter();
        let worker = workers.find(|worker| worker.schedule_key() == job.schedule.profile);
        let next = match (job.enabled, job.next_at.and_then(|at| moment(at, zone))) {
            (true, Some(at)) => at,
            (true, None) => "On weekdays".into(),
            (false, _) if job.enable_on_success => "On weekdays after this one".into(),
            (false, _) => "Only when you ask".into(),
        };
        let report = self.inbox.report(job.id);
        let update = report.and_then(|(report, _)| moment(report.updated_at, zone));
        let access = match reaches {
            true => access(self.holds(job)),
            false => "Unavailable",
        };
        let facts = [
            (
                "Profile",
                worker.map_or_else(|| "Gone".into(), |worker| worker.name.clone()),
            ),
            ("Access", access.into()),
            ("Last update", update.unwrap_or_else(|| "None yet".into())),
            ("Next check", next),
        ];
        facts.map(|(name, value)| (name.to_owned(), value)).into()
    }
}

fn ran(state: JobState) -> &'static str {
    match state {
        JobState::Starting => "The check starts.",
        JobState::Working => "The agent checks for new messages.",
        JobState::Finished => "The last check finished.",
        JobState::Failed => "The last check failed.",
        JobState::Interrupted => "The last check was interrupted.",
        JobState::Skipped => "The last check was skipped.",
    }
}

/// What someone can do with the agent now. `reported` is after its first
/// check, because it has nothing to talk about before.
pub(super) fn tools(job: &ScheduledJob, offline: bool, reported: bool) -> Vec<(RouteTool, Tool)> {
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
        add(Symbol::Clock, "Check on weekdays", !offline, set);
    }
    if reported {
        let area = match job.schedule.service {
            Some(Service::Calendar) => Area::Calendar,
            _ => Area::Inbox,
        };
        add(Symbol::Ask, "Ask this agent", !offline, Tool::Talk(area));
    }
    if let Some(session) = job.latest.as_ref().and_then(|run| run.session) {
        let open = Tool::Go(ServiceDestination::Run(session));
        add(Symbol::ArrowNe, "Open check", true, open);
    }
    if let Some(service) = job.schedule.service
        && let Some(ask) = Suggestion::manage(service, None)
    {
        let ask = Tool::Go(ServiceDestination::AskGeni(ask));
        add(Symbol::GeniSpark, "Manage with Geni", true, ask);
    }
    tools
}
