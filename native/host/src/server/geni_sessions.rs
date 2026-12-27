//! Geni sessions of this computer: the requests of its window. The rules that
//! need no running agent are in `geni::team`.
use super::Host;
use crate::{
    cli::team::{Arrival, Heard},
    geni::team::{self, Book, Linked, Talk},
    local,
};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use togle_session::{
    AgentGroups, AgentStatus, FromDevice, PairedReply, Reply, Session,
    geni_manage::{Command, WorkerAccess},
    team::{
        Account, Agent, CHANGED, CHILD_ACCOUNT, CHILD_CLI, CHILD_REQUIRED, Child, Closed, EXPIRED,
        GONE, Item, Key, Lead, MEMBERS, MISSING, Member, Message, NAME, NAME_CHILD, Origin,
        Problem, QUESTION, READ_ONLY, RESTRICTED, REVIEW, Receipt, Recipient, Request, Response,
        Review, SENDER, Said, Settings, Turn as TeamTurn, View, check_messages, message_words,
    },
};

mod asker;
#[cfg(feature = "reach-setup")]
mod far;
#[cfg(feature = "reach-setup")]
mod paired;
mod partners;
#[cfg(feature = "reach-setup")]
mod served;

#[cfg(test)]
mod tests;

/// Reviews that nobody sent, more than one person looks at.
const HELD: usize = 16;
/// The same limit applies to the first page and earlier turns on a paired device.
const DEVICE_TURNS: usize = 20;
const UNSEEN: &str = "The Geni session is unavailable.";
pub(super) use asker::Asker;
#[cfg(any(feature = "reach-setup", test))]
use asker::Paired as PairedAsker;
#[cfg(feature = "reach-setup")]
pub(super) use partners::Visitor as PartnerVisitor;

pub(super) struct Desk {
    book: Book,
    /// Sessions that work together.
    partners: partners::Desk,
    reviews: BTreeMap<String, Held>,
    /// The agents that started here for a paired device.
    #[cfg(feature = "reach-setup")]
    hired: BTreeMap<u64, Mark>,
    /// Hires that were taken back before they arrived.
    #[cfg(feature = "reach-setup")]
    withdrawn: std::collections::VecDeque<Mark>,
    #[cfg(feature = "reach-setup")]
    paired: paired::Paired,
    /// Requests that wait for other computers.
    #[cfg(feature = "reach-setup")]
    far: far::Waiting,
}

/// A hire, by the device that asked and the name that it gave the request.
#[cfg(feature = "reach-setup")]
#[derive(PartialEq, Eq)]
struct Mark {
    asker: String,
    mark: String,
}

/// A review that waits for a person.
struct Held {
    viewer: String,
    lead: u64,
    revision: u64,
    made: Instant,
    from: Option<Key>,
    /// What the person saw of each agent, to tell whether it still holds.
    seen: BTreeMap<Key, String>,
}

/// An agent as this computer knows it now.
#[derive(Clone)]
struct Known {
    agent: Agent,
    running: bool,
}

impl Desk {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            book: Book::new(root),
            partners: partners::Desk::new(root),
            reviews: BTreeMap::new(),
            #[cfg(feature = "reach-setup")]
            hired: BTreeMap::new(),
            #[cfg(feature = "reach-setup")]
            withdrawn: Default::default(),
            #[cfg(feature = "reach-setup")]
            paired: paired::Paired::default(),
            #[cfg(feature = "reach-setup")]
            far: far::Waiting::default(),
        }
    }

    /// The Geni sessions of this computer.
    #[cfg(feature = "reach-setup")]
    pub(super) fn leads(&mut self) -> Result<Vec<u64>> {
        Ok(self.book.leads()?.map(|(id, _)| id).collect())
    }
}

/// The session that leads, when a request names it.
fn named_lead(request: &Request) -> Option<u64> {
    match request {
        Request::Open { lead }
        | Request::Earlier { lead, .. }
        | Request::Save { lead, .. }
        | Request::Pause { lead, .. }
        | Request::Return { lead, .. }
        | Request::Ask { lead, .. }
        | Request::Prepare { lead, .. }
        | Request::Dismiss { lead, .. } => Some(*lead),
        Request::Choices { lead, .. } => *lead,
        _ => None,
    }
}

fn refused(text: &str) -> Response {
    let line = team::cut(&crate::credentials::redacted(text, 240), 240);
    Response::Refused { text: line }
}

/// Words that a list or a card can show.
fn shown(text: &str, most: usize) -> Option<String> {
    if crate::credentials::contains_secret(text) {
        return None;
    }
    let text = togle_session::collab::visible(text);
    let text = team::cut(&crate::credentials::redacted(&text, most), most);
    (!text.is_empty()).then_some(text)
}

fn folder_name(folder: &Path) -> String {
    let name = folder.file_name().and_then(|name| name.to_str());
    shown(name.unwrap_or("Project"), 96).unwrap_or_else(|| "Project".into())
}

fn account_name(name: &str) -> Option<String> {
    togle_session::AgentProfile::valid_shared_name(name)
        .then(|| shown(name, 50))
        .flatten()
}

/// What a Geni session does. One that rests works while a linked agent does.
/// A command that an agent left running comes after that.
fn led(own: AgentStatus, members: impl Iterator<Item = AgentStatus>) -> AgentStatus {
    use AgentStatus::{Waiting, Watching, Working};
    if matches!(own, Waiting | Working) {
        return own;
    }
    let mut status = own;
    for member in members {
        match member {
            Working => return Working,
            Watching => status = Watching,
            _ => {}
        }
    }
    status
}

fn token() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("Could not save this."))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

/// A message as the agent reads it, below the line that says who sent it.
fn said_by(team: &str, text: &str) -> String {
    format!("Geni · {team} › {}", text.trim())
}

fn origin(talk: &str, session: Option<u64>) -> PairedReply {
    PairedReply {
        device: SENDER.into(),
        membership: 0,
        request: session.map_or_else(|| talk.to_owned(), |id| format!("{talk}:{id}")),
    }
}

impl Host {
    /// Everything that Geni sessions ask of this computer.
    pub(super) fn geni_sessions(&mut self, request: Request) -> Response {
        self.geni_sessions_for(&Asker::window(), request)
    }

