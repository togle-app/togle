//! The form for one more agent that reads a service.
use super::{Around, ServicePanel, Sheet};
use crate::{
    jobs::account_name,
    launcher::refresh::Watch,
    services::{
        ConnectionDraft, ServiceDestination,
        changes::{CONNECTS, Order, Step},
    },
};
use eframe::egui::{self, Id};
use std::{path::PathBuf, time::Duration};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        inbox::{Connection, ConnectionAction, connection},
        limits::Limits,
    },
    theme::palette,
    view,
};
use togle_session::{
    Action, AgentProfile, Provider, Reply, Service,
    github::{GithubCli, source},
    service_agents::{Candidate, Change, Report, Request, Response},
};

/// How often the host says what it offers, and sooner while it still looks.
const AGAIN: Duration = Duration::from_secs(60);
const SOON: Duration = Duration::from_secs(1);
const BUSY: &str =
    "This profile needs a current subscription reading and an idle agent. Try again soon.";
/// Someone chose GitHub CLI, and the host doesn’t offer it now.
const AWAY: &str =
    "GitHub CLI can’t be used for this check now. Choose another source or try again soon.";

impl ServicePanel {
    pub(super) fn show_connect(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        mut draft: ConnectionDraft,
        around: Around<'_>,
    ) -> Option<ServiceDestination> {
        let workers = around.workers;
        if draft.profile.is_empty()
            && let [worker] = workers
        {
            draft.profile = worker.schedule_key();
        }
        let place = |worker: &&AgentProfile| worker.schedule_key() == draft.profile;
        let chosen = workers.iter().position(place);
        let names: Vec<_> = workers.iter().map(|worker| account_name(worker)).collect();
        let worker = chosen.and_then(|at| workers.get(at)).copied();
        self.read_github(ctx, client, &mut draft, around.folder, worker);
        let mut sources = sources(&draft, worker);
        let offered = sources.iter().any(|(_, one)| *one == draft.repository);
        if draft.service != Service::Github {
            draft.repository = None;
        } else if let Some(repository) = draft.repository.as_ref().filter(|_| !offered) {
            // The form keeps what someone chose, also while it can’t be used.
            let name = source("this computer", repository);
            sources.push((name, Some(repository.clone())));
        }
        let chosen_source = sources.iter().find(|(_, one)| *one == draft.repository);
        let limits = match &draft.repository {
            Some(_) => Some(Limits::through_github()),
            None => worker
                .zip(self.limited())
                .map(|(worker, limited)| Limits::of(worker.provider, [draft.service], limited)),
        };
        let cli = draft.offer.as_ref().and_then(|report| report.cli);
        let cli = cli.filter(|_| draft.service == Service::Github && worker.is_some());
        let able = AgentProfile::supports_recurring_checks(&draft.profile);
        draft.recurring &= able;
        // What goes to the host stays as it is.
        let waits = self.changes.sends(draft.sent);
        let detail = match chosen {
            _ if waits => CONNECTS.into(),
            None => String::new(),
            Some(_) if able => {
                format!("{} · Uses the model and the billing of this agent", self.zone())
            }
            Some(_) => "This agent checks once. Automatic checks need a Codex profile with a verified allowance.".into(),
        };
        let name = chosen.and_then(|at| names.get(at)).cloned();
        let services = Service::INBOX;
        let page = Connection {
            services: services.iter().map(|service| service.label()).collect(),
            service: services
                .iter()
                .position(|service| *service == draft.service)
                .unwrap_or(0),
            agent: (!workers.is_empty()).then(|| name.unwrap_or_else(|| "Choose an agent".into())),
            source: chosen_source
                .filter(|_| sources.len() > 1)
                .map(|(name, _)| name.clone()),
            about: match &draft.repository {
                Some(_) if !offered => Some(AWAY.into()),
                _ => cli.and_then(|cli| cli.words("this computer")),
            },
            limits,
            repeat: (able && chosen.is_some()).then_some(draft.recurring),
            detail,
            ready: chosen.is_some()
                && !self.offline
                && !self.changes.connects()
                && (offered || draft.repository.is_none()),
            problem: self.error.clone(),
        };
        let p = palette(&ctx.style().visuals);
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = Id::new("inbox-connect");
        let seen = view::dialog(ctx, id, narrow, connection(p, &page, app));
        let taken = view::pick(seen.answer("profile"), &names, chosen).filter(|_| !waits);
        if let Some(worker) = taken.and_then(|at| workers.get(at)) {
            draft.profile = worker.schedule_key();
            // Another agent starts with its own connection.
            draft.repository = None;
            ctx.request_repaint();
        }
        let names: Vec<_> = sources.iter().map(|(name, _)| name.clone()).collect();
        let now = sources.iter().position(|(_, one)| *one == draft.repository);
        let taken = view::pick(seen.answer("source"), &names, now).filter(|_| !waits);
        if let Some((_, source)) = taken.and_then(|at| sources.get(at)) {
            draft.repository = source.clone();
            ctx.request_repaint();
        }
        let mut next = None;
        let mut open = true;
        for action in seen.actions {
            match action {
                ConnectionAction::Service(_)
                | ConnectionAction::Repeat
                | ConnectionAction::Check
                    if waits => {}
                ConnectionAction::Service(at) => {
                    draft.service = services.get(at).copied().unwrap_or(draft.service);
                }
                ConnectionAction::Repeat => draft.recurring = !draft.recurring,
                ConnectionAction::Check => {
                    let folder = PathBuf::from(around.folder);
                    let connect = match draft.repository {
                        Some(_) => through_github(&draft, folder, worker),
                        None => Some(Action::ConnectService {
                            service: draft.service,
                            profile: draft.profile.clone(),
                            folder,
                            recurring: draft.recurring,
                        }),
                    };
                    if let Some(connect) = connect {
                        let label = draft.service.label();
                        let order = Order {
                            steps: vec![Step::Ask(connect)],
                            job: None,
                            says: CONNECTS,
                            done: Some(format!("{label} is connected. The first check runs now.")),
                        };
                        draft.sent = self.apply(client, order);
                    } else {
                        self.error = Some(BUSY.into());
                    }
                }
                ConnectionAction::Agents => {
                    next = Some(ServiceDestination::Profiles);
                    open = false;
                }
                ConnectionAction::Close => {
                    self.error = None;
                    open = false;
                }
            }
            ctx.request_repaint();
        }
        if let Some(end) = self.changes.end(draft.sent) {
            open &= end.error.is_some();
            // What the host offers can be another one now.
            draft.read.again();
        }
        if open {
            self.desk.sheet = Some(Sheet::Connect(draft));
        }
        next
    }

