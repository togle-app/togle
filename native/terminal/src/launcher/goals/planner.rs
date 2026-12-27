//! The dialog that reviews a goal before two agents work on it: which computer,
//! which folder, which agents and what each of them is told.
use super::{
    super::{Launcher, computers::Computer},
    GoalsState,
};
use crate::launcher::refresh::{self, Errand};
use eframe::egui::Context;
use std::time::{Duration, Instant};
use togle_native_terminal::{
    lend,
    pages::goals::{
        self, Planner, PlannerAction,
        choose::{
            Agent, Agents, Starts, agents_at, folder_name, fresh_id, keep_id, names,
            own_instructions, places_of, roles_after,
        },
    },
    view,
};
use togle_session::{
    Action, AgentProfile, DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup, Reply,
    plans::{self, Command, Draft, INSTRUCTION, Role, TITLE, Worker, suggested_agents},
};

const POLL: Duration = Duration::from_millis(200);
const PATIENCE: Duration = Duration::from_secs(30);

/// What a paired computer says about its agents.
enum Setup {
    Unknown,
    Asked { ticket: u64, at: Instant },
    Known(Box<DeviceAgentSetup>),
    Failed(String),
}

/// A goal that someone reviews.
pub(crate) struct Review {
    goal: String,
    /// It came from the box on Today, which empties once the plan runs.
    pub from_draft: bool,
    /// The computer that does the work. None is this one.
    device: Option<String>,
    folder: Option<String>,
    /// The agents that someone chose.
    roles: Option<Agents>,
    instructions: [Option<String>; 2],
    words: [String; 2],
    more: bool,
    instructions_open: bool,
    setup: Setup,
    /// The agents of this computer, while the host reads them again.
    agents: Option<Errand>,
    /// Why the computer did not start it.
    refused: Option<String>,
    /// The plan that was sent last.
    sent: Option<Draft>,
}

impl Review {
    fn new(goal: &str, from_draft: bool) -> Self {
        Self {
            goal: goal.trim().to_owned(),
            from_draft,
            device: None,
            folder: None,
            roles: None,
            instructions: [None, None],
            words: Default::default(),
            more: false,
            instructions_open: false,
            setup: Setup::Unknown,
            agents: None,
            refused: None,
            sent: None,
        }
    }

    /// The review of a goal that went out before, with everything that someone
    /// chose for it.
    fn again(device: Option<String>, plan: Draft, from_draft: bool) -> Self {
        let agents = [&plan.implement, &plan.review].map(|worker| Some(Agent::from(worker)));
        Self {
            device,
            folder: Some(plan.folder.clone()),
            roles: Some(agents),
            instructions: own_instructions(&plan),
            sent: Some(plan.clone()),
            ..Self::new(&plan.title, from_draft)
        }
    }

    /// Whether this plan is the one that the review sent last, or one that
    /// another review sent for the same goal.
    pub fn is_for(&self, device: Option<&str>, plan: &Draft) -> bool {
        self.sent.as_ref().is_some_and(|sent| sent.id == plan.id)
            || self.device.as_deref() == device && self.goal.trim() == plan.title
    }

    pub fn refused(&mut self, plan: &Draft, words: String) {
        self.sent = Some(plan.clone());
        self.refused = Some(words);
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
}

impl GoalsState {
    /// The review of this goal. One that is out already goes on with its plan,
    /// also when nobody knows what became of it. `knows` says which plans the
    /// computers report.
    fn review_of(&mut self, goal: &str, from_draft: bool, knows: impl Fn(&str) -> bool) -> Review {
        self.starts.reported(knows);
        match self.starts.find(goal) {
            Some((device, plan)) => Review::again(device, plan, from_draft),
            None => Review::new(goal, from_draft),
        }
    }

    /// The plan of this review is on its way.
    fn starts(&self, review: &Review) -> bool {
        self.sent.iter().any(|sent| {
            let device = sent.device.as_deref();
            matches!(&sent.command, Command::Start { plan } if review.is_for(device, plan))
        })
    }
}

impl Launcher {
    /// Opens the review of a new goal, with these words to start from.
    pub(in crate::launcher) fn plan_goal(&mut self, ctx: &Context, words: &str) {
        self.review_goal(ctx, words, false);
    }

    /// Whether agents may work here can have changed in Settings, and so can
    /// the agents. The dialog shows the last ones until the host says it.
    fn review_goal(&mut self, ctx: &Context, words: &str, from_draft: bool) {
        let computers = self.computers();
        let plans = self.plans(&computers);
        let knows = |id: &str| plans.iter().any(|one| one.plan.id == id);
        let mut review = self.goals.review_of(words, from_draft, knows);
        review.agents = Some(Errand::start(&mut self.client, Action::LocalSetup));
        self.goals.review = Some(review);
        self.goals.read_at = None;
        ctx.request_repaint();
    }

