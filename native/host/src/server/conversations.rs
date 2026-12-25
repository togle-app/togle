//! Conversations that began outside Togle, next to its own sessions. Their
//! records can be very long. What an answer needs from a disk is read before
//! it takes the host's lock, so typing in a terminal never waits for it.
use super::{Host, programs};
use crate::cli::{self, found};
use anyhow::{Result, anyhow};
use std::{path::Path, sync::Mutex, time::Duration};
use togle_session::{Action, AgentProfile, Reply, Session};

/// The window shows a page that takes longer as "Loading".
const PAGE: Duration = Duration::from_millis(250);
/// A list without the conversations of open tabs would close them.
const FIRST_LIST: Duration = Duration::from_millis(1500);
/// Continue needs the whole record first.
const CONTINUE: Duration = Duration::from_secs(20);

pub(super) fn prepare(host: &Mutex<Host>, action: &Action) {
    let Ok(root) = crate::codex::dev_home() else {
        return;
    };
    match action {
        Action::List | Action::PreviousTasks { .. } => found::first_look(&root, FIRST_LIST),
        Action::CodexChat { session } => found::settle(&root, *session, PAGE),
        Action::ResumeCli { session } => found::settle(&root, *session, CONTINUE),
        Action::EarlierChat { session, before } => older(host, &root, *session, before),
        _ => {}
    }
}

/// The same for a paired device. A phone asks less often, so it can wait.
#[cfg(feature = "reach-setup")]
pub(super) fn prepare_paired(host: &Mutex<Host>, request: &serde_json::Value) {
    use base64::Engine;
    let Ok(root) = crate::codex::dev_home() else {
        return;
    };
    #[cfg(feature = "geni-api")]
    if let Some(id) = super::geni_work::wanted(request) {
        found::settle(&root, id, 8 * PAGE);
        return;
    }
    let id = |value: &serde_json::Value| value["task"].as_str()?.parse::<u64>().ok();
    match request["kind"].as_str() {
        Some("want") => found::first_look(&root, FIRST_LIST),
        Some("phone-read") if request["query"]["kind"] == "session" => {
            let query = &request["query"];
            let Some(id) = id(query) else { return };
            found::settle(&root, id, 8 * PAGE);
            let before = query["before"].as_str().filter(|text| text.len() <= 172);
            let before = before
                .and_then(|text| {
                    base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .decode(text)
                        .ok()
                })
                .and_then(|text| String::from_utf8(text).ok());
            if let Some(before) = before {
                older(host, &root, id, &before);
            }
        }
        Some("act")
            if matches!(
                request["act"]["what"].as_str(),
                Some("continue-cli" | "take-over-cli")
            ) =>
        {
            if let Some(id) = id(&request["act"]) {
                found::settle(&root, id, CONTINUE / 2);
            }
        }
        _ => {}
    }
}

/// Another device takes over a conversation that runs in a terminal here. Its
/// program ends without the host's lock. Then the request goes on like any
/// other Continue, and everything is checked again. Returns a refusal.
#[cfg(feature = "reach-setup")]
pub(super) fn end_for_device(
    host: &Mutex<Host>,
    folder: &Path,
    from: &crate::reach_setup::Caller<'_>,
    request: &serde_json::Value,
) -> Option<serde_json::Value> {
    if request["kind"] != "act" || request["act"]["what"] != "take-over-cli" {
        return None;
    }
    let ended = host
        .lock()
        .unwrap()
        .terminal_for_device(folder, from, request)
        .and_then(|terminal| terminal.end());
    if let Err(error) = ended {
        let now = crate::reach_setup::now().unwrap_or_default();
        return Some(super::continuation::acted(
            request,
            now,
            Some(error.to_string()),
        ));
    }
    let id = request["act"]["task"]
        .as_str()
        .and_then(|id| id.parse().ok());
    if let Some((root, id)) = crate::codex::dev_home().ok().zip(id) {
        // The last words of the program belong to the conversation too.
        found::settle(&root, id, CONTINUE / 2);
    }
    None
}

fn older(host: &Mutex<Host>, root: &Path, id: u64, before: &str) {
    found::settle(root, id, CONTINUE);
    let live = {
        let Ok(host) = super::interactive::after_send(host, id) else {
            return;
        };
        host.cli.get(&id).map(|agent| agent.older(before))
    };
    if let Some(part) = live.unwrap_or_else(|| cli::older_saved(root, id, before)) {
        part.load();
    }
}

