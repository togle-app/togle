//! The account agent of a check: one for each check, in its profile and
//! folder. Where Togle keeps the conversation of the checks, the agent has a
//! terminal that goes on with it. It stays out of the list of sessions, and its
//! checks and the person take turns in it. A check whose agent holds mail or
//! calendar tools keeps none, so there is nothing to open.

use super::{Host, Mutex, unused::LOOKING};
use crate::{
    cli::{self, AccountThread, Journal, reading},
    local,
    workspace::account_agents::{AccountAgent, Former, Identity},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, sync_channel},
};
use togle_session::{
    Provider, Reply, ScheduledJob,
    account_agents::{Opened, Row},
};

const NOT_A_CHECK: &str = "Choose the check of an account.";
pub(super) const CHECKING: &str =
    "A check of this account is running. Open the terminal when it ends.";
pub(super) const BUSY: &str =
    "This account’s terminal is working or has unsent text. Run the check when it rests.";
pub(super) const GONE: &str = "Togle can’t open the saved conversation of this account agent again. Details still shows what each check said.";
pub(super) const NO_CONVERSATION: &str =
    "There is no conversation to open for this check. Details shows what it said and how it ended.";
pub(super) const STILL_WORKING: &str =
    "An account agent of this profile is still working. Try again when it rests.";
const CHANGED_MEANWHILE: &str = "This check changed. Open its terminal again.";
const NOT_NOW: &str = "Togle couldn’t open the saved conversation just now. Try again shortly. Details shows what each check said.";

/// What Codex said about the limits of an account terminal.
pub(super) struct Held {
    /// The profile that was asked.
    home: PathBuf,
    /// Why the terminal stays closed.
    refused: Option<&'static str>,
}

impl Held {
    /// It takes as long as Codex needs to start, so ask beside the session table.
    pub fn ask(view: reading::apps::View) -> Self {
        let refused = view.held().err();
        Self {
            home: view.home,
            refused,
        }
    }
}

/// Asks on a thread of its own whether every limit holds, for a check that is
/// to go on with a conversation.
pub(super) fn ask_beside(view: reading::apps::View) -> Receiver<bool> {
    let (tell, told) = sync_channel(1);
    // Nobody to tell is the same as a limit that doesn't hold.
    let _ = std::thread::Builder::new()
        .name("togle-account-rules".into())
        .spawn(move || {
            let _ = tell.send(view.held().is_ok());
        });
    told
}

/// "Open terminal". Codex says which of the limits hold before anything opens,
/// and nobody waits for the session table meanwhile.
pub(super) fn open(host: &Mutex<Host>, job: u64, again: bool) -> Result<Reply> {
    let view = {
        let mut host = host.lock().unwrap();
        host.admit(false)?;
        host.account_view(job)?
    };
    let held = view.map(Held::ask);
    let mut host = host.lock().unwrap();
    host.admit(false)?;
    host.open_account_agent(job, again, held)
}

/// What a run has to tell its account agent once it is over.
pub(super) struct AccountRun {
    /// The account that the check was to read.
    identity: Identity,
}

/// A run of a check that just ended.
pub(super) struct Over {
    pub job: u64,
    pub run: AccountRun,
    /// The conversation that Codex named.
    pub thread: Option<String>,
    /// It found another account than the one that the check read before.
    pub other: bool,
    /// Whether Codex keeps its conversation, once it started.
    pub kept: Option<bool>,
}

fn name_thread(threads: &mut Vec<String>, thread: &str) {
    if !threads.iter().any(|known| known == thread) {
        threads.push(thread.to_owned());
    }
}

/// Which check the agent is for, in which CLI profile and folder. A title
/// says nothing about whose account it reads.
fn key(job: &ScheduledJob) -> String {
    let setup = (job.id, &job.schedule.profile, &job.schedule.folder);
    serde_json::to_string(&setup).expect("a number and two names")
}

impl Host {
    /// What is verified about the account that this check reads.
    fn identity(&self, job: &ScheduledJob) -> Identity {
        // A connection and the address behind it, whatever it is called.
        let link = self.bound_account(job).map(|account| {
            let parts = (account.link, account.profile, account.address);
            serde_json::to_string(&parts).expect("three names")
        });
        self.workspace.source_identity(job.id, link.as_deref())
    }