    fn geni_sessions_for(&mut self, asker: &Asker, request: Request) -> Response {
        match self.geni_session_request(asker, request) {
            Ok(response) if response.valid() => response,
            Ok(_) => refused("Could not show this Geni session."),
            Err(error) => refused(&error.to_string()),
        }
    }

    fn geni_session_request(&mut self, asker: &Asker, request: Request) -> Result<Response> {
        if let Some(why) = asker.refuses(&request) {
            return Ok(refused(why));
        }
        if let Some(lead) = named_lead(&request) {
            ensure!(self.sees_session(asker, lead), UNSEEN);
        }
        let viewer = asker.id.as_str();
        let mut response = match request {
            Request::List => {
                // Agents that nobody could use end while someone looks.
                #[cfg(feature = "reach-setup")]
                self.sweep();
                self.list_leads()
            }
            Request::Open { lead } => self.open_lead_view(asker, lead),
            Request::Earlier { lead, before } => self.earlier_turns(asker, lead, before),
            Request::Choices { lead, account } => self.lead_choices(lead, account),
            Request::Create { ref children, .. } | Request::Save { ref children, .. }
                if children.iter().any(|child| child.host.is_some()) =>
            {
                return self.start_far_form(asker, request);
            }
            Request::Create {
                account,
                folder,
                settings,
                children,
            } => self.create_lead(asker, account, folder, settings, children, Vec::new()),
            Request::Save {
                lead,
                revision,
                settings,
                children,
            } => self.save_lead(asker, lead, revision, settings, children, Vec::new()),
            Request::Pause {
                lead,
                revision,
                paused,
            } => self.pause_lead(lead, revision, paused),
            Request::Return { lead, revision } => {
                self.leading.book.retire(lead, revision)?;
                self.forget_reviews(lead)?;
                Ok(Response::Done)
            }
            Request::Ask {
                lead,
                text,
                only,
                answer,
            } => self.ask_lead(asker, lead, text, only, answer),
            Request::Prepare {
                lead,
                only,
                from,
                text,
            } => self.prepare_messages(asker, lead, only, from, &text),
            Request::Check { ticket, chosen } => {
                let problem = self.review_problem(asker, &ticket, &chosen)?;
                Ok(Response::Checked { problem })
            }
            Request::Send { ticket, messages } => self.send_messages(asker, &ticket, messages),
            Request::Discard { ticket } => {
                let own = |held: &Held| held.viewer == viewer;
                if self.leading.reviews.get(&ticket).is_some_and(own) {
                    self.leading.reviews.remove(&ticket);
                }
                Ok(Response::Done)
            }
            Request::Dismiss { lead, turn, key } => {
                ensure!(self.sees(asker, &key), CHANGED);
                self.dismiss_receipt(viewer, lead, &turn, &key)
            }
            Request::Workers { read_only } => {
                if let Some(read_only) = read_only {
                    let access = if read_only {
                        WorkerAccess::ReadOnly
                    } else {
                        WorkerAccess::AskFirst
                    };
                    let now = crate::workspace::now();
                    self.control.run(Command::Workers { access }, now)?;
                    self.settle_letters()?;
                }
                let read_only = self.workers_read_only();
                Ok(Response::Workers { read_only })
            }
            Request::Places => self.places(asker),
            Request::Hire {
                account,
                folder,
                title,
                mark,
            } => self.hire(asker, account, folder, title, mark),
            Request::Release { mark } => self.release(asker, mark),
            Request::Finish { ticket } => return self.finish(asker, &ticket),
        }?;
        self.keep_seen(asker, &mut response);
        Ok(response)
    }

    #[cfg(not(feature = "reach-setup"))]
    fn sees_session(&mut self, _asker: &Asker, _id: u64) -> bool {
        true
    }

    #[cfg(not(feature = "reach-setup"))]
    fn sees(&mut self, _asker: &Asker, _key: &Key) -> bool {
        true
    }

    #[cfg(not(feature = "reach-setup"))]
    fn keep_seen(&mut self, _asker: &Asker, _response: &mut Response) {}

    #[cfg(not(feature = "reach-setup"))]
    fn start_far_form(&mut self, _asker: &Asker, _request: Request) -> Result<Response> {
        bail!("That computer is unavailable.")
    }

    #[cfg(not(feature = "reach-setup"))]
    fn finish(&mut self, _asker: &Asker, _ticket: &str) -> Result<Response> {
        bail!("Open the form again.")
    }

    #[cfg(not(feature = "reach-setup"))]
    fn places(&mut self, _asker: &Asker) -> Result<Response> {
        bail!("That computer is unavailable.")
    }

    #[cfg(not(feature = "reach-setup"))]
    fn hire(&mut self, _: &Asker, _: Account, _: String, _: String, _: String) -> Result<Response> {
        bail!("That computer is unavailable.")
    }

    #[cfg(not(feature = "reach-setup"))]
    fn release(&mut self, _asker: &Asker, _mark: String) -> Result<Response> {
        bail!("That computer is unavailable.")
    }

    fn forget_reviews(&mut self, lead: u64) -> Result<()> {
        self.leading.reviews.retain(|_, held| held.lead != lead);
        // Honor a revoked link or a pause before the next command can
        // restore access. The background check can run a second later.
        self.settle_letters()
    }

    /// One session of this computer, running or not.
    fn record(&self, id: u64) -> Option<(Session, bool)> {
        match self.cli.get(&id) {
            Some(journal) => {
                let row = journal.live();
                let running = !row.ended;
                Some((row, running))
            }
            None => {
                let row = self.saved.iter().find(|row| row.id == id)?;
                Some((row.clone(), false))
            }
        }
    }

