//! Goals that two agents work on: the plans of every computer, the dialog that
//! reviews a new one and the one that shows how far it is. The computer that
//! runs the agents keeps the plan, so this only asks and says.
mod earlier;
mod planner;

use super::{
    Launcher, Page,
    computers::Computer,
    refresh::{self, Errand, Pending, Query},
};
use crate::tasks::TaskTarget;
use eframe::egui::Context;
pub(super) use planner::Review;
use std::{
    io,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::goals::{self, Card, GoalAct, ProgressAction, choose::Starts, of},
    view,
};
use togle_session::{
    Action, Reply,
    plans::{Answer, Command, Draft, Phase, Plan, Plans, Role, Wanted, wanted},
};

/// How often the plans of this computer are read while one of them runs, and
/// otherwise.
const BUSY: Duration = Duration::from_secs(2);
const QUIET: Duration = Duration::from_secs(8);
const POLL: Duration = Duration::from_millis(200);
/// A computer that takes longer did not confirm the change.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long a short note stays.
const NOTE: Duration = view::note_stays(false);

/// Which plan of which computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanKey {
    /// None is this computer.
    pub device: Option<String>,
    pub id: String,
}

impl PlanKey {
    fn text(&self) -> String {
        match &self.device {
            Some(device) => format!("{device}/{}", self.id),
            None => self.id.clone(),
        }
    }

    fn read(text: &str) -> Self {
        match text.split_once('/') {
            Some((device, id)) => Self {
                device: Some(device.into()),
                id: id.into(),
            },
            None => Self {
                device: None,
                id: text.into(),
            },
        }
    }
}

/// A plan and what is known about its computer.
#[derive(Clone)]
pub(super) struct Found {
    pub key: PlanKey,
    pub plan: Plan,
    pub computer: String,
    pub symbol: togle_native_terminal::ui::Symbol,
    pub online: bool,
    pub read_only: bool,
    /// What still happens to it after a press.
    pub waits: Option<&'static str>,
}

/// Nothing changes a plan whose last change is on its way.
fn rest(buttons: &mut [goals::Button]) {
    for button in buttons {
        let looks = matches!(
            button.act,
            GoalAct::Open | GoalAct::Reconnect | GoalAct::Close
        );
        button.enabled = button.enabled && looks;
    }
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

    /// What the card and its buttons know the plan by.
    pub fn card_key(&self) -> String {
        self.key.text()
    }

    pub fn card(&self) -> Option<Card> {
        let mut card = of::card(self.key.text(), &self.plan, self.at())?;
        if let Some(words) = self.waits {
            words.clone_into(&mut card.body);
            rest(&mut card.buttons);
        }
        Some(card)
    }

    fn progress(&self) -> goals::Progress {
        let mut progress = of::progress(&self.plan, self.at());
        if let Some(words) = self.waits {
            words.clone_into(&mut progress.summary);
            rest(&mut progress.buttons);
        }
        progress
    }

    /// It runs or waits to be looked at, so its tasks don't ask for
    /// themselves.
    pub fn holds_tasks(&self) -> bool {
        self.plan.running() || self.plan.phase == Phase::Ready
    }

    pub fn task(&self, role: Role) -> Option<TaskTarget> {
        let id = self.plan.step(role).task?;
        Some(match &self.key.device {
            Some(device) => TaskTarget::Shared(device.clone(), id),
            None => TaskTarget::Local(id),
        })
    }

    pub fn has_task(&self, target: &TaskTarget) -> bool {
        Role::BOTH
            .into_iter()
            .any(|role| self.task(role).as_ref() == Some(target))
    }
}

/// A change that its computer has not confirmed yet. Every plan has one at a
/// time.
struct Sent {
    /// None is this computer.
    device: Option<String>,
    way: Way,
    at: Instant,
    command: Command,
}

enum Way {
    Here(Errand),
    /// The ticket of a request to a paired computer.
    There(u64),
}

/// The plan that a command is about.
fn plan_of(command: &Command) -> &str {
    match command {
        Command::Start { plan } => &plan.id,
        Command::Pause { id }
        | Command::Resume { id }
        | Command::Stop { id }
        | Command::Finish { id } => id,
        Command::List | Command::Earlier { .. } => "",
    }
}