    /// The same for the words of the box on Today, which stay there until the
    /// plan runs.
    pub(in crate::launcher) fn plan_from_draft(&mut self, ctx: &Context, words: &str) {
        self.review_goal(ctx, words, true);
    }

    /// The folder of the agent that did something last.
    fn latest_folder(&self) -> String {
        let agents = self
            .sessions
            .iter()
            .filter(|row| row.cli.is_some() || row.program.is_some());
        let latest = agents.max_by_key(|row| row.updated_at);
        latest.map_or_else(
            || self.folder.clone(),
            |row| row.folder.display().to_string(),
        )
    }

    /// Reads the answer about the agents of the chosen computer.
    fn read_setup(&mut self, ctx: &Context, review: &mut Review) {
        let read = review.agents.as_ref();
        if let Some(reply) = read.and_then(|read| read.take(&self.client)) {
            review.agents = None;
            if let Ok(Reply::LocalSetup(setup)) = reply {
                self.setup = setup;
            }
        }
        let Some(device) = review.device.clone() else {
            return;
        };
        match &review.setup {
            Setup::Unknown => {
                let ask = Action::StartDeviceAgentRequest {
                    device,
                    request: DeviceAgentRequest::Inventory,
                };
                review.setup = match refresh::ask(&self.client, ask) {
                    Ok(Reply::DeviceReadTicket(ticket)) => Setup::Asked {
                        ticket,
                        at: Instant::now(),
                    },
                    _ => Setup::Failed("That computer does not answer.".into()),
                };
                ctx.request_repaint_after(POLL);
            }
            Setup::Asked { ticket, at } => {
                ctx.request_repaint_after(POLL);
                let (ticket, at) = (*ticket, *at);
                let read = Action::DeviceRead { ticket };
                review.setup = match refresh::call(&mut self.client, read) {
                    Ok(Reply::DeviceReadPending) if at.elapsed() < PATIENCE => return,
                    Ok(Reply::DeviceAgentResult(DeviceAgentResult::Setup(setup))) => {
                        Setup::Known(Box::new(setup))
                    }
                    Ok(Reply::Error(error)) => Setup::Failed(error),
                    _ => Setup::Failed("That computer does not answer.".into()),
                };
                ctx.request_repaint();
            }
            Setup::Known(_) | Setup::Failed(_) => {}
        }
    }

