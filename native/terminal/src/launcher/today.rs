//! The Today page: what needs an answer, what is on the calendar and what
//! runs where, from everything that this window knows.
mod listen;
mod notices;

use super::{
    Launcher, Page,
    computers::{Computer, Place},
    goals::{Found, PlanKey},
};
use crate::{
    meetings::{Upcoming, UpcomingKey},
    services::{AccountProblem, Letter, LetterKey},
    tasks::{Finished, Pending, TaskTarget},
};
use eframe::egui;
use listen::Listener;
use std::hash::{DefaultHasher, Hash, Hasher};
use togle_native_terminal::{
    pages::{
        goals::GoalAct,
        today::{
            Composer, Does, TodayAction,
            attention::{self, Ears},
            composer_field,
            day::{Coming, Day, Opened, midnight, prepare},
            notices::Marks,
            today,
        },
    },
    view,
};
use togle_session::{
    Service, Session,
    plans::{Phase, Wanted, wanted},
};

type Press = attention::Press<TaskTarget, LetterKey>;
type Entry = attention::Entry<TaskTarget, LetterKey>;

#[derive(Default)]
pub(super) struct TodayPage {
    open: Opened,
    listener: Listener,
    /// What someone writes in the box at the top.
    pub(super) draft: String,
    /// The list of what runs is open.
    runs: bool,
    /// The dialog of Decisions or Activity is open. It shows Activity.
    pub(super) overview: Option<bool>,
    /// Activity lists all that the host did and not only the latest.
    all_activity: bool,
    /// The decisions that were on the screen.
    marks: Marks,
}

/// A line of "Done today".
enum Done {
    Goal(PlanKey),
    Task(Finished),
}

/// What someone pressed, with everything that it is about.
enum Goes {
    Finished(Done),
    Event(UpcomingKey),
    Prepare(String),
    Press(Press),
    Page(TodayAction),
}

impl Launcher {
    fn entries(&self, computers: &[Computer], plans: &[Found]) -> Vec<Entry> {
        let own = computers.first().map(|computer| computer.name.as_str());
        // A goal that runs or waits to be looked at shows as its card.
        let carded = |task: &Pending| {
            plans
                .iter()
                .any(|plan| plan.holds_tasks() && plan.has_task(&task.target))
        };
        let tasks = self.tasks.pending(&self.sessions).into_iter();
        let tasks: Vec<_> = tasks
            .map(|task| {
                let carded = carded(&task);
                attention::Pending {
                    carded,
                    ..pending(task, own)
                }
            })
            .collect();
        let problems = self.inbox.account_problems().into_iter();
        let waiting = attention::Waiting {
            computers,
            tasks,
            problems: problems.map(problem).collect(),
            letters: self.inbox.your_turn().into_iter().map(letter).collect(),
        };
        attention::entries(waiting, &self.today.listener)
    }

    /// Reads what the agent of the open request says. Decisions compares the
    /// questions of all who wait, so while it is open each is read once.
    fn hear(&mut self, ctx: &egui::Context, entries: &[Entry], open: Option<&Place>) {
        let reads = |place: &Place| match place {
            Place::Local(id) => {
                let row = self.sessions.iter().find(|row| row.id == *id);
                row.is_some_and(Session::has_chat)
            }
            Place::Paired { .. } => true,
        };
        let unread = self.today.overview.and_then(|_| {
            let waiting = entries.iter().filter(|entry| entry.waits);
            let mut places = waiting.filter_map(|entry| entry.place.as_ref());
            places.find(|place| self.today.listener.heard(place).is_none() && reads(place))
        });
        self.today.listener.listen(
            ctx,
            &mut self.client,
            &self.desk.endpoint,
            &self.sessions,
            unread.or(open),
        );
    }

    /// How many things wait for the person.
    pub(super) fn count_waiting(&mut self) -> usize {
        let computers = self.computers();
        let plans = self.plans(&computers);
        let entries = self.entries(&computers, &plans);
        self.count_decisions(&computers, &entries);
        entries.len()
    }

