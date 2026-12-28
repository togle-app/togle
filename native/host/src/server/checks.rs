//! Start work only from an explicitly reviewed batch. A local pass can
//! update the summary but cannot adopt a new task, account, or folder.
use super::Host;
use crate::{
    geni::checks::{self, Phone, Queue, Store},
    workspace,
};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use togle_session::{
    Task, TaskAccount,
    checks::{CHANGED, CheckCommand, CheckView, Frequency, TASK_CHANGED},
};
use workers::Roster;

mod allowance;
mod automatic;
#[cfg(test)]
mod automatic_tests;
mod delivery;
mod pages;
#[cfg(feature = "reach-setup")]
mod paired;
#[cfg(test)]
mod tests;
mod workers;

pub(super) fn label_workers(workers: &mut [togle_session::checks::Worker]) {
    // Duplicate display names still need distinct, stable controls.
    let names: Vec<_> = workers.iter().map(|worker| worker.name.clone()).collect();
    for worker in workers {
        if names.iter().filter(|name| **name == worker.name).count() > 1 {
            worker.name.push_str(&format!(" · {}", &worker.key[..6]));
        }
    }
}

#[derive(Default)]
pub(super) struct Runtime {
    allowance: allowance::Cache,
    pending: Option<delivery::Pending>,
    wake: Option<Instant>,
    rescan: Option<Instant>,
    receipt: Option<delivery::Receipt>,
    /// The last request to work through the to-dos.
    run: Option<automatic::Run>,
    /// A live meeting, which a test has no microphone for.
    #[cfg(test)]
    meeting: bool,
}

impl Runtime {
    fn sleep_until(&mut self, store: &Store, now: i64) {
        let delay = store
            .plan
            .next
            .map_or(3600, |next| next.saturating_sub(now).clamp(1, 3600));
        self.wake = Some(Instant::now() + Duration::from_secs(delay as u64));
    }
}

impl Host {
    fn meeting_active(&self) -> bool {
        #[cfg(feature = "voice")]
        let recording = self.voice.recording_meeting().is_some();
        #[cfg(not(feature = "voice"))]
        let recording = false;
        #[cfg(test)]
        let pretended = self.checks.meeting;
        #[cfg(not(test))]
        let pretended = false;
        recording || pretended
    }

    fn require_grant(&mut self, folder: &Path, phone: Option<&Phone>) -> Result<()> {
        if let Some(peer) = phone {
            #[cfg(feature = "reach-setup")]
            ensure!(
                self.reach_setup
                    .current_checks(folder, &peer.device)?
                    .as_ref()
                    == Some(&peer.grant),
                "Access to automatic tasks changed. Review the queue on the computer."
            );
            #[cfg(not(feature = "reach-setup"))]
            {
                let _ = (peer, folder);
                anyhow::bail!("Access to automatic tasks changed.");
            }
        }
        Ok(())
    }

