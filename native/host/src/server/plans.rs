//! Goals that two agents work on, one after the other. This computer runs both
//! of them, so the second one starts here, with or without a window.
#[cfg(feature = "reach-setup")]
mod paired;
mod starter;
mod store;
#[cfg(test)]
pub(super) mod tests;

use super::Host;
use crate::{credentials, local, workspace::now};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::{Duration, Instant},
};
pub(super) use store::FILE;
use store::{Kept, Starter, Store};
use togle_session::{
    AgentStart, AgentStarted, AgentStatus, Chat, FromDevice, Reply, Task, TurnControl,
    plans::{self, Command, Draft, Held, Phase, Plan, REPORT, Role, Step, Worker},
};

/// An agent can look done for a moment between two of its steps.
const SETTLED: Duration = Duration::from_secs(3);
/// Someone stopped an agent that rests this long without an answer.
const RESTED: Duration = Duration::from_secs(20);
const GONE: &str = "This plan is no longer here.";

pub(super) struct Plans {
    store: Store,
    /// Since when the agent of a plan does nothing.
    resting: BTreeMap<String, Instant>,
    /// Plans of devices in the group of another Togle service. Nobody asks
    /// about them again until this host starts again.
    apart: BTreeSet<String>,
    /// Whether a shared folder has plans that left the list, until the next
    /// plan starts.
    #[cfg(feature = "reach-setup")]
    shared: BTreeMap<crate::reach_setup::SharedFolder, bool>,
}

impl Plans {
    pub fn open(root: &Path) -> Self {
        Self {
            store: Store::open(root),
            resting: BTreeMap::new(),
            apart: BTreeSet::new(),
            #[cfg(feature = "reach-setup")]
            shared: BTreeMap::new(),
        }
    }

    /// A plan that still runs says when this task is done.
    pub fn keep(&self, task: u64) -> bool {
        self.store.plans().any(|kept| kept.plan.keeps(task))
    }

    fn running(&self, id: &str) -> Result<Kept> {
        let kept = self.store.get(id).context(GONE)?;
        ensure!(kept.plan.running(), "This plan has already ended.");
        Ok(kept.clone())
    }
}

/// What the agent of a step does.
#[derive(Debug, PartialEq)]
enum Seen {
    Works,
    /// It sits at its prompt and has not answered.
    Rests,
    /// It finished its turn, with these words when its record has them.
    Done(Option<String>),
    Held(Held),
}

impl Seen {
    /// How long this has to last before it counts.
    fn counts_after(&self) -> Duration {
        match self {
            Self::Works | Self::Held(_) => Duration::ZERO,
            Self::Done(Some(_)) => SETTLED,
            Self::Rests | Self::Done(None) => RESTED,
        }
    }
}

/// Words that still wait for the agent belong to its step.
fn seen(status: AgentStatus, chat: impl FnOnce() -> Chat) -> Seen {
    match status {
        AgentStatus::Working => Seen::Works,
        AgentStatus::Waiting => Seen::Held(Held::Waits),
        AgentStatus::Watching => Seen::Held(Held::Commands),
        AgentStatus::Failed => Seen::Held(Held::Failed),
        AgentStatus::Stopped | AgentStatus::Offline => Seen::Held(Held::Ended),
        AgentStatus::Ready | AgentStatus::Idle => {
            let chat = chat();
            let queued = chat.queued.iter().any(|row| !row.kept_back());
            let waits = queued || !chat.queue.taken.is_empty();
            match status {
                _ if waits && chat.notice.is_some() => Seen::Held(Held::Waits),
                _ if waits => Seen::Works,
                AgentStatus::Ready => Seen::Done(last_words(&chat)),
                _ => Seen::Rests,
            }
        }
    }
}

/// How the answer to the last words starts. Nothing that looks like a password
/// gets into it.
fn last_words(chat: &Chat) -> Option<String> {
    let answer = chat.messages.last().filter(|message| !message.user)?;
    if credentials::contains_secret(&answer.text) {
        return Some("The answer is in its session.".into());
    }
    let text = answer.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut words: String = text
        .chars()
        .filter(|letter| !letter.is_control())
        .take(REPORT)
        .collect();
    if words.len() < text.len() {
        words = words.trim_end().to_owned();
        words.push('…');
    }
    (!words.is_empty()).then_some(words)
}

