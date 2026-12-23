//! Background Inbox questions never create a terminal or change a schedule.
//! Answers belong to the reviewed channel, even if the client disconnects.
#[cfg(feature = "reach-setup")]
mod paired;

use crate::workspace::{Workspace, inbox::Question};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use togle_session::{InboxCommand, InboxDiscussion, InboxTarget};

struct Pending {
    question: Question,
    answer: Receiver<Result<String>>,
}

#[derive(Default)]
pub(super) struct Inbox {
    pending: BTreeMap<String, Pending>,
    failed: BTreeMap<String, String>,
}

impl Inbox {
    pub(super) fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn poll(&mut self, workspace: &mut Workspace) {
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
                    .insert(channel.clone(), pending.question.revision.clone());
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
            ensure!(self.pending.len() < 4, "The background agents are busy");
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

    pub(super) fn handle(
        &mut self,
        workspace: &mut Workspace,
        profiles: &mut crate::codex::Profiles,
        target: InboxTarget,
        command: InboxCommand,
    ) -> Result<InboxDiscussion> {
        self.poll(workspace);
        let mut view = workspace.inbox_discussion(target)?;
        view.waiting = self.pending.contains_key(&view.channel);
        if self.failed.get(&view.channel) == Some(&view.revision) {
            view.notice = Some("The agent could not save a reply. Check the connection and review the latest update.".into());
        }
        if !matches!(command, InboxCommand::Read) {
            ensure!(!view.waiting, "This agent is still answering");
        }
        match command {
            InboxCommand::Read => Ok(view),
            InboxCommand::Ask {
                revision,
                text,
                draft,
            } => {
                let question = workspace.inbox_question(target, revision, text, draft)?;
                self.start(question, profiles)?;
                view.waiting = true;
                view.notice = None;
                Ok(view)
            }
            InboxCommand::CreateTask { revision } => workspace.create_inbox_task(target, &revision),
            InboxCommand::SetHandled { revision, handled } => {
                ensure!(
                    view.revision == revision,
                    "The update changed. Open it again."
                );
                let mut update = target
                    .update
                    .ok_or_else(|| anyhow::anyhow!("Open an update first."))?;
                let report = workspace.set_inbox_handled(update, handled)?;
                let togle_session::ServiceRows::Inbox { items } = report.rows else {
                    anyhow::bail!("Missing Inbox report");
                };
                update.version = items[update.index].state_version;
                workspace.inbox_discussion(InboxTarget {
                    update: Some(update),
                    ..target
                })
            }
        }
    }
}