fn says(command: &Command) -> Option<&'static str> {
    Some(match command {
        Command::Pause { .. } => "Pausing the plan…",
        Command::Resume { .. } => "Resuming the plan…",
        Command::Stop { .. } => "Stopping the plan…",
        Command::Finish { .. } => "Completing the goal…",
        Command::Start { .. } | Command::List | Command::Earlier { .. } => return None,
    })
}

#[derive(Default)]
pub(super) struct GoalsState {
    /// What this computer answered last.
    local: Plans,
    earlier: earlier::Earlier,
    read_at: Option<Instant>,
    reads: Pending,
    /// The dialog that reviews a new goal.
    pub(super) review: Option<Review>,
    /// The plan whose progress shows.
    shown: Option<PlanKey>,
    sent: Vec<Sent>,
    /// The plans whose start no computer confirmed or refused yet.
    starts: Starts,
    note: Option<(String, Instant)>,
}

/// The goals of a computer: its list, and the earlier ones that someone asked
/// for.
fn with_earlier<'a>(listed: &'a [Plan], earlier: &'a [Plan]) -> impl Iterator<Item = &'a Plan> {
    let earlier = earlier.iter();
    let earlier = earlier.filter(move |old| !listed.iter().any(|plan| plan.id == old.id));
    listed.iter().chain(earlier)
}

impl GoalsState {
    pub fn note(&mut self, words: impl Into<String>) {
        self.note = Some((words.into(), Instant::now() + NOTE));
    }

    fn changes(&self, device: Option<&str>, id: &str) -> Option<&Sent> {
        let mut sent = self.sent.iter();
        sent.find(|sent| sent.device.as_deref() == device && plan_of(&sent.command) == id)
    }

    /// Sends a change once, or says why it did not go out.
    fn send(
        &mut self,
        client: &mut Client,
        device: Option<String>,
        command: Command,
    ) -> Result<(), &'static str> {
        if self.changes(device.as_deref(), plan_of(&command)).is_some() {
            return Err("Wait for the last change to arrive.");
        }
        let asked = command.clone();
        let way = match device.clone() {
            None => Way::Here(Errand::start(client, Action::Plans { command: asked })),
            Some(device) => {
                let action = Action::StartPairedPlans {
                    device,
                    command: asked,
                };
                let Ok(Reply::DeviceReadTicket(ticket)) = refresh::change(client, action) else {
                    return Err("The change was not sent. Check the connection and try again.");
                };
                Way::There(ticket)
            }
        };
        if let Command::Start { plan } = &command {
            self.starts.sent(device.as_deref(), plan);
        }
        self.sent.push(Sent {
            device,
            way,
            at: Instant::now(),
            command,
        });
        Ok(())
    }

    /// The changes that have an answer now.
    fn ended(&mut self, ctx: &Context, client: &mut Client) -> Vec<(Sent, io::Result<Reply>)> {
        let mut ended = Vec::new();
        for sent in std::mem::take(&mut self.sent) {
            let reply = match &sent.way {
                Way::Here(errand) => errand.take(client),
                Way::There(ticket) => {
                    ctx.request_repaint_after(POLL);
                    let read = Action::DeviceRead { ticket: *ticket };
                    let reply = refresh::call(client, read);
                    let waits = matches!(reply, Ok(Reply::DeviceReadPending));
                    let waits = waits && sent.at.elapsed() < PATIENCE;
                    (!waits).then_some(reply)
                }
            };
            let Some(reply) = reply else {
                self.sent.push(sent);
                continue;
            };
            // An error about a paired computer can come after it took the plan.
            let certain = match &sent.way {
                Way::Here(_) => matches!(reply, Ok(Reply::Plans(_) | Reply::Error(_))),
                Way::There(_) => matches!(reply, Ok(Reply::PairedPlans(_))),
            };
            if certain {
                self.starts.over(plan_of(&sent.command));
            }
            ended.push((sent, reply));
        }
        ended
    }

    /// Takes a plan from the answer to its change. Another change can have an
    /// answer already, so the other plans come with the next read.
    fn take(&mut self, plans: Plans, id: &str) {
        self.read_at = None;
        let mut plans = plans.plans.into_iter();
        let Some(plan) = plans.find(|plan| plan.id == id) else {
            return;
        };
        let mut known = self.local.plans.iter_mut();
        match known.find(|known| known.id == id) {
            Some(known) => *known = plan,
            None => self.local.plans.insert(0, plan),
        }
    }
}