/// What happens to a running plan now.
#[derive(Debug, PartialEq)]
enum Next {
    /// It stays with its step.
    Stay,
    /// The change is there, and the reviewer starts.
    HandOver,
    /// The review is there, and a person decides.
    Show,
}

/// Writes down what the agent does since `lasts`, and says what follows.
fn go_on(kept: &mut Kept, seen: Seen, lasts: Duration, read_only: bool) -> Next {
    let Some(role) = kept.plan.phase.role() else {
        return Next::Stay;
    };
    let counts = lasts >= seen.counts_after();
    let before = kept.finished;
    kept.finished = match &seen {
        Seen::Done(_) => before || counts,
        // Its answer stays when someone closes the session after it.
        Seen::Held(Held::Ended) => before,
        _ => false,
    };
    kept.plan.held = match seen {
        Seen::Held(_) if kept.finished => None,
        Seen::Held(held) => Some(held),
        Seen::Rests if counts => Some(Held::Interrupted),
        Seen::Works | Seen::Rests => None,
        Seen::Done(report) => {
            if report.is_some() {
                kept.plan.step_mut(role).report = report;
            }
            None
        }
    };
    if read_only && kept.plan.held.is_none() {
        kept.plan.held = Some(Held::ReadOnly);
    }
    if !kept.finished || kept.plan.paused || kept.plan.held.is_some() {
        return Next::Stay;
    }
    match role {
        Role::Implement => Next::HandOver,
        Role::Review => Next::Show,
    }
}

/// An agent that is there now, before the first one starts.
fn step(worker: Worker) -> Result<Step> {
    let provider = worker.provider;
    local::executable(provider)
        .with_context(|| format!("{} is not installed on this computer.", provider.label()))?;
    let account = local::profile(provider, &worker.profile)
        .context(plans::NO_AGENTS)?
        .name;
    Ok(Step {
        worker,
        account: Some(account).filter(|name| !name.is_empty()),
        task: None,
        session: None,
        report: None,
    })
}

impl Host {
    pub(super) fn plans(&mut self, command: Command) -> Result<plans::Plans> {
        self.plans_of(Starter::Owner, command)
    }

    fn plans_of(&mut self, by: Starter, command: Command) -> Result<plans::Plans> {
        match command {
            Command::List => {}
            Command::Earlier { before } => {
                let (plans, earlier) = self.plans.store.earlier(before.as_ref(), Some)?;
                return Ok(plans::Plans {
                    plans,
                    earlier,
                    read_only: self.workers_read_only(),
                });
            }
            Command::Start { plan } => self.start_plan(*plan, by)?,
            Command::Pause { id } => {
                let mut kept = self.plans.running(&id)?;
                kept.plan.paused = true;
                self.keep_plan(kept);
            }
            Command::Resume { id } => {
                let mut kept = self.plans.running(&id)?;
                ensure!(!self.workers_read_only(), plans::READ_ONLY);
                self.go_on_for(&mut kept, by);
                kept.plan.paused = false;
                if matches!(kept.plan.held, Some(Held::NotStarted { .. })) {
                    kept.plan.held = None;
                }
                self.keep_plan(kept);
                self.follow_plan(&id);
            }
            Command::Stop { id } => self.stop_plan(&id)?,
            Command::Finish { id } => self.finish_plan(&id)?,
        }
        Ok(self.known_plans())
    }

    fn known_plans(&mut self) -> plans::Plans {
        let read_only = self.workers_read_only();
        plans::Plans {
            plans: self
                .plans
                .store
                .plans()
                .map(|kept| kept.plan.clone())
                .collect(),
            read_only,
            earlier: self.plans.store.has_earlier(),
        }
    }

    pub(super) fn tick_plans(&mut self) {
        if self.shutting_down {
            return;
        }
        let ids: Vec<_> = self
            .plans
            .store
            .plans()
            .filter(|kept| kept.plan.phase != Phase::Stopped)
            .map(|kept| kept.plan.id.clone())
            .collect();
        for id in ids {
            self.follow_plan(&id);
        }
        self.plans.store.save_again();
    }

    fn keep_plan(&mut self, mut kept: Kept) {
        if self.plans.store.get(&kept.plan.id) != Some(&kept) {
            kept.plan.changed = now();
            self.plans.store.put(kept);
        }
    }

