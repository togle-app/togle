use super::{Host, Phone, Queue, Store, workers::Choice};
use crate::{
    cli::CheckedTurn,
    geni::checks::{self, Previous},
};
use anyhow::{Context, Result, ensure};
use std::time::{Duration, Instant};
use togle_session::{Chat, ChatDelivery, Reply, Task, assistant::Identity, checks::TASK_CHANGED};

pub(super) const REVIEW: &str =
    "Queue stopped. Review the linked task and terminal before retrying.";
pub(super) const CHANGED: &str = "The agent, account or project changed. Review the queue again.";
const WAIT: &str = "Waiting for the previous agent to reply and return to an idle prompt.";
pub(super) const LIMIT: &str =
    "Waiting for an available agent and a recent allowance above reserve.";

pub(super) struct Pending {
    queue: Queue,
    linked: Previous,
    claim: String,
    started: Instant,
    automatic: bool,
}

/// Generic confirmation for the initiating phone only. Never substitute
/// the desktop summary, which could include counts from other projects.
pub(super) struct Receipt {
    at: String,
    note: &'static str,
    sent: Instant,
}

impl Receipt {
    pub(super) fn for_view(&self, at: &str) -> Option<&'static str> {
        (self.at == at && self.sent.elapsed() < Duration::from_secs(120)).then_some(self.note)
    }
}

impl Pending {
    /// How many tasks wait behind the one that starts now.
    pub(super) fn waiting(&self) -> usize {
        self.queue.batch.items.len()
    }

    /// Nothing is kept for later after this delivery.
    pub(super) fn leave_rest(&mut self) {
        self.queue.batch.items.clear();
    }

    /// The task that starts now.
    pub(super) fn task(&self) -> u64 {
        self.linked.task.task
    }

    pub(super) fn belongs_to(&self, peer: &Phone, folder: Option<&std::path::Path>) -> bool {
        self.queue.phone.as_ref() == Some(peer) && Some(self.queue.folder.as_path()) == folder
    }
}

enum Outcome {
    Waiting,
    Sent,
}

fn linked<'a>(tasks: &'a [Task], previous: &Previous) -> Result<&'a Task> {
    let task = tasks
        .iter()
        .find(|row| row.id == previous.task.task)
        .context(TASK_CHANGED)?;
    ensure!(
        task.sessions == [previous.session] && checks::reference(task)? == previous.task,
        TASK_CHANGED
    );
    Ok(task)
}

fn answered(chat: &Chat, prompt: &str) -> Result<bool> {
    ensure!(
        !chat.disconnected && !chat.earlier && chat.queued.is_empty(),
        REVIEW
    );
    let Some(first) = chat.messages.first() else {
        return Ok(false);
    };
    ensure!(
        first.user
            && first.id == "terminal-1"
            && first.text == prompt
            && chat.messages[1..].iter().all(|message| !message.user),
        REVIEW
    );
    Ok(first.meta.delivery == Some(ChatDelivery::Delivered)
        && chat.messages[1..]
            .iter()
            .any(|message| !message.text.trim().is_empty())
        && chat.ready
        && !chat.working
        && chat.pending.is_empty())
}

impl Host {
    pub(super) fn completed(
        &self,
        tasks: &[Task],
        previous: &Previous,
        assistant: &Identity,
    ) -> Result<CheckedTurn> {
        let task = linked(tasks, previous)?;
        let journal = self.cli.get(&previous.session).context(REVIEW)?;
        ensure!(
            journal.session.pid == previous.pid && journal.session.agent_item(),
            REVIEW
        );
        let state = self.sessions.get(&previous.session).context(REVIEW)?;
        let chat = journal.chat();
        let typed = state.entry.hold().next_input > 0;
        ensure!(!typed && chat.draft.version == 0, REVIEW);
        let replied = answered(&chat, &assistant.handoff(&task.agent_prompt()))?;
        Ok(match journal.checked_turn()? {
            CheckedTurn::Completed if !replied => CheckedTurn::Waiting,
            turn => turn,
        })
    }