    pub(super) fn show_today(&mut self, ctx: &egui::Context) {
        let events = self
            .preparation
            .upcoming(ctx, &mut self.client, &mut self.meetings);
        let clock = self.meetings.calendars().clock;

        let computers = self.computers();
        let plans = self.plans(&computers);
        let entries = self.entries(&computers, &plans);
        self.around.today_lists(ctx, entries.len());
        let open = self.today.open.among(&entries);
        let places: Vec<_> = entries
            .iter()
            .filter_map(|row| row.place.as_ref())
            .collect();
        self.today.listener.keep(&places);
        let shown = entries
            .iter()
            .find(|entry| Some(&entry.request.key) == open.as_ref())
            .and_then(|entry| entry.place.as_ref());
        self.hear(ctx, &entries, shown);
        self.today.listener.settle(ctx, &mut self.client);

        let since = midnight(&clock);
        // Goals that a person marked done today come first.
        let done_goals = plans.iter().filter(|one| {
            one.plan.phase == Phase::Done
                && u64::try_from(one.plan.changed).unwrap_or_default() * 1000 >= since
        });
        let mut finished: Vec<Done> = Vec::new();
        let mut titles: Vec<String> = Vec::new();
        for one in done_goals {
            titles.push(one.plan.title.clone());
            finished.push(Done::Goal(one.key.clone()));
        }
        for task in self.tasks.finished(since) {
            if plans.iter().any(|plan| plan.has_task(&task.target)) {
                continue;
            }
            titles.push(task.title.clone());
            finished.push(Done::Task(task));
        }
        let coming: Vec<_> = events.iter().map(coming).collect();
        let p = togle_native_terminal::theme::palette(&ctx.style().visuals);
        let narrow = view::narrow(ctx);
        let person = self.around.person.row().name;
        let first = person.split_whitespace().next().unwrap_or_default();
        let first = if first == "Settings" { "" } else { first };
        let mut page = Day {
            clock,
            name: first,
            entries: &entries,
            open,
            finished: titles,
            events: &coming,
            computers: &computers,
            checking: None,
            narrow,
            phone: false,
        }
        .page(p);
        page.goals = plans.iter().filter_map(Found::card).collect();
        let (earlier, past) = self.goals.earlier_goals(&plans, &clock);
        page.earlier = earlier;
        page.runs = self.today.runs;
        page.short = !narrow && ctx.content_rect().height() <= 800.;
        // The open panel of Geni is the place to write, unless words wait
        // here.
        if !self.geni.open || !self.today.draft.trim().is_empty() {
            page.composer = Some(Composer {
                name: self.geni.name().to_owned(),
                plans: true,
                away: None,
                does: match wanted(&self.today.draft) {
                    Wanted::Plan(_) => Does::Plan,
                    Wanted::Task { .. } => Does::NewTask,
                    Wanted::Schedule => Does::Schedule,
                    Wanted::Work => Does::Work,
                    Wanted::Ask => Does::Ask,
                },
            });
        }
        let field = composer_field();
        let focused = ctx.memory(|memory| memory.has_focus(field));
        // Enter sends what is written, also before the field sees it.
        let entered = focused
            && !self.today.draft.trim().is_empty()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let draft = &mut self.today.draft;
        let mut seen = view::page(ctx, |ui| {
            let rect = ui.max_rect();
            view::show(ui, rect, today(p, &page, draft, focused, rect.width()))
        });
        if entered {
            seen.actions.push(TodayAction::Send);
        }
        for action in seen.actions {
            let goes = match action {
                TodayAction::Finished(index) if index < finished.len() => {
                    Goes::Finished(finished.swap_remove(index))
                }
                TodayAction::Earlier => {
                    self.goals.show_earlier();
                    ctx.request_repaint();
                    continue;
                }
                TodayAction::EarlierGoal(index) => match past.get(index) {
                    Some(key) => Goes::Finished(Done::Goal(key.clone())),
                    None => continue,
                },
                TodayAction::Goal(key, act) => {
                    self.goal_act(ctx, &key, act);
                    continue;
                }
                TodayAction::Event(key) => match find(&events, &key) {
                    Some(event) => Goes::Event(event.key.clone()),
                    None => continue,
                },
                TodayAction::Prepare => Goes::Prepare(prepare(&coming, &clock)),
                TodayAction::Request(key, index) => {
                    let row = entries.iter().find(|entry| entry.request.key == key);
                    match row.and_then(|entry| entry.presses.get(index)) {
                        Some(press) => Goes::Press(press.clone()),
                        None => continue,
                    }
                }
                TodayAction::Session(key) => {
                    let mut agents = computers.iter().flat_map(|computer| &computer.agents);
                    match agents.find(|agent| agent.place.name() == key) {
                        Some(agent) => Goes::Press(Press::Agent(agent.place.clone())),
                        None => continue,
                    }
                }
                action => Goes::Page(action),
            };
            self.follow_today(ctx, goes);
        }
    }