    fn start_plan(&mut self, draft: Draft, by: Starter) -> Result<()> {
        let draft = draft.checked().map_err(anyhow::Error::msg)?;
        if self.plans.store.get(&draft.id).is_some() {
            return Ok(());
        }
        ensure!(!self.workers_read_only(), plans::READ_ONLY);
        let folder = Path::new(&draft.folder);
        ensure!(folder.is_absolute(), "Name the folder in full.");
        ensure!(folder.is_dir(), "That folder is not there.");
        let project = folder
            .file_name()
            .map_or(draft.folder.clone(), |name| name.to_string_lossy().into());
        let at = now();
        let plan = Plan {
            implement: step(draft.implement)?,
            review: step(draft.review)?,
            id: draft.id.clone(),
            title: draft.title,
            folder: draft.folder,
            project,
            phase: Phase::Implement,
            paused: false,
            held: None,
            started: at,
            changed: at,
        };
        self.plans.store.add(Kept {
            plan,
            finished: false,
            opens: None,
            by: Some(by),
        })?;
        #[cfg(feature = "reach-setup")]
        self.plans.shared.clear();
        self.open_step(&draft.id, Role::Implement)
            .inspect_err(|_| self.plans.store.forget(&draft.id))
    }

    /// Opens the agent of this step with its approved instruction and a task
    /// of its own.
    fn open_step(&mut self, id: &str, role: Role) -> Result<()> {
        let kept = self.plans.store.get(id).context(GONE)?;
        let worker = kept.plan.step(role).worker.clone();
        let devices = kept.by.as_ref().map(Starter::devices);
        let start = AgentStart {
            provider: worker.provider,
            profile: Some(worker.profile),
            folder: kept.plan.folder.clone().into(),
            text: worker.instruction,
            title: Some(role.task_title(&kept.plan.title)),
            pictures: Vec::new(),
            task: None,
            asks: false,
            account: Default::default(),
        };
        self.plans.store.claim(id, role)?;
        let opened = self.open_agent(start, devices.unwrap_or_default());
        let mut kept = self.plans.store.get(id).context(GONE)?.clone();
        kept.opens = None;
        if let Ok(started) = &opened {
            let step = kept.plan.step_mut(role);
            step.session = Some(started.session.id);
            step.task = started.task.as_ref().map(|task| task.id);
        }
        self.keep_plan(kept);
        opened.map(|_| ())
    }

    /// An agent without its words is no start. It closes again.
    fn open_agent(&mut self, start: AgentStart, devices: Vec<FromDevice>) -> Result<AgentStarted> {
        let Reply::AgentStarted(started) = self.start_agent_for(devices, start, None)? else {
            anyhow::bail!("Could not open the agent.");
        };
        if let Some(problem) = started.problem {
            let _ = self.stop_terminal(started.session.id);
            anyhow::bail!(problem);
        }
        Ok(*started)
    }

    fn follow_plan(&mut self, id: &str) {
        let Some(mut kept) = self.plans.store.get(id).cloned() else {
            return;
        };
        let Some(role) = kept.plan.phase.role() else {
            self.follow_result(kept);
            return;
        };
        if kept.by.is_none() {
            self.find_starter(&mut kept, role);
            self.keep_plan(kept.clone());
        }
        if kept.needs_a_person() {
            return;
        }
        if kept.plan.step(role).session.is_none() {
            if !kept.plan.paused {
                self.start_step(kept, role);
            }
            return;
        }
        let seen = self.look_at(&kept, role);
        let mut lasts = Duration::ZERO;
        if seen.counts_after().is_zero() {
            self.plans.resting.remove(id);
        } else {
            let since = self.plans.resting.entry(id.into());
            lasts = since.or_insert_with(Instant::now).elapsed();
        }
        let read_only = self.workers_read_only();
        match go_on(&mut kept, seen, lasts, read_only) {
            Next::Stay => self.keep_plan(kept),
            Next::HandOver => self.start_step(kept, Role::Review),
            Next::Show => {
                kept.plan.phase = Phase::Ready;
                self.keep_plan(kept);
            }
        }
    }

