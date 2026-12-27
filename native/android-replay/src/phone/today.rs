//! The Today page: what needs an answer, what is on the calendar and what
//! runs where, from everything that the computers told this phone.
mod listen;
mod notices;
mod waiting;

use super::{
    Operation, Phone, ProjectPage,
    goals::Found,
    navigation::Tab,
    task_list::{self, Review},
};
use eframe::egui::{self, Context, Ui};
use listen::{Listener, Listening};
use std::time::{Duration, Instant};
use togle_native_terminal::{
    pages::{
        computers::{Computer, Place},
        goals::GoalAct,
        today::{
            Composer, Does, TodayAction,
            attention::{self, Entry, Press, Waiting},
            composer_field,
            day::{Coming, Day, Opened, checking, clock_here, midnight, prepare},
            today,
        },
    },
    ui::{group::EventKey, roster::DeviceLink},
    view,
};
use togle_session::{
    Service,
    group_reports::Page,
    planner::agenda::Clock,
    plans::{Phase, Wanted, wanted},
};
use waiting::{LetterKey, Memory};

/// Another page counts the requests this often.
const COUNTS: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct TodayPage {
    open: Opened,
    /// What someone writes in the box at the top.
    draft: String,
    /// The list of what runs is open.
    runs: bool,
    listener: Listener,
    memory: Memory,
    notices: notices::Shown,
    /// How many requests there are, and when this phone counted them.
    count: usize,
    counted: Option<Instant>,
}

impl TodayPage {
    /// What the strip shows beside Today.
    pub(super) fn count(&self) -> usize {
        self.count
    }

    pub(super) fn listener(&mut self) -> &mut Listener {
        &mut self.listener
    }

    pub(super) fn draft(&self) -> &str {
        &self.draft
    }

    /// The words of the box are on their way as a goal.
    pub(super) fn clear_draft(&mut self) {
        self.draft.clear();
    }
}

/// What a line below "Done today" opens.
enum Done {
    Task(Review),
    /// A goal, by the key of its card.
    Goal(String),
}

/// What the page shows, and what each of its lines is about.
struct Board {
    clock: Clock,
    computers: Vec<Computer>,
    entries: Vec<Entry<Review, LetterKey>>,
    events: Vec<(EventKey, Coming)>,
    finished: Vec<(Done, String)>,
    goals: Vec<Found>,
    /// Who still has to say whether anything waits.
    checking: Option<String>,
}

impl Phone {
    fn board(&mut self) -> Board {
        let now = Instant::now();
        let clock = clock_here();
        let computers = self.computers(now);
        let goals = self.goals_found(&computers);
        let found = waiting::tasks(&self.task_feeds, self.personal_tasks.as_ref(), &self.agents);
        let since = midnight(&clock);
        let (mut tasks, done) = self.today.memory.follow(found, &clock, since);
        let of_goal = |task: &Review, holding: bool| match task {
            Review::Shared(device, id) => goals
                .iter()
                .any(|goal| (!holding || goal.holds_tasks()) && goal.has_task(device, *id)),
            Review::Personal(_) => false,
        };
        // A goal that runs or waits to be looked at shows as its card.
        for task in &mut tasks {
            task.carded = of_goal(&task.target, true);
        }
        // Goals that a person marked done today come first.
        let marked = goals.iter().filter(|goal| {
            goal.plan.phase == Phase::Done
                && u64::try_from(goal.plan.changed).unwrap_or_default() * 1000 >= since
        });
        let mut finished: Vec<_> = marked
            .map(|goal| (Done::Goal(goal.card_key()), goal.plan.title.clone()))
            .collect();
        let others = done.into_iter().filter(|(task, _)| !of_goal(task, false));
        finished.extend(others.map(|(task, title)| (Done::Task(task), title)));
        let entries = attention::entries(
            Waiting {
                computers: &computers,
                tasks,
                problems: waiting::problems(&self.devices, &self.services, &self.agents, now),
                letters: waiting::letters(self.services.feed(Page::Inbox), &clock),
            },
            &Listening::new(&self.today.listener, &self.agents, &self.outbox),
        );
        let places: Vec<_> = entries
            .iter()
            .filter_map(|row| row.place.as_ref())
            .collect();
        self.today.listener.keep(&places);
        self.today.count = entries.len();
        self.today.counted = Some(now);
        Board {
            events: waiting::coming(self.services.feed(Page::Meetings), &clock),
            checking: self.checking(now),
            clock,
            computers,
            entries,
            finished,
            goals,
        }
    }

    /// Keeps the number in the strip current on every other page.
    pub(super) fn count_requests(&mut self) {
        let counted = self.today.counted;
        if counted.is_none_or(|at| at.elapsed() >= COUNTS) {
            self.board();
        }
    }