    pub(super) fn advance_checks(
        &mut self,
        store: &mut Store,
        tasks: &[Task],
        queue: Queue,
    ) -> Result<()> {
        if queue.context != store.context
            || queue.author != store.assistant.at
            || self
                .require_grant(&queue.folder, queue.phone.as_ref())
                .is_err()
        {
            return store.save(CHANGED, true);
        }
        if !checks::fresh(tasks, &queue.batch) {
            return store.save(TASK_CHANGED, true);
        }
        let previous = queue.previous.as_ref().context(REVIEW)?;
        let reading_since = self.checks.rescan.take().unwrap_or_else(Instant::now);
        match self.completed(tasks, previous, &store.assistant) {
            Err(_) => return store.save(REVIEW, true),
            Ok(CheckedTurn::Reading) if reading_since.elapsed() < Duration::from_secs(30) => {
                // A closed Chat tab can leave an asynchronous read in flight
                // at the first check. The approval remains unclaimed on disk.
                self.checks.rescan = Some(reading_since);
                store.plan.next = Some(crate::workspace::now().saturating_add(1));
                return Ok(());
            }
            Ok(CheckedTurn::Reading | CheckedTurn::Waiting) => {
                store.plan.queue = Some(queue);
                return store.save(WAIT, false);
            }
            Ok(CheckedTurn::Completed) => {}
        }
        let Ok(roster) = self.check_workers(&queue.folder, None) else {
            return store.save(CHANGED, true);
        };
        if roster.reading {
            // Leave the original, still-due approval on disk until the
            // off-thread scan finishes. This pass contacted no worker.
            store.plan.next = Some(crate::workspace::now().saturating_add(2));
            return Ok(());
        }
        let Some(choice) = roster
            .choices
            .into_iter()
            .find(|row| row.worker.key == queue.batch.worker)
        else {
            return store.save(CHANGED, true);
        };
        if choice.busy || !choice.worker.automatic {
            store.plan.queue = Some(queue);
            return store.save(LIMIT, false);
        }
        self.start_checked(store, queue, choice, tasks)
    }

    pub(super) fn start_checked(
        &mut self,
        store: &mut Store,
        mut queue: Queue,
        choice: Choice,
        tasks: &[Task],
    ) -> Result<()> {
        ensure!(
            !self.shutting_down && !self.meeting_active() && self.checks.pending.is_none(),
            REVIEW
        );
        self.require_grant(&queue.folder, queue.phone.as_ref())?;
        let item = queue.batch.items.first().context(TASK_CHANGED)?;
        let task = checks::matched(tasks, item).context(TASK_CHANGED)?;
        let automatic = queue.previous.is_some() || queue.batch.items.len() > 1;
        ensure!(
            queue.author == store.assistant.at
                && choice.worker.key == queue.batch.worker
                && !choice.busy
                && (!automatic || choice.worker.automatic),
            CHANGED
        );
        let claim = store.claim()?;
        let Reply::Started(session) =
            self.launch_cli(choice.profile, choice.program, queue.folder.clone())?
        else {
            anyhow::bail!(REVIEW)
        };
        ensure!(
            session.agent_item() && session.cli.is_some() && session.folder == queue.folder,
            REVIEW
        );
        let task = self.workspace.link_session(
            task.id,
            task.version,
            task.links_version,
            session.id,
            true,
        )?;
        queue.batch.items.remove(0);
        self.checks.pending = Some(Pending {
            claim,
            queue,
            started: Instant::now(),
            automatic,
            linked: Previous {
                task: checks::reference(&task)?,
                session: session.id,
                pid: session.pid,
            },
        });
        Ok(())
    }

