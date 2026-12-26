//! A question about a shell of a paired computer. It goes beside the screens
//! and the keys of that terminal, and the computer checks the right for each.
use super::terminal::request_id;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use togle_session::{
    Reply,
    shell::{Help, Helped},
};

/// Nobody knows whether the computer got it. A command in the prompt shows on
/// the screen, and Enter is still up to the person.
pub(super) const BROKEN: &str = "The connection broke. Look at the terminal and try again.";
const UNCLEAR: &str = "The paired computer did not answer. Try again.";

pub(super) struct Question {
    id: String,
    /// The terminal as the other computer knows it.
    lease: String,
    ask: Help,
}

impl Question {
    pub fn new(lease: &str, ask: Help) -> Result<Self> {
        Ok(Self {
            id: request_id()?,
            lease: lease.to_owned(),
            ask,
        })
    }

    pub fn note(&self, at: u64) -> Value {
        json!({"kind": "terminal-request", "id": self.id, "at": at,
            "request": {"op": "shell", "lease": self.lease, "ask": self.ask}})
    }

    pub fn receive(&self, note: &Value) -> Option<Result<Reply>> {
        let ours = note["kind"] == "terminal-response" && note["id"] == self.id;
        ours.then(|| {
            if let Some(message) = note["error"].as_str() {
                anyhow::bail!("{}", message.chars().take(240).collect::<String>());
            }
            let helped: Helped = serde_json::from_value(note["shell"].clone()).context(UNCLEAR)?;
            Ok(match helped.to(self.ask).context(UNCLEAR)? {
                Helped::Output(output) => Reply::ShellOutput(output),
                Helped::Port(conflict) => Reply::PortConflict(conflict),
                Helped::Typed => Reply::Ok,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_answer_to_this_question_counts() {
        let ask = Help::Free {
            number: 2,
            port: 3001,
        };
        let question = Question::new("a-lease", ask).unwrap();
        let note = question.note(7);
        let wire = json!({"op": "shell", "lease": "a-lease",
            "ask": {"free": {"number": 2, "port": 3001}}});
        assert_eq!((&note["request"], &note["at"]), (&wire, &json!(7)));
        let answer =
            |shell: Value| json!({"kind": "terminal-response", "id": note["id"], "shell": shell});
        assert!(matches!(
            question.receive(&answer(json!("typed"))),
            Some(Ok(Reply::Ok))
        ));
        let mut other = answer(json!("typed"));
        other["id"] = json!("another");
        assert!(question.receive(&other).is_none());
        for strange in [json!({"port": null}), json!("later"), Value::Null] {
            let said = question.receive(&answer(strange)).unwrap();
            assert_eq!(said.unwrap_err().to_string(), UNCLEAR);
        }
        let mut refused = answer(Value::Null);
        refused["error"] = json!("Another window types in this terminal.");
        let said = question.receive(&refused).unwrap().unwrap_err();
        assert_eq!(said.to_string(), "Another window types in this terminal.");
    }
}