    /// Nobody can say that nothing waits before every computer answered.
    fn checking(&self, now: Instant) -> Option<String> {
        let unread = |id: &str| match self.agents.link(id, now) {
            DeviceLink::Connecting => true,
            DeviceLink::Offline | DeviceLink::Update => false,
            DeviceLink::Online => self.agents.last_report(id).is_some_and(|report| {
                report.project_tasks && self.task_feeds.unread(id)
                    || report.project_inbox && self.services.feed(Page::Inbox).unread(id)
            }),
        };
        let ids = self.devices.iter().map(|(id, _)| id);
        let unread = ids.filter(|id| unread(id));
        checking(unread.map(|id| self.agents.host(id).name))
    }

    pub(super) fn show_today(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let board = self.board();
        let open = self.today.open.among(&board.entries);
        let shown = board.entries.iter();
        let mut shown = shown.filter(|entry| Some(&entry.request.key) == open.as_ref());
        let listens = shown.next().and_then(|entry| entry.place.clone());
        let coming: Vec<_> = board
            .events
            .iter()
            .map(|(_, event)| event.clone())
            .collect();
        let p = view::colors(ui);
        let mut page = Day {
            clock: Clock {
                now: board.clock.now,
                zone: board.clock.zone,
            },
            // The phone does not know the name of the person.
            name: "",
            entries: &board.entries,
            open,
            finished: board
                .finished
                .iter()
                .map(|(_, title)| title.clone())
                .collect(),
            events: &coming,
            computers: &board.computers,
            checking: board.checking.clone(),
            narrow: true,
            phone: true,
        }
        .page(p);
        page.runs = self.today.runs;
        page.goals = board.goals.iter().filter_map(Found::card).collect();
        // Without a computer that plans goals, those words go to Geni.
        let plans = self.can_plan();
        page.composer = Some(Composer {
            name: self.geni.name().to_owned(),
            plans,
            away: self.geni.away(&self.agents).map(str::to_owned),
            does: match wanted(&self.today.draft) {
                Wanted::Task { .. } => Does::NewTask,
                Wanted::Plan(_) if plans => Does::Plan,
                Wanted::Schedule => Does::Schedule,
                Wanted::Work => Does::Work,
                Wanted::Plan(_) | Wanted::Ask => Does::Ask,
            },
        });
        let focused = ctx.memory(|memory| memory.has_focus(composer_field()));
        let entered = focused
            && !self.today.draft.trim().is_empty()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let room = ui.available_rect_before_wrap();
        let draft = &mut self.today.draft;
        let mut seen = view::show(ui, room, today(p, &page, draft, focused, room.width()));
        if entered {
            seen.actions.push(TodayAction::Send);
        }
        for action in seen.actions {
            self.follow_today(&ctx, &board, action);
        }
        // They wait while Today itself fails.
        if !self.mishap.hides_dialogs(true) {
            self.show_goals(&ctx);
        }
        self.read_reply(&ctx, listens.as_ref());
    }

    fn follow_today(&mut self, ctx: &Context, board: &Board, action: TodayAction) {
        ctx.request_repaint();
        match action {
            TodayAction::Toggle(key) => self.today.open.toggle(key),
            TodayAction::Request(key, index) => {
                let mut rows = board.entries.iter();
                let row = rows.find(|entry| entry.request.key == key);
                if let Some(press) = row.and_then(|entry| entry.presses.get(index)) {
                    self.press_request(ctx, press.clone());
                }
            }
            TodayAction::Finished(index) => match board.finished.get(index) {
                Some((Done::Task(task), _)) => self.open_task(ctx, task.clone()),
                Some((Done::Goal(key), _)) => self.open_goal(ctx, key),
                None => {}
            },
            TodayAction::Event(index) => {
                let event = index.parse().ok();
                let event = event.and_then(|index: usize| board.events.get(index));
                if let Some((key, _)) = event {
                    self.open_page(ProjectPage::Meetings);
                    self.meetings.open(key.clone());
                }
            }
            TodayAction::Calendar => self.open_page(ProjectPage::Meetings),
            TodayAction::Prepare => {
                let events: Vec<_> = board
                    .events
                    .iter()
                    .map(|(_, event)| event.clone())
                    .collect();
                self.ask_geni(ctx, prepare(&events, &board.clock));
            }
            TodayAction::Devices => self.open_device(None),
            TodayAction::Device(key) => self.open_device(Some(key)),
            TodayAction::Session(key) => self.open_session(ctx, &board.computers, &key),
            TodayAction::NewTask => {
                self.open_page(ProjectPage::Tasks);
                task_list::write_task(ctx, self.personal_tasks.as_ref());
            }
            TodayAction::Settings => self.account_open = true,
            TodayAction::Sessions => self.select_tab(ctx, Tab::Agents),
            TodayAction::Geni | TodayAction::Ask => self.select_tab(ctx, Tab::Geni),
            TodayAction::Send => self.send_today_draft(ctx, board),
            TodayAction::Clear => self.today.draft.clear(),
            TodayAction::Runs => self.today.runs = !self.today.runs,
            TodayAction::Plan => self.plan_goal(ctx, "", false),
            TodayAction::Goal(key, act) => self.goal_act(ctx, &key, act),
            // Its request opens the agent. The earlier goals stay on their
            // computer.
            TodayAction::Proof(_) | TodayAction::Earlier | TodayAction::EarlierGoal(_) => {}
        }
    }