    /// A plan goes to its next step only when the agent of that step is open.
    fn start_step(&mut self, mut kept: Kept, role: Role) {
        let id = kept.plan.id.clone();
        if self.workers_read_only() {
            kept.plan.held = Some(Held::ReadOnly);
            self.keep_plan(kept);
            return;
        }
        let may = self.may_go_on(&mut kept, role);
        self.keep_plan(kept);
        if !may {
            return;
        }
        let opened = self.open_step(&id, role);
        let Some(mut kept) = self.plans.store.get(&id).cloned() else {
            return;
        };
        match opened {
            Ok(()) if role == Role::Review => {
                kept.plan.phase = Phase::Review;
                kept.finished = false;
                self.plans.resting.remove(&id);
                if let Some(task) = kept.plan.implement.task {
                    let _ = self.close_task(task);
                }
            }
            Ok(()) => {}
            Err(error) => {
                let mut text = error.to_string();
                text.truncate(text.floor_char_boundary(240));
                kept.plan.held = Some(Held::NotStarted { role, text });
            }
        }
        self.keep_plan(kept);
    }

    /// The task of the review says whether a person is done with the goal, also
    /// when that person used Tasks for it.
    fn follow_result(&mut self, mut kept: Kept) {
        let task = kept.plan.review.task.and_then(|id| self.workspace.task(id));
        if let Some(task) = task
            && matches!(kept.plan.phase, Phase::Ready | Phase::Done)
        {
            kept.plan.phase = if task.done { Phase::Done } else { Phase::Ready };
            self.keep_plan(kept);
        }
    }

    fn close_task(&mut self, id: u64) -> Result<()> {
        let task = self.workspace.task(id).context("This task is gone.")?;
        if !task.done {
            self.workspace
                .save_task(Some(id), Some(task.version), task.title, task.notes, true)?;
        }
        Ok(())
    }

    /// The step counts only with the session and the task that this plan made
    /// for it, and with the account that a person approved.
    fn look_at(&self, kept: &Kept, role: Role) -> Seen {
        let changed = Seen::Held(Held::Changed);
        let linked = |step: &Step| -> Option<Task> {
            let task = self.workspace.task(step.task?)?;
            task.sessions.contains(&step.session?).then_some(task)
        };
        let step = kept.plan.step(role);
        let Some(task) = linked(step) else {
            return changed;
        };
        if role == Role::Review && linked(&kept.plan.implement).is_none_or(|task| !task.done) {
            return changed;
        }
        let Some(agent) = step.session.and_then(|id| self.cli.get(&id)) else {
            let known = self.saved.iter().any(|row| Some(row.id) == step.session);
            return if known {
                Seen::Held(Held::Ended)
            } else {
                changed
            };
        };
        let live = agent.live();
        let same = live.cli.as_ref().is_some_and(|account| {
            account.provider == step.worker.provider && account.id == step.worker.profile
        });
        if !same {
            return changed;
        }
        let seen = if live.ended {
            Seen::Held(Held::Ended)
        } else {
            seen(live.agent_status(), || agent.chat())
        };
        // Someone took the task out of the plan before its agent was done.
        if task.done && !matches!(seen, Seen::Done(_)) && !kept.finished {
            return changed;
        }
        seen
    }

    fn stop_plan(&mut self, id: &str) -> Result<()> {
        let mut kept = self.plans.running(id)?;
        let working = kept.plan.phase.role().filter(|_| !kept.finished);
        let step = working.map(|role| kept.plan.step(role).clone());
        kept.plan.phase = Phase::Stopped;
        kept.plan.held = None;
        kept.plan.paused = false;
        self.keep_plan(kept);
        self.plans.resting.remove(id);
        if let Some(step) = step
            && let Some(agent) = step.session.and_then(|id| self.cli.get(&id))
        {
            // Its instruction must not start it later. Words of a person stay.
            for row in agent.chat().queued {
                if row.text.trim() == step.worker.instruction {
                    let _ = agent.control(TurnControl::Remove { message: row.id });
                }
            }
            // An agent at its prompt has no turn to end.
            let _ = agent.control(TurnControl::Stop);
        }
        Ok(())
    }

    fn finish_plan(&mut self, id: &str) -> Result<()> {
        let mut kept = self.plans.store.get(id).context(GONE)?.clone();
        if kept.plan.phase == Phase::Done {
            return Ok(());
        }
        ensure!(
            kept.plan.phase == Phase::Ready,
            "Both agents have to be done first."
        );
        let task = kept.plan.review.task;
        if let Some(task) = task.filter(|&id| self.workspace.task(id).is_some()) {
            self.close_task(task)?;
        }
        kept.plan.phase = Phase::Done;
        self.keep_plan(kept);
        Ok(())
    }
}
