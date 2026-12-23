//! A goal can follow a journal across a verified continuation, never a
//! shell, a profile lookalike or a new CLI launched in the same directory.
use super::{Journal, Launch, prompt};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use togle_session::{
    AttentionId, ChatDelivery,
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

impl Journal {
    pub(crate) fn last_activity(&self) -> u64 {
        self.port.activity().1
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
            prompt::Prompt::Unknown => GoalState::Terminal,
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
            // Do not include screenshots, local drafts, pending instructions,
            // tool output, unconfirmed input or a transient progress line.
            for message in archive
                .messages
                .iter()
                .rev()
                .filter(|message| {
                    !archive.progress.tentative(&message.id)
                        && (!message.user || message.meta.delivery == Some(ChatDelivery::Delivered))
                        && !message.text.trim().is_empty()
                })
                .take(2)
            {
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