/// Moves a conversation here from the terminal where someone has it open.
/// The program there ends once nothing stands in the way any more.
pub(super) fn take_over(host: &Mutex<Host>, id: u64) -> Result<Reply> {
    let root = crate::codex::dev_home()?;
    found::settle(&root, id, CONTINUE);
    let terminal = host.lock().unwrap().in_terminal(&root, id)?;
    let Some(terminal) = terminal else {
        return host.lock().unwrap().resume_cli(id, Vec::new());
    };
    terminal.end()?;
    // Its last words belong to the conversation too.
    found::settle(&root, id, CONTINUE);
    let resumed = host.lock().unwrap().resume_cli(id, terminal.flags);
    resumed.map_err(|error| {
        let thread = terminal.thread;
        anyhow!(
            "{error} The conversation is saved: go on in your terminal with claude --resume {thread}"
        )
    })
}

impl Host {
    /// Only link sessions that are actually available on this computer.
    /// Signing into a different account with the same display name doesn't
    /// change the provider, profile and thread in a checklist reference.
    pub(super) fn previous_tasks(&mut self, review: Option<&str>) -> Result<Reply> {
        let root = crate::codex::dev_home()?;
        let external = found::known_threads(&root);
        let mut threads = Vec::new();
        for session in self.list_sessions() {
            if !session.agent_item() {
                continue;
            }
            let id = session.id;
            let thread = match self.cli.get(&id) {
                Some(agent) => agent.thread(),
                None => self
                    .threads
                    .get(&id)
                    .cloned()
                    .or_else(|| session.imported.as_ref().map(found::Thread::imported))
                    .or_else(|| session.outside.and_then(|_| external.get(&id).cloned())),
            };
            if let Some(thread) = thread {
                threads.push((id, thread));
            }
        }
        self.workspace.previous_tasks(threads, review)
    }

    pub(super) fn in_terminal(&mut self, root: &Path, id: u64) -> Result<Option<found::Takeover>> {
        anyhow::ensure!(!self.shutting_down, "Host is stopping");
        anyhow::ensure!(
            !super::gate_closed(self.update_gate.as_deref()),
            "Native Dev is checking an update"
        );
        let runs = |state: &super::SessionState| !state.process.ended();
        anyhow::ensure!(
            !self.sessions.get(&id).is_some_and(runs),
            "This conversation is already open here."
        );
        self.make_room()?;
        cli::Journal::in_terminal(root, id, |home, profile, thread| {
            self.ensure_thread_free(home, profile, thread)
        })
    }

    /// Every session: the ones that Togle runs or ran, and the conversations
    /// that the agents on this computer keep themselves. An agent that the
    /// person took off the lists has none.
    pub(super) fn list_sessions(&self) -> Vec<Session> {
        let mut all = self.known_sessions();
        let removed = programs::removed();
        all.retain(|session| !programs::belongs_to(session, &removed));
        all
    }

    fn known_sessions(&self) -> Vec<Session> {
        let own = self.own_sessions();
        let Ok(root) = crate::codex::dev_home() else {
            return own;
        };
        let mut starting = Vec::new();
        let own = own
            .into_iter()
            .map(|session| {
                let thread = match self.cli.get(&session.id) {
                    Some(agent) => {
                        let thread = agent.thread();
                        if thread.is_none() {
                            starting.extend(agent.starting());
                        }
                        thread
                    }
                    None => self.threads.get(&session.id).cloned(),
                };
                (session, thread)
            })
            .collect();
        found::complete(&root, own, &starting)
    }

    fn own_sessions(&self) -> Vec<Session> {
        self.sessions
            .values()
            .filter(|state| {
                !self.cli.contains_key(&state.process.session.id)
                    && !self.saved.iter().any(|session| {
                        session.id == state.process.session.id
                            && (session.terminal_history() || session.imported.is_some())
                    })
            })
            .map(|state| {
                let mut session = state.process.session.clone();
                session.ended = state.process.ended();
                session.updated_at = state.process.updated_millis();
                programs::live(&mut session, &state.process);
                session
            })
            .chain(self.cli.values().map(cli::Journal::live))
            .chain(self.jobs.values().filter_map(|job| {
                job.batch
                    .as_ref()
                    .filter(|b| b.archived())
                    .map(|batch| batch.session().clone())
            }))
            .chain(
                self.saved
                    .iter()
                    .filter(|session| !self.cli.contains_key(&session.id))
                    .cloned(),
            )
            .collect()
    }

    /// Whether this number stands for a conversation from outside Togle that
    /// nobody has continued here.
    pub(super) fn outside(&self, id: u64) -> Result<bool> {
        Ok(!self.cli.contains_key(&id) && found::outside(&crate::codex::dev_home()?, id))
    }

    /// The account that a conversation works with.
    pub(super) fn account_of(&self, id: u64) -> Option<AgentProfile> {
        let own = self.cli.get(&id).map(|agent| &agent.session);
        let own = own.or_else(|| self.saved.iter().find(|session| session.id == id));
        match own {
            Some(session) => session.cli.clone(),
            None => found::account(&crate::codex::dev_home().ok()?, id),
        }
    }
}