    /// Sends the words of the box at the top where they belong.
    fn send_today_draft(&mut self, ctx: &Context, board: &Board) {
        let words = self.today.draft.trim().to_owned();
        if words.is_empty() {
            return;
        }
        if let Wanted::Plan(goal) = wanted(&words)
            && self.can_plan()
        {
            // A goal that is already on its way opens instead. The words stay
            // until the computer has the plan.
            let mut goals = board.goals.iter();
            match goals.find(|one| one.holds_tasks() && one.plan.title == goal) {
                Some(one) => self.goal_act(ctx, &one.card_key(), GoalAct::Open),
                None => self.plan_goal(ctx, &goal, true),
            }
            return;
        }
        let taken = match wanted(&words) {
            Wanted::Task { title, account } => {
                self.open_page(ProjectPage::Tasks);
                let tasks = self.personal_tasks.as_ref();
                let opened = task_list::write_task_titled(ctx, tasks, title, account);
                if !opened {
                    self.error = Some(task_list::EDITING.into());
                }
                opened
            }
            Wanted::Plan(_) | Wanted::Schedule | Wanted::Work | Wanted::Ask => {
                self.ask_geni(ctx, words)
            }
        };
        // The other page says why it did not take them.
        if taken {
            self.today.draft.clear();
        }
    }

    fn press_request(&mut self, ctx: &Context, press: Press<Review, LetterKey>) {
        match press {
            Press::Say(place, said) => {
                // It leaves the page at once. When the computer says no, the
                // request comes back with the reason.
                if let Some(action) = self.today.listener.action(&self.agents, &place, said)
                    && let Place::Paired { device, key } = place
                {
                    self.answer_listed(device, key, action);
                }
            }
            Press::Task(task) => self.open_task(ctx, task),
            Press::Agent(place) => self.open_agent(ctx, place),
            Press::Letter(letter) => {
                self.open_page(ProjectPage::Inbox);
                if let Some(access) = &letter.access {
                    self.inbox.open_letter(&letter.host, access);
                }
            }
            Press::Geni(words) => {
                self.ask_geni(ctx, words);
            }
            Press::Devices => self.open_device(None),
            Press::Accounts(Service::Calendar) => self.open_page(ProjectPage::Meetings),
            Press::Accounts(_) => self.open_page(ProjectPage::Inbox),
        }
    }

    /// Opens a task on its page, from wherever someone is.
    pub(super) fn open_task(&mut self, ctx: &Context, task: Review) {
        self.select_tab(ctx, Tab::Project(ProjectPage::Tasks));
        task_list::open_review(ctx, self.personal_tasks.as_ref(), task);
    }

    pub(super) fn open_device(&mut self, device: Option<String>) {
        self.device_in_front = device;
        self.open_page(ProjectPage::Devices);
    }

    /// Returns whether Ask Geni has the words now. Typed ones stay where they
    /// are until then.
    pub(super) fn ask_geni(&mut self, ctx: &Context, words: String) -> bool {
        self.select_tab(ctx, Tab::Geni);
        self.geni.ask(words)
    }

    /// Opens the session that a page names.
    pub(super) fn open_session(&mut self, ctx: &Context, computers: &[Computer], name: &str) {
        let mut agents = computers.iter().flat_map(|computer| &computer.agents);
        if let Some(agent) = agents.find(|agent| agent.place.name() == name) {
            self.open_agent(ctx, agent.place.clone());
        }
    }

    /// Reads what the agent of the open request said, when the list of its
    /// computer does not tell it. A finger on the screen comes first.
    fn read_reply(&mut self, ctx: &Context, open: Option<&Place>) {
        let touched = ctx.input(|input| input.pointer.any_down() || input.pointer.any_released());
        if self.pending.is_some() || self.resume_view.is_some() || touched {
            return;
        }
        let agents = &self.agents;
        if let Some((host, task)) = self.today.listener.next(agents, open, Instant::now()) {
            self.run_quietly(Operation::Chat(host, task));
            // Coming back to the app does not open this conversation.
            self.view_request = None;
        }
    }
}
