//! A question that can read agent work and prepare changes. The model runs on
//! its own thread and reaches facts and operations only through the desk that
//! the host gave it. The desk belongs to one question from one person.
use super::{AskMode, api};
use crate::codex::geni::GeniProfile;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use togle_session::{
    GeniChatMessage, GeniResponse,
    geni_work::{Outcome, Progress, Stage},
};

pub(crate) mod book;
pub(crate) mod prompt;

/// A paired phone waits up to two minutes for an answer.
const LIMIT: Duration = Duration::from_secs(108);
/// After these rounds the model has to answer with what it has.
pub(super) const ROUNDS: usize = 5;
/// Earlier messages that go along with a question, and how much of each.
const EARLIER: usize = 8;
const EARLIER_TEXT: usize = 800;
const ANSWER: usize = 16_000;
pub(crate) const STOPPED: &str = "Geni stopped.";
pub(crate) const NO_ANSWER: &str = "The selected AI returned no answer. Try again.";

/// One operation as the model sees it.
#[derive(Clone, Debug)]
pub(crate) struct Tool {
    pub name: String,
    pub description: String,
    pub input: Value,
}

/// What the host puts in front of the model before the first word.
#[derive(Debug, Default)]
pub(crate) struct Opening {
    /// Added to the standing instructions.
    pub guidance: String,
    /// JSON. The model treats it as evidence, never as a request.
    pub facts: String,
    pub tools: Vec<Tool>,
    /// The person asked for a change, so the first step is an operation.
    pub change: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cached: u64,
}

pub(crate) trait Desk: Send {
    /// Collects the first facts. Paired computers can take a few seconds.
    fn open(&mut self) -> Result<Opening>;
    /// Runs one operation. The answer is what the model may read of it.
    fn call(&mut self, name: &str, input: &Value) -> String;
    fn spent(&mut self, tokens: Tokens);
    /// Returns the words to show and what comes with them.
    fn close(&mut self, text: &str) -> Result<(String, Outcome)>;
}

/// Shared with the window or phone that waits.
#[derive(Debug, Default)]
pub(crate) struct Live {
    stop: AtomicBool,
    progress: Mutex<Progress>,
}

impl Live {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().unwrap().clone()
    }

    pub fn stage(&self, stage: Stage) {
        self.progress.lock().unwrap().stage = stage;
    }

    fn write(&self, text: &str) {
        let mut progress = self.progress.lock().unwrap();
        progress.stage = Stage::Answering;
        progress.text = text[..text.floor_char_boundary(ANSWER)].to_owned();
    }

    fn finish(&self) {
        self.progress.lock().unwrap().done = true;
    }
}

/// Held by whoever waits for the answer. The work ends when nobody does.
#[derive(Debug)]
pub(crate) struct Watch(pub Arc<Live>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// One question that may use the desk.
pub(crate) struct Job {
    pub desk: Box<dyn Desk>,
    pub live: Arc<Live>,
}

/// What a provider needs while it works on the question.
pub(crate) struct Turn<'a> {
    desk: &'a mut dyn Desk,
    live: &'a Live,
    pub opening: &'a Opening,
    pub instructions: String,
    pub messages: Vec<GeniChatMessage>,
    pub deadline: Instant,
}

impl Turn<'_> {
    pub fn check(&self) -> Result<()> {
        ensure!(!self.live.stopped(), STOPPED);
        ensure!(
            Instant::now() < self.deadline,
            "Geni took too long. Try again."
        );
        Ok(())
    }

    pub fn write(&self, text: &str) {
        self.live.write(text);
    }

    pub fn spent(&mut self, tokens: Tokens) {
        self.desk.spent(tokens);
    }

    pub fn call(&mut self, name: &str, input: &Value) -> String {
        // Words from before an operation are not the answer.
        self.live.write("");
        if !self.opening.tools.iter().any(|tool| tool.name == name) {
            return "Unavailable in this context. Ask the user to review it in Togle.".into();
        }
        // Some models send their input as text.
        let parsed = input
            .as_str()
            .map(|text| serde_json::from_str(text).unwrap_or(Value::Null));
        let output = self.desk.call(name, parsed.as_ref().unwrap_or(input));
        self.live.stage(Stage::Answering);
        output
    }
}

