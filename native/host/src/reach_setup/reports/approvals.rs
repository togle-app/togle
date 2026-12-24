//! What a paired device may decide for an agent. It sees a request whole or
//! not at all. With each one comes a token that stands for exactly this
//! request on exactly this device.
use super::{Peer, read_id};
use crate::{cli, credentials::contains_secret};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use togle_session::{ChatRequest, Prompt, Question, TerminalNeed};

const CHANGED: &str = "Check the current permission request and try again.";
pub(super) const NO_ACCESS: &str = "This host has not granted approval access to this device.";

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
        let shown = review(request, root).context(CHANGED)?;
        let current = self.token(peer, agent.session.id, id, &shown);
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

/// Every line of a command is visible, and nothing in it is hidden, masked or
/// private. A folder and a file stand on one line.
fn readable(text: &str, most: usize, lines: bool) -> bool {
    let hidden = |ch: char| {
        matches!(ch, '\0'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{ad}'
            | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}')
            || !lines && matches!(ch, '\t' | '\n')
    };
    !text.trim().is_empty()
        && text.encode_utf16().count() <= most
        && !text.chars().any(hidden)
        && !text.contains("••••")
        && !contains_secret(text)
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
    (!question.secret
        && readable(&question.text, 1_000, true)
        && (!question.options.is_empty() || takes_text(question))
        && question.options.len() <= 10
        && question
            .options
            .iter()
            .all(|answer| readable(answer, 200, false)))
    .then_some(question)
}

/// The command or the files, if a person can judge them on another device.
fn review(request: &ChatRequest, root: &Path) -> Option<Value> {
    let Prompt::Command {
        command,
        folder,
        approve: true,
        deny: true,
        details,
    } = &request.prompt
    else {
        return None;
    };
    let shared = || {
        let folder = Path::new(folder).canonicalize();
        folder.is_ok_and(|folder| folder.starts_with(root))
    };
    if details.here_only || !readable(folder, 1_000, false) || !shared() {
        return None;
    }
    let mut row = if details.files.is_empty() {
        if !readable(command, 8_000, true) {
            return None;
        }
        json!({"kind": "command", "command": command})
    } else {
        let files = &details.files;
        if files.len() > 20 || !files.iter().all(|file| readable(file, 400, false)) {
            return None;
        }
        json!({"kind": "edit", "files": files})
    };
    if let Some(tool) = &details.connector {
        let sends = command.strip_prefix(tool.as_str())?.strip_prefix('\n')?;
        let sends: Value = serde_json::from_str(sends).ok()?;
        if !sends.is_object() || !readable(tool, 256, false) {
            return None;
        }
        row["connector"] = json!(tool);
    }
    if let Some(danger) = &details.danger {
        if !readable(danger, 1_000, false) {
            return None;
        }
        row["danger"] = json!(danger);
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
            asks(&inside, "deploy --token abcdef0123456789abcdef", plain()),
            asks(root.parent().unwrap(), "ls", plain()),
        ] {
            assert_eq!(review(&request, &root), None);
        }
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
        assert!(!ask("Which color?", &["Red", "Blue"], 2));
        assert!(!ask("Which color?", &[], 1));
        assert!(!ask(&"x".repeat(1_001), &["Red"], 1));
        assert!(!ask("Which color?", &[&"x".repeat(201)], 1));
    }
}