    pub(super) fn task_checks(
        &mut self,
        context: &str,
        folder: Option<PathBuf>,
        phone: Option<Phone>,
        command: CheckCommand,
    ) -> Result<CheckView> {
        let mut store = self.geni.check_store()?;
        ensure!(
            store.context == context,
            "The account changed. Open automatic tasks again."
        );
        let folder = folder
            .filter(|path| path.is_absolute() && path.is_dir())
            .and_then(|path| path.canonicalize().ok());
        if phone.is_some() {
            self.require_grant(
                folder
                    .as_deref()
                    .context("The shared project is unavailable.")?,
                phone.as_ref(),
            )?;
        }
        let mut tasks = self.workspace.tasks();
        // A look at a running request reads no agents and lists no tasks.
        let progress = matches!(command, CheckCommand::Progress);
        let mut roster = match folder.as_deref() {
            Some(folder) if !progress => self.check_workers(folder, None)?,
            _ => Roster::default(),
        };
        let now = workspace::now();
        let page = match &command {
            CheckCommand::More { page } => Some(page.clone()),
            _ => None,
        };
        let meeting = self.meeting_active();
        match &command {
            CheckCommand::Work { .. } | CheckCommand::WorkPersonal => {
                let (only, account) = match &command {
                    CheckCommand::Work { task } => (*task, TaskAccount::Work),
                    _ => (None, TaskAccount::Personal),
                };
                if let (Some(peer), Some(queue)) = (&phone, &store.plan.queue) {
                    ensure!(
                        Some(&queue.folder) == folder.as_ref()
                            && queue.phone.as_ref().is_none_or(|owner| owner == peer),
                        "Manage this queue on the computer."
                    );
                }
                let roster = std::mem::take(&mut roster);
                let wanted = automatic::Wanted { only, account };
                self.work_through(&mut store, folder.clone(), phone.clone(), wanted, roster)?;
                tasks = self.workspace.tasks();
            }
            CheckCommand::StopWork { request } => self.stop_work(&mut store, request)?,
            _ => {}
        }
        if let CheckCommand::Save {
            at,
            frequency,
            batch,
        } = command
        {
            ensure!(
                self.checks.pending.is_none(),
                "Wait for the first task to start."
            );
            ensure!(store.at(phone.as_ref())? == at, CHANGED);
            if let (Some(peer), Some(queue)) = (&phone, &store.plan.queue) {
                ensure!(
                    Some(&queue.folder) == folder.as_ref()
                        && queue.phone.as_ref().is_none_or(|owner| owner == peer),
                    "Manage this queue on the computer."
                );
            }
            self.checks.rescan = None;
            // What is saved here replaces a request from Geni.
            self.checks.run = None;
            store.schedule(frequency, now);
            if let Some(batch) = batch {
                if let Some(why) = self.starts_nothing() {
                    anyhow::bail!(why);
                }
                ensure!(
                    !meeting,
                    "Finish recording the meeting before starting work."
                );
                ensure!(!roster.reading, "Wait for the latest allowance reading.");
                let folder = folder
                    .clone()
                    .context("Choose a project folder on the computer.")?;
                let choice = roster
                    .choices
                    .iter()
                    .position(|row| !row.busy && row.worker.key == batch.worker)
                    .map(|i| roster.choices.remove(i))
                    .context("The agent or project changed. Refresh before starting.")?;
                batch
                    .validate(frequency, &choice.worker)
                    .map_err(anyhow::Error::msg)?;
                ensure!(checks::fresh(&tasks, &batch), TASK_CHANGED);
                let queue = Queue {
                    context: store.context.clone(),
                    author: store.assistant.at.clone(),
                    phone: phone.clone(),
                    folder,
                    batch,
                    previous: None,
                };
                self.start_checked(&mut store, queue, choice, &tasks)?;
                tasks = self.workspace.tasks();
            } else {
                store.plan.queue = None;
                store.save(
                    if frequency == Frequency::Off {
                        "Automatic tasks stopped."
                    } else {
                        "Automatic tasks updated."
                    },
                    true,
                )?;
            }
            self.checks.sleep_until(&store, now);
        }

        let starting = self.checks.pending.is_some();
        let at = store.at(phone.as_ref())?;
        let mut note = store.plan.note.clone();
        let mut queued = Vec::new();
        if let Some(pending) = &self.checks.pending {
            if let Some(peer) = &phone {
                ensure!(
                    pending.belongs_to(peer, folder.as_deref()),
                    "Manage this queue on the computer."
                );
            }
            note = "Opening the linked agent terminal. Check Tasks for the result.".into();
        } else if let Some(queue) = &store.plan.queue {
            if phone.is_some()
                && (Some(&queue.folder) != folder.as_ref()
                    || queue
                        .phone
                        .as_ref()
                        .is_some_and(|owner| Some(owner) != phone.as_ref()))
            {
                anyhow::bail!("Manage this queue on the computer.");
            }
            if !checks::fresh(&tasks, &queue.batch)
                || queue.context != store.context
                || queue.author != store.assistant.at
            {
                note = "The queue changed. Review the selected tasks again.".into();
            } else {
                queued = queue.batch.items.iter().map(|item| item.task).collect();
                if let Some(why) = self.starts_nothing() {
                    note = format!("The queue waits. {why}");
                }
            }
        }
        let items: Vec<_> = tasks
            .iter()
            .filter(|_| !progress)
            .filter_map(checks::candidate)
            .collect();
        // An unassigned-task grant never discloses other projects' linked work.
        let open = if phone.is_some() {
            items.len()
        } else {
            tasks.iter().filter(|task| !task.done).count()
        };
        if phone.is_some() && store.plan.queue.is_none() && !starting {
            note = self
                .checks
                .receipt
                .as_ref()
                .and_then(|r| r.for_view(&at))
                .unwrap_or_default()
                .into();
        }
        let reserve = self.control.reserve();
        let mut workers: Vec<_> = roster
            .choices
            .into_iter()
            .filter(|row| !row.busy && row.worker.remaining.is_none_or(|left| left > reserve))
            .map(|row| row.worker)
            .collect();
        label_workers(&mut workers);
        pages::part(
            CheckView {
                at,
                sender: Some(store.assistant.label()),
                frequency: store.plan.frequency,
                next: store.plan.next,
                note,
                open,
                queued,
                starting,
                items,
                more: None,
                workers,
                reading_usage: roster.reading,
                meeting,
                automatic: self.automatic(&store),
                folder: folder.as_deref().map(|folder| {
                    if phone.is_some() {
                        folder
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("Shared project")
                            .into()
                    } else {
                        folder.display().to_string()
                    }
                }),
            },
            page,
        )
    }

