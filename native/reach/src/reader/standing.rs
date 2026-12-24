//! How a session stands, in words. Only a computer that this phone reaches
//! can say it. Old news never tells that an agent works or waits.
use super::{DevicePrompt, DeviceTask};
use serde::{Deserialize, de::IgnoredAny};
use std::borrow::Cow;
use togle_session::AgentStatus;

/// What an agent waits for once its turn is over.
#[derive(Clone, Copy, Default, Deserialize)]
struct Background {
    monitors: usize,
    shells: usize,
}

/// What a report adds to the plain state of a session.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Signs {
    setup: Option<String>,
    signed_out: bool,
    account_changed: bool,
    turn_over: bool,
    waiting_on: Option<Background>,
    monitors: Vec<IgnoredAny>,
    shells: Vec<IgnoredAny>,
}

/// One meaning for each state, in a list, in Chat and over a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// The canonical state shared by the session list, chat and terminal.
    pub state: &'static str,
    /// More exact words than the name of the state.
    pub says: Option<Cow<'static, str>>,
}

impl DeviceTask {
    pub fn standing(&self) -> Standing {
        let state = self.plain_state();
        if state == "offline" {
            return Standing { state, says: None };
        }
        let says = |state, says: &'static str| Standing {
            state,
            says: Some(says.into()),
        };
        let rests = !matches!(state, "working" | "waiting");
        if self.setup().is_some() {
            says("failed", "Setup needed")
        } else if self.signs.account_changed && rests {
            says("failed", "Check sign-in")
        } else if self.signs.signed_out {
            says("failed", "Signed out")
        } else if state == "waiting" && self.asks_a_question() {
            says("waiting", "Question for you")
        } else if let Some(words) = self.background(state) {
            Standing {
                state: "watching",
                says: Some(format!("Background · {words}").into()),
            }
        } else {
            Standing { state, says: None }
        }
    }

    /// What the agent needs before it can start.
    pub fn setup(&self) -> Option<&str> {
        self.signs
            .setup
            .as_deref()
            .filter(|setup| !setup.is_empty())
    }

    fn plain_state(&self) -> &'static str {
        match AgentStatus::from_report(&self.state, !self.pending.is_empty()) {
            // Nobody stopped a session that Togle does not run.
            AgentStatus::Stopped if self.elsewhere => "idle",
            status => status.as_str(),
        }
    }

    /// A newer status can retire an old question or background activity.
    /// Only a full host report grants actions, permissions and new requests.
    pub fn observe_status(&mut self, status: AgentStatus) {
        if status == AgentStatus::Offline {
            self.go_offline();
            return;
        }
        self.state.clear();
        self.state.push_str(status.as_str());
        if status != AgentStatus::Waiting {
            self.pending.clear();
            self.waiting_for = None;
            self.notice = None;
        }
        if self.standing().state != status.as_str() {
            self.signs = Signs::default();
        }
    }

    fn asks_a_question(&self) -> bool {
        let reason = self.waiting_for.as_deref();
        // An app that needs a sign-in has a card of its own.
        let question =
            |prompt: &DevicePrompt| matches!(prompt, DevicePrompt::Question { app: None, .. });
        matches!(reason, Some("an answer" | "a question"))
            || self.pending.iter().any(|request| question(&request.prompt))
    }

    /// A finished turn can leave monitors and shells that still run.
    fn background(&self, state: &str) -> Option<String> {
        let signs = &self.signs;
        let waits = match (state, signs.waiting_on) {
            ("idle" | "working", Some(waits)) => waits,
            ("idle", None) => signs.left(),
            ("working", None) if signs.turn_over => signs.left(),
            _ => return None,
        };
        let count = |count: usize, what: &str| match count {
            0 => None,
            1 => Some(format!("1 {what}")),
            _ => Some(format!("{count} {what}s")),
        };
        let parts = [
            count(waits.monitors, "monitor"),
            count(waits.shells, "shell"),
        ];
        let parts: Vec<_> = parts.into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(" and "))
    }
}

impl Signs {
    fn left(&self) -> Background {
        Background {
            monitors: self.monitors.len(),
            shells: self.shells.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn standing(extra: Value) -> (&'static str, String) {
        let mut row = json!({"key": "1", "title": "Release", "folder": "", "state": "idle"});
        let fields = row.as_object_mut().unwrap();
        fields.extend(extra.as_object().unwrap().clone());
        let row: DeviceTask = serde_json::from_value(row).unwrap();
        let Standing { state, says } = row.standing();
        (state, says.unwrap_or_default().into_owned())
    }

    #[test]
    fn a_problem_with_the_account_comes_before_the_state_of_the_agent() {
        for (extra, state, says) in [
            (json!({}), "idle", ""),
            (json!({"state": "running"}), "working", ""),
            (json!({"state": "ready"}), "ready", ""),
            (
                json!({"state": "ended", "signedOut": true}),
                "failed",
                "Signed out",
            ),
            (
                json!({"setup": "model-provider", "signedOut": true}),
                "failed",
                "Setup needed",
            ),
            (json!({"setup": null}), "idle", ""),
            (
                json!({"state": "offline", "signedOut": true}),
                "offline",
                "",
            ),
            (json!({"accountChanged": true}), "failed", "Check sign-in"),
            (
                json!({"accountChanged": true, "state": "working"}),
                "working",
                "",
            ),
        ] {
            assert_eq!(standing(extra.clone()), (state, says.into()), "{extra}");
        }
    }

    #[test]
    fn an_agent_that_asks_says_so() {
        let question = json!([{"id": "1", "kind": "question", "question": "Which one?"}]);
        let command = json!([{"id": "1", "kind": "command"}]);
        for (extra, says) in [
            (json!({"state": "waiting"}), ""),
            (json!({"state": "waiting", "waitingFor": "approval"}), ""),
            (
                json!({"state": "waiting", "waitingFor": "an answer"}),
                "Question for you",
            ),
            (json!({"pending": question}), "Question for you"),
            (json!({"pending": command}), ""),
        ] {
            assert_eq!(standing(extra.clone()), ("waiting", says.into()), "{extra}");
        }
    }

    #[test]
    fn work_in_the_background_shows_only_after_the_turn() {
        let one = json!([{"label": "build"}]);
        let two = json!([{"label": "a"}, {"label": "b"}]);
        for (extra, state, says) in [
            (
                json!({"monitors": one, "shells": two}),
                "watching",
                "Background · 1 monitor and 2 shells",
            ),
            (json!({"state": "working", "monitors": one}), "working", ""),
            (
                json!({"state": "working", "turnOver": true, "shells": one}),
                "watching",
                "Background · 1 shell",
            ),
            (
                json!({"state": "working", "waitingOn": {"monitors": 3, "shells": 0}}),
                "watching",
                "Background · 3 monitors",
            ),
            (json!({"state": "stopped", "monitors": one}), "stopped", ""),
        ] {
            assert_eq!(standing(extra.clone()), (state, says.into()), "{extra}");
        }
    }
}