impl Launcher {
    /// Every plan that a computer told about, the newest first.
    pub(super) fn plans(&mut self, computers: &[Computer]) -> Vec<Found> {
        let mut all = Vec::new();
        let found = |key, plan: &Plan, computer: &Computer, online, read_only| Found {
            key,
            plan: plan.clone(),
            computer: computer.name.clone(),
            symbol: computer.symbol(),
            online,
            read_only,
            waits: None,
        };
        if let Some(here) = computers.first() {
            let listed = &self.goals.local.plans;
            for plan in with_earlier(listed, self.goals.earlier.plans(None)) {
                let key = PlanKey {
                    device: None,
                    id: plan.id.clone(),
                };
                all.push(found(key, plan, here, true, self.goals.local.read_only));
            }
        }
        for (device, fresh, plans) in self.tasks.paired_tasks().plans() {
            let paired = computers
                .iter()
                .find(|computer| computer.device.as_deref() == Some(device));
            let Some(computer) = paired else { continue };
            for plan in with_earlier(&plans.plans, self.goals.earlier.plans(Some(device))) {
                let key = PlanKey {
                    device: Some(device.to_owned()),
                    id: plan.id.clone(),
                };
                let online = fresh && computer.online;
                all.push(found(key, plan, computer, online, plans.read_only));
            }
        }
        for one in &mut all {
            let sent = self.goals.changes(one.key.device.as_deref(), &one.key.id);
            one.waits = sent.and_then(|sent| says(&sent.command));
        }
        all.sort_by_key(|one| std::cmp::Reverse(one.plan.started));
        all
    }

    /// Reads the plans of this computer and follows the changes that are on
    /// their way.
    pub(super) fn follow_goals(&mut self, ctx: &Context) {
        self.settle_goals(ctx);
        if !self.client.supports_plans() {
            return;
        }
        self.read_earlier_goals(ctx);
        let running = self.goals.local.plans.iter().any(Plan::running);
        let every = if running { BUSY } else { QUIET };
        let (client, last) = (&mut self.client, &mut self.goals.read_at);
        let read = self
            .goals
            .reads
            .renew(ctx, client, last, every, Query::Goals);
        if let Some(Ok(Reply::Plans(plans))) = read
            && plans.valid()
        {
            if plans != self.goals.local {
                ctx.request_repaint();
            }
            self.goals.local = plans;
        }
        self.follow_earlier_goals();
        if running {
            ctx.request_repaint_after(BUSY);
        }
    }

    /// Asks the computer of a plan to change it. The page goes on, and only
    /// this plan rests until the answer is there.
    pub(super) fn control_goal(&mut self, ctx: &Context, device: Option<String>, command: Command) {
        ctx.request_repaint();
        let (to, asked) = (device.clone(), command.clone());
        match self.goals.send(&mut self.client, device, command) {
            Ok(()) => self.settle_goals(ctx),
            Err(words) => self.goal_refused(to.as_deref(), &asked, words.into()),
        }
    }

    fn settle_goals(&mut self, ctx: &Context) {
        for (sent, reply) in self.goals.ended(ctx, &mut self.client) {
            self.goal_answered(ctx, &sent, reply);
        }
    }

    fn goal_answered(&mut self, ctx: &Context, sent: &Sent, reply: io::Result<Reply>) {
        ctx.request_repaint();
        let id = plan_of(&sent.command);
        let device = sent.device.as_deref();
        let refused = match (device, reply) {
            (None, Ok(Reply::Plans(plans))) if plans.valid() => {
                let done = |plan: &Plan| plan.id == id && plan.phase == Phase::Done;
                let done = plans.plans.iter().any(done);
                self.goals.take(plans, id);
                self.list_again();
                return self.goal_changed(ctx, device, &sent.command, done);
            }
            (Some(device), Ok(Reply::PairedPlans(Answer::Plans(plans)))) if plans.valid() => {
                self.tasks.paired_tasks().planned(device, plans);
                return self.goal_changed(ctx, Some(device), &sent.command, true);
            }
            (_, Ok(Reply::PairedPlans(Answer::Refused { text }) | Reply::Error(text))) => text,
            (Some(device), Ok(Reply::PairedPlans(Answer::Denied))) => {
                let name = self.computer_name(device);
                format!("{name} does not let this computer run plans there.")
            }
            (Some(device), _) => {
                let name = self.computer_name(device);
                format!("{name} did not confirm the change. Check the plan there.")
            }
            (None, _) if matches!(sent.command, Command::Start { .. }) => {
                "The plan was not confirmed. Check Today before trying again.".into()
            }
            (None, _) => "The change was not confirmed. Check the plan before trying again.".into(),
        };
        self.goal_refused(device, &sent.command, refused);
    }

