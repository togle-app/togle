//! Goals that two agents work on, as this phone sees and changes them. The
//! computer that runs the agents keeps each plan. It checks the right to start
//! work before every change, so this only asks and says.
use super::{Operation, Phone, task_list::Review};
use eframe::egui::Context;
use std::{
    cmp::Reverse,
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    agent_setup::{DeviceAgentResult, DeviceAgentSetup},
    lend,
    pages::{
        computers::Computer,
        goals::{
            self, Card, GoalAct, Planner, PlannerAction, ProgressAction,
            choose::{
                Agent, Agents, Starts, agents_at, folder_name, fresh_id, keep_id, names,
                own_instructions, places_of, roles_after,
            },
            of,
        },
    },
    ui::Symbol,
    view,
};
use togle_session::{
    AgentProfile,
    plans::{
        self, Answer, Command, Draft, INSTRUCTION, Phase, Plan, Plans, Role, TITLE, Wanted, Worker,
        suggested_agents, wanted,
    },
};

/// How long a short note stays.
const NOTE: Duration = view::note_stays(false);
const UNSENT: &str = "The change was not sent. Check the connection and try again.";
const UNCONFIRMED: &str = "The change was not confirmed. Check the goals before trying again.";

/// Which goal of which computer.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    device: String,
    id: String,
}

impl Key {
    fn text(&self) -> String {
        format!("{}/{}", self.device, self.id)
    }

    fn read(text: &str) -> Option<Self> {
        let (device, id) = text.split_once('/')?;
        Some(Self {
            device: device.into(),
            id: id.into(),
        })
    }
}

/// A goal with what this phone knows about its computer.
#[derive(Clone)]
pub(super) struct Found {
    key: Key,
    pub plan: Plan,
    computer: String,
    symbol: Symbol,
    online: bool,
    read_only: bool,
}

impl Found {
    fn at(&self) -> of::Computer<'_> {
        of::Computer {
            name: &self.computer,
            symbol: self.symbol,
            online: self.online,
            read_only: self.read_only,
        }
    }

    /// What the card and its buttons know the goal by.
    pub fn card_key(&self) -> String {
        self.key.text()
    }

    pub fn card(&self) -> Option<Card> {
        of::card(self.key.text(), &self.plan, self.at())
    }

    /// It runs or waits to be looked at, so its tasks don't ask for
    /// themselves.
    pub fn holds_tasks(&self) -> bool {
        self.plan.running() || self.plan.phase == Phase::Ready
    }

    /// The task of one of its steps.
    pub fn has_task(&self, device: &str, task: u64) -> bool {
        self.key.device == device && of::tasks_of(&self.plan).any(|id| id == task)
    }
}

/// What `open_goal` knows the goal by that runs this task of a computer. A
/// stopped goal no longer does.
pub(super) fn of_task(plans: Option<&Plans>, device: &str, task: u64) -> Option<String> {
    let mut found = plans?.plans.iter();
    let plan = found
        .find(|plan| plan.phase != Phase::Stopped && of::tasks_of(plan).any(|id| id == task))?;
    let key = Key {
        device: device.into(),
        id: plan.id.clone(),
    };
    Some(key.text())
}

/// What a computer says about its agents.
enum Setup {
    Reading,
    Known(Box<DeviceAgentSetup>),
    Failed(String),
}

/// A goal that someone reviews before it starts.
struct Planning {
    goal: String,
    /// It came from the box on Today, which empties once the plan runs.
    from_draft: bool,
    /// The computer that does the work.
    device: Option<String>,
    folder: String,
    /// The agents that someone chose.
    roles: Option<Agents>,
    instructions: [Option<String>; 2],
    words: [String; 2],
    more: bool,
    instructions_open: bool,
    setups: BTreeMap<String, Setup>,
    /// Why the computer did not start it.
    refused: Option<String>,
    /// The plan that was sent last.
    sent: Option<Draft>,
}

impl Planning {
    fn new(goal: &str, from_draft: bool, device: Option<String>) -> Self {
        Self {
            goal: goal.trim().to_owned(),
            from_draft,
            device,
            folder: String::new(),
            roles: None,
            instructions: [None, None],
            words: Default::default(),
            more: false,
            instructions_open: false,
            setups: BTreeMap::new(),
            refused: None,
            sent: None,
        }
    }