    pub(super) fn poll_checked(&mut self, pending: Pending) {
        // Loss of authority, a process restart, or an uncertain write all
        // leave the persisted claim consumed. Never re-launch or re-send.
        let Ok(mut store) = self.geni.check_store() else {
            return;
        };
        if store.at(None).as_deref().ok() != Some(pending.claim.as_str()) {
            return;
        }
        let peer = pending.queue.phone.clone();
        let note = match self.deliver_checked(&pending, &store.assistant) {
            Ok(Outcome::Waiting) => {
                self.checks.pending = Some(pending);
                return;
            }
            Ok(Outcome::Sent) => {
                let mut queue = pending.queue;
                if !queue.batch.items.is_empty() {
                    queue.previous = Some(pending.linked);
                    store.plan.queue = Some(queue);
                }
                "Started the linked agent. Review the result in Tasks."
            }
            Err(_) => REVIEW,
        };
        if store.save(note, true).is_ok() {
            self.checks.receipt = peer.and_then(|peer| {
                Some(Receipt {
                    at: store.at(Some(&peer)).ok()?,
                    sent: Instant::now(),
                    note,
                })
            });
        }
    }

    fn deliver_checked(&mut self, pending: &Pending, assistant: &Identity) -> Result<Outcome> {
        let queue = &pending.queue;
        let id = pending.linked.session;
        ensure!(
            pending.started.elapsed() < Duration::from_secs(30)
                && !self.meeting_active()
                && self.starts_nothing().is_none(),
            REVIEW
        );
        self.require_grant(&queue.folder, queue.phone.as_ref())?;
        let tasks = self.workspace.tasks();
        let task = linked(&tasks, &pending.linked)?;
        ensure!(checks::fresh(&tasks, &queue.batch), TASK_CHANGED);
        if let Some(previous) = &queue.previous {
            match self.completed(&tasks, previous, assistant)? {
                CheckedTurn::Reading => return Ok(Outcome::Waiting),
                CheckedTurn::Waiting => anyhow::bail!(REVIEW),
                CheckedTurn::Completed => {}
            }
        }
        let state = self.sessions.get(&id).context(REVIEW)?;
        let untouched = {
            let hold = state.entry.hold();
            hold.next_input == 0 && hold.owner.is_none()
        };
        ensure!(
            state.process.session.pid == pending.linked.pid && untouched && !state.process.ended(),
            REVIEW
        );
        #[cfg(feature = "reach-setup")]
        ensure!(
            !self
                .device_terminals
                .has_live_lease(id, crate::reach_setup::now()?),
            REVIEW
        );
        let chat = self.cli.get(&id).context(REVIEW)?.chat();
        ensure!(
            chat.messages.is_empty()
                && !chat.earlier
                && chat.queued.is_empty()
                && !chat.disconnected
                && chat.draft.version == 0
                && !chat.working,
            REVIEW
        );
        if !chat.ready {
            return Ok(Outcome::Waiting);
        }
        let roster = self.check_workers(&queue.folder, Some(id))?;
        if roster.reading {
            return Ok(Outcome::Waiting);
        }
        let reserve = self.control.reserve();
        let choice = roster
            .choices
            .iter()
            .find(|row| row.worker.key == queue.batch.worker)
            .context(CHANGED)?;
        ensure!(
            !choice.busy
                && (!pending.automatic || choice.worker.automatic)
                && choice.worker.remaining.is_none_or(|left| left > reserve),
            LIMIT
        );
        let journal = self.cli.get(&id).context(REVIEW)?;
        ensure!(
            journal.session.pid == pending.linked.pid
                && journal.session.agent_item()
                && journal.session.folder == queue.folder
                && journal
                    .session
                    .cli
                    .as_ref()
                    .is_some_and(|profile| profile.schedule_key() == choice.profile.schedule_key()),
            REVIEW
        );
        let message = assistant.handoff(&task.agent_prompt());
        journal.send(message.clone(), None, None)?;
        let chat = journal.chat();
        ensure!(
            chat.queued.is_empty()
                && chat
                    .messages
                    .first()
                    .is_some_and(|first| first.id == "terminal-1"
                        && first.user
                        && first.text == message),
            REVIEW
        );
        Ok(Outcome::Sent)
    }
}