    /// `done` says that a goal which someone completed is over.
    fn goal_changed(&mut self, ctx: &Context, device: Option<&str>, command: &Command, done: bool) {
        match command {
            Command::Start { plan } => self.goal_started(ctx, device, plan),
            Command::Finish { .. } if done => self.goals.note("Goal completed"),
            _ => {}
        }
    }

    pub(super) fn computer_name(&self, device: &str) -> String {
        let computers = self.computers();
        let found = computers
            .iter()
            .find(|computer| computer.device.as_deref() == Some(device));
        found.map_or_else(|| "The computer".to_owned(), |one| one.name.clone())
    }

    /// Why a change did not happen, beside the dialog that asked for it.
    fn goal_refused(&mut self, device: Option<&str>, command: &Command, words: String) {
        if let Command::Start { plan } = command
            && let Some(review) = &mut self.goals.review
            && review.is_for(device, plan)
        {
            review.refused(plan, words);
        } else {
            self.goals.note(words);
        }
    }

    /// Shows both steps of a plan. Another page can name it by the key of its
    /// card.
    pub(super) fn open_goal(&mut self, ctx: &Context, key: &str) {
        self.goals.shown = Some(PlanKey::read(key));
        ctx.request_repaint();
    }

    pub(super) fn goal_act(&mut self, ctx: &Context, key: &str, act: GoalAct) {
        let key = PlanKey::read(key);
        let id = key.id.clone();
        match act {
            GoalAct::Open => self.goals.shown = Some(key),
            GoalAct::Pause => self.control_goal(ctx, key.device, Command::Pause { id }),
            GoalAct::Resume => self.control_goal(ctx, key.device, Command::Resume { id }),
            GoalAct::Stop => {
                self.control_goal(ctx, key.device, Command::Stop { id });
                self.goals.shown = None;
            }
            GoalAct::Finish => {
                self.control_goal(ctx, key.device, Command::Finish { id });
                self.goals.shown = None;
            }
            GoalAct::Reconnect => {
                self.goals.shown = None;
                self.device_in_front = key.device;
                self.turn_to(ctx, Page::Devices);
            }
            GoalAct::Close => self.goals.shown = None,
        }
        ctx.request_repaint();
    }

    /// The dialogs of goals, and the note about the last change.
    pub(super) fn show_goals(&mut self, ctx: &Context) {
        self.show_goal_review(ctx);
        self.show_progress(ctx);
        self.show_goal_note(ctx);
    }