    fn profiles_of(&self, review: &Review) -> Vec<AgentProfile> {
        match (&review.device, &review.setup) {
            (None, _) => self
                .setup
                .background_profiles()
                .into_iter()
                .cloned()
                .collect(),
            (Some(_), Setup::Known(setup)) => setup
                .profiles
                .iter()
                .filter(|profile| {
                    setup
                        .agents
                        .iter()
                        .any(|agent| agent.provider == profile.provider && agent.installed)
                })
                .cloned()
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The agents of that computer may only read, as far as it said.
    fn only_reads(&mut self, device: Option<&str>) -> bool {
        let Some(device) = device else {
            return self.goals.local.read_only;
        };
        let mut plans = self.tasks.paired_tasks().plans();
        plans.any(|(known, fresh, plans)| known == device && fresh && plans.read_only)
    }

    /// Why this plan can't start.
    fn problem_of(
        &self,
        review: &Review,
        computer: Option<&Computer>,
        only_reads: bool,
        folder: &str,
        profiles: &[AgentProfile],
        roles: [Option<usize>; 2],
    ) -> Option<String> {
        let name = computer.map_or("The computer", |one| one.name.as_str());
        if review.device.is_none() && !self.client.supports_plans() {
            return Some("Update Togle on this computer to run plans.".into());
        }
        if review.goal.trim().is_empty() || review.device.is_none() && folder.trim().is_empty() {
            return Some(plans::NO_GOAL.into());
        }
        if review.words.iter().any(|words| words.trim().is_empty()) {
            return Some(plans::NO_INSTRUCTIONS.into());
        }
        if review.device.is_some() {
            if !computer.is_some_and(|one| one.online) {
                return Some(format!(
                    "{name} is offline. Reconnect to start a plan there."
                ));
            }
            match &review.setup {
                Setup::Unknown | Setup::Asked { .. } => {
                    return Some(format!("Checking {name}…"));
                }
                Setup::Failed(error) => return Some(error.clone()),
                Setup::Known(setup) if !setup.plans => {
                    return Some(format!(
                        "{name} does not let this computer run plans there."
                    ));
                }
                Setup::Known(_) => {}
            }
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
            [Some(writer), Some(reviewer)] if writer != reviewer => review.refused.clone(),
            _ => Some(plans::NO_AGENTS.into()),
        }
    }

    pub(super) fn show_goal_review(&mut self, ctx: &Context) {
        let mut starts = None;
        lend::open(
            self,
            |window| &mut window.goals.review,
            |window, review| {
                let (stays, plan) = window.draw_goal_review(ctx, review);
                starts = plan;
                stays
            },
        );
        if let Some(plan) = starts {
            self.start_goal(ctx, plan);
        }
    }

    /// Returns whether the dialog stays, and the plan that someone starts.
    fn draw_goal_review(&mut self, ctx: &Context, review: &mut Review) -> (bool, Option<Draft>) {
        self.read_setup(ctx, review);
        let computers = self.computers();
        let options: Vec<Option<String>> = computers
            .iter()
            .map(|computer| computer.device.clone())
            .collect();
        let chosen = options
            .iter()
            .position(|device| *device == review.device)
            .unwrap_or(0);
        let computer = computers.get(chosen);
        let profiles = self.profiles_of(review);
        let roles = match &review.roles {
            Some(agents) => places_of(&profiles, agents),
            None => suggested_agents(&profiles, &review.goal),
        };
        let mut folder = review.folder.clone().unwrap_or_else(|| {
            if review.device.is_none() {
                self.latest_folder()
            } else {
                String::new()
            }
        });
        let shown_folder = match (&review.setup, folder.trim().is_empty()) {
            (Setup::Known(setup), true) if review.device.is_some() => setup.folder.clone(),
            _ => folder.clone(),
        };
        let suggested_words = Role::BOTH.map(|role| role.suggested(&review.goal));
        for (at, words) in review.words.iter_mut().enumerate() {
            *words = review.instructions[at]
                .clone()
                .unwrap_or_else(|| suggested_words[at].clone());
        }
        let only_reads = self.only_reads(review.device.as_deref());
        let problem = self.problem_of(review, computer, only_reads, &folder, &profiles, roles);
        let starting = self.goals.starts(review);
        let goal_before = review.goal.clone();
        let folder_before = folder.clone();
        let named = review.roles.is_some()
            || ["claude", "codex", "hermes"]
                .iter()
                .any(|name| review.goal.to_lowercase().contains(name));
        let edited = review.instructions.iter().any(Option::is_some);
        let [writer_words, reviewer_words] = &mut review.words;
        let page = Planner {
            goal: &mut review.goal,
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
            more: review.more,
            instructions: review.instructions_open,
            problem: problem.clone(),
            starting,
        };
        let seen = goals::planner(ctx, view::narrow(ctx), page);

        if review.goal != goal_before {
            review.goal = review.goal.chars().take(TITLE).collect();
            review.refused = None;
        }
        if folder != folder_before {
            review.folder = Some(folder.clone());
            review.refused = None;
        }
        for (at, words) in review.words.iter().enumerate() {
            let shown = review.instructions[at]
                .clone()
                .unwrap_or_else(|| suggested_words[at].clone());
            if *words != shown {
                review.instructions[at] = Some(words.chars().take(INSTRUCTION).collect());
            }
        }
        for action in seen.actions {
            match action {
                PlannerAction::Close => return (false, None),
                PlannerAction::More => review.more = !review.more,
                PlannerAction::Instructions => {
                    review.instructions_open = !review.instructions_open;
                }
                PlannerAction::Computer(at) => {
                    if let Some(device) = options.get(at)
                        && *device != review.device
                    {
                        review.device = device.clone();
                        review.folder = None;
                        review.roles = None;
                        review.setup = Setup::Unknown;
                        review.refused = None;
                    }
                }
                PlannerAction::Implement(at) => {
                    review.roles = Some(agents_at(&profiles, roles_after(roles, 0, at)));
                    review.refused = None;
                }
                PlannerAction::Review(at) => {
                    review.roles = Some(agents_at(&profiles, roles_after(roles, 1, at)));
                    review.refused = None;
                }
                PlannerAction::Restore => review.instructions = [None, None],
                PlannerAction::Start if problem.is_none() && !starting => {
                    let worker = |at: usize, profile: Option<usize>| {
                        let profile = profile.and_then(|at| profiles.get(at))?;
                        Some(Worker {
                            provider: profile.provider,
                            profile: profile.id.clone(),
                            instruction: review.words[at].clone(),
                        })
                    };
                    let (Some(implement), Some(second)) =
                        (worker(0, roles[0]), worker(1, roles[1]))
                    else {
                        continue;
                    };
                    let draft = Draft {
                        id: fresh_id(),
                        title: review.goal.clone(),
                        folder: folder.clone(),
                        implement,
                        review: second,
                    };
                    match draft.checked() {
                        Err(why) => review.refused = Some(why.into()),
                        Ok(plan) => {
                            let plan = review.with_id(&self.goals.starts, plan);
                            return (true, Some(plan));
                        }
                    }
                }
                PlannerAction::Start => {}
            }
            ctx.request_repaint();
        }
        (true, None)
    }

    fn start_goal(&mut self, ctx: &Context, plan: Draft) {
        let device = self
            .goals
            .review
            .as_ref()
            .and_then(|one| one.device.clone());
        let command = Command::Start {
            plan: Box::new(plan),
        };
        self.control_goal(ctx, device, command);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;
    use togle_session::Provider;

    const GOAL: &str = "Fix the form";

    fn profiles() -> Vec<AgentProfile> {
        let profile = |provider, id: &str| AgentProfile {
            provider,
            id: id.into(),
            name: id.into(),
        };
        vec![
            profile(Provider::Codex, "work"),
            profile(Provider::Claude, "home"),
        ]
    }

    /// The plan of a review, as a press on Start makes it.
    fn plan(review: &mut Review, starts: &Starts) -> Draft {
        let profiles = profiles();
        let places = match &review.roles {
            Some(agents) => places_of(&profiles, agents),
            None => [Some(1), Some(0)],
        };
        let worker = |step: usize| {
            let profile = &profiles[places[step].unwrap()];
            let own = review.instructions[step].clone();
            Worker {
                provider: profile.provider,
                profile: profile.id.clone(),
                instruction: own.unwrap_or_else(|| Role::BOTH[step].suggested(&review.goal)),
            }
        };
        let draft = Draft {
            id: fresh_id(),
            title: review.goal.clone(),
            folder: review.folder.clone().unwrap_or_else(|| "/shop".into()),
            implement: worker(0),
            review: worker(1),
        };
        review.with_id(starts, draft.checked().unwrap())
    }

    /// Someone closes the dialog before the computer answers and sends the same
    /// words again. No answer comes, and the words go out once more.
    #[test]
    fn a_goal_that_someone_writes_again_starts_once() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut goals = GoalsState::default();
        let mut first = goals.review_of(GOAL, true, |_| false);
        first.folder = Some("/other".into());
        first.instructions[1] = Some("Only the labels.".into());
        let sent = plan(&mut first, &goals.starts);
        let start = Command::Start {
            plan: Box::new(sent.clone()),
        };
        assert_eq!(goals.send(&mut client, None, start), Ok(()));
        drop(first);

        let mut second = goals.review_of(GOAL, true, |_| false);
        assert!(goals.starts(&second), "it rests until the answer is there");
        // So does one where someone writes the goal in the dialog itself.
        let mut empty = goals.review_of("", false, |_| false);
        assert!(!goals.starts(&empty));
        empty.goal = GOAL.into();
        assert!(goals.starts(&empty));

        host.hold(false);
        let ended = Held::until(|| goals.ended(&ctx, &mut client).pop());
        assert!(ended.1.is_err() && !goals.starts(&second));
        // The computer knows a plan that it has already by its id.
        assert_eq!(plan(&mut second, &goals.starts), sent);
        let mut third = goals.review_of(GOAL, true, |_| false);
        assert_eq!(plan(&mut third, &goals.starts), sent);
        assert_eq!(host.asked(), ["Plans"]);

        // Once a computer reports the plan, the same goal can start again.
        let mut fourth = goals.review_of(GOAL, true, |id| id == sent.id);
        assert_ne!(plan(&mut fourth, &goals.starts).id, sent.id);
    }

    #[test]
    fn a_goal_that_a_computer_took_or_refused_is_no_longer_out() {
        for refused in [true, false] {
            let host = Held::start(move |_| {
                Some(match refused {
                    true => Reply::Error("That folder is not there.".into()),
                    false => Reply::Plans(plans::Plans::default()),
                })
            });
            let (mut client, _window) = host.client();
            let mut goals = GoalsState::default();
            let mut review = goals.review_of(GOAL, false, |_| false);
            let sent = plan(&mut review, &goals.starts);
            let start = Command::Start {
                plan: Box::new(sent),
            };
            assert_eq!(goals.send(&mut client, None, start), Ok(()));
            assert!(goals.starts.find(GOAL).is_some());
            host.hold(false);
            let _ended = Held::until(|| goals.ended(&Context::default(), &mut client).pop());
            assert!(goals.starts.find(GOAL).is_none());
        }
    }
}