    /// Asks the host which sources a check of GitHub can have here.
    fn read_github(
        &self,
        ctx: &egui::Context,
        client: &mut Client,
        draft: &mut ConnectionDraft,
        folder: &str,
        worker: Option<&AgentProfile>,
    ) {
        let asks = draft.service == Service::Github
            && worker.is_some_and(|worker| worker.provider == Provider::Codex)
            && client.supports_service_agents()
            && !self.offline;
        if !asks {
            (draft.offer, draft.read) = (None, Watch::default());
            return;
        }
        let every = match &draft.offer {
            Some(report) if report.reading || report.cli == Some(GithubCli::Looking) => SOON,
            _ => AGAIN,
        };
        ctx.request_repaint_after(every);
        let reply = draft.read.read(client, every, || Action::ServiceAgent {
            folder: PathBuf::from(folder),
            request: Request::review(Service::Github),
        });
        if let Some(reply) = reply {
            draft.offer = match reply {
                Ok(Reply::ServiceAgent(Response::Options(report))) => Some(report),
                _ => None,
            };
        }
    }
}

/// Starts the check through GitHub CLI that someone reviewed here.
fn through_github(
    draft: &ConnectionDraft,
    folder: PathBuf,
    worker: Option<&AgentProfile>,
) -> Option<Action> {
    let change = match draft.recurring {
        true => Change::Schedule,
        false => Change::CheckOnce,
    };
    let report = draft.offer.as_ref()?;
    let mut offers = offers(report, worker?);
    let offer = offers.find(|one| one.github == draft.repository)?;
    let request = report.confirm(&offer.offer, change)?;
    Some(Action::ServiceAgent { folder, request })
}

