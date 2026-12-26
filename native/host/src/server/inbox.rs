//! Background Inbox questions never create a terminal or change a schedule.
//! Answers belong to the reviewed channel, even if the client disconnects.
#[cfg(feature = "reach-setup")]
mod paired;

use crate::workspace::{
    Workspace,
    inbox::{PAGE_BYTES, Question},
};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use togle_session::{InboxAsked, InboxCommand, InboxDiscussion, InboxTarget, InboxUpdateRef};

/// The agents answer this many questions at the same time.
#[cfg(feature = "geni-api")]
const MOST: usize = 4;

struct Pending {
    question: Question,
    answer: Receiver<Result<String>>,
}

#[derive(Default)]
pub(super) struct Inbox {
    pending: BTreeMap<String, Pending>,
    /// Answers that nobody waits for any more. They count until they end.
    stopped: Vec<Receiver<Result<String>>>,
    /// What the last question was about that got no answer, for each channel.
    failed: BTreeMap<String, String>,
}

impl Inbox {
    pub(super) fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn poll(&mut self, workspace: &mut Workspace) {
        self.stopped
            .retain(|answer| matches!(answer.try_recv(), Err(TryRecvError::Empty)));
        self.pending.retain(|channel, pending| {
            let answer = match pending.answer.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Agent disconnected")),
                Ok(reply) => reply,
            };
            let result = answer.and_then(|text| {
                workspace.finish_inbox_question(&pending.question, text, crate::workspace::now())
            });
            if result.is_err() {
                if self.failed.len() >= 32 {
                    self.failed.pop_first();
                }
                self.failed
                    .insert(channel.clone(), pending.question.basis.clone());
            }
            false
        });
    }

    fn start(
        &mut self,
        mut question: Question,
        profiles: &mut crate::codex::Profiles,
    ) -> Result<()> {
        #[cfg(feature = "geni-api")]
        {
            let running = self.pending.len() + self.stopped.len();
            ensure!(running < MOST, "The background agents are busy");
            let profile = profiles.geni(&question.profile)?;
            let mode = crate::geni::AskMode::Inbox {
                service: question.service,
                draft: question.draft,
            };
            let messages = std::mem::take(&mut question.messages);
            let (send, answer) = std::sync::mpsc::sync_channel(1);
            std::thread::Builder::new()
                .name("inbox-question".into())
                .spawn(move || {
                    let _ = send.send(
                        profile
                            .ask(messages, mode, None, togle_session::assistant::DEFAULT_NAME)
                            .map(|response| response.text),
                    );
                })?;
            self.failed.remove(&question.channel);
            self.pending
                .insert(question.channel.clone(), Pending { question, answer });
            Ok(())
        }
        #[cfg(not(feature = "geni-api"))]
        {
            let _ = (
                profiles,
                &mut question.messages,
                question.profile,
                question.service,
            );
            anyhow::bail!("This host does not support Inbox questions")
        }
    }

    /// The conversation with what this process knows about its last question.
    fn view(&self, workspace: &Workspace, target: InboxTarget) -> Result<InboxDiscussion> {
        let mut view = workspace.inbox_discussion(target)?;
        let pending = self.pending.get(&view.channel);
        view.waiting = pending.is_some();
        if let Some(note) = &mut view.note {
            note.asked = pending.map(|pending| InboxAsked {
                text: pending.question.text.clone(),
                draft: pending.question.draft,
            });
        }
        if let Some(basis) = self.failed.get(&view.channel)
            && *basis == workspace.inbox_basis(target)?
        {
            view.notice = Some("The agent could not save a reply. Check the connection and review the latest update.".into());
        }
        Ok(view)
    }

    pub(super) fn handle(
        &mut self,
        workspace: &mut Workspace,
        profiles: &mut crate::codex::Profiles,
        target: InboxTarget,
        command: InboxCommand,
    ) -> Result<InboxDiscussion> {
        self.poll(workspace);
        let mut view = self.view(workspace, target)?;
        if matches!(
            command,
            InboxCommand::Ask { .. } | InboxCommand::Clear { .. }
        ) {
            ensure!(!view.waiting, "This agent is still answering");
        }
        let letter = || {
            let update = target.update;
            update.ok_or_else(|| anyhow::anyhow!("Open an update first."))
        };
        let reviewed = |revision: &str| {
            ensure!(
                view.revision == revision,
                "The update changed. Open it again."
            );
            Ok(())
        };
        // A marked letter has another version, and the answer is about that.
        let marked = |update: InboxUpdateRef, version: u64| InboxTarget {
            update: Some(InboxUpdateRef { version, ..update }),
            ..target
        };
        match command {
            InboxCommand::Read => Ok(view),
            InboxCommand::Earlier { before } => {
                workspace.earlier_inbox_turns(target, &before, PAGE_BYTES)
            }
            InboxCommand::Ask {
                revision,
                text,
                draft,
            } => {
                let question = workspace.inbox_question(target, revision, text, draft)?;
                self.start(question, profiles)?;
                view = self.view(workspace, target)?;
                view.notice = None;
                Ok(view)
            }
            InboxCommand::CreateTask { revision, title } => {
                workspace.create_inbox_task(target, &revision, title.as_deref())?;
                self.view(workspace, target)
            }
            InboxCommand::SetHandled { revision, handled } => {
                reviewed(&revision)?;
                let update = letter()?;
                let report = workspace.set_inbox_handled(update, handled)?;
                let togle_session::ServiceRows::Inbox { items } = report.rows else {
                    anyhow::bail!("Missing Inbox report");
                };
                let version = items[update.index].state_version;
                self.view(workspace, marked(update, version))
            }
            InboxCommand::Snooze { revision, until } => {
                reviewed(&revision)?;
                let update = letter()?;
                let version = workspace.snooze_inbox(update, until, crate::workspace::now())?;
                self.view(workspace, marked(update, version))
            }
            InboxCommand::Seen => {
                workspace.see_inbox(letter()?)?;
                Ok(view)
            }
            InboxCommand::Write { version, text } => {
                let now = crate::workspace::now();
                workspace.write_inbox_reply(target, version, text, now)?;
                self.view(workspace, target)
            }
            InboxCommand::Clear { revision } => {
                workspace.clear_inbox_discussion(target, &revision)?;
                self.failed.remove(&view.channel);
                self.view(workspace, target)
            }
            InboxCommand::Stop => {
                if let Some(pending) = self.pending.remove(&view.channel) {
                    self.stopped.push(pending.answer);
                }
                self.view(workspace, target)
            }
        }
    }
}