    fn known_here(&self, groups: &AgentGroups, id: u64) -> Option<Known> {
        let (row, running) = self.record(id)?;
        let profile = row.cli.as_ref()?;
        let status = match row.agent_status {
            Some(status) if running => status,
            _ if running => AgentStatus::Idle,
            _ => AgentStatus::Stopped,
        };
        let journal = self.cli.get(&id);
        let report = match status {
            AgentStatus::Waiting => Some("Waiting for you in its terminal.".to_owned()),
            _ => journal
                .and_then(|journal| journal.last_words())
                .and_then(|words| shown(&words, Agent::REPORT)),
        };
        let title = shown(&groups.title(&row), 180).unwrap_or_else(|| "Agent".into());
        let agent = Agent {
            key: Key::here(id),
            title,
            provider: profile.provider,
            account: account_name(&profile.name),
            computer: crate::computer::label(),
            project: folder_name(&row.folder),
            status,
            report,
            closed: (!running).then_some(Closed::Stopped),
        };
        Some(Known { agent, running })
    }

    /// The linked agent, or what was kept of it when nobody has it now.
    fn member(&mut self, groups: &AgentGroups, link: &Linked) -> Known {
        let found = match &link.key.host {
            None => self.known_here(groups, link.key.session),
            Some(_) => self.known_paired(&link.key),
        };
        found.unwrap_or_else(|| Known {
            agent: Agent {
                key: link.key.clone(),
                title: link.title.clone(),
                provider: link.provider,
                account: link.account.clone(),
                computer: link.computer.clone(),
                project: link.project.clone(),
                status: AgentStatus::Offline,
                report: None,
                closed: Some(Closed::Offline),
            },
            running: false,
        })
    }

    #[cfg(not(feature = "reach-setup"))]
    fn known_paired(&mut self, _key: &Key) -> Option<Known> {
        None
    }

    fn lead_status(
        &mut self,
        groups: &AgentGroups,
        lead: u64,
        links: &[Linked],
        paused: bool,
    ) -> (AgentStatus, bool) {
        let Some(own) = self.known_here(groups, lead) else {
            return (AgentStatus::Offline, true);
        };
        let missing = self.profile_hidden(lead);
        if paused || missing || !own.running {
            return (own.agent.status, missing);
        }
        let members = links
            .iter()
            .map(|link| self.member(groups, link).agent.status);
        (led(own.agent.status, members), false)
    }

    fn lead_summary(&mut self, groups: &AgentGroups, id: u64, team: &team::Team) -> Lead {
        let own = self.known_here(groups, id);
        let (status, missing) = self.lead_status(groups, id, &team.links, team.paused);
        let members = team.links.iter().map(|link| link.key.clone()).collect();
        let (provider, account) = own.map_or((togle_session::Provider::Codex, None), |own| {
            (own.agent.provider, own.agent.account)
        });
        let mut lead = team::summary(id, team, members, status, provider, account);
        lead.missing = missing;
        lead
    }

    fn list_leads(&mut self) -> Result<Response> {
        let groups = self.groups.read()?.clone();
        let teams: Vec<_> = self
            .leading
            .book
            .leads()?
            .map(|(id, team)| (id, team.clone()))
            .collect();
        let leads = teams
            .iter()
            .map(|(id, team)| self.lead_summary(&groups, *id, team))
            .collect();
        Ok(Response::Leads {
            leads,
            read_only: self.workers_read_only(),
            writes: true,
        })
    }

    fn team(&mut self, lead: u64) -> Result<team::Team> {
        self.leading.book.lead(lead)?.cloned().context(CHANGED)
    }

    fn open_lead_view(&mut self, asker: &Asker, lead: u64) -> Result<Response> {
        self.ask_paired_if_linked(lead)?;
        self.settle_talks(lead)?;
        let groups = self.groups.read()?.clone();
        let team = self.team(lead)?;
        let read_only = self.workers_read_only();
        let known: Vec<_> = team
            .links
            .iter()
            .map(|link| self.member(&groups, link))
            .collect();
        // The names of linked agents change without anyone changing a setting.
        let names: Vec<_> = team
            .links
            .iter()
            .zip(&known)
            .filter(|(_, known)| known.agent.status != AgentStatus::Offline)
            .map(|(link, known)| Linked {
                key: link.key.clone(),
                read_only: link.read_only,
                title: known.agent.title.clone(),
                provider: known.agent.provider,
                account: known.agent.account.clone(),
                computer: known.agent.computer.clone(),
                project: known.agent.project.clone(),
            })
            .collect();
        self.leading.book.rename(lead, &names)?;
        let members = team
            .links
            .iter()
            .zip(known)
            .map(|(link, known)| {
                let mut agent = known.agent;
                if agent.closed.is_none() && (link.read_only || read_only) {
                    agent.closed = Some(Closed::ReadOnly);
                }
                Member {
                    agent,
                    read_only: link.read_only,
                }
            })
            .collect();
        // Turns with an agent that left, or that this device does not see,
        // stay away.
        let talks: Vec<Talk> = self.leading.book.talks(lead)?.to_vec();
        let turns = self.turns_for(asker, &team, &talks);
        let earlier = self.leading.book.has_older_talks(lead);
        let summary = self.lead_summary(&groups, lead, &team);
        let project = self
            .record(lead)
            .map(|(row, _)| folder_name(&row.folder))
            .unwrap_or_else(|| "Project".into());
        Ok(Response::Open {
            view: Box::new(View {
                lead: summary,
                computer: crate::computer::label(),
                project,
                origin: team.origin,
                members,
                turns,
                earlier,
                writes: asker.writes(),
                read_only,
                hidden: false,
            }),
        })
    }

    fn turns_for(&mut self, asker: &Asker, team: &team::Team, talks: &[Talk]) -> Vec<TeamTurn> {
        talks
            .iter()
            .filter(|talk| {
                talk.agents()
                    .all(|key| team.link(key).is_some() && self.sees(asker, key))
            })
            .map(|talk| talk.seen_on(&asker.id))
            .collect()
    }

    /// The turns before one that this device has.
    fn earlier_turns(&mut self, asker: &Asker, lead: u64, mut before: String) -> Result<Response> {
        let team = self.team(lead)?;
        loop {
            let talks = self.leading.book.talks(lead)?;
            let at = talks.iter().position(|talk| talk.id == before);
            let (talks, more) = match at.filter(|at| *at > 0) {
                Some(at) => {
                    let talks = talks[..at].to_vec();
                    (talks, self.leading.book.has_older_talks(lead))
                }
                None => self.leading.book.older_talks(lead, &before)?,
            };
            let mut turns = self.turns_for(asker, &team, &talks);
            let over = match asker.device {
                Some(_) => turns.len().saturating_sub(DEVICE_TURNS),
                None => 0,
            };
            turns.drain(..over);
            let more = more || over > 0;
            match talks.first() {
                // None of these are for this device.
                Some(first) if turns.is_empty() && more => before = first.id.clone(),
                _ => return Ok(Response::Earlier { turns, more }),
            }
        }
    }