/// What the host offers for one profile.
fn offers<'a>(
    report: &'a Report,
    worker: &AgentProfile,
) -> impl Iterator<Item = &'a Candidate> + use<'a> {
    let label = worker.label();
    report.choices.iter().filter(move |one| {
        let rest = one.profile().strip_prefix(&label);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(" · "))
    })
}

/// The names of the sources with their repositories. The MCP connection of the
/// agent comes first, and nobody has to choose while there is nothing else.
fn sources(
    draft: &ConnectionDraft,
    worker: Option<&AgentProfile>,
) -> Vec<(String, Option<String>)> {
    let mut all = vec![("MCP connection of this agent".to_owned(), None)];
    if draft.service == Service::Github
        && let Some(worker) = worker
        && let Some(report) = &draft.offer
    {
        let more = offers(report, worker).filter_map(|one| {
            let repository = one.github.as_ref()?;
            Some((
                source("this computer", repository),
                Some(repository.clone()),
            ))
        });
        all.extend(more);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::service_agents::State;

    const APP: &str = "northstar/storefront";

    fn worker(name: &str) -> AgentProfile {
        AgentProfile {
            provider: Provider::Codex,
            id: name.to_lowercase(),
            name: name.into(),
        }
    }

    fn draft(choices: &[(&str, Option<&str>)]) -> ConnectionDraft {
        let choices = choices.iter().zip('a'..).map(|((name, github), letter)| {
            let own = format!("{name} · Codex");
            Candidate {
                key: letter.to_string().repeat(64),
                offer: letter.to_string().repeat(64),
                name: match github {
                    Some(repository) => Candidate::through_github(&own, repository),
                    None => own,
                },
                remaining: Some(80),
                ready: true,
                state: State::Available,
                checks: None,
                job: None,
                github: github.map(str::to_owned),
            }
        });
        let report = Report {
            service: Service::Github,
            issued: 1,
            folder: "storefront".into(),
            timezone: "Europe/Berlin".into(),
            reading: false,
            choices: choices.collect(),
            reserve: 20,
            tools: None,
            cli: Some(GithubCli::Ready),
        };
        let mut draft = ConnectionDraft::new(Service::Github);
        draft.offer = Some(report);
        draft
    }

    /// The form offers what the host found for this agent, and the MCP
    /// connection stands first until someone chooses.
    #[test]
    fn each_agent_has_its_own_sources() {
        let mut draft = draft(&[("Work", None), ("Work", Some(APP)), ("Home", None)]);
        assert_eq!(draft.repository, None);
        let names = |draft: &ConnectionDraft, name: &str| {
            let sources = sources(draft, Some(&worker(name)));
            sources.into_iter().map(|one| one.0).collect::<Vec<_>>()
        };
        let mcp = "MCP connection of this agent";
        let cli = "GitHub CLI on this computer · northstar/storefront";
        assert_eq!(names(&draft, "Work"), [mcp, cli]);
        assert_eq!(names(&draft, "Home"), [mcp]);
        // The name of one agent can start like the name of another.
        assert_eq!(names(&draft, "Wor"), [mcp]);
        let report = draft.offer.as_ref().unwrap();
        let through =
            offers(report, &worker("Work")).find(|one| one.github.as_deref() == Some(APP));
        assert_eq!(through.unwrap().offer, "b".repeat(64));
        draft.service = Service::Email;
        assert_eq!(names(&draft, "Work"), [mcp]);
        (draft.service, draft.offer) = (Service::Github, None);
        assert_eq!(names(&draft, "Work"), [mcp]);
    }
}
