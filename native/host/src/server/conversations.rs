//! Conversations that began outside Togle, next to its own sessions. Their
//! records can be very long. What an answer needs from a disk is read before
//! it takes the host's lock, so typing in a terminal never waits for it.
use super::Host;
use crate::cli::{self, found};
use anyhow::Result;
use std::{path::Path, sync::Mutex, time::Duration};
use togle_session::{Action, Session};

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
        Action::List => found::first_look(&root, FIRST_LIST),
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
        Some("act") if request["act"]["what"] == "continue-cli" => {
            if let Some(id) = id(&request["act"]) {
                found::settle(&root, id, CONTINUE / 2);
            }
        }
        _ => {}
    }
}

fn older(host: &Mutex<Host>, root: &Path, id: u64, before: &str) {
    found::settle(root, id, CONTINUE);
    let live = {
        let host = host.lock().unwrap();
        host.cli.get(&id).map(|agent| agent.older(before))
    };
    if let Some(part) = live.unwrap_or_else(|| cli::older_saved(root, id, before)) {
        part.load();
    }
}

impl Host {
    /// Every session: the ones that Togle runs or ran, and the conversations
    /// that the agents on this computer keep themselves.
    pub(super) fn list_sessions(&self) -> Vec<Session> {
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
}