    /// How to ask the Codex of this profile about an account terminal.
    pub(super) fn view_of(&self, home: &Path, project: &Path) -> Result<reading::apps::View> {
        Ok(reading::apps::View {
            program: local::executable(Provider::Codex).context("Install Codex first")?,
            home: home.to_owned(),
            folder: cli::account_folder(project)?,
            settings: reading::view_settings(home)?,
        })
    }

    /// What to ask before the terminal of this check opens. Nothing when no
    /// terminal would start.
    pub(super) fn account_view(&mut self, job: u64) -> Result<Option<reading::apps::View>> {
        let Some(job) = self.workspace.check_job(job) else {
            return Ok(None);
        };
        if !self.account_terminals().contains(&job.id) {
            return Ok(None);
        }
        let identity = self.identity(&job);
        let agent = self.workspace.account_agent(&key(&job));
        let runs = agent.is_some_and(|agent| {
            !agent.identity.differs(&identity) && self.live_terminal(agent.session)
        });
        if runs {
            return Ok(None);
        }
        let profile = local::scheduled_profile(&job.schedule.profile)?;
        let home = local::home(profile.provider, &profile.id)?;
        self.view_of(&home, &job.schedule.folder).map(Some)
    }

    /// "Open terminal": shows the terminal that the account has, or goes on
    /// with its conversation. `again` gives up one that can't open any more.
    /// Where Togle keeps no conversation, nothing starts, and neither does
    /// anything while `held` says that a limit doesn't hold.
    pub(super) fn open_account_agent(
        &mut self,
        job: u64,
        again: bool,
        held: Option<Held>,
    ) -> Result<Reply> {
        let job = self.workspace.check_job(job).context(NOT_A_CHECK)?;
        let key = key(&job);
        // What a change of account leaves behind stays hidden.
        self.note_account_threads();
        let identity = self.identity(&job);
        let known = self.account_agent_of(&key, &identity)?;
        let known = known.filter(|known| known.kept && !known.identity.differs(&identity));
        let Some(known) = known else {
            let words = NO_CONVERSATION.into();
            return Ok(Reply::AccountAgent(Opened::NoConversation { words }));
        };
        if self.live_terminal(known.session) {
            return self.account_opened(&key);
        }
        ensure!(!self.checking(job.id), CHECKING);
        let profile = local::scheduled_profile(&job.schedule.profile)?;
        let home = local::home(profile.provider, &profile.id)?;
        self.ensure_sign_in_idle(&home)?;
        let held = held.filter(|held| held.home == home);
        if let Some(words) = held.context(CHANGED_MEANWHILE)?.refused {
            let words = words.into();
            return Ok(Reply::AccountAgent(Opened::NoConversation { words }));
        }
        let folder = cli::account_folder(&job.schedule.folder)?;
        let view = cli::view(&home)?;
        let root = self.cli_ids.root()?.to_owned();
        let saved = match known.closed {
            true => AccountThread::Gone,
            false => Journal::account_thread(&root, known.session),
        };
        match saved {
            AccountThread::Goes(_) => {
                self.resume_account_terminal(&root, known.session, view)?;
                return self.account_opened(&key);
            }
            // One that nothing was ever said in has nothing to lose.
            AccountThread::Unwritten => {}
            // Starting another is the person's to ask for, and only once this
            // one is past opening.
            AccountThread::Gone if again => {}
            AccountThread::Gone => {
                let words = GONE.into();
                return Ok(Reply::AccountAgent(Opened::Gone { words }));
            }
            AccountThread::NotNow => {
                let words = NOT_NOW.into();
                return Ok(Reply::AccountAgent(Opened::NoConversation { words }));
            }
        }
        let provider = profile.provider;
        let program = local::executable(provider)
            .with_context(|| format!("Install {} first", provider.label()))?;
        self.forget_ended();
        let session = self.cli_ids.reserve()?;
        let (process, journal) =
            Journal::open_account(&root, session, profile, program, folder, job.id, view)?;
        self.keep_journal(session, journal);
        self.insert(process)?;
        let agent = AccountAgent {
            session,
            closed: false,
            ..known
        };
        self.workspace.keep_account_agent(&key, agent)?;
        self.account_opened(&key)
    }

