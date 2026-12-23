//! A goal can follow a journal across a verified continuation, never a
//! shell, a profile lookalike or a new CLI launched in the same directory.
use super::{Archive, Journal, Launch, prompt, queue};
use crate::geni::{account::digest, goals::act::Act};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use togle_session::{
    AttentionId, ChatDelivery, ChatMessage, ChatRequest, PairedReply, Prompt, TurnControl,
    geni_work::{Detail, Line, Marks, Open},
    goals::{GoalSession, GoalState, GoalTarget},
};

pub(crate) struct Source {
    pub row: GoalSession,
    pub key: String,
    pub folder: PathBuf,
    pub turn: String,
    pub recent: Vec<(bool, String)>,
}

fn safe(text: &str, limit: usize) -> String {
    if crate::credentials::contains_secret(text) {
        return "[redacted]".into();
    }
    crate::credentials::redacted(text, limit)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Do not include screenshots, local drafts, pending instructions, tool
/// output, unconfirmed input or a transient progress line. Newest first.
fn confirmed(archive: &Archive) -> impl Iterator<Item = &ChatMessage> {
    archive.messages.iter().rev().filter(|message| {
        !archive.progress.tentative(&message.id)
            && (!message.user || message.meta.delivery == Some(ChatDelivery::Delivered))
            && !message.text.trim().is_empty()
    })
}

/// Cut text ends with a mark, so nobody reads it as the whole message.
fn clipped(text: &str, limit: usize) -> String {
    let mut short = safe(text, limit);
    if text.chars().count() > limit && short != "[redacted]" {
        short.push('…');
    }
    short
}

/// The last messages of a conversation that no agent of Togle runs now. All
/// of its messages are confirmed.
pub(crate) fn excerpt(messages: &[ChatMessage], earlier: bool, detail: &mut Detail) {
    let spoken = messages.iter().filter(|row| !row.text.trim().is_empty());
    let rows: Vec<_> = spoken.collect();
    let first = rows.len().saturating_sub(Detail::MESSAGES);
    detail.messages = rows[first..]
        .iter()
        .map(|row| Line {
            user: row.user,
            text: clipped(&row.text, Detail::LINE),
        })
        .collect();
    detail.earlier = rows
        .get(first)
        .filter(|_| first > 0 || earlier)
        .map(|row| row.id.clone());
}

/// Work that another agent's cleanup could break.
fn verifies(line: &str) -> bool {
    line.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| {
            matches!(
                word,
                "test" | "tests" | "testing" | "build" | "building" | "release" | "benchmark"
            )
        })
}

/// A question with a private answer stays in the agent's own terminal, and
/// so does a form with several questions.
fn open(request: &ChatRequest) -> Option<Open> {
    match &request.prompt {
        Prompt::Questions { questions } => {
            let [question] = questions.as_slice() else {
                return None;
            };
            let choices = question.options.iter().take(8);
            (!question.secret).then(|| Open {
                id: format!("{}:{}", request.id, question.id),
                question: true,
                text: safe(&question.text, Open::TEXT),
                folder: None,
                choices: choices.map(|option| safe(option, 200)).collect(),
                free: question.free,
                approve: false,
                refuse: false,
            })
        }
        Prompt::Command {
            command,
            folder,
            approve,
            deny,
            ..
        } => Some(Open {
            id: request.id.to_string(),
            question: false,
            text: safe(command, Open::TEXT),
            folder: Path::new(folder)
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| safe(name, 120)),
            choices: Vec::new(),
            free: false,
            approve: *approve,
            refuse: *deny,
        }),
    }
}

impl Journal {
    pub(crate) fn last_activity(&self) -> u64 {
        self.port.activity().1
    }