    /// The review of a goal that went out before, with everything that someone
    /// chose for it.
    fn again(device: Option<String>, plan: Draft, from_draft: bool) -> Self {
        let agents = [&plan.implement, &plan.review].map(|worker| Some(Agent::from(worker)));
        Self {
            folder: plan.folder.clone(),
            roles: Some(agents),
            instructions: own_instructions(&plan),
            sent: Some(plan.clone()),
            ..Self::new(&plan.title, from_draft, device)
        }
    }

    /// Whether this plan is the one that the review sent last, or one that
    /// another review sent for the same goal.
    fn is_for(&self, device: &str, plan: &Draft) -> bool {
        self.sent.as_ref().is_some_and(|sent| sent.id == plan.id)
            || self.device.as_deref() == Some(device) && self.goal.trim() == plan.title
    }

    /// Gives a plan the id that it went out with before.
    fn with_id(&mut self, starts: &Starts, plan: Draft) -> Draft {
        if self.sent.is_none() {
            let before = starts.find(&plan.title);
            let before = before.filter(|(device, _)| *device == self.device);
            self.sent = before.map(|(_, plan)| plan);
        }
        keep_id(&mut self.sent, plan)
    }

    fn setup(&self) -> Option<&Setup> {
        self.setups.get(self.device.as_deref()?)
    }

    /// The agents that can take a step there.
    fn profiles(&self) -> Vec<AgentProfile> {
        let Some(Setup::Known(setup)) = self.setup() else {
            return Vec::new();
        };
        let installed = |profile: &&AgentProfile| {
            let mut agents = setup.agents.iter();
            agents.any(|agent| agent.provider == profile.provider && agent.installed)
        };
        setup.profiles.iter().filter(installed).cloned().collect()
    }
}

/// A request that its computer has not answered yet.
#[derive(Clone)]
pub(super) enum Sent {
    Change { device: String, command: Command },
    Setup { device: String },
}

#[derive(Default)]
pub(super) struct Goals {
    planning: Option<Planning>,
    /// The goal whose progress shows.
    shown: Option<Key>,
    /// A change that waits for the one connection.
    queued: Option<(String, Command)>,
    pub(super) sent: Option<Sent>,
    /// The plans whose start no computer confirmed or refused yet.
    starts: Starts,
    note: Option<(String, Instant)>,
}

impl Goals {
    fn say(&mut self, words: impl Into<String>) {
        self.note = Some((words.into(), Instant::now() + NOTE));
    }

    /// The review of this goal when it is out already, also when nobody knows
    /// what became of it. `knows` says which plans the computers report.
    fn again(
        &mut self,
        goal: &str,
        from_draft: bool,
        knows: impl Fn(&str) -> bool,
    ) -> Option<Planning> {
        self.starts.reported(knows);
        let (device, plan) = self.starts.find(goal)?;
        Some(Planning::again(device, plan, from_draft))
    }

    /// The plan of this review is on its way.
    fn starting(&self, planning: &Planning) -> bool {
        let sent = match &self.sent {
            Some(Sent::Change { device, command }) => Some((device, command)),
            _ => None,
        };
        let queued = self
            .queued
            .iter()
            .map(|(device, command)| (device, command));
        let mut changes = sent.into_iter().chain(queued);
        changes.any(|(device, command)| {
            matches!(command, Command::Start { plan } if planning.is_for(device, plan))
        })
    }

    /// Why a change did not happen, beside the dialog that asked for it.
    fn refused(&mut self, device: &str, command: &Command, words: String) {
        if let Command::Start { plan } = command
            && let Some(planning) = &mut self.planning
            && planning.is_for(device, plan)
        {
            planning.sent = Some((**plan).clone());
            planning.refused = Some(words);
        } else {
            self.say(words);
        }
    }

    /// A computer took this plan. Another goal that someone reviews now stays.
    /// Returns whether the words in the box on Today are this goal.
    fn started(&mut self, device: &str, plan: &Draft, words: &str) -> bool {
        self.starts.over(&plan.id);
        let planning = &mut self.planning;
        let planning = planning.take_if(|planning| planning.is_for(device, plan));
        self.say("Plan started");
        planning.is_some_and(|planning| planning.from_draft)
            || matches!(wanted(words), Wanted::Plan(goal) if goal == plan.title)
    }