    /// The conversation that the check of this job goes on with, and what to
    /// tell its account agent once the run is over. Only Codex keeps one.
    pub(super) fn account_run(
        &mut self,
        job: u64,
        provider: Provider,
    ) -> Option<(Option<String>, AccountRun)> {
        if provider != Provider::Codex {
            return None;
        }
        let job = self.workspace.check_job(job)?;
        self.note_account_threads();
        let identity = self.identity(&job);
        // Without its agent the check starts a conversation of its own.
        let agent = self.account_agent_of(&key(&job), &identity).ok().flatten();
        let agent = agent.filter(|agent| !agent.closed && !agent.identity.differs(&identity));
        let root = self.cli_ids.root().ok()?;
        let thread = match agent.map(|agent| Journal::account_thread(root, agent.session)) {
            Some(AccountThread::Goes(thread)) => Some(thread),
            // It keeps its place. This check starts a conversation that
            // nobody keeps.
            Some(AccountThread::NotNow) => return None,
            _ => None,
        };
        Some((thread, AccountRun { identity }))
    }

    /// Keeps the conversation of a check that is over for its account agent,
    /// and out of every list of sessions.
    pub(super) fn check_is_over(&mut self, over: Over) {
        let Over {
            job,
            run,
            thread,
            other,
            kept,
        } = over;
        let Some(job) = self.workspace.check_job(job) else {
            return;
        };
        let key = key(&job);
        // The person can pick another account while the check runs. What it
        // read stays with the account that it was asked to read.
        let now = self.identity(&job);
        let identity = match run.identity.differs(&now) {
            true => run.identity,
            false => run.identity.and(&now),
        };
        if let Some(thread) = &thread {
            // The folder of the checks is hidden too, so a miss shows nothing.
            let _ = self.keep_account_thread(&job, &key, identity, thread);
        }
        if let Some(mut agent) = self.workspace.account_agent(&key).cloned() {
            // A run that failed says nothing about the conversation. Whether
            // it can go on is read from the disk when someone asks for it.
            agent.closed |= other;
            agent.kept = kept.unwrap_or(agent.kept);
            let _ = self.workspace.keep_account_agent(&key, agent);
        }
    }

    fn keep_account_thread(
        &mut self,
        job: &ScheduledJob,
        key: &str,
        identity: Identity,
        thread: &str,
    ) -> Result<()> {
        let known = self.account_agent_of(key, &identity)?;
        let own = known
            .as_ref()
            .filter(|known| !known.identity.differs(&identity));
        let root = self.cli_ids.root()?.to_owned();
        self.forget_ended();
        let mut unwritten = None;
        if let Some(own) = own {
            let saved = Journal::account_thread(&root, own.session);
            let same = saved == AccountThread::Goes(thread.to_owned());
            // A terminal that someone uses keeps what it has.
            if same && !own.closed || self.live_terminal(own.session) {
                let mut agent = own.clone();
                name_thread(&mut agent.threads, thread);
                return self.workspace.keep_account_agent(key, agent);
            }
            let free = !self.cli.contains_key(&own.session);
            unwritten = (free && saved == AccountThread::Unwritten).then_some(own.session);
        }
        let profile = local::scheduled_profile(&job.schedule.profile)?;
        let folder = cli::account_folder(&job.schedule.folder)?;
        let session = match unwritten {
            Some(session) => session,
            None => self.cli_ids.reserve()?,
        };
        let row =
            Journal::keep_account_thread(&root, session, profile.clone(), &folder, job.id, thread)?;
        self.saved.retain(|saved| saved.id != session);
        self.saved.push(row);
        // Whatever another one takes the place of stays in the record.
        let replaces = unwritten.is_none();
        let (mut former, mut threads) = Default::default();
        if let Some(known) = known {
            (former, threads) = (known.former, known.threads);
            if replaces {
                former.push(Former {
                    identity: known.identity,
                    session: known.session,
                });
            }
        }
        name_thread(&mut threads, thread);
        let agent = AccountAgent {
            session,
            job: job.id,
            identity,
            former,
            closed: false,
            kept: false,
            provider: profile.provider,
            profile: profile.id,
            threads,
        };
        self.workspace.keep_account_agent(key, agent)
    }