    /// The account that a new or an existing session runs with.
    fn lead_account(
        &mut self,
        lead: Option<u64>,
        account: Option<&Account>,
    ) -> Result<(togle_session::Provider, Option<String>)> {
        if let Some(account) = account {
            let profile = local::profile(account.provider, &account.id)
                .map_err(|_| anyhow::anyhow!("Choose an available agent profile."))?;
            return Ok((account.provider, account_name(&profile.name)));
        }
        let lead = lead.context("Choose an available agent profile.")?;
        let (row, _) = self.record(lead).context(CHANGED)?;
        let profile = row.cli.context(CHANGED)?;
        Ok((profile.provider, account_name(&profile.name)))
    }

    /// Ordinary agents of one account that a session can lead.
    fn candidates(
        &mut self,
        lead: Option<u64>,
        account: (togle_session::Provider, Option<&str>),
    ) -> Result<Vec<Known>> {
        let groups = self.groups.read()?.clone();
        let leads: Vec<u64> = self.leading.book.leads()?.map(|(id, _)| id).collect();
        let jobs = crate::server::active_sessions(&self.jobs);
        let ids: Vec<u64> = self
            .cli
            .keys()
            .copied()
            .filter(|id| Some(*id) != lead && !leads.contains(id))
            .filter(|id| !groups.archived.contains(id) && !jobs.contains(id))
            .collect();
        let mut found: Vec<Known> = ids
            .into_iter()
            .filter_map(|id| {
                let (row, running) = self.record(id)?;
                if !running || !row.agent_item() {
                    return None;
                }
                self.known_here(&groups, id)
            })
            .collect();
        found.extend(self.paired_candidates());
        found.retain(|known| {
            let theirs = (known.agent.provider, known.agent.account.as_deref());
            team::same_account(account, theirs)
        });
        Ok(found)
    }

    #[cfg(not(feature = "reach-setup"))]
    fn paired_candidates(&mut self) -> Vec<Known> {
        Vec::new()
    }

    #[cfg(not(feature = "reach-setup"))]
    fn ask_paired_if_linked(&mut self, _lead: u64) -> Result<()> {
        Ok(())
    }

    fn lead_choices(&mut self, lead: Option<u64>, account: Option<Account>) -> Result<Response> {
        self.ask_paired();
        let (provider, name) = self.lead_account(lead, account.as_ref())?;
        let agents = self
            .candidates(lead, (provider, name.as_deref()))?
            .into_iter()
            .map(|known| known.agent)
            .collect();
        Ok(Response::Choices {
            agents,
            missing: self.silent_computers(),
        })
    }

    #[cfg(not(feature = "reach-setup"))]
    fn ask_paired(&mut self) {}