    /// The app was away, so nobody knows what became of a request.
    pub fn interrupted(&mut self) {
        match self.sent.take() {
            Some(Sent::Setup { device }) => {
                if let Some(planning) = &mut self.planning {
                    planning.setups.remove(&device);
                }
            }
            Some(Sent::Change { device, command }) => {
                self.refused(&device, &command, UNCONFIRMED.into());
            }
            None => {}
        }
    }

    /// Takes the problem of a request of this page.
    pub fn failed(&mut self, problem: &str) -> bool {
        match self.sent.take() {
            Some(Sent::Setup { device }) => {
                if let Some(planning) = &mut self.planning {
                    let failed = Setup::Failed(problem.to_owned());
                    planning.setups.insert(device, failed);
                }
            }
            Some(Sent::Change { device, command }) => {
                let words = format!("{problem} Check the goals before trying again.");
                self.refused(&device, &command, words);
            }
            None => return false,
        }
        true
    }
}

/// Why this plan can't start.
fn problem_of(
    planning: &Planning,
    computer: Option<&Computer>,
    // Whether agents may only read there. None when it told nothing about goals.
    only_reads: Option<bool>,
    profiles: &[AgentProfile],
    roles: [Option<usize>; 2],
) -> Option<String> {
    let Some(computer) = computer else {
        return Some("Pair a computer to plan goals.".into());
    };
    let name = computer.name.as_str();
    if planning.goal.trim().is_empty() {
        return Some(plans::NO_GOAL.into());
    }
    if planning.words.iter().any(|words| words.trim().is_empty()) {
        return Some(plans::NO_INSTRUCTIONS.into());
    }
    if !computer.online {
        return Some(format!(
            "{name} is offline. Reconnect to start a plan there."
        ));
    }
    let Some(only_reads) = only_reads else {
        return Some(format!(
            "{name} can’t run plans from this phone. Update Togle there and check task access."
        ));
    };
    match planning.setup() {
        None | Some(Setup::Reading) => return Some(format!("Checking {name}…")),
        Some(Setup::Failed(error)) => return Some(error.clone()),
        Some(Setup::Known(setup)) if !setup.plans => {
            return Some(format!("{name} does not let this phone run plans there."));
        }
        Some(Setup::Known(_)) => {}
    }
    if only_reads {
        return Some(plans::READ_ONLY.into());
    }
    if profiles.len() < 2 {
        return Some(format!(
            "{name} needs two agent profiles. Choose another computer."
        ));
    }
    match roles {
        [Some(writer), Some(reviewer)] if writer != reviewer => planning.refused.clone(),
        _ => Some(plans::NO_AGENTS.into()),
    }
}

impl Phone {
    /// Every goal that a paired computer told about, the newest first.
    pub(super) fn goals_found(&self, computers: &[Computer]) -> Vec<Found> {
        let mut all = Vec::new();
        for report in self.task_feeds.known() {
            let Some(plans) = &report.tasks.plans else {
                continue;
            };
            let mut computers = computers.iter();
            let Some(computer) =
                computers.find(|computer| computer.device.as_deref() == Some(report.device))
            else {
                continue;
            };
            for plan in &plans.plans {
                all.push(Found {
                    key: Key {
                        device: report.device.into(),
                        id: plan.id.clone(),
                    },
                    plan: plan.clone(),
                    computer: computer.name.clone(),
                    symbol: computer.symbol(),
                    online: computer.online && !report.offline,
                    read_only: plans.read_only,
                });
            }
        }
        all.sort_by_key(|one| Reverse(one.plan.started));
        all
    }

    /// Whether this computer told about goals, so a phone can ask it.
    fn lists_goals(&self, device: &str) -> bool {
        self.only_reads(device).is_some()
    }

    /// Whether the agents of this computer may only read. None when it told
    /// nothing about goals.
    fn only_reads(&self, device: &str) -> Option<bool> {
        let mut reports = self.task_feeds.known();
        let report = reports.find(|report| report.device == device)?;
        Some(report.tasks.plans.as_ref()?.read_only)
    }

    /// Some paired computer can plan goals from this phone.
    pub(super) fn can_plan(&self) -> bool {
        self.task_feeds
            .known()
            .any(|report| report.tasks.plans.is_some())
    }