    /// The agent of this check as it stands for this account. An account that
    /// the check read before gets its own history back, and one that is only
    /// now known keeps what the agent has.
    fn account_agent_of(&mut self, key: &str, identity: &Identity) -> Result<Option<AccountAgent>> {
        let Some(mut agent) = self.workspace.account_agent(key).cloned() else {
            return Ok(None);
        };
        if !agent.identity.differs(identity) {
            agent.identity = agent.identity.and(identity);
        } else if let Some(at) = agent
            .former
            .iter()
            .rposition(|former| former.identity.matches(identity))
        {
            if self.live_terminal(agent.session) {
                ensure!(self.rests_for_good(agent.session, true), BUSY);
                self.stop_terminal(agent.session)?;
            }
            let back = agent.former.remove(at);
            agent.former.push(Former {
                identity: std::mem::replace(&mut agent.identity, back.identity.and(identity)),
                session: std::mem::replace(&mut agent.session, back.session),
            });
        }
        self.workspace.keep_account_agent(key, agent.clone())?;
        Ok(Some(agent))
    }

    fn resume_account_terminal(&mut self, root: &Path, id: u64, view: Vec<String>) -> Result<()> {
        if let Some(journal) = self.cli.get(&id) {
            // Record how it ended before reading it back.
            journal.live();
        }
        if !self.sessions.contains_key(&id) {
            self.forget_ended();
        }
        let (process, journal) =
            Journal::resume_account(root, id, view, |home, profile, thread| {
                self.ensure_thread_free(home, profile, thread)
            })?;
        self.keep_journal(id, journal);
        self.insert(process)?;
        // One that nobody types into ends again after a while.
        self.session(id)?.resumed_account = true;
        Ok(())
    }

    fn account_opened(&self, key: &str) -> Result<Reply> {
        let agent = self.workspace.account_agent(key).context(NOT_A_CHECK)?;
        let row = self
            .account_row(agent)
            .context("This terminal has ended.")?;
        let row = Box::new(row);
        Ok(Reply::AccountAgent(Opened::Open { row }))
    }

    /// The checks whose agent has a conversation to open, for the account that
    /// each one reads now or read before.
    pub(super) fn account_terminals(&self) -> BTreeSet<u64> {
        let agents = self.workspace.account_agents();
        let agents = agents.filter_map(|(key, agent)| {
            let job = self.workspace.check_job(agent.job)?;
            if !agent.kept || self::key(&job) != *key {
                return None;
            }
            let now = self.identity(&job);
            let former = || agent.former.iter().any(|one| one.identity.matches(&now));
            (!agent.identity.differs(&now) || former()).then_some(job.id)
        });
        agents.collect()
    }

    /// The agent of each check that still exists.
    pub(super) fn account_agent_rows(&self) -> Vec<Row> {
        let agents = self.workspace.account_agents();
        agents
            .filter(|(key, agent)| {
                let job = self.workspace.check_job(agent.job);
                job.is_some_and(|job| self::key(&job) == **key)
            })
            .filter_map(|(_, agent)| self.account_row(agent))
            .collect()
    }

    fn account_row(&self, agent: &AccountAgent) -> Option<Row> {
        let live = self.cli.get(&agent.session).map(Journal::live);
        let saved = || self.saved.iter().find(|row| row.id == agent.session);
        let session = live.or_else(|| saved().cloned())?;
        let due = || self.workspace.due_checks(crate::workspace::now());
        let check_waits = !session.ended && due().iter().any(|job| job.id == agent.job);
        Some(Row {
            job: agent.job,
            session,
            check_waits,
        })
    }

    /// Whether this session is the account agent of a check, or was one for an
    /// account that the check read before.
    pub(super) fn is_account_agent(&self, id: u64) -> bool {
        let running = self.cli.get(&id).map(|agent| agent.session.account_agent);
        let saved = || self.saved.iter().find(|row| row.id == id);
        running.or_else(|| saved().map(|row| row.account_agent)) == Some(true)
            || self.workspace.account_agents().any(|(_, agent)| {
                agent.session == id || agent.former.iter().any(|one| one.session == id)
            })
    }