    fn summary(&self, tasks: &[Task]) -> String {
        let mut count = 0;
        let mut priority = 5;
        for task in tasks.iter().filter(|task| !task.done) {
            count += 1;
            if task.sessions.is_empty() {
                priority = priority.min(2);
            }
            for session in &task.sessions {
                let rank = if let Some(journal) = self.cli.get(session) {
                    let live = journal.live();
                    if live.ended || live.waiting > 0 {
                        0
                    } else if live.working {
                        3
                    } else {
                        1
                    }
                } else {
                    4
                };
                priority = priority.min(rank);
            }
        }
        let because = match priority {
            0 => "Needs your decision",
            1 => "Check the result",
            2 => "Next from Tasks",
            3 => "In progress",
            4 => "Linked session unavailable",
            _ => return "No open to-dos".into(),
        };
        format!("{because} · {count} open")
    }

    pub(super) fn tick_checks(&mut self) {
        if let Some(pending) = self.checks.pending.take() {
            self.poll_checked(pending);
            if self.checks.pending.is_none() {
                self.after_delivery();
            }
            return;
        }
        if self.advance_work() {
            return;
        }
        if self.checks.wake.is_some_and(|wake| wake > Instant::now()) || self.meeting_active() {
            return;
        }
        self.checks.wake = Some(Instant::now() + Duration::from_secs(60));
        if !self.geni.checks_configured() {
            return;
        }
        let Ok(mut store) = self.geni.check_store() else {
            return;
        };
        let now = workspace::now();
        if store.plan.queue.is_some() && self.starts_nothing().is_some() {
            return;
        }
        let working = self
            .checks
            .run
            .as_ref()
            .is_some_and(|run| run.active(&store.context));
        if store.due(now) && !working {
            let tasks = self.workspace.tasks();
            store.schedule(store.plan.frequency, now);
            let result = if let Some(queue) = store.plan.queue.take() {
                self.advance_checks(&mut store, &tasks, queue)
            } else {
                store.save(&self.summary(&tasks), false)
            };
            if result.is_err() {
                return;
            }
        }
        self.checks.sleep_until(&store, now);
    }
}