    fn show_progress(&mut self, ctx: &Context) {
        let Some(key) = self.goals.shown.clone() else {
            return;
        };
        let computers = self.computers();
        let found = self
            .plans(&computers)
            .into_iter()
            .find(|one| one.key == key);
        let narrow = view::narrow(ctx);
        let Some(found) = found else {
            let words = "Check your project access and open the plan again.";
            let seen = goals::unavailable(ctx, narrow, "Plan unavailable", words);
            if !seen.actions.is_empty() {
                self.goals.shown = None;
                ctx.request_repaint();
            }
            return;
        };
        let progress = found.progress();
        let seen = goals::progress(ctx, narrow, &progress);
        for action in seen.actions {
            match action {
                ProgressAction::Close => self.goals.shown = None,
                ProgressAction::Step(role) => {
                    if let Some(target) = found.task(role) {
                        self.goals.shown = None;
                        self.tasks.open_target(target);
                        self.turn_to(ctx, Page::Tasks);
                    }
                }
                ProgressAction::Goal(act) => {
                    let key = key.text();
                    self.goal_act(ctx, &key, act);
                }
            }
            ctx.request_repaint();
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
        if view::toast(ctx, view::narrow(ctx), words, None, ())
            .actions
            .pop()
            .is_some()
        {
            self.goals.note = None;
        }
    }

    /// A plan started. The page shows its card, unless someone closed the
    /// dialog and went on in the meantime.
    fn goal_started(&mut self, ctx: &Context, device: Option<&str>, plan: &Draft) {
        self.goals.note("Plan started");
        let review = &mut self.goals.review;
        let review = review.take_if(|review| review.is_for(device, plan));
        // The box still has the words when someone closed the dialog.
        let names = matches!(wanted(&self.today.draft), Wanted::Plan(goal) if goal == plan.title);
        if names || review.as_ref().is_some_and(|review| review.from_draft) {
            self.today.draft.clear();
        }
        if review.is_some() {
            self.geni.open = false;
            self.turn_to(ctx, Page::Today);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;
    use serde_json::json;

    fn plan(id: &str, phase: &str) -> Plan {
        let step = json!({"provider": "codex", "profile": "work", "instruction": "Do it"});
        serde_json::from_value(json!({
            "id": id, "title": "Fix the form", "folder": "/shop", "project": "shop",
            "implement": step, "review": step, "phase": phase, "started": 1, "changed": 1
        }))
        .unwrap()
    }

    fn pause(id: &str) -> Command {
        Command::Pause { id: id.into() }
    }

    /// Only the plan that changes rests, and the answer about one plan says
    /// nothing about another.
    #[test]
    fn every_plan_has_one_change_on_its_way() {
        let host = Held::start(|action| {
            let Action::Plans { command } = action else {
                panic!("nobody asked for this")
            };
            let mut plans = vec![plan("one", "implement"), plan("two", "implement")];
            match command {
                Command::Pause { id } if id == "one" => plans[0].paused = true,
                Command::Stop { id } if id == "two" => plans[1] = plan("two", "stopped"),
                _ => return None,
            }
            Some(Reply::Plans(Plans {
                plans,
                ..Plans::default()
            }))
        });
        let (mut client, _window) = host.client();
        let ctx = Context::default();
        let mut goals = GoalsState::default();
        goals.local.plans = vec![plan("one", "implement"), plan("two", "implement")];
        assert_eq!(goals.send(&mut client, None, pause("one")), Ok(()));
        assert!(goals.ended(&ctx, &mut client).is_empty());
        assert!(goals.send(&mut client, None, pause("one")).is_err());
        assert_eq!(
            goals.changes(None, "one").map(|sent| &sent.command),
            Some(&pause("one"))
        );
        assert!(goals.changes(None, "two").is_none());
        assert!(goals.changes(Some("studio"), "one").is_none());
        let stop = Command::Stop { id: "two".into() };
        assert_eq!(goals.send(&mut client, None, stop), Ok(()));
        host.hold(false);
        let mut left = 2;
        Held::until(|| {
            for (sent, reply) in goals.ended(&ctx, &mut client) {
                let Ok(Reply::Plans(plans)) = reply else {
                    panic!("the host answers")
                };
                goals.take(plans, plan_of(&sent.command));
                left -= 1;
            }
            (left == 0).then_some(())
        });
        let [one, two] = &goals.local.plans[..] else {
            panic!("no plan comes twice")
        };
        assert_eq!((one.paused, one.phase), (true, Phase::Implement));
        assert_eq!((two.paused, two.phase), (false, Phase::Stopped));

        // Nobody knows whether this one counts, and it goes out once.
        assert_eq!(goals.send(&mut client, None, pause("two")), Ok(()));
        let ended = Held::until(|| goals.ended(&ctx, &mut client).pop());
        assert!(ended.1.is_err() && goals.sent.is_empty());
        assert_eq!(host.asked().len(), 3);
    }

    #[test]
    fn a_plan_with_a_change_on_its_way_says_so_and_rests() {
        let mut found = Found {
            key: PlanKey {
                device: None,
                id: "one".into(),
            },
            plan: plan("one", "implement"),
            computer: "Studio".into(),
            symbol: togle_native_terminal::ui::Symbol::Monitor,
            online: true,
            read_only: false,
            waits: None,
        };
        let changes = |progress: &goals::Progress| {
            let mut buttons = progress.buttons.iter();
            buttons.any(|button| button.enabled && matches!(button.act, GoalAct::Pause))
        };
        assert!(changes(&found.progress()));
        found.waits = says(&pause("one"));
        let progress = found.progress();
        assert_eq!(progress.summary, "Pausing the plan…");
        assert!(!changes(&progress));
    }
}