    fn live_terminal(&self, id: u64) -> bool {
        self.sessions
            .get(&id)
            .is_some_and(|state| !state.process.ended())
    }

    /// Whether this check runs now.
    fn checking(&self, job: u64) -> bool {
        let mut runs = self.jobs.values();
        runs.any(|dispatch| dispatch.job == job && dispatch.run.state.active())
    }

    /// The terminal rests: an empty prompt, nothing unsent and nothing at work.
    /// Unless the person `asked`, nobody may be looking at it either.
    pub(super) fn rests_for_good(&self, id: u64, asked: bool) -> bool {
        let Some(state) = self.sessions.get(&id) else {
            return true;
        };
        if state.process.ended() {
            return true;
        }
        let seen = || state.process.looked_within(LOOKING) || state.entry.hold().has_viewers();
        if !asked && seen() {
            return false;
        }
        let prompt = self.cli.get(&id).map(Journal::check_update_idle);
        matches!(prompt, Some(Ok(prompt)) if state.process.idle_for_update(Some(prompt)))
    }

    /// The scheduled checks whose account terminal is in use. A terminal that
    /// rests out of view ends here, and its check runs at the next look.
    pub(super) fn checks_that_wait(&mut self, at: i64) -> BTreeSet<u64> {
        let live: Vec<_> = self
            .workspace
            .account_agents()
            .filter(|(_, agent)| self.live_terminal(agent.session))
            .map(|(_, agent)| (agent.job, agent.session))
            .collect();
        let mut waits = BTreeSet::new();
        if live.is_empty() {
            return waits;
        }
        let due = self.workspace.due_checks(at);
        for (job, session) in live {
            let due = due.iter().any(|one| one.id == job);
            // One whose check is gone can't be opened any more.
            let over = due || self.workspace.check_job(job).is_none();
            if over && self.rests_for_good(session, false) {
                // Its conversation stays saved.
                let _ = self.stop_terminal(session);
            }
            if due {
                waits.insert(job);
            }
        }
        waits
    }

    /// A check that someone starts by hand takes the account terminal when it
    /// rests, also while the window shows it.
    pub(super) fn free_account_terminal(&mut self, job: u64) -> Result<()> {
        let job = self.workspace.check_job(job);
        let agent = job.and_then(|job| self.workspace.account_agent(&key(&job)));
        let Some(session) = agent.map(|agent| agent.session) else {
            return Ok(());
        };
        if self.live_terminal(session) {
            ensure!(self.rests_for_good(session, true), BUSY);
            self.stop_terminal(session)?;
        }
        Ok(())
    }

    /// Ends the account terminals of this profile, which the person has no way
    /// to finish. One at work refuses.
    pub(super) fn end_account_terminals(&mut self, home: &Path) -> Result<()> {
        let live: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, state)| {
                state.process.session.account_agent
                    && !state.process.ended()
                    && state.process.profile_home.as_deref() == Some(home)
            })
            .map(|(&id, _)| id)
            .collect();
        ensure!(
            live.iter().all(|&id| self.rests_for_good(id, true)),
            STILL_WORKING
        );
        for id in live {
            self.stop_terminal(id)?;
        }
        Ok(())
    }

    /// Remembers every conversation of an account agent, so that it never shows
    /// up as one that someone else started.
    pub(super) fn note_account_threads(&mut self) {
        let named: Vec<_> = self
            .workspace
            .account_agents()
            .filter_map(|(key, agent)| {
                let thread = self.cli.get(&agent.session)?.thread()?.thread;
                (!agent.threads.contains(&thread)).then(|| (key.clone(), thread))
            })
            .collect();
        for (key, thread) in named {
            if let Some(mut agent) = self.workspace.account_agent(&key).cloned() {
                agent.threads.push(thread);
                // The next look tries again.
                let _ = self.workspace.keep_account_agent(&key, agent);
            }
        }
    }

    pub(super) fn account_threads(&self) -> Vec<cli::found::Thread> {
        let agents = self.workspace.account_agents();
        agents
            .flat_map(|(_, agent)| {
                agent.threads.iter().map(|thread| cli::found::Thread {
                    provider: agent.provider,
                    profile: agent.profile.clone(),
                    thread: thread.clone(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
