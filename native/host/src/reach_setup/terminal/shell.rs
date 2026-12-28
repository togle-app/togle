//! What a device asks about a shell that it has open: the last output, and a
//! free port for a server that found its own taken. The device needs the same
//! right and the same open view as for a key.
use super::{DISCONNECTED, Lease, Terminals, fresh, owns, refused, scoped, valid_id};
use crate::{reach_setup::Peer, server::SessionState};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use togle_session::shell::{Help, Helped, Holder};

const KEYS: &str = "Your last keys are still on their way. Try again.";

/// The kind of request that this is about.
const OPERATION: &str = "shell";

pub(crate) struct Question {
    pub session: u64,
    pub help: Help,
    primary: u64,
}

/// An agent answers in its own words, and Togle types nothing for it.
pub(super) fn plain(state: &SessionState) -> bool {
    let session = &state.process.session;
    !session.has_chat()
        && session.program.is_none()
        && !session.sign_in
        && session.background_job.is_none()
        && !state.process.ended()
}

impl Lease {
    fn current(&self, peer: &Peer<'_>) -> bool {
        owns(self, peer) && self.until > peer.now && self.revision == peer.book.revision()
    }
}

impl Question {
    pub fn asks(note: &Value) -> bool {
        note["kind"] == "terminal-request" && note["request"]["op"] == OPERATION
    }

    /// The answer as the device gets it. It knows the terminals of this
    /// session by the IDs of their tabs and hears nothing about others.
    pub fn answer(
        note: &Value,
        sessions: &BTreeMap<u64, SessionState>,
        said: Result<(Self, Helped)>,
    ) -> Value {
        let id = note["id"].as_str().unwrap_or_default();
        match said {
            Ok((question, mut helped)) => {
                if let Helped::Port(Some(found)) = &mut helped
                    && let Holder::Session(holder) = found.holder
                {
                    found.holder = question.place(sessions, holder);
                }
                json!({"kind": "terminal-response", "id": id, "shell": helped})
            }
            Err(error) => refused(id, &error),
        }
    }

    fn place(&self, sessions: &BTreeMap<u64, SessionState>, holder: u64) -> Holder {
        if holder == self.primary {
            return Holder::Pane(None);
        }
        let session = |id| sessions.get(id);
        let beside = session(&holder).zip(session(&self.primary));
        let beside = beside.filter(|(pane, master)| {
            let master = &master.process.session;
            pane.process.session.shell_of(master)
        });
        beside
            .and_then(|(pane, _)| pane.pane_key.clone())
            .map_or(Holder::Elsewhere, |key| Holder::Pane(Some(key)))
    }
}

impl Terminals {
    /// The shell that this device has open now, and what it wants to know. A
    /// request that is too old or has no ID gets no answer from here.
    pub(crate) fn question(
        &self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        note: &Value,
    ) -> Option<Result<Question>> {
        let asked = note["id"].as_str().is_some_and(valid_id)
            && note["at"].as_u64().is_some_and(|at| fresh(at, peer.now));
        asked.then(|| self.asked(sessions, root, peer, &note["request"]))
    }

    fn asked(
        &self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Question> {
        let lease = request["lease"].as_str().filter(|id| valid_id(id));
        let lease = self
            .leases
            .get(lease.context("Invalid terminal lease")?)
            .filter(|lease| lease.current(peer))
            .context(DISCONNECTED)?;
        let state = scoped(sessions, root, lease.primary, lease.session)?;
        ensure!(plain(state), "An agent runs in this terminal.");
        let help = Help::deserialize(&request["ask"]).context("Unknown terminal operation")?;
        let types = matches!(help, Help::Free { .. });
        ensure!(!types || lease.held.is_none(), KEYS);
        Ok(Question {
            session: lease.session,
            help,
            primary: lease.primary,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_question_about_a_shell_goes_this_way() {
        let note = |kind: &str, op: &str| json!({"kind": kind, "request": {"op": op}});
        assert!(Question::asks(&note("terminal-request", "shell")));
        assert!(!Question::asks(&note("terminal-request", "sync")));
        assert!(!Question::asks(&note("act", "shell")));
    }

    #[test]
    fn a_device_hears_nothing_about_a_terminal_that_it_does_not_see() {
        let question = |help| Question {
            session: 21,
            help,
            primary: 21,
        };
        let none = BTreeMap::new();
        let place = |holder| question(Help::Port).place(&none, holder);
        assert_eq!(place(21), Holder::Pane(None));
        assert_eq!(place(33), Holder::Elsewhere);
        let note = json!({"id": "a".repeat(22)});
        let found = Helped::Port(Some(togle_session::shell::Conflict {
            number: 1,
            port: 3000,
            holder: Holder::Session(33),
            offer: togle_session::shell::Offer::Full,
        }));
        let told = Question::answer(&note, &none, Ok((question(Help::Port), found)));
        assert_eq!(told["shell"]["port"]["holder"], "elsewhere");
        assert_eq!(told["id"], note["id"]);
        let refusal = anyhow::anyhow!(DISCONNECTED);
        let told = Question::answer(&note, &none, Err(refusal));
        assert_eq!(told["error"], DISCONNECTED);
        assert!(told["shell"].is_null());
    }
}
