//! "Work through my to-dos": the eligible tasks of this computer and of one
//! account, one at a time. Each next one starts only after the reply to the one
//! before, and only while the same account, project, permission and allowance
//! hold. The queue itself
//! is the saved queue of the To-do checks, so a restart of the host asks for the
//! same proofs before anything else starts.
use super::{Host, Phone, Queue, Store, delivery, workers::Choice, workers::Roster};
use crate::{cli::CheckedTurn, geni::checks, workspace};
use anyhow::{Context, Result, bail, ensure};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use togle_session::{
    Provider, Task, TaskAccount,
    checks::{Automatic, Batch, Frequency, ItemRef, MAX_ITEMS},
    schedules::below_reserve,
};

/// The reasons that a person reads in Geni.
pub(super) const NOT_THIS: &str = "This task needs your attention or already has an agent.";
pub(super) const BUSY: &str =
    "This agent is busy or waiting for input. Check its session before continuing.";
pub(super) const NO_AGENT: &str = "There’s no available agent for these tasks on this computer.";
pub(super) const NO_READING: &str =
    "I need a recent Codex usage reading before starting multiple tasks.";
pub(super) const READING: &str = "Wait for the latest allowance reading.";
pub(super) const MEETING: &str = "Finish the live meeting first. The selected tasks will wait.";
pub(super) const WORKING: &str = "I’m already working on your tasks.";
pub(super) const MOVED: &str =
    "The original computer, profile or phone access changed. Ask again to continue.";
pub(super) const PREVIOUS: &str = "The previous task or session changed. Ask again to continue.";
pub(super) const NO_FOLDER: &str = "Choose a project folder on the computer.";

pub(super) fn none(account: TaskAccount) -> String {
    format!(
        "There are no available {} tasks here. Your other tasks are unchanged.",
        account.label()
    )
}

/// What a request takes.
#[derive(Clone, Copy)]
pub(super) struct Wanted {
    /// Only this task, whose own account then counts.
    pub only: Option<u64>,
    pub account: TaskAccount,
}

/// How often it looks whether the running task has its reply.
const LOOK: Duration = Duration::from_millis(900);

/// One request and what became of it.
pub(super) struct Run {
    request: String,
    context: String,
    /// The check frequency that was chosen before, when the request had to
    /// turn checks on for its queue.
    restore: Option<Frequency>,
    last: u64,
    started: u16,
    extra: u16,
    error: Option<String>,
    stopped: bool,
    /// No further task waits for its turn.
    over: bool,
    looked: Option<Instant>,
}

impl Run {
    /// Tasks of this account still wait for their turn.
    pub(super) fn active(&self, context: &str) -> bool {
        !self.over && self.context == context
    }

    fn end(&mut self, error: Option<&str>) {
        self.over = true;
        if let Some(error) = error {
            self.error = Some(error.to_owned());
        }
    }
}

/// The agent for a request with this many tasks. An agent of the other account
/// takes none of them.
pub(super) fn choose(
    roster: Roster,
    account: TaskAccount,
    many: bool,
    reserve: u16,
) -> Result<Choice> {
    ensure!(!roster.reading, READING);
    let fit = roster.choices.into_iter();
    let fit: Vec<_> = fit.filter(|row| account.takes(&row.profile.name)).collect();
    ensure!(!fit.is_empty(), NO_AGENT);
    let free: Vec<_> = fit.into_iter().filter(|row| !row.busy).collect();
    ensure!(!free.is_empty(), BUSY);
    let left: Vec<_> = free
        .into_iter()
        .filter(|row| row.worker.remaining.is_none_or(|left| left > reserve))
        .collect();
    ensure!(!left.is_empty(), below_reserve(reserve));
    // A confirmed reading comes first, then the agent with the account's name,
    // then Codex, which can give a reading.
    let best = left.into_iter().min_by_key(|row| {
        (
            !row.worker.automatic,
            !account.owns(&row.profile.name),
            row.profile.provider != Provider::Codex,
        )
    });
    let best = best.context(NO_AGENT)?;
    ensure!(!many || best.worker.automatic, NO_READING);
    Ok(best)
}