    /// Facts about the turn for an overview. No message is part of it, except
    /// the question or the command that waits for a person.
    pub(crate) fn marks(&self) -> Marks {
        if self.port.ended() {
            return Marks::default();
        }
        let project = self
            .session
            .folder
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_lowercase);
        let task = self
            .opening_question()
            .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
            // "Continue" in two sessions is not the same work.
            .filter(|text| text.chars().count() >= 12)
            .and_then(|text| digest(("task", project, text.to_lowercase())).ok());
        let account = self
            .session
            .cli
            .as_ref()
            .map(|profile| profile.name.as_str())
            .filter(|name| togle_session::AgentProfile::valid_shared_name(name))
            .map(|name| safe(name, 60));
        let mut marks = Marks {
            task,
            account,
            ..Marks::default()
        };
        let (last, review, active) = {
            let mut state = self.state.lock().unwrap();
            let status = state.status(&self.port).1;
            let line = state.follow.line.as_deref().unwrap_or_default();
            marks.need = (status == prompt::Prompt::Waiting).then_some(state.need);
            marks.queued = state.waiting().count();
            marks.can_stop = state.busy();
            marks.takes = status != prompt::Prompt::Unknown && marks.queued < queue::MOST;
            marks.checking = status == prompt::Prompt::Working && verifies(line);
            let last = state.archive.messages.iter().rev().find(|row| row.user);
            (
                last.map(|row| row.id.clone()),
                state.archive.next_review,
                matches!(status, prompt::Prompt::Working | prompt::Prompt::Waiting),
            )
        };
        if active {
            let chat = self.chat();
            let requests = chat.pending.iter().filter_map(open);
            marks.open = requests.take(Marks::OPEN).collect();
            marks.yolo = (chat.yolo.version != 0).then_some(chat.yolo.enabled);
        }
        let open: Vec<_> = marks.open.iter().map(|open| &open.id).collect();
        marks.turn = digest((self.session.pid, last, review, marks.can_stop, open)).ok();
        marks
    }

    /// One reviewed message, stop or change of what waits. `origin` names the
    /// device and the request that a message came from.
    pub(crate) fn act(&self, act: &Act, name: &str, origin: Option<PairedReply>) -> Result<()> {
        let handoff = |text: &str| {
            let on_behalf = togle_session::assistant::on_behalf(name);
            format!("{on_behalf}\n{}", text.trim())
        };
        match act {
            Act::Send { text } => match origin {
                #[cfg(feature = "reach-setup")]
                Some(origin) => self.reply(handoff(text), None, origin, None).map(|_| ()),
                _ => self.send_or_wait(handoff(text), None, None, false),
            },
            Act::Interrupt { text } => self.send_or_wait(handoff(text), None, None, true),
            Act::Stop => self.control(TurnControl::Stop).map(|_| ()),
            Act::Release => self.control(TurnControl::Send).map(|_| ()),
            Act::Withdraw { index, text } => {
                let message = {
                    let state = self.state.lock().unwrap();
                    let row = state.waiting().nth(*index).filter(|row| {
                        // The reviewer saw the short form.
                        clipped(&row.text, Detail::QUEUED) == *text
                    });
                    row.context("That message is no longer waiting.")?.id
                };
                self.control(TurnControl::Remove { message }).map(|_| ())
            }
            Act::Answer { .. } | Act::Decide { .. } | Act::Yolo { .. } => {
                anyhow::bail!("Use the agent terminal for this action.")
            }
        }
    }

    /// Adds the last messages of the conversation, or those before `before`.
    pub(crate) fn excerpt(&self, before: Option<&str>, detail: &mut Detail) {
        let state = self.state.lock().unwrap();
        let archive = &state.archive;
        let mut rows = confirmed(archive).peekable();
        if let Some(id) = before {
            while rows.next_if(|row| row.id != id).is_some() {}
            rows.next();
        }
        let mut oldest = None;
        for row in rows.by_ref().take(Detail::MESSAGES) {
            oldest = Some(&row.id);
            detail.messages.push(Line {
                user: row.user,
                text: clipped(&row.text, Detail::LINE),
            });
        }
        detail.messages.reverse();
        detail.earlier = oldest.filter(|_| rows.peek().is_some()).cloned();
        detail.queue = state
            .waiting()
            .take(Detail::QUEUE)
            .map(|row| clipped(&row.text, Detail::QUEUED))
            .collect();
        detail.context = archive
            .context_usage
            .as_ref()
            .map(|usage| (usage.used, usage.capacity));
    }

    pub(crate) fn goal_source(
        &self,
        groups: &togle_session::AgentGroups,
        evidence: impl FnOnce(&str) -> bool,
        terminal: bool,
    ) -> Result<Source> {
        let session = &self.session;
        let profile = session.cli.as_ref().context("No interactive agent")?;
        ensure!(
            session.agent_item() && !self.port.ended(),
            "This session is offline"
        );
        let folder = session.folder.canonicalize()?;
        let mut state = self.state.lock().unwrap();
        let status = state.status(&self.port).1;
        let archive = &state.archive;
        let expected = if let Some(resume) = &archive.resume {
            resume.check(session)?;
            &resume.folder
        } else {
            match state.launch.as_ref().context("Unknown agent sign-in")? {
                Launch::Codex(launch) => launch.goal_folder()?,
                Launch::Hermes(launch) => launch.goal_folder()?,
            }
        };
        ensure!(
            *expected == folder && !self.port.ended(),
            "The original project changed"
        );
        let identity = if let Some(id) = &archive.binding {
            ("terminal", id.as_str())
        } else {
            (
                "resumed",
                archive
                    .resume
                    .as_ref()
                    .context("Unknown session")?
                    .thread
                    .as_str(),
            )
        };
        let key = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(
                session.id,
                identity,
                profile.provider,
                &profile.id,
                &folder
            ))?)
        );
        let title = safe(&groups.title(session), 110);
        let project = safe(
            folder
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Project"),
            96,
        );
        let version = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(&key, session.pid, &title, &project))?)
        );
        let target = GoalTarget {
            host: None,
            session: session.id,
            version,
        };
        let review = (terminal && status == prompt::Prompt::Waiting).then_some(AttentionId {
            session: session.id,
            request: archive.next_review,
        });
        let state = match status {
            prompt::Prompt::Waiting => GoalState::Waiting,
            prompt::Prompt::Working => GoalState::Working,
            prompt::Prompt::Ready => GoalState::Idle,
            prompt::Prompt::Unknown | prompt::Prompt::Typed => GoalState::Terminal,
        };
        let can_send = terminal && state == GoalState::Idle && archive.queue.is_empty();
        let row = GoalSession {
            target,
            title,
            project,
            agent: profile.provider,
            state,
            review,
            can_send,
        };
        let mut recent = Vec::new();
        let mut turn = String::new();
        if evidence(&key) {
            for message in confirmed(archive).take(2) {
                recent.push((message.user, safe(&message.text, 440)));
            }
            recent.reverse();
            turn = format!(
                "{:x}",
                Sha256::digest(serde_json::to_vec(&(
                    archive.next,
                    archive.next_review,
                    &recent,
                    archive.messages.last().map(|message| &message.id),
                ))?)
            );
        }
        Ok(Source {
            row,
            key,
            folder,
            turn,
            recent,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hides_secrets_before_clipping_and_never_splits_text() {
        assert_eq!(safe("hello\nAPI_KEY=some-secret", 6), "[redacted]");
        assert_eq!(safe("one  two 😀", 10), "one two");
    }
}
