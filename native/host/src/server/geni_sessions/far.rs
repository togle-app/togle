//! Requests that a paired computer answers, and forms whose new children start
//! on other computers. Each waits under a ticket until `Finish` takes it.
use super::{Asker, Host, Linked, named_lead, refused, token};
use crate::{
    geni::{goals::peer, team},
    reach_setup::{GoalComputer, GoalRead},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_session::{
    Provider,
    team::{
        Agent, CHANGED, CHILD_ACCOUNT, Child, Key, NAME, NAME_CHILD, RESTRICTED, Request, Response,
    },
};

/// How long an answer is kept for whoever asked.
const KEPT: Duration = Duration::from_secs(60);
const WAITING: usize = 32;
/// How long a computer that does not answer is asked to end an agent again,
/// and the time between two tries.
const RELEASING: Duration = Duration::from_secs(10 * 60);
const AGAIN: Duration = Duration::from_secs(15);
const SILENT: &str = "That computer did not answer.";
const UNAVAILABLE: &str = "That computer is unavailable.";
const CLOSED: &str = "That computer does not allow this.";
const LOST: &str = "Open the form again.";

#[derive(Default)]
pub(super) struct Waiting {
    waits: BTreeMap<String, Wait>,
    /// Agents that are being ended again.
    releases: Vec<Release>,
}

/// A hire that its form can't use. It is taken back by its name, because its
/// computer may have started the agent without an answer.
struct Release {
    computer: String,
    phone: Option<String>,
    mark: String,
    made: Instant,
    asked: Instant,
    read: Option<GoalRead>,
}

impl Release {
    fn query(&self) -> peer::Query {
        let mark = self.mark.clone();
        peer::Query::Team {
            request: Box::new(Request::Release { mark }),
        }
    }

    /// Whether its computer has answered, or had time enough to.
    fn over(&mut self) -> bool {
        match self.read.as_ref().and_then(GoalRead::answer) {
            Some(Some(_)) => return true,
            Some(None) => self.read = None,
            None => {}
        }
        self.made.elapsed() >= RELEASING
    }
}

enum Wait {
    /// A request of this window that a paired computer answers.
    Forward {
        made: Instant,
        read: GoalRead,
        keeper: String,
        own: String,
    },
    Form(Box<Form>),
}

impl Wait {
    fn made(&self) -> Instant {
        match self {
            Self::Forward { made, .. } => *made,
            Self::Form(form) => form.made,
        }
    }
}

struct Form {
    made: Instant,
    asker: String,
    phone: Option<String>,
    /// The form as it came, with its local folders found.
    request: Request,
    hires: Vec<Hiring>,
}

/// A child that another computer starts.
struct Hiring {
    computer: GoalComputer,
    mark: String,
    title: String,
    read_only: bool,
    read: Option<GoalRead>,
    /// Its computer said no, so there is nothing to take back.
    refused: bool,
    answer: Option<Result<Agent, String>>,
}

impl Hiring {
    fn poll(&mut self) {
        if self.answer.is_some() {
            return;
        }
        let Some(answer) = self.read.as_ref().and_then(GoalRead::answer) else {
            return;
        };
        self.refused = matches!(
            &answer,
            Some(peer::Report::Refused { .. } | peer::Report::Denied)
        ) || matches!(
            &answer,
            Some(peer::Report::Team { response }) if matches!(**response, Response::Refused { .. })
        );
        self.answer = Some(match answer {
            Some(peer::Report::Team { response }) => match *response {
                Response::Hired { agent } => Ok(*agent),
                Response::Refused { text } => Err(text),
                _ => Err(CLOSED.into()),
            },
            Some(peer::Report::Refused { text }) => Err(text),
            Some(_) => Err(CLOSED.into()),
            None => Err(SILENT.into()),
        });
    }
}

/// What a form says about its session and the new children.
fn parts(request: &Request) -> Option<(Option<u64>, &[Child])> {
    match request {
        Request::Create { children, .. } => Some((None, children)),
        Request::Save { lead, children, .. } => Some((Some(*lead), children)),
        _ => None,
    }
}

impl Host {
    fn computer(&mut self, phone: Option<&str>, id: &str) -> Result<GoalComputer> {
        self.reach_setup
            .goal_computers(phone)
            .ok()
            .and_then(|computers| computers.into_iter().find(|computer| computer.id() == id))
            .context(UNAVAILABLE)
    }

    fn wait(&mut self, wait: Wait) -> Result<Response> {
        ensure!(
            self.leading.far.waits.len() < WAITING,
            "Too many requests wait for other computers. Try again."
        );
        let ticket = token()?;
        self.leading.far.waits.insert(ticket.clone(), wait);
        Ok(Response::Waits { ticket })
    }

    /// Ends the agents that a form started elsewhere and can't use, also those
    /// whose computer did not answer.
    fn end_hires(&mut self, form: &Form) {
        for hire in &form.hires {
            if hire.read.is_none() || hire.refused {
                continue;
            }
            let mut release = Release {
                computer: hire.computer.id().to_owned(),
                phone: form.phone.clone(),
                mark: hire.mark.clone(),
                made: Instant::now(),
                asked: Instant::now(),
                read: None,
            };
            let read = hire.computer.start(&self.reach_setup, release.query());
            release.read = read.ok();
            self.leading.far.releases.push(release);
        }
    }

    /// Asks a computer again that did not answer.
    fn end_again(&mut self) {
        let mut releases = std::mem::take(&mut self.leading.far.releases);
        releases.retain_mut(|release| !release.over());
        for release in &mut releases {
            if release.read.is_some() || release.asked.elapsed() < AGAIN {
                continue;
            }
            release.asked = Instant::now();
            let phone = release.phone.clone();
            if let Ok(computer) = self.computer(phone.as_deref(), &release.computer) {
                let read = computer.start(&self.reach_setup, release.query());
                release.read = read.ok();
            }
        }
        self.leading.far.releases = releases;
    }

    /// Lets go of what nobody came back for.
    pub(super) fn sweep(&mut self) {
        self.end_again();
        let far = &mut self.leading.far;
        let old: Vec<String> = far
            .waits
            .iter()
            .filter(|(_, wait)| wait.made().elapsed() >= KEPT)
            .map(|(ticket, _)| ticket.clone())
            .collect();
        for ticket in old {
            if let Some(Wait::Form(mut form)) = self.leading.far.waits.remove(&ticket) {
                form.hires.iter_mut().for_each(Hiring::poll);
                self.end_hires(&form);
            }
        }
    }

    /// The window of this computer asks a paired computer.
    pub(in crate::server) fn geni_sessions_far(
        &mut self,
        device: &str,
        mut request: Request,
    ) -> Response {
        self.sweep();
        let sent = (|| -> Result<Response> {
            let computer = self.computer(None, device)?;
            let own = computer.local().to_owned();
            request.rehost(&own, device);
            let query = peer::Query::Team {
                request: Box::new(request),
            };
            let read = computer.start(&self.reach_setup, query)?;
            self.wait(Wait::Forward {
                made: Instant::now(),
                read,
                keeper: device.to_owned(),
                own,
            })
        })();
        sent.unwrap_or_else(|error| refused(&error.to_string()))
    }

    /// Checks all that this computer can check, then asks the other computers
    /// to start their children. Nothing starts here yet.
    pub(super) fn start_far_form(&mut self, asker: &Asker, request: Request) -> Result<Response> {
        self.sweep();
        let (lead, children) = parts(&request).context(LOST)?;
        let (settings, own) = match &request {
            Request::Create {
                account,
                folder,
                settings,
                ..
            } => {
                self.prepared(account, folder)?;
                (settings, self.lead_account(None, Some(account))?)
            }
            Request::Save {
                lead,
                revision,
                settings,
                ..
            } => {
                let current = self.leading.book.lead(*lead)?.map(|team| team.revision);
                ensure!(*revision == current.unwrap_or(0), CHANGED);
                if current.is_none() {
                    self.check_convert(asker, *lead)?;
                }
                (settings, self.lead_account(Some(*lead), None)?)
            }
            _ => return Err(anyhow::anyhow!(LOST)),
        };
        let settings = settings.clone().clean().map_err(anyhow::Error::msg)?;
        let own_account = (own.0, own.1.as_deref());
        let here: Vec<Child> = children
            .iter()
            .filter(|child| child.host.is_none())
            .cloned()
            .collect();
        self.check_children(own_account, &here)?;
        let read_only = self.workers_read_only();
        let mut away = Vec::new();
        for child in children {
            let Some(host) = &child.host else {
                continue;
            };
            let title = child.title.trim();
            ensure!(!title.is_empty(), NAME_CHILD);
            ensure!(
                title.chars().count() <= NAME && !crate::credentials::contains_secret(title),
                "Use a shorter name, and leave credentials out."
            );
            ensure!(child.read_only || !read_only, RESTRICTED);
            // A paired computer gains no agent on a third computer this way.
            let theirs = asker
                .device
                .as_ref()
                .is_none_or(|device| device.phone || *host == device.id);
            ensure!(theirs, UNAVAILABLE);
            away.push((self.computer(asker.phone(), host)?, child.clone()));
        }
        let hidden = match lead {
            Some(lead) => self.hidden_links(asker, lead)?.len(),
            None => 0,
        };
        for link in &settings.links {
            ensure!(self.sees(asker, &link.key), togle_session::team::GONE);
        }
        self.chosen_links(lead, own_account, &settings, children.len() + hidden)?;
        let mut named = Vec::new();
        for (computer, child) in away {
            named.push((computer, child, token()?));
        }
        let hires = named
            .into_iter()
            .map(|(computer, child, mark)| {
                let title = child.title.trim().to_owned();
                let query = peer::Query::Team {
                    request: Box::new(Request::Hire {
                        account: child.account,
                        folder: child.folder,
                        title: title.clone(),
                        mark: mark.clone(),
                    }),
                };
                let read = computer.start(&self.reach_setup, query);
                Hiring {
                    computer,
                    mark,
                    title,
                    read_only: child.read_only,
                    refused: false,
                    answer: read.as_ref().err().map(|error| Err(error.to_string())),
                    read: read.ok(),
                }
            })
            .collect();
        self.wait(Wait::Form(Box::new(Form {
            made: Instant::now(),
            asker: asker.id.clone(),
            phone: asker.phone().map(str::to_owned),
            request,
            hires,
        })))
    }

    /// What became of a request that waits for other computers.
    pub(super) fn finish(&mut self, asker: &Asker, ticket: &str) -> Result<Response> {
        self.sweep();
        let again = || {
            Ok(Response::Waits {
                ticket: ticket.to_owned(),
            })
        };
        match self.leading.far.waits.get_mut(ticket) {
            None => return Ok(refused(LOST)),
            Some(Wait::Forward {
                read, keeper, own, ..
            }) => {
                // Only the window forwards.
                ensure!(asker.device.is_none(), LOST);
                let Some(answer) = read.answer() else {
                    return again();
                };
                let response = match answer {
                    Some(peer::Report::Team { mut response }) => {
                        response.rehost(keeper, own);
                        *response
                    }
                    Some(peer::Report::Refused { text }) => refused(&text),
                    Some(peer::Report::Denied) => Response::Denied,
                    _ => refused(SILENT),
                };
                self.leading.far.waits.remove(ticket);
                return Ok(response);
            }
            Some(Wait::Form(form)) => {
                ensure!(form.asker == asker.id, LOST);
                form.hires.iter_mut().for_each(Hiring::poll);
                if form.hires.iter().any(|hire| hire.answer.is_none()) {
                    return again();
                }
            }
        }
        let Some(Wait::Form(form)) = self.leading.far.waits.remove(ticket) else {
            return Ok(refused(LOST));
        };
        let saved = self.save_form(asker, &form);
        if !matches!(saved, Ok(Response::Saved { .. })) {
            self.end_hires(&form);
        }
        saved
    }

    /// Saves a form whose other computers have answered.
    fn save_form(&mut self, asker: &Asker, form: &Form) -> Result<Response> {
        for hire in &form.hires {
            if let Some(Err(why)) = &hire.answer {
                let text = format!("{}: {why}", hire.computer.name);
                return Ok(refused(&text));
            }
        }
        // Permissions can change while the other computers start.
        if let Some(why) = asker.refuses(&form.request) {
            return Ok(refused(why));
        }
        if let Some(lead) = named_lead(&form.request) {
            ensure!(self.sees_session(asker, lead), super::UNSEEN);
        }
        let own: (Provider, Option<String>) = match &form.request {
            Request::Create { account, .. } => self.lead_account(None, Some(account))?,
            Request::Save { lead, .. } => self.lead_account(Some(*lead), None)?,
            _ => return Ok(refused(LOST)),
        };
        let mut hired = Vec::new();
        for hire in &form.hires {
            let Some(Ok(agent)) = &hire.answer else {
                return Ok(refused(SILENT));
            };
            let theirs = (agent.provider, agent.account.as_deref());
            ensure!(
                team::same_account((own.0, own.1.as_deref()), theirs),
                CHILD_ACCOUNT
            );
            hired.push(Linked {
                key: Key {
                    host: Some(hire.computer.id().to_owned()),
                    session: agent.key.session,
                },
                read_only: hire.read_only,
                title: hire.title.clone(),
                provider: agent.provider,
                account: agent.account.clone(),
                computer: hire.computer.name.clone(),
                project: agent.project.clone(),
            });
        }
        let response = match form.request.clone() {
            Request::Create {
                account,
                folder,
                settings,
                mut children,
            } => {
                children.retain(|child| child.host.is_none());
                self.create_lead(asker, account, folder, settings, children, hired)
            }
            Request::Save {
                lead,
                revision,
                settings,
                mut children,
            } => {
                children.retain(|child| child.host.is_none());
                self.save_lead(asker, lead, revision, settings, children, hired)
            }
            _ => Ok(refused(LOST)),
        }?;
        // Their computers list the new agents from now on.
        self.relist();
        Ok(response)
    }
}