    fn follow_today(&mut self, ctx: &egui::Context, goes: Goes) {
        ctx.request_repaint();
        match goes {
            Goes::Finished(Done::Task(task)) => {
                self.tasks.open_target(task.target);
                self.page = Page::Tasks;
            }
            Goes::Finished(Done::Goal(key)) => {
                let key = match &key.device {
                    Some(device) => format!("{device}/{}", key.id),
                    None => key.id.clone(),
                };
                self.open_goal(ctx, &key);
            }
            Goes::Event(key) => {
                self.preparation.open_upcoming(ctx, &mut self.client, &key);
                self.page = Page::Meetings;
            }
            Goes::Prepare(words) => self.geni.ask(words),
            Goes::Press(press) => self.press_request(ctx, press),
            Goes::Page(action) => match action {
                TodayAction::Toggle(key) => self.today.open.toggle(key),
                TodayAction::Calendar => self.page = Page::Meetings,
                TodayAction::Devices => {
                    self.device_in_front = None;
                    self.page = Page::Devices;
                }
                TodayAction::Device(key) => {
                    self.device_in_front = Some(key);
                    self.page = Page::Devices;
                }
                TodayAction::NewTask => self.tasks.new_task(),
                TodayAction::Settings => self.page = Page::AiConnection,
                TodayAction::Sessions => self.browse_sessions(ctx),
                TodayAction::Geni | TodayAction::Ask => self.geni.open = true,
                TodayAction::Plan => self.plan_goal(ctx, ""),
                TodayAction::Send => self.send_draft(ctx),
                TodayAction::Clear => self.today.draft.clear(),
                TodayAction::Runs => self.today.runs = !self.today.runs,
                _ => {}
            },
        }
    }

    /// Sends the words of the box at the top where they belong.
    fn send_draft(&mut self, ctx: &egui::Context) {
        let words = self.today.draft.trim().to_owned();
        if words.is_empty() {
            return;
        }
        match wanted(&words) {
            Wanted::Plan(goal) => {
                // A goal that is already on its way opens instead.
                let computers = self.computers();
                let same = self
                    .plans(&computers)
                    .into_iter()
                    .find(|one| one.holds_tasks() && one.plan.title == goal);
                match same {
                    Some(one) => self.goal_act(ctx, &one.card_key(), GoalAct::Open),
                    None => self.plan_from_draft(ctx, &goal),
                }
            }
            Wanted::Task { title, account } => {
                self.tasks.add_named(title, account);
                self.today.draft.clear();
            }
            Wanted::Schedule | Wanted::Work | Wanted::Ask => {
                self.geni.ask(words);
                self.today.draft.clear();
            }
        }
    }

    fn press_request(&mut self, ctx: &egui::Context, press: Press) {
        match press {
            Press::Say(place, said) => {
                self.today.listener.answer(&mut self.client, &place, said);
                // The page shows what the agent does with it.
                self.list_again();
            }
            Press::Task(target) => {
                self.tasks.open_target(target);
                self.page = Page::Tasks;
            }
            Press::Agent(place) => self.enter_place(ctx, place),
            Press::Letter(key) => {
                self.inbox.open_letter(&key);
                self.page = Page::Inbox;
            }
            Press::Geni(words) => self.geni.ask(words),
            Press::Devices => {
                self.device_in_front = None;
                self.page = Page::Devices;
            }
            Press::Accounts(Service::Calendar) => self.page = Page::Meetings,
            Press::Accounts(_) => self.page = Page::Inbox,
        }
    }
}

fn pending(task: Pending, own: Option<&str>) -> attention::Pending<TaskTarget> {
    let session = task.session;
    let (name, place) = match &task.target {
        TaskTarget::Local(id) => (id.to_string(), session.map(Place::Local)),
        TaskTarget::Shared(device, id) => (
            format!("{device}-{id}"),
            session.map(|session| Place::paired(device, session)),
        ),
    };
    attention::Pending {
        name,
        place,
        target: task.target,
        title: task.title,
        computer: task.computer.or_else(|| own.map(str::to_owned)),
        offline: task.offline,
        account: task.account,
        carded: false,
        waits: task.waits,
    }
}

fn problem(problem: AccountProblem) -> attention::Problem {
    attention::Problem {
        name: problem.job.to_string(),
        account: problem.account,
        services: problem.services,
        agent: problem.agent,
        host: problem.host,
        offline: problem.offline,
        text: problem.text,
    }
}

fn letter(letter: Letter) -> attention::Letter<LetterKey> {
    let mut name = DefaultHasher::new();
    letter.key.hash(&mut name);
    attention::Letter {
        name: format!("{:x}", name.finish()),
        key: letter.key,
        title: letter.title,
        who: letter.who,
        place: letter.place,
        account: letter.account,
        service: letter.service,
        due: letter.due,
        text: letter.text,
    }
}

fn coming(event: &Upcoming) -> Coming {
    Coming {
        title: event.title.clone(),
        start: event.start,
        minutes: event.minutes,
        account: event.account.clone(),
    }
}

fn find<'a>(events: &'a [Upcoming], key: &str) -> Option<&'a Upcoming> {
    events.get(key.parse::<usize>().ok()?)
}