    /// Opens the review of a new goal, on the computer in front or else the
    /// first one that can take it.
    pub(super) fn plan_goal(&mut self, ctx: &Context, words: &str, from_draft: bool) {
        self.plan_goal_on(ctx, words, from_draft, self.active.clone());
    }

    /// The same, but Geni's own computer comes first.
    pub(super) fn plan_geni_goal(&mut self, ctx: &Context, words: &str) {
        let own = self.geni.computer().map(str::to_owned);
        self.plan_goal_on(ctx, words, false, own.or_else(|| self.active.clone()));
    }

    fn plan_goal_on(
        &mut self,
        ctx: &Context,
        words: &str,
        from_draft: bool,
        front: Option<String>,
    ) {
        let computers = self.computers(Instant::now());
        let able = |computer: &&Computer| {
            let device = computer.device.as_deref();
            computer.online && device.is_some_and(|device| self.lists_goals(device))
        };
        let chosen = computers
            .iter()
            .filter(able)
            .find(|computer| computer.device == front)
            .or_else(|| computers.iter().find(able))
            .or_else(|| computers.first());
        let device = chosen.and_then(|computer| computer.device.clone());
        let plans = self.goals_found(&computers);
        let knows = |id: &str| plans.iter().any(|one| one.plan.id == id);
        let again = self.goals.again(words, from_draft, knows);
        let planning = again.unwrap_or_else(|| Planning::new(words, from_draft, device));
        self.goals.planning = Some(planning);
        ctx.request_repaint();
    }

    pub(super) fn open_goal(&mut self, ctx: &Context, key: &str) {
        self.goals.shown = Key::read(key);
        ctx.request_repaint();
    }

    pub(super) fn goal_act(&mut self, ctx: &Context, key: &str, act: GoalAct) {
        let Some(key) = Key::read(key) else {
            return;
        };
        let id = key.id.clone();
        ctx.request_repaint();
        match act {
            GoalAct::Open => self.goals.shown = Some(key),
            GoalAct::Pause => self.change_goal(key.device, Command::Pause { id }),
            GoalAct::Resume => self.change_goal(key.device, Command::Resume { id }),
            GoalAct::Stop => {
                self.change_goal(key.device, Command::Stop { id });
                self.goals.shown = None;
            }
            GoalAct::Finish => {
                self.change_goal(key.device, Command::Finish { id });
                self.goals.shown = None;
            }
            GoalAct::Reconnect => {
                self.goals.shown = None;
                self.open_device(Some(key.device));
            }
            GoalAct::Close => self.goals.shown = None,
        }
    }

    /// One change at a time. A second press waits for the first answer.
    fn change_goal(&mut self, device: String, command: Command) {
        let busy = matches!(self.goals.sent, Some(Sent::Change { .. }));
        if busy || self.goals.queued.is_some() {
            self.goals.say("Wait for the last change to arrive.");
            return;
        }
        if let Command::Start { plan } = &command {
            self.goals.starts.sent(Some(&device), plan);
        }
        self.goals.queued = Some((device, command));
    }

    /// The computer whose agents the open review still has to read.
    fn setup_wanted(&self) -> Option<String> {
        let planning = self.goals.planning.as_ref()?;
        let device = planning.device.as_ref()?;
        let unread = !planning.setups.contains_key(device) && self.lists_goals(device);
        let online = !self.agents.is_silent(device);
        (unread && online).then(|| device.clone())
    }