/// The tasks that one request takes, and how many it has to leave.
pub(super) fn chosen(tasks: &[Task], wanted: Wanted) -> Result<(Vec<ItemRef>, u16)> {
    let mut items: Vec<_> = tasks
        .iter()
        .filter(|task| match wanted.only {
            Some(id) => task.id == id,
            None => task.account == wanted.account,
        })
        .filter_map(|task| checks::candidate(task).map(|item| item.at))
        .collect();
    if items.is_empty() {
        match wanted.only {
            Some(_) => bail!(NOT_THIS),
            None => bail!(none(wanted.account)),
        }
    }
    let extra = items.len().saturating_sub(MAX_ITEMS);
    items.truncate(MAX_ITEMS);
    Ok((items, u16::try_from(extra).unwrap_or(u16::MAX)))
}

impl Host {
    /// Starts the first task of a request. The same request while one still
    /// has tasks waiting starts nothing.
    pub(super) fn work_through(
        &mut self,
        store: &mut Store,
        folder: Option<PathBuf>,
        phone: Option<Phone>,
        wanted: Wanted,
        roster: Roster,
    ) -> Result<()> {
        let running = self
            .checks
            .run
            .as_ref()
            .is_some_and(|run| !run.over && run.context == store.context);
        let waiting = store.plan.queue.is_some()
            || self
                .checks
                .pending
                .as_ref()
                .is_some_and(|pending| pending.waiting() > 0);
        if waiting {
            ensure!(running, WORKING);
            return Ok(());
        }
        ensure!(
            self.checks.pending.is_none(),
            "Wait for the first task to start."
        );
        if let Some(why) = self.starts_nothing() {
            bail!(why);
        }
        ensure!(!self.meeting_active(), MEETING);
        let folder = folder.context(NO_FOLDER)?;
        let tasks = self.workspace.tasks();
        let (items, extra) = chosen(&tasks, wanted)?;
        let first = items[0].task;
        let account = tasks
            .iter()
            .find(|task| task.id == first)
            .map_or(wanted.account, |task| task.account);
        let choice = choose(roster, account, items.len() > 1, self.control.reserve())?;
        let now = workspace::now();
        // The saved queue needs checks to be on. What was chosen comes back
        // when the request is over.
        let before = store.plan.frequency;
        let frequency = if before == Frequency::Off {
            Frequency::Hourly
        } else {
            before
        };
        store.schedule(frequency, now);
        let queue = Queue {
            context: store.context.clone(),
            author: store.assistant.at.clone(),
            phone,
            folder,
            batch: Batch {
                worker: choice.worker.key.clone(),
                items,
            },
            previous: None,
        };
        self.checks.rescan = None;
        if let Err(error) = self.start_checked(store, queue, choice, &tasks) {
            store.schedule(before, now);
            store.save("Automatic tasks stopped.", false)?;
            return Err(error);
        }
        self.checks.run = Some(Run {
            request: crate::geni::new_context()?,
            context: store.context.clone(),
            restore: (before != frequency).then_some(before),
            last: first,
            started: 1,
            extra,
            error: None,
            stopped: false,
            over: false,
            looked: None,
        });
        self.checks.sleep_until(store, now);
        Ok(())
    }

    /// No further task starts for this request. The running one goes on.
    pub(super) fn stop_work(&mut self, store: &mut Store, request: &str) -> Result<()> {
        let Some(run) = self.checks.run.as_mut() else {
            return Ok(());
        };
        if run.over || run.request != request || run.context != store.context {
            return Ok(());
        }
        run.stopped = true;
        run.over = true;
        match self.checks.pending.as_mut() {
            // Its delivery holds the saved claim. It then has nothing to keep.
            Some(pending) => pending.leave_rest(),
            None => {
                if store.plan.queue.take().is_some() {
                    store.save("Automatic tasks stopped.", true)?;
                }
                self.restore_frequency(store)?;
            }
        }
        Ok(())
    }

    /// How the last request of this account stands.
    pub(super) fn automatic(&self, store: &Store) -> Option<Automatic> {
        let run = self.checks.run.as_ref()?;
        (run.context == store.context).then(|| Automatic {
            request: run.request.clone(),
            last: run.last,
            started: run.started,
            extra: run.extra,
            more: !run.over
                && (store.plan.queue.is_some()
                    || self
                        .checks
                        .pending
                        .as_ref()
                        .is_some_and(|pending| pending.waiting() > 0)),
            error: run.error.clone(),
            stopped: run.stopped,
        })
    }