    #[cfg(not(feature = "reach-setup"))]
    fn silent_computers(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// Checks everything about the chosen sessions before anything starts.
    fn chosen_links(
        &mut self,
        lead: Option<u64>,
        account: (togle_session::Provider, Option<&str>),
        settings: &Settings,
        // Members that are not among the links: new ones, and those that the
        // asker does not see.
        more: usize,
    ) -> Result<Vec<Linked>> {
        let before = match lead {
            Some(lead) => self.leading.book.lead(lead)?.cloned(),
            None => None,
        };
        let read_only = self.workers_read_only();
        let choices = self.candidates(lead, account)?;
        let mut links = Vec::new();
        for link in &settings.links {
            let kept = before.as_ref().and_then(|team| team.link(&link.key));
            let found = choices.iter().find(|known| known.agent.key == link.key);
            let linked = match (found, kept) {
                (Some(known), _) => Linked {
                    key: link.key.clone(),
                    read_only: link.read_only,
                    title: known.agent.title.clone(),
                    provider: known.agent.provider,
                    account: known.agent.account.clone(),
                    computer: known.agent.computer.clone(),
                    project: known.agent.project.clone(),
                },
                (None, Some(kept)) => Linked {
                    read_only: link.read_only,
                    ..kept.clone()
                },
                (None, None) => bail!(GONE),
            };
            let writer = kept.is_some_and(|kept| !kept.read_only);
            let ready = found.is_some_and(|known| known.agent.closed.is_none());
            ensure!(
                link.read_only || writer || (ready && !read_only),
                RESTRICTED
            );
            links.push(linked);
        }
        ensure!(!links.is_empty() || more > 0, CHILD_REQUIRED);
        ensure!(
            links.len() + more <= MEMBERS,
            "Link up to 12 agent sessions."
        );
        Ok(links)
    }

    /// The folder and the program of a new CLI, checked before any starts.
    fn prepared(&mut self, account: &Account, folder: &str) -> Result<PathBuf> {
        local::profile(account.provider, &account.id)
            .map_err(|_| anyhow::anyhow!("Choose an available agent profile."))?;
        ensure!(
            local::executable(account.provider).is_some(),
            "Choose an available agent profile."
        );
        let folder = PathBuf::from(folder);
        let folder = folder
            .canonicalize()
            .ok()
            .filter(|folder| folder.is_dir())
            .context("Enter a session name and a project folder.")?;
        Ok(folder)
    }

    fn check_children(
        &mut self,
        account: (togle_session::Provider, Option<&str>),
        children: &[Child],
    ) -> Result<Vec<PathBuf>> {
        let read_only = self.workers_read_only();
        children
            .iter()
            .map(|child| {
                let title = child.title.trim();
                ensure!(!title.is_empty(), NAME_CHILD);
                ensure!(
                    title.chars().count() <= NAME && !crate::credentials::contains_secret(title),
                    "Use a shorter name, and leave credentials out."
                );
                let folder = self
                    .prepared(&child.account, &child.folder)
                    .map_err(|_| anyhow::anyhow!(CHILD_CLI))?;
                let theirs = self.lead_account(None, Some(&child.account))?;
                ensure!(
                    team::same_account(account, (theirs.0, theirs.1.as_deref())),
                    CHILD_ACCOUNT
                );
                ensure!(child.read_only || !read_only, RESTRICTED);
                Ok(folder)
            })
            .collect()
    }

    /// Starts one CLI and gives its session this name.
    fn start_named(&mut self, account: &Account, folder: PathBuf, title: &str) -> Result<u64> {
        let started = self.launch_profile(account.provider, account.id.clone(), folder)?;
        let Reply::Started(session) = started else {
            bail!("The agent did not start.");
        };
        let id = session.id;
        let version = self.groups.read().map(|groups| groups.version);
        if let Ok(version) = version {
            let change = togle_session::GroupChange::Title {
                session: id,
                name: title.to_owned(),
            };
            // A name that can't be saved does not stop the start.
            let _ = self.groups.change(version, change, &[session]);
        }
        Ok(id)
    }

    /// Ends what a form started when not all of it could be saved.
    fn undo_start(&mut self, ids: &[u64]) {
        for &id in ids {
            let _ = self.stop_terminal(id);
            self.sessions.remove(&id);
            if let Some(journal) = self.cli.remove(&id) {
                journal.erase();
            }
        }
    }

    /// The new children, with the links that lead to them.
    fn start_children(
        &mut self,
        children: &[Child],
        folders: Vec<PathBuf>,
        started: &mut Vec<u64>,
    ) -> Result<Vec<Linked>> {
        let mut links = Vec::new();
        for (child, folder) in children.iter().zip(folders) {
            let project = folder_name(&folder);
            let id = self.start_named(&child.account, folder, child.title.trim())?;
            started.push(id);
            let (provider, account) = self.lead_account(None, Some(&child.account))?;
            links.push(Linked {
                key: Key::here(id),
                read_only: child.read_only,
                title: child.title.trim().to_owned(),
                provider,
                account,
                computer: crate::computer::label(),
                project,
            });
        }
        Ok(links)
    }

    fn create_lead(
        &mut self,
        asker: &Asker,
        account: Account,
        folder: String,
        settings: Settings,
        children: Vec<Child>,
        // Children that already started on other computers.
        hired: Vec<Linked>,
    ) -> Result<Response> {
        let settings = settings.clean().map_err(anyhow::Error::msg)?;
        let (provider, name) = self.lead_account(None, Some(&account))?;
        let own = (provider, name.as_deref());
        let folder = self.prepared(&account, &folder)?;
        let folders = self.check_children(own, &children)?;
        for link in &settings.links {
            ensure!(self.sees(asker, &link.key), GONE);
        }
        let more = children.len() + hired.len();
        let mut links = self.chosen_links(None, own, &settings, more)?;
        links.extend(hired);
        let mut started = Vec::new();
        let saved = (|| -> Result<u64> {
            let lead = self.start_named(&account, folder, &settings.name)?;
            started.push(lead);
            links.extend(self.start_children(&children, folders, &mut started)?);
            self.leading
                .book
                .save(lead, 0, settings.clone(), links, None)?;
            Ok(lead)
        })();
        match saved {
            Ok(lead) => Ok(Response::Saved { lead }),
            Err(error) => {
                self.undo_start(&started);
                Err(error)
            }
        }
    }

    /// Refuses a change of role that would leave another session without a
    /// child, or that waits for a decision.
    fn check_convert(&mut self, asker: &Asker, lead: u64) -> Result<()> {
        let parents: Vec<(u64, team::Team)> = self
            .leading
            .book
            .leads()?
            .filter(|(_, team)| team.link(&Key::here(lead)).is_some())
            .map(|(id, team)| (id, team.clone()))
            .collect();
        for (parent, team) in &parents {
            ensure!(
                self.record(*parent).is_some() && self.sees_session(asker, *parent),
                "A linked Geni session is unavailable. Check access on its computer."
            );
            ensure!(
                team.links.len() > 1,
                togle_session::team::only_child(&team.name)
            );
        }
        let decision = self.cli.get(&lead).and_then(|journal| journal.attention());
        ensure!(
            !matches!(decision, Some((_, false))),
            "Review the command in this terminal before changing the session role."
        );
        Ok(())
    }

    fn save_lead(
        &mut self,
        asker: &Asker,
        lead: u64,
        revision: u64,
        settings: Settings,
        children: Vec<Child>,
        hired: Vec<Linked>,
    ) -> Result<Response> {
        let settings = settings.clean().map_err(anyhow::Error::msg)?;
        let (row, _) = self.record(lead).context(CHANGED)?;
        ensure!(
            row.agent_item() && row.cli.is_some(),
            "Choose an available agent profile."
        );
        let leads = self.leading.book.lead(lead)?.map(|team| team.revision);
        ensure!(revision == leads.unwrap_or(0), CHANGED);
        let converting = leads.is_none();
        if converting {
            self.check_convert(asker, lead)?;
        }
        let (provider, name) = self.lead_account(Some(lead), None)?;
        let own = (provider, name.as_deref());
        let folders = self.check_children(own, &children)?;
        // What this device does not see stays as it is.
        let hidden = self.hidden_links(asker, lead)?;
        for link in &settings.links {
            ensure!(self.sees(asker, &link.key), GONE);
        }
        let more = children.len() + hired.len() + hidden.len();
        let mut links = self.chosen_links(Some(lead), own, &settings, more)?;
        links.extend(hidden);
        links.extend(hired);
        let origin = converting.then(|| {
            let groups = self.groups.read().cloned().unwrap_or_default();
            let journal = self.cli.get(&lead);
            let said = |words: Option<String>| words.and_then(|w| shown(&w, Agent::REPORT));
            Origin {
                title: shown(&groups.title(&row), 180).unwrap_or_else(|| "Agent".into()),
                asked: said(journal.and_then(|journal| journal.first_words())),
                report: said(journal.and_then(|journal| journal.last_words())),
            }
        });
        let mut started = Vec::new();
        let saved = (|| -> Result<()> {
            links.extend(self.start_children(&children, folders, &mut started)?);
            self.leading
                .book
                .save(lead, revision, settings.clone(), links, origin)
        })();
        match saved {
            Ok(()) => {
                self.forget_reviews(lead)?;
                Ok(Response::Saved { lead })
            }
            Err(error) => {
                self.undo_start(&started);
                Err(error)
            }
        }
    }

    fn hidden_links(&mut self, asker: &Asker, lead: u64) -> Result<Vec<Linked>> {
        let team = self.leading.book.lead(lead)?;
        let links = team.map(|team| team.links.clone()).unwrap_or_default();
        Ok(links
            .into_iter()
            .filter(|link| !self.sees(asker, &link.key))
            .collect())
    }

    fn pause_lead(&mut self, lead: u64, revision: u64, paused: bool) -> Result<Response> {
        let team = self.team(lead)?;
        ensure!(team.revision == revision && team.paused != paused, CHANGED);
        if !paused {
            self.check_lead_runs(lead)?;
        }
        self.leading.book.pause(lead, revision, paused)?;
        self.forget_reviews(lead)?;
        Ok(Response::Done)
    }

    fn check_lead_runs(&mut self, lead: u64) -> Result<()> {
        if let Some(why) = self.control.rests() {
            bail!(why);
        }
        ensure!(
            self.record(lead).is_some_and(|(_, running)| running),
            "The Geni session is unavailable."
        );
        ensure!(!self.profile_hidden(lead), MISSING);
        Ok(())
    }

    /// Someone took the CLI profile of this session off the launchers. Its
    /// terminal goes on, and Geni leads nobody from it.
    fn profile_hidden(&self, id: u64) -> bool {
        let profile = self.record(id).and_then(|(row, _)| row.cli);
        profile.is_some_and(|profile| crate::local::offers::hides(&profile))
    }

    fn ask_lead(
        &mut self,
        asker: &Asker,
        lead: u64,
        text: String,
        only: Option<Key>,
        answer: bool,
    ) -> Result<Response> {
        self.ask_paired_if_linked(lead)?;
        let team = self.team(lead)?;
        ensure!(!team.paused, "Resume this Geni session first.");
        self.check_lead_runs(lead)?;
        let text = text.trim();
        ensure!(
            !text.is_empty() && text.chars().count() <= QUESTION,
            "Ask a shorter question."
        );
        let groups = self.groups.read()?.clone();
        let chosen: Vec<Linked> = team
            .links
            .iter()
            .filter(|link| only.as_ref().is_none_or(|key| *key == link.key))
            .filter(|link| self.sees(asker, &link.key))
            .cloned()
            .collect();
        let targets: Vec<Known> = chosen
            .iter()
            .map(|link| self.member(&groups, link))
            .collect();
        ensure!(!targets.is_empty(), "No accessible children.");
        let talk_id = token()?;
        let items = targets.iter().map(|known| {
            let agent = &known.agent;
            let words = match agent.status {
                AgentStatus::Offline => Some("This agent is offline.".to_owned()),
                _ => agent.report.clone(),
            };
            Item {
                key: agent.key.clone(),
                title: agent.title.clone(),
                provider: agent.provider,
                computer: agent.computer.clone(),
                said: Said::Report {
                    status: agent.status,
                    text: words
                        .unwrap_or_else(|| "No output yet. Ready for instructions.".to_owned()),
                },
            }
        });
        let mut talk = Talk::new(talk_id.clone(), now_millis(), items);
        talk.asked = text.to_owned();
        if answer {
            let reports: Vec<_> = talk
                .entries
                .iter()
                .filter_map(|entry| match &entry.item.said {
                    Said::Report { text, .. } => Some((entry.item.title.clone(), text.clone())),
                    Said::Sent { .. } => None,
                })
                .collect();
            let words = team::question(text, &team.purpose, &reports, 3_500);
            let journal = self.cli.get(&lead).context(CHANGED)?;
            talk.answer = Some(
                match journal.ask(words, origin(&talk_id, None), asker.devices()) {
                    Ok(()) => togle_session::team::Answer::Waits,
                    Err(error) => togle_session::team::Answer::Failed {
                        text: team::cut(
                            &crate::credentials::redacted(&error.to_string(), 200),
                            200,
                        ),
                    },
                },
            );
        }
        self.leading.book.add(lead, talk)?;
        Ok(Response::Done)
    }

    /// What a review shows of one agent, so a change to it can be told.
    fn evidence(&mut self, groups: &AgentGroups, link: &Linked) -> String {
        let agent = self.member(groups, link).agent;
        let seen = (
            &agent.key,
            &agent.title,
            &agent.account,
            &agent.project,
            agent.status,
            &agent.report,
            link.read_only,
        );
        let words = serde_json::to_vec(&seen).unwrap_or_default();
        format!("{:x}", Sha256::digest(words))
    }

    fn prepare_messages(
        &mut self,
        asker: &Asker,
        lead: u64,
        only: Option<Key>,
        from: Option<Key>,
        text: &str,
    ) -> Result<Response> {
        self.ask_paired_if_linked(lead)?;
        let team = self.team(lead)?;
        ensure!(!team.paused, "Resume this Geni session before sending.");
        ensure!(!self.workers_read_only(), READ_ONLY);
        self.check_lead_runs(lead)?;
        let groups = self.groups.read()?.clone();
        let source = match &from {
            Some(key) => {
                ensure!(self.sees(asker, key), CHANGED);
                let link = team.link(key).context(CHANGED)?.clone();
                let known = self.member(&groups, &link);
                ensure!(
                    known.running,
                    "The source session is unavailable. Reopen the handoff."
                );
                Some(known.agent)
            }
            None => None,
        };
        let targets: Vec<Linked> = team
            .links
            .iter()
            .filter(|link| only.as_ref().is_none_or(|key| *key == link.key))
            .filter(|link| Some(&link.key) != from.as_ref())
            .filter(|link| self.sees(asker, &link.key))
            .cloned()
            .collect();
        ensure!(!targets.is_empty(), "Select at least one agent.");
        let several = targets.len() > 1;
        // A result goes to one agent, until someone chooses more.
        let mut taken = false;
        let request = text.trim();
        let agents = targets
            .iter()
            .map(|link| {
                let known = self.member(&groups, link);
                let mut agent = known.agent;
                if agent.closed.is_none() && link.read_only {
                    agent.closed = Some(Closed::ReadOnly);
                }
                let detail = team::draft(&agent.title, "");
                let words = match &source {
                    Some(source) => {
                        let report = source.report.as_deref().unwrap_or("No output yet.");
                        let ask = if request.is_empty() { &detail } else { request };
                        team::handoff(&source.title, &source.computer, report, ask)
                    }
                    None if request.is_empty() => detail,
                    None if several => format!("{request}\n{detail}"),
                    None => request.to_owned(),
                };
                let chosen = agent.closed.is_none() && !taken;
                taken |= chosen && source.is_some();
                Recipient {
                    agent,
                    text: words,
                    chosen,
                }
            })
            .collect::<Vec<_>>();
        let seen = team
            .links
            .iter()
            .map(|link| (link.key.clone(), self.evidence(&groups, link)))
            .collect();
        let ticket = token()?;
        let reviews = &mut self.leading.reviews;
        reviews.retain(|_, held| held.made.elapsed() < Duration::from_secs(2 * REVIEW));
        while reviews.len() >= HELD {
            let oldest = reviews.iter().min_by_key(|(_, held)| held.made);
            let Some(id) = oldest.map(|(id, _)| id.clone()) else {
                break;
            };
            reviews.remove(&id);
        }
        reviews.insert(
            ticket.clone(),
            Held {
                viewer: asker.id.clone(),
                lead,
                revision: team.revision,
                made: Instant::now(),
                from: from.clone(),
                seen,
            },
        );
        Ok(Response::Review {
            review: Box::new(Review {
                ticket,
                lead,
                from: source,
                agents,
            }),
        })
    }

    /// Why a review can't be sent to these agents now.
    fn review_problem(
        &mut self,
        asker: &Asker,
        ticket: &str,
        chosen: &[Key],
    ) -> Result<Option<Problem>> {
        let problem = |text: &str, refresh: bool| {
            Some(Problem {
                text: team::cut(text, 240),
                refresh,
            })
        };
        // A pause or a changed setting ends a review. What someone wrote in it
        // goes on in a new one.
        let Some(held) = self.leading.reviews.get(ticket) else {
            return Ok(problem("Open the message review again.", true));
        };
        if held.viewer != asker.id {
            return Ok(problem("Open the message review again.", false));
        }
        let (lead, revision, from) = (held.lead, held.revision, held.from.clone());
        let (seen, expired) = (held.seen.clone(), held.made.elapsed().as_secs() >= REVIEW);
        if expired {
            return Ok(problem(EXPIRED, true));
        }
        let Some(team) = self.leading.book.lead(lead)?.cloned() else {
            return Ok(problem("The Geni session is unavailable.", false));
        };
        let running = self.record(lead).is_some_and(|(_, running)| running);
        if !running || !self.sees_session(asker, lead) {
            return Ok(problem(UNSEEN, false));
        }
        if self.profile_hidden(lead) {
            return Ok(problem(MISSING, false));
        }
        if let Some(why) = self.control.rests() {
            return Ok(problem(why, false));
        }
        if team.paused {
            return Ok(problem("Resume this Geni session before sending.", false));
        }
        if self.workers_read_only() {
            return Ok(problem(READ_ONLY, false));
        }
        if team.revision != revision {
            return Ok(problem(CHANGED, true));
        }
        let groups = self.groups.read()?.clone();
        if let Some(key) = &from {
            let source = team.link(key).map(|link| self.member(&groups, link));
            if !source.is_some_and(|known| known.running) || chosen.contains(key) {
                return Ok(problem(
                    "The source session is unavailable. Reopen the handoff.",
                    true,
                ));
            }
        }
        for key in chosen {
            let seen = self.sees(asker, key);
            let Some(link) = team.link(key).filter(|_| seen).cloned() else {
                return Ok(problem(
                    "A session changed. Check the linked sessions and review again.",
                    true,
                ));
            };
            let known = self.member(&groups, &link);
            // An agent of a paired computer can close there without going away.
            let shut = matches!(
                known.agent.closed,
                Some(Closed::Offline | Closed::Terminal | Closed::ReadOnly)
            );
            if known.agent.status == AgentStatus::Offline || shut {
                let text = format!(
                    "{} is offline or read only. Nothing will be sent.",
                    known.agent.computer
                );
                return Ok(problem(&text, true));
            }
            if !known.running {
                return Ok(problem("An agent is no longer available.", true));
            }
            if link.read_only {
                let text = format!("{} is linked for reading only.", known.agent.title);
                return Ok(problem(&text, true));
            }
        }
        // Everyone in it still says what the person read.
        for key in chosen.iter().chain(from.as_ref()) {
            let link = team.link(key).context(CHANGED)?;
            if seen.get(key) != Some(&self.evidence(&groups, link)) {
                let text = if from.is_some() {
                    "A result changed. Reopen the handoff with the latest result."
                } else {
                    "A session changed. Check the latest output and review again."
                };
                return Ok(problem(text, true));
            }
        }
        Ok(None)
    }

    fn send_messages(
        &mut self,
        asker: &Asker,
        ticket: &str,
        mut messages: Vec<Message>,
    ) -> Result<Response> {
        check_messages(messages.iter().map(|message| message.text.as_str()))
            .map_err(anyhow::Error::msg)?;
        for message in &mut messages {
            message.text = message_words(&message.text);
        }
        let mut keys: Vec<Key> = messages.iter().map(|message| message.key.clone()).collect();
        keys.sort();
        keys.dedup();
        ensure!(
            keys.len() == messages.len(),
            "Open the message review again."
        );
        if let Some(problem) = self.review_problem(asker, ticket, &keys)? {
            return Ok(refused(&problem.text));
        }
        // One review sends once.
        let held = self.leading.reviews.remove(ticket).context(CHANGED)?;
        let team = self.team(held.lead)?;
        let groups = self.groups.read()?.clone();
        let talk_id = token()?;
        let mut items = Vec::new();
        for message in &messages {
            let link = team.link(&message.key).context(CHANGED)?.clone();
            let agent = self.member(&groups, &link).agent;
            items.push(Item {
                key: agent.key.clone(),
                title: agent.title.clone(),
                provider: agent.provider,
                computer: agent.computer.clone(),
                said: Said::Sent {
                    text: message.text.clone(),
                    receipt: Receipt::Sending,
                },
            });
        }
        let mut talk = Talk::new(talk_id.clone(), now_millis(), items);
        talk.from = held.from.as_ref().and_then(|key| {
            let link = team.link(key)?;
            Some((key.clone(), link.title.clone()))
        });
        // Kept before anything goes out, so nothing is ever sent twice.
        self.leading.book.add(held.lead, talk)?;
        let (mut waits, mut open) = (false, false);
        for message in messages {
            let words = said_by(&team.name, &message.text);
            let receipt = match &message.key.host {
                None => {
                    let session = message.key.session;
                    let origin = origin(&talk_id, Some(session));
                    Some(self.hand_over(asker.devices(), session, origin, words, None))
                }
                Some(_) => self.deliver_paired(held.lead, &talk_id, &message.key, words),
            };
            open |= !matches!(receipt, Some(Receipt::Queued | Receipt::Received));
            if let Some(receipt) = receipt {
                waits |= receipt == Receipt::Queued;
                self.leading
                    .book
                    .settle(held.lead, &talk_id, &message.key, receipt)?;
            }
        }
        Ok(Response::Sent {
            turn: talk_id,
            waits,
            open,
        })
    }

    /// The one way into the queue of a session, for a person who leads it and
    /// for another agent, which is then the sender. The paired devices behind
    /// it need their right until the agent has it.
    fn hand_over(
        &mut self,
        devices: Vec<FromDevice>,
        session: u64,
        origin: PairedReply,
        words: String,
        sender: Option<togle_session::collab::Party>,
    ) -> Receipt {
        let refusal = |error: anyhow::Error| Receipt::Refused {
            text: team::cut(&crate::credentials::redacted(&error.to_string(), 200), 200),
        };
        if let Err(error) = self.ensure_job_idle(session) {
            return refusal(error);
        }
        let Some(journal) = self.cli.get(&session) else {
            return refusal(anyhow::anyhow!("An agent is no longer available."));
        };
        let result = match sender {
            Some(sender) => journal
                .take_from_session(devices, words, origin.clone(), sender)
                .map(|_| ()),
            None => journal.ask(words, origin.clone(), devices),
        };
        match journal.arrival(&origin, result) {
            Ok(Arrival::Waits) => Receipt::Queued,
            Ok(Arrival::Received) => Receipt::Received,
            Ok(Arrival::Unsure) => Receipt::Unconfirmed { dismissed: false },
            Err(error) => refusal(error),
        }
    }

    #[cfg(not(feature = "reach-setup"))]
    fn deliver_paired(&mut self, _: u64, _: &str, _: &Key, _: String) -> Option<Receipt> {
        Some(Receipt::Refused {
            text: "That computer is unavailable.".into(),
        })
    }

    /// What became of messages and questions that still waited.
    fn settle_talks(&mut self, lead: u64) -> Result<()> {
        self.settle_paired(lead)?;
        let Some(team) = self.leading.book.lead(lead)?.cloned() else {
            return Ok(());
        };
        let open: Vec<Talk> = self
            .leading
            .book
            .talks(lead)?
            .iter()
            .filter(|talk| talk.open())
            .cloned()
            .collect();
        for talk in open {
            if talk.answer == Some(togle_session::team::Answer::Waits) {
                let heard = self
                    .cli
                    .get(&lead)
                    .and_then(|journal| journal.heard(&origin(&talk.id, None)));
                let answer = match heard {
                    Some(Heard::Waits) => None,
                    Some(Heard::Said(text)) => Some(togle_session::team::Answer::Said {
                        text: shown(&text, togle_session::team::Answer::LENGTH)
                            .unwrap_or_else(|| "Open the terminal to read the answer.".into()),
                    }),
                    Some(Heard::Nothing) => Some(togle_session::team::Answer::Failed {
                        text: "Geni finished without an answer.".into(),
                    }),
                    None => Some(togle_session::team::Answer::Failed {
                        text: "The answer was lost. Ask again.".into(),
                    }),
                };
                if let Some(answer) = answer {
                    self.leading
                        .book
                        .edit(lead, &talk.id, |talk| talk.answer = Some(answer))?;
                }
            }
            for entry in &talk.entries {
                let key = &entry.item.key;
                let Said::Sent {
                    receipt: Receipt::Sending | Receipt::Queued,
                    ..
                } = &entry.item.said
                else {
                    continue;
                };
                if key.host.is_some() {
                    continue;
                }
                let allowed = !team.paused && team.link(key).is_some_and(|link| !link.read_only);
                let waits = self
                    .cli
                    .get(&key.session)
                    .and_then(|journal| journal.waits(&origin(&talk.id, Some(key.session))));
                let receipt = match waits {
                    Some(true) if allowed => continue,
                    Some(false) => Receipt::Received,
                    _ => Receipt::Unconfirmed { dismissed: false },
                };
                self.leading.book.settle(lead, &talk.id, key, receipt)?;
            }
        }
        Ok(())
    }

    #[cfg(not(feature = "reach-setup"))]
    fn settle_paired(&mut self, _lead: u64) -> Result<()> {
        Ok(())
    }

    fn dismiss_receipt(
        &mut self,
        viewer: &str,
        lead: u64,
        turn: &str,
        key: &Key,
    ) -> Result<Response> {
        self.team(lead)?;
        let changed = self.leading.book.edit(lead, turn, |talk| {
            for entry in &mut talk.entries {
                let unsure = matches!(
                    entry.item.said,
                    Said::Sent {
                        receipt: Receipt::Unconfirmed { .. },
                        ..
                    }
                );
                if unsure && entry.item.key == *key {
                    entry.read_on.insert(viewer.to_owned());
                }
            }
        })?;
        ensure!(changed, CHANGED);
        Ok(Response::Done)
    }
}