    /// Sends what waits, as soon as the connection is free. A change is never
    /// sent twice.
    pub(super) fn follow_goals(&mut self, ctx: &Context) {
        let change = self.goals.queued.as_ref().map(|(device, _)| device.clone());
        let Some(device) = change.or_else(|| self.setup_wanted()) else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(250));
        if self.pending.is_some() || self.goals.sent.is_some() {
            self.needs_connection(&device);
            return;
        }
        if let Some((device, command)) = self.goals.queued.take() {
            let operation = Operation::Plans(device.clone(), Box::new(command.clone()));
            self.run(operation);
            if self.pending.is_some() {
                self.goals.sent = Some(Sent::Change { device, command });
            } else {
                self.goals.refused(&device, &command, UNSENT.into());
            }
        } else {
            self.run(Operation::PlanSetup(device.clone()));
            if self.pending.is_some()
                && let Some(planning) = &mut self.goals.planning
            {
                planning.setups.insert(device.clone(), Setup::Reading);
                self.goals.sent = Some(Sent::Setup { device });
            }
        }
    }

    /// A computer answered a change, or refused it.
    pub(super) fn plans_answered(&mut self, ctx: &Context, host: &str, answer: Answer) {
        let command = match self.goals.sent.take() {
            Some(Sent::Change { device, command }) if device == host => command,
            _ => return,
        };
        let name = self.agents.host(host).name.to_owned();
        if let Command::Start { plan } = &command {
            self.goals.starts.over(&plan.id);
        }
        match answer {
            Answer::Plans(plans) => {
                self.task_feeds.planned(host, plans);
                match &command {
                    Command::Start { plan } => {
                        if self.goals.started(host, plan, self.today.draft()) {
                            self.today.clear_draft();
                        }
                    }
                    Command::Finish { .. } => self.goals.say("Goal completed"),
                    _ => {}
                }
            }
            Answer::Refused { text } => self.goals.refused(host, &command, text),
            Answer::Denied => {
                let words = format!("{name} does not let this phone run plans there.");
                self.goals.refused(host, &command, words);
            }
        }
        ctx.request_repaint();
    }

    /// What the chosen computer says about its agents.
    pub(super) fn plan_setup(&mut self, host: &str, result: DeviceAgentResult) {
        let device = match self.goals.sent.take() {
            Some(Sent::Setup { device }) if device == host => device,
            other => {
                self.goals.sent = other;
                return;
            }
        };
        let name = self.agents.host(host).name.to_owned();
        let setup = match result {
            DeviceAgentResult::Setup(setup) => Setup::Known(Box::new(setup)),
            DeviceAgentResult::Error(error) => Setup::Failed(error),
            _ => Setup::Failed(format!("{name} does not let this phone run plans there.")),
        };
        if let Some(planning) = &mut self.goals.planning {
            planning.setups.insert(device, setup);
        }
    }

    /// The dialogs of goals, and the note about the last change.
    pub(super) fn show_goals(&mut self, ctx: &Context) {
        self.show_planner(ctx);
        self.show_progress(ctx);
        self.show_goal_note(ctx);
    }

    fn show_planner(&mut self, ctx: &Context) {
        lend::open(
            self,
            |phone| &mut phone.goals.planning,
            |phone, planning| phone.draw_planner(ctx, planning),
        );
    }

    /// Draws the form of a goal, and says whether it stays open.
    fn draw_planner(&mut self, ctx: &Context, planning: &mut Planning) -> bool {
        let computers = self.computers(Instant::now());
        let chosen = computers
            .iter()
            .position(|computer| computer.device == planning.device)
            .unwrap_or(0);
        let computer = computers.get(chosen);
        let device = planning.device.as_deref();
        let only_reads = device.and_then(|device| self.only_reads(device));
        let profiles = planning.profiles();
        let roles = match &planning.roles {
            Some(agents) => places_of(&profiles, agents),
            None => suggested_agents(&profiles, &planning.goal),
        };
        let suggested_words = Role::BOTH.map(|role| role.suggested(&planning.goal));
        for (at, words) in planning.words.iter_mut().enumerate() {
            *words = planning.instructions[at]
                .clone()
                .unwrap_or_else(|| suggested_words[at].clone());
        }
        let shown_folder = match planning.setup() {
            Some(Setup::Known(setup)) if planning.folder.trim().is_empty() => setup.folder.clone(),
            _ => planning.folder.clone(),
        };
        let problem = problem_of(planning, computer, only_reads, &profiles, roles);
        let starting = self.goals.starting(planning);
        let named = planning.roles.is_some()
            || ["claude", "codex", "hermes"]
                .iter()
                .any(|name| planning.goal.to_lowercase().contains(name));
        let edited = planning.instructions.iter().any(Option::is_some);
        let mut goal = planning.goal.clone();
        let mut folder = planning.folder.clone();
        let [writer_words, reviewer_words] = &mut planning.words;
        let page = Planner {
            goal: &mut goal,
            folder: &mut folder,
            project: folder_name(&shown_folder),
            computers: computers.iter().map(|one| one.name.clone()).collect(),
            computer: chosen,
            agents: names(&profiles),
            implement: roles[0],
            review: roles[1],
            named,
            words: [writer_words, reviewer_words],
            edited,
            more: planning.more,
            instructions: planning.instructions_open,
            problem: problem.clone(),
            starting,
        };
        let seen = goals::planner(ctx, true, page);

        if goal != planning.goal {
            planning.goal = goal.chars().take(TITLE).collect();
            planning.refused = None;
        }
        if folder != planning.folder {
            planning.folder = folder;
            planning.refused = None;
        }
        for (at, words) in planning.words.iter().enumerate() {
            let shown = planning.instructions[at]
                .clone()
                .unwrap_or_else(|| suggested_words[at].clone());
            if *words != shown {
                planning.instructions[at] = Some(words.chars().take(INSTRUCTION).collect());
            }
        }
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                PlannerAction::Close => return false,
                PlannerAction::More => planning.more = !planning.more,
                PlannerAction::Instructions => {
                    planning.instructions_open = !planning.instructions_open;
                }
                PlannerAction::Computer(at) => {
                    let device = computers.get(at).and_then(|one| one.device.clone());
                    if device.is_some() && device != planning.device {
                        planning.device = device;
                        planning.folder.clear();
                        planning.roles = None;
                        planning.refused = None;
                    }
                }
                PlannerAction::Implement(at) => {
                    planning.roles = Some(agents_at(&profiles, roles_after(roles, 0, at)));
                    planning.refused = None;
                }
                PlannerAction::Review(at) => {
                    planning.roles = Some(agents_at(&profiles, roles_after(roles, 1, at)));
                    planning.refused = None;
                }
                PlannerAction::Restore => planning.instructions = [None, None],
                PlannerAction::Start if problem.is_none() && !starting => {
                    let worker = |at: usize, profile: Option<usize>| {
                        let profile = profile.and_then(|at| profiles.get(at))?;
                        Some(Worker {
                            provider: profile.provider,
                            profile: profile.id.clone(),
                            instruction: planning.words[at].clone(),
                        })
                    };
                    let (Some(implement), Some(review)) =
                        (worker(0, roles[0]), worker(1, roles[1]))
                    else {
                        continue;
                    };
                    let draft = Draft {
                        id: fresh_id(),
                        title: planning.goal.clone(),
                        folder: planning.folder.trim().replace('\\', "/"),
                        implement,
                        review,
                    };
                    let Some(device) = planning.device.clone() else {
                        continue;
                    };
                    match draft.checked() {
                        Err(why) => planning.refused = Some(why.into()),
                        Ok(draft) => {
                            let plan = Box::new(planning.with_id(&self.goals.starts, draft));
                            self.change_goal(device, Command::Start { plan });
                        }
                    }
                }
                PlannerAction::Start => {}
            }
        }
        true
    }

    fn show_progress(&mut self, ctx: &Context) {
        let Some(key) = self.goals.shown.clone() else {
            return;
        };
        let computers = self.computers(Instant::now());
        let found = self.goals_found(&computers);
        let Some(found) = found.into_iter().find(|one| one.key == key) else {
            let words = "Check your project access and open the plan again.";
            let seen = goals::unavailable(ctx, true, "Plan unavailable", words);
            if !seen.actions.is_empty() {
                self.goals.shown = None;
                ctx.request_repaint();
            }
            return;
        };
        let progress = of::progress(&found.plan, found.at());
        for action in goals::progress(ctx, true, &progress).actions {
            ctx.request_repaint();
            match action {
                ProgressAction::Close => self.goals.shown = None,
                ProgressAction::Step(role) => {
                    if let Some(task) = found.plan.step(role).task {
                        self.goals.shown = None;
                        let task = Review::Shared(found.key.device.clone(), task);
                        self.open_task(ctx, task);
                    }
                }
                ProgressAction::Goal(act) => {
                    let key = key.text();
                    self.goal_act(ctx, &key, act);
                }
            }
        }
    }

    fn show_goal_note(&mut self, ctx: &Context) {
        let Some((words, until)) = &self.goals.note else {
            return;
        };
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            self.goals.note = None;
            ctx.request_repaint();
            return;
        };
        ctx.request_repaint_after(left);
        if view::toast(ctx, true, words, None, ())
            .actions
            .pop()
            .is_some()
        {
            self.goals.note = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Someone closes the review before the computer answers. The app goes away
    /// and nobody knows what became of the plan.
    #[test]
    fn a_goal_that_someone_writes_again_goes_on_with_its_plan() {
        let worker = |profile: &str| Worker {
            provider: togle_session::Provider::Codex,
            profile: profile.into(),
            instruction: "Do it.".into(),
        };
        let draft = |title: &str| Draft {
            id: fresh_id(),
            title: title.into(),
            folder: "web".into(),
            implement: worker("work"),
            review: worker("home"),
        };
        let plan = draft("Fix the export");
        let command = Command::Start {
            plan: Box::new(plan.clone()),
        };
        let mut goals = Goals::default();
        goals.starts.sent(Some("pc"), &plan);
        goals.queued = Some(("pc".into(), command.clone()));
        let again = goals.again("Fix the export", true, |_| false).unwrap();
        assert!(goals.starting(&again) && again.device.as_deref() == Some("pc"));
        let other = Planning::new("Fix the import", false, Some("pc".into()));
        assert!(!goals.starting(&other), "another goal says nothing of it");

        goals.queued = None;
        goals.sent = Some(Sent::Change {
            device: "pc".into(),
            command: command.clone(),
        });
        assert!(goals.starting(&again));
        goals.interrupted();
        let (said, _) = goals.note.take().expect("it says that nobody knows");
        assert_eq!(said, UNCONFIRMED);
        let mut again = goals.again("Fix the export", true, |_| false).unwrap();
        assert!(!goals.starting(&again));
        let same = again.with_id(&goals.starts, draft("Fix the export"));
        assert_eq!(same.id, plan.id);

        // A review of another goal stays with its words, and says nothing about
        // this one.
        goals.planning = Some(other);
        goals.refused("pc", &command, "No answer.".into());
        assert!(goals.planning.as_ref().unwrap().refused.is_none() && goals.note.is_some());
        assert!(!goals.started("pc", &plan, "Fix the export and review it"));
        assert!(goals.planning.is_some());
        assert!(goals.again("Fix the export", true, |_| false).is_none());
        goals.planning = Some(again);
        assert!(goals.started("pc", &plan, ""));
        assert!(goals.planning.is_none());
    }

    #[test]
    fn a_key_names_the_computer_and_the_goal() {
        let key = Key {
            device: "pc".into(),
            id: "0a1b2c3d".into(),
        };
        assert_eq!(Key::read(&key.text()), Some(key));
        assert_eq!(Key::read("0a1b2c3d"), None);
    }

    #[test]
    fn a_plan_says_why_it_can_not_start() {
        let computer = Computer {
            device: Some("pc".into()),
            name: "Studio PC".into(),
            system: "Computer".into(),
            server: false,
            online: true,
            connects: false,
            accounts: Vec::new(),
            routines: Vec::new(),
            agents: Vec::new(),
        };
        let mut planning = Planning::new("Fix the export", false, Some("pc".into()));
        planning.words = ["Do it.".into(), "Check it.".into()];
        let none = [None, None];
        let problem = |planning: &Planning, computer: &Computer, only_reads| {
            problem_of(planning, Some(computer), only_reads, &[], none)
        };
        assert!(
            problem(&planning, &computer, None)
                .unwrap()
                .contains("can’t run plans from this phone")
        );
        assert_eq!(
            problem(&planning, &computer, Some(false)).as_deref(),
            Some("Checking Studio PC…")
        );
        let setup = |plans| {
            let setup = DeviceAgentSetup {
                create_tasks: plans,
                browse_folders: false,
                plans,
                folder: "storefront".into(),
                agents: Vec::new(),
                profiles: Vec::new(),
                hidden: Vec::new(),
                profile_choices: false,
                defaults: None,
                terminals: None,
            };
            Setup::Known(Box::new(setup))
        };
        planning.setups.insert("pc".into(), setup(false));
        assert!(
            problem(&planning, &computer, Some(false))
                .unwrap()
                .contains("does not let this phone")
        );
        planning.setups.insert("pc".into(), setup(true));
        assert_eq!(
            problem(&planning, &computer, Some(true)).as_deref(),
            Some(plans::READ_ONLY)
        );
        assert!(
            problem(&planning, &computer, Some(false))
                .unwrap()
                .contains("needs two agent profiles")
        );
        let away = Computer {
            online: false,
            ..computer
        };
        assert!(
            problem(&planning, &away, Some(false))
                .unwrap()
                .contains("offline")
        );
    }
}