    fn restore_frequency(&mut self, store: &mut Store) -> Result<()> {
        let Some(before) = self.checks.run.as_mut().and_then(|run| run.restore.take()) else {
            return Ok(());
        };
        let note = store.plan.note.clone();
        store.schedule(before, workspace::now());
        store.save(&note, false)
    }

    /// A delivery just ended. It either left the rest of the queue or nothing.
    pub(super) fn after_delivery(&mut self) {
        let Ok(mut store) = self.geni.check_store() else {
            return;
        };
        let Some(run) = self.checks.run.as_mut() else {
            return;
        };
        if run.context != store.context {
            return;
        }
        if !run.stopped && store.plan.note == delivery::REVIEW {
            run.end(Some(PREVIOUS));
        }
        if store.plan.queue.is_none() {
            run.over = true;
            let _ = self.restore_frequency(&mut store);
        }
    }

    /// Starts the next task when the running one has its reply. It reports
    /// whether it looked at the queue.
    pub(super) fn advance_work(&mut self) -> bool {
        let Some(run) = self.checks.run.as_mut() else {
            return false;
        };
        if run.over || run.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return false;
        }
        run.looked = Some(Instant::now());
        let context = run.context.clone();
        let Ok(mut store) = self.geni.check_store() else {
            return false;
        };
        if store.context != context {
            if let Some(run) = self.checks.run.as_mut() {
                run.end(Some(MOVED));
                run.restore = None;
            }
            return false;
        }
        let tasks = self.workspace.tasks();
        let Some(previous) = store
            .plan
            .queue
            .as_ref()
            .and_then(|queue| queue.previous.as_ref())
        else {
            if let Some(run) = self.checks.run.as_mut() {
                run.over = true;
            }
            let _ = self.restore_frequency(&mut store);
            return false;
        };
        if matches!(
            self.completed(&tasks, previous, &store.assistant),
            Ok(CheckedTurn::Reading | CheckedTurn::Waiting)
        ) {
            return false;
        }
        let meeting = self.meeting_active().then_some(MEETING);
        if let Some(why) = self.starts_nothing().or(meeting) {
            self.halt(&mut store, why);
            return true;
        }
        let Some(queue) = store.plan.queue.take() else {
            return false;
        };
        let (folder, worker) = (queue.folder.clone(), queue.batch.worker.clone());
        if self.advance_checks(&mut store, &tasks, queue).is_err() {
            self.halt(&mut store, PREVIOUS);
            return true;
        }
        if let Some(pending) = &self.checks.pending {
            if let Some(run) = self.checks.run.as_mut() {
                run.started += 1;
                run.last = pending.task();
            }
            return true;
        }
        let Ok(mut after) = self.geni.check_store() else {
            return true;
        };
        match (&after.plan.queue, after.plan.note.as_str()) {
            (Some(_), delivery::LIMIT) => {
                let why = self.why_not(&folder, &worker);
                self.halt(&mut after, &why);
            }
            // The usage is still being read. The queue stays as it is.
            (Some(_), _) => {}
            (None, note) => {
                let why = match note {
                    delivery::CHANGED => MOVED,
                    togle_session::checks::TASK_CHANGED => togle_session::checks::TASK_CHANGED,
                    _ => PREVIOUS,
                };
                self.halt(&mut after, why);
            }
        }
        true
    }

    fn why_not(&mut self, folder: &std::path::Path, worker: &str) -> String {
        let busy = self.check_workers(folder, None).is_ok_and(|roster| {
            roster
                .choices
                .iter()
                .any(|row| row.worker.key == worker && row.busy)
        });
        if busy {
            BUSY.into()
        } else {
            below_reserve(self.control.reserve())
        }
    }

    /// Ends the request with a reason. Nothing else starts for it.
    fn halt(&mut self, store: &mut Store, why: &str) {
        if store.plan.queue.take().is_some() || store.plan.note != why {
            let _ = store.save(why, true);
        }
        if let Some(run) = self.checks.run.as_mut() {
            run.end(Some(why));
        }
        let _ = self.restore_frequency(store);
    }
}