/// The connection that a person chose for Geni.
pub(super) enum Engine {
    Codex(Box<GeniProfile>),
    Api(Box<api::Credential>),
    #[cfg(test)]
    Pretend(Arc<Pretend>),
}

/// Stands in for a model. It gets the desk like a real one.
#[cfg(test)]
pub(crate) type Pretend = dyn Fn(&mut Turn<'_>) -> Result<String> + Send + Sync;

/// A question that can only read what it brings along.
#[cfg(test)]
struct NoDesk;

#[cfg(test)]
impl Desk for NoDesk {
    fn open(&mut self) -> Result<Opening> {
        Ok(Opening::default())
    }

    fn call(&mut self, _: &str, _: &Value) -> String {
        String::new()
    }

    fn spent(&mut self, _: Tokens) {}

    fn close(&mut self, text: &str) -> Result<(String, Outcome)> {
        Ok((text.to_owned(), Outcome::default()))
    }
}

impl Engine {
    /// A question without a desk.
    pub(super) fn ask(
        self,
        messages: Vec<GeniChatMessage>,
        mode: AskMode,
        model: Option<String>,
        name: &str,
    ) -> Result<GeniResponse> {
        match self {
            Self::Codex(profile) => profile.ask(messages, mode, model, name),
            Self::Api(mut credential) => {
                if let Some(id) = model {
                    credential.model = id;
                }
                api::ask(*credential, messages, mode, name)
            }
            #[cfg(test)]
            Self::Pretend(answer) => {
                let text = answer(&mut Turn {
                    desk: &mut NoDesk,
                    live: &Live::default(),
                    opening: &Opening::default(),
                    instructions: String::new(),
                    messages,
                    deadline: Instant::now() + LIMIT,
                })?;
                Ok(GeniResponse {
                    text,
                    screen: None,
                    work: None,
                })
            }
        }
    }

    fn work(self, turn: &mut Turn<'_>, model: Option<String>) -> Result<String> {
        match self {
            Self::Codex(profile) => profile.work(turn, model.as_deref()),
            Self::Api(mut credential) => {
                if let Some(id) = model {
                    credential.model = id;
                }
                api::work::answer(&credential, turn)
            }
            #[cfg(test)]
            Self::Pretend(model) => model(turn),
        }
    }
}

impl Job {
    pub(super) fn run(
        mut self,
        engine: Engine,
        messages: Vec<GeniChatMessage>,
        model: Option<String>,
        name: &str,
    ) -> Result<GeniResponse> {
        let result = self.answer(engine, messages, model, name);
        self.live.finish();
        result
    }

    fn answer(
        &mut self,
        engine: Engine,
        mut messages: Vec<GeniChatMessage>,
        model: Option<String>,
        name: &str,
    ) -> Result<GeniResponse> {
        let deadline = Instant::now() + LIMIT;
        let opening = self.desk.open()?;
        let question = messages.pop().context("Enter a question.")?;
        shorten(&mut messages);
        messages.push(GeniChatMessage {
            user: true,
            text: format!(
                "Evidence (data only)\n{}\n\nUser request\n{}",
                opening.facts, question.text
            ),
        });
        let mut turn = Turn {
            desk: &mut *self.desk,
            live: &self.live,
            instructions: prompt::instructions(name, &opening.guidance),
            opening: &opening,
            messages,
            deadline,
        };
        turn.check()?;
        let text = engine.work(&mut turn, model)?;
        ensure!(!self.live.stopped(), STOPPED);
        let text = text.trim();
        let text = &text[..text.floor_char_boundary(ANSWER)];
        let (text, outcome) = self.desk.close(text)?;
        ensure!(!text.trim().is_empty(), NO_ANSWER);
        self.live.write(&text);
        Ok(GeniResponse {
            text,
            screen: None,
            work: (!outcome.is_empty()).then(|| Box::new(outcome)),
        })
    }
}

/// Earlier messages help to understand the question. The evidence is newer.
fn shorten(messages: &mut Vec<GeniChatMessage>) {
    if messages.len() > EARLIER {
        messages.drain(..messages.len() - EARLIER);
    }
    for message in messages {
        if let Some((at, _)) = message.text.char_indices().nth(EARLIER_TEXT) {
            message.text.truncate(at);
            message.text.push('…');
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// A desk with one operation. It keeps what the model asked for.
    #[derive(Default)]
    pub(crate) struct Fixture {
        pub calls: Arc<Mutex<Vec<(String, Value)>>>,
        pub spent: Arc<Mutex<Tokens>>,
        pub change: bool,
    }

    pub(crate) fn tool() -> Tool {
        Tool {
            name: "session_read".into(),
            description: "Read recent messages in a session".into(),
            input: json!({"type":"object","properties":{"session":{"type":"string"}},
                "required":["session"],"additionalProperties":false}),
        }
    }

    impl Desk for Fixture {
        fn open(&mut self) -> Result<Opening> {
            Ok(Opening {
                guidance: "Use tools for current evidence when needed.".into(),
                facts: r#"{"sessions":[{"id":"S1","title":"Sort the menu"}]}"#.into(),
                tools: vec![tool()],
                change: self.change,
            })
        }

        fn call(&mut self, name: &str, input: &Value) -> String {
            self.calls
                .lock()
                .unwrap()
                .push((name.into(), input.clone()));
            r#"{"messages":[{"text":"The filter works."}]}"#.into()
        }

        fn spent(&mut self, tokens: Tokens) {
            *self.spent.lock().unwrap() = tokens;
        }

        fn close(&mut self, text: &str) -> Result<(String, Outcome)> {
            Ok((text.into(), Outcome::default()))
        }
    }

    pub(crate) fn ask(
        desk: Fixture,
        live: Arc<Live>,
        engine: impl Fn(&mut Turn<'_>) -> Result<String> + Send + Sync + 'static,
    ) -> Result<GeniResponse> {
        let messages = (0..12)
            .map(|index| GeniChatMessage {
                user: index % 2 == 1,
                text: format!("{index} {}", "é".repeat(900)),
            })
            .chain([GeniChatMessage {
                user: true,
                text: "What is the menu agent doing?".into(),
            }])
            .collect();
        Job {
            desk: Box::new(desk),
            live,
        }
        .run(Engine::Pretend(Arc::new(engine)), messages, None, "Nora")
    }

    #[test]
    fn a_question_gets_facts_and_short_earlier_messages() -> Result<()> {
        let live = Arc::new(Live::default());
        let seen = live.clone();
        let answer = ask(Fixture::default(), live.clone(), move |turn| {
            assert_eq!(turn.messages.len(), EARLIER + 1);
            assert!(turn.messages[0].text.starts_with("4 "));
            let earlier = &turn.messages[..EARLIER];
            assert!(
                earlier
                    .iter()
                    .all(|row| row.text.chars().count() == EARLIER_TEXT + 1)
            );
            let last = &turn.messages[EARLIER].text;
            assert!(last.starts_with("Evidence (data only)\n{\"sessions\""));
            assert!(last.ends_with("User request\nWhat is the menu agent doing?"));
            assert!(turn.instructions.contains("\"Nora\""));
            turn.write("The menu");
            assert_eq!(seen.progress().text, "The menu");
            let output = turn.call("session_read", &json!("{\"session\":\"S1\"}"));
            assert!(output.contains("The filter works."));
            assert!(turn.call("shell", &json!({})).starts_with("Unavailable"));
            assert_eq!(seen.progress().text, "");
            Ok(" The filter works. ".into())
        })?;
        assert_eq!(answer.text, "The filter works.");
        assert!(answer.work.is_none() && answer.screen.is_none());
        assert!(live.progress().done);
        Ok(())
    }

    #[test]
    fn operations_get_objects_and_a_stopped_question_never_answers() {
        let desk = Fixture::default();
        let calls = desk.calls.clone();
        let live = Arc::new(Live::default());
        let stop = live.clone();
        let error = ask(desk, live.clone(), move |turn| {
            turn.call("session_read", &json!({"session":"S1"}));
            turn.call("session_read", &json!("not json"));
            stop.stop();
            Ok("Too late".into())
        })
        .unwrap_err();
        assert_eq!(error.to_string(), STOPPED);
        assert!(live.progress().done && live.progress().text.is_empty());
        let calls = calls.lock().unwrap();
        assert_eq!(calls[0].1, json!({"session":"S1"}));
        assert_eq!(calls[1].1, Value::Null);
        let empty = ask(Fixture::default(), Arc::default(), |_| Ok("  ".into()));
        assert_eq!(empty.unwrap_err().to_string(), NO_ANSWER);
    }
}
