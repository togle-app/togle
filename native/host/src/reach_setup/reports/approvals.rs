//! What a paired device may decide for an agent. It sees a request whole or
//! not at all. With each one comes a token that stands for exactly this
//! request on exactly this device. A command that it can't see whole comes
//! with a token that takes only a no.
use super::{Peer, read_id};
use crate::cli;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use togle_session::{
    ChatRequest, Prompt, Question, SecretText, TerminalNeed,
    whole::{self, Refusal, Unseen},
};

const CHANGED: &str = "Check the current permission request and try again.";
pub(super) const NO_ACCESS: &str = "This computer does not let this device decide approvals.";

pub(super) enum Decision<'a> {
    Choice(usize),
    Answer(&'a togle_session::QuestionAnswer),
    Approve(&'a str),
    Refuse(&'a str),
}

/// The secret that makes the tokens of this host. It ends with the process.
pub(super) struct Approvals(Option<[u8; 32]>);

impl Default for Approvals {
    fn default() -> Self {
        let mut secret = [0u8; 32];
        Self(getrandom::fill(&mut secret).is_ok().then_some(secret))
    }
}

impl Approvals {
    /// The requests of one session that this device may decide.
    pub fn offer(
        &self,
        peer: &Peer<'_>,
        root: &Path,
        session: u64,
        pending: &[ChatRequest],
        typed: bool,
    ) -> Vec<Value> {
        let offers = pending.iter().filter_map(|request| {
            let mut row = if let Some(question) = question(request) {
                let mut row = json!({"kind": "question", "question": question.text, "choices": question.options});
                if typed && let Some(token) = self.answer_token(peer, session, request.id, question) {
                    row["nativeAnswer"] = json!(token);
                } else if question.options.is_empty() {
                    // Earlier clients can only answer a list of choices.
                    return None;
                }
                row
            } else {
                let mut row = review(request, root)?;
                row["approval"] = json!(self.token(peer, session, request.id, &row)?);
                row
            };
            row["id"] = json!(request.id.to_string());
            Some(row)
        });
        offers.collect()
    }

    /// The first request, when it is a command that this device can only
    /// refuse. The device learns why and nothing about the command.
    pub fn refusal(
        &self,
        peer: &Peer<'_>,
        root: &Path,
        session: u64,
        pending: &[ChatRequest],
    ) -> Option<Refusal> {
        let request = pending.first()?;
        let why = unseen(&request.prompt, root)?;
        let token = self.refusal_token(peer, session, request.id, why)?;
        Some(Refusal {
            request: request.id.to_string(),
            why,
            token: SecretText(token),
        })
    }

    fn refusal_token(&self, peer: &Peer<'_>, session: u64, id: u64, why: Unseen) -> Option<String> {
        self.token(peer, session, id, &json!({"refuse": why}))
    }

    fn token(&self, peer: &Peer<'_>, session: u64, id: u64, shown: &Value) -> Option<String> {
        let device = &peer.pass.keys.device;
        let bound = json!([device, peer.book.revision(), session, id, shown]);
        let mut hash = Sha256::new();
        hash.update(self.0?);
        hash.update(bound.to_string().as_bytes());
        Some(URL_SAFE_NO_PAD.encode(hash.finalize()))
    }

    fn answer_token(
        &self,
        peer: &Peer<'_>,
        session: u64,
        id: u64,
        question: &Question,
    ) -> Option<String> {
        if !takes_text(question) {
            return None;
        }
        // Cover the original call and item ID as well as its visible words.
        self.token(peer, session, id, &json!({"answer": question}))
    }

    pub fn decide(
        &self,
        peer: &Peer<'_>,
        root: &Path,
        agent: &cli::Journal,
        act: &Value,
        decision: Decision<'_>,
    ) -> Result<()> {
        let id = read_id(act, "request").context(CHANGED)?;
        let pending = agent.pending();
        let request = pending.iter().find(|request| request.id == id);
        let request = request.context(CHANGED)?;
        let (token, allow) = match decision {
            Decision::Choice(choice) => {
                let question = question(request).context(CHANGED)?;
                let answer = question.options.get(choice);
                let answer = answer.context("Select one of the answers shown.")?;
                return agent.answer(id, &[(question.id.clone(), answer.clone())]);
            }
            Decision::Answer(answer) => {
                let changed = "That question changed. Check the conversation and try again.";
                let question = question(request).context(changed)?;
                let token = self.answer_token(peer, agent.session.id, id, question);
                ensure!(
                    answer.valid()
                        && answer.request == id.to_string()
                        && token.as_ref() == Some(&answer.token.0),
                    changed
                );
                return agent.answer(id, &[(question.id.clone(), answer.text.clone())]);
            }
            Decision::Approve(token) => (token, true),
            Decision::Refuse(token) => (token, false),
        };
        let session = agent.session.id;
        let current = match review(request, root) {
            Some(shown) => self.token(peer, session, id, &shown),
            None if allow => None,
            None => unseen(&request.prompt, root)
                .and_then(|why| self.refusal_token(peer, session, id, why)),
        };
        ensure!(current.as_deref() == Some(token), CHANGED);
        agent.decide(id, allow, false)
    }
}

/// What the agent waits for, on a device that can't decide it.
pub(super) fn need(pending: &[ChatRequest]) -> Option<TerminalNeed> {
    pending.first().map(|request| match request.prompt {
        Prompt::Questions { .. } => TerminalNeed::Answer,
        Prompt::Command { .. } => TerminalNeed::Approval,
    })
}

fn takes_text(question: &Question) -> bool {
    question.free
        && !question.secret
        && !question.plan
        && togle_session::codex_questions::is_async(&question.id)
}

/// One question with answers that a device can show as they are.
fn question(request: &ChatRequest) -> Option<&Question> {
    let Prompt::Questions { questions } = &request.prompt else {
        return None;
    };
    let [question] = questions.as_slice() else {
        return None;
    };
    let answers = !question.options.is_empty() || takes_text(question);
    (answers && whole::question(question).is_ok()).then_some(question)
}

/// The command or the files, if a person can judge them on another device.
fn review(request: &ChatRequest, root: &Path) -> Option<Value> {
    shown(&request.prompt, root)
}

/// What a device can say yes to with YOLO.
pub(in crate::reach_setup) fn sees(root: &Path) -> cli::YoloSees {
    let root = root.to_owned();
    Box::new(move |prompt| shown(prompt, &root).is_some())
}

/// Why a person on another device can't judge a command of this folder.
fn unseen(prompt: &Prompt, root: &Path) -> Option<Unseen> {
    let Prompt::Command {
        folder, deny: true, ..
    } = prompt
    else {
        return None;
    };
    let why = whole::command(prompt).err()?;
    shared(folder, root).then_some(why)
}

fn shared(folder: &str, root: &Path) -> bool {
    let folder = Path::new(folder).canonicalize();
    folder.is_ok_and(|folder| folder.starts_with(root))
}

fn shown(prompt: &Prompt, root: &Path) -> Option<Value> {
    whole::command(prompt).ok()?;
    let Prompt::Command {
        command,
        folder,
        details,
        ..
    } = prompt
    else {
        return None;
    };
    if !shared(folder, root) {
        return None;
    }
    let mut row = if details.files.is_empty() {
        json!({"kind": "command", "command": command})
    } else {
        json!({"kind": "edit", "files": details.files})
    };
    if let Some(tool) = &details.connector {
        row["connector"] = json!(tool);
    }
    if let Some(danger) = &details.danger {
        row["danger"] = json!(danger);
    }
    if let Some(note) = &details.note {
        row["note"] = json!(note);
    }
    // The device gives it back when it turns YOLO on.
    if let Some(mark) = &details.mark {
        row["mark"] = json!(mark);
    }
    row["folder"] = json!(folder);
    Some(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::RequestDetails;

    fn asks(folder: &Path, command: &str, details: RequestDetails) -> ChatRequest {
        ChatRequest {
            id: 7,
            prompt: Prompt::Command {
                command: command.into(),
                folder: folder.display().to_string(),
                approve: true,
                deny: true,
                details,
            },
        }
    }

    #[test]
    fn a_device_sees_a_request_whole_or_not_at_all() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let inside = root.join("shop");
        std::fs::create_dir(&inside).unwrap();
        let plain = RequestDetails::default;
        let danger = RequestDetails {
            danger: Some("It deletes files or folders for good.".into()),
            ..plain()
        };
        let row = review(&asks(&inside, "rm -rf build\nls", danger), &root).unwrap();
        assert_eq!(row["command"], "rm -rf build\nls");
        assert_eq!(row["danger"], "It deletes files or folders for good.");
        assert!(row.get("note").is_none() && row.get("mark").is_none());
        // What sets it apart and what stands for it go along.
        let apart = RequestDetails {
            note: Some("Runs in the background.".into()),
            mark: Some("ab".into()),
            ..plain()
        };
        let row = review(&asks(&inside, "npm start", apart), &root).unwrap();
        assert_eq!(row["note"], "Runs in the background.");
        assert_eq!(row["mark"], "ab");
        let files = |count: usize| RequestDetails {
            files: (0..count).map(|index| format!("{index}.rs")).collect(),
            ..plain()
        };
        let edit = review(&asks(&inside, "0.rs\n1.rs", files(2)), &root).unwrap();
        assert_eq!(edit["files"], json!(["0.rs", "1.rs"]));
        assert_eq!(edit["kind"], "edit");
        assert!(edit.get("command").is_none());
        let tool = |command: &str| {
            let details = RequestDetails {
                connector: Some("mcp__chat__send".into()),
                ..plain()
            };
            review(&asks(&inside, command, details), &root)
        };
        assert!(tool("mcp__chat__send\n{\"text\":\"Hello\"}").is_some());

        assert_eq!(tool("mcp__chat__send\nHello"), None);
        assert_eq!(tool("mcp__chat__read\n{}"), None);
        let here = RequestDetails {
            here_only: true,
            ..plain()
        };
        for request in [
            asks(&inside, "NewTool\n{}", here),
            asks(&inside, "0.rs", files(21)),
            asks(&inside, &"x".repeat(8_001), plain()),
            asks(&inside, "echo safe\u{202e} fdsa", plain()),
            // An agent reads these, and no person sees them.
            asks(&inside, "echo safe\u{e0072}\u{e006d}", plain()),
            asks(&inside, "rm a\u{3164}b", plain()),
            asks(&inside, "rm a\u{fe0f}b", plain()),
            asks(&inside, "deploy --token abcdef0123456789abcdef", plain()),
            asks(root.parent().unwrap(), "ls", plain()),
        ] {
            assert_eq!(review(&request, &root), None);
        }
    }

    #[test]
    fn a_device_learns_why_it_can_only_refuse() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let plain = RequestDetails::default;
        let why = |request: &ChatRequest| unseen(&request.prompt, &root);
        assert_eq!(why(&asks(&root, "ls", plain())), None);
        assert_eq!(
            why(&asks(&root, "ls\u{200b}", plain())),
            Some(Unseen::Hidden)
        );
        let long = "x".repeat(whole::COMMAND + 1);
        assert_eq!(why(&asks(&root, &long, plain())), Some(Unseen::Long));
        let here = RequestDetails {
            here_only: true,
            ..plain()
        };
        assert_eq!(why(&asks(&root, "NewTool\n{}", here)), Some(Unseen::Here));
        // A folder that this device doesn't share, and an agent that takes no
        // refusal.
        let outside = root.parent().unwrap();
        assert_eq!(why(&asks(outside, "ls\u{200b}", plain())), None);
        let mut only_yes = asks(&root, "ls", plain());
        if let Prompt::Command { deny, .. } = &mut only_yes.prompt {
            *deny = false;
        }
        assert_eq!(why(&only_yes), None);
        let questions = Vec::new();
        let question = ChatRequest {
            id: 7,
            prompt: Prompt::Questions { questions },
        };
        assert_eq!(why(&question), None);
    }

    #[test]
    fn typed_answers_require_a_single_free_nonsecret_codex_item() {
        let question = Question {
            id: r#"["request_user_input_async","call_3",0]"#.into(),
            text: "Which branch?".into(),
            options: vec![],
            free: true,
            secret: false,
            plan: false,
        };
        let offered = |questions| {
            let prompt = Prompt::Questions { questions };
            super::question(&ChatRequest { id: 5, prompt }).is_some_and(takes_text)
        };
        assert!(offered(vec![question.clone()]));
        assert!(!offered(vec![question.clone(), question.clone()]));
        for refused in [
            Question {
                secret: true,
                ..question.clone()
            },
            Question {
                plan: true,
                ..question.clone()
            },
            Question {
                free: false,
                ..question.clone()
            },
            Question {
                id: "0".into(),
                ..question.clone()
            },
            Question {
                text: "Which\u{202e} branch?".into(),
                ..question.clone()
            },
        ] {
            assert!(!offered(vec![refused]));
        }
    }

    #[test]
    fn a_question_needs_answers_that_fit() {
        let ask = |text: &str, options: &[&str], count: usize| {
            let question = Question {
                id: "0".into(),
                text: text.into(),
                options: options.iter().map(|&option| option.into()).collect(),
                free: true,
                secret: false,
                plan: false,
            };
            let questions = vec![question; count];
            let prompt = Prompt::Questions { questions };
            super::question(&ChatRequest { id: 1, prompt }).is_some()
        };
        assert!(ask("Which color?", &["Red", "Blue"], 1));
        assert!(ask("⚠️ Which color?", &["Red", "Blue"], 1));
        assert!(!ask("Which color?\u{e0041}", &["Red", "Blue"], 1));
        assert!(!ask("Which color?", &["Red", "Blue"], 2));
        assert!(!ask("Which color?", &[], 1));
        assert!(!ask(&"x".repeat(1_001), &["Red"], 1));
        assert!(!ask("Which color?", &[&"x".repeat(201)], 1));
    }
}
