//! What Ask Geni tells about the list of tasks beside it.
use super::*;
use crate::geni::{Item, Thing};
use togle_native_terminal::{pages::geni::Mark, ui::Symbol, view};

/// The list that shows beside Geni.
#[derive(Default)]
pub(crate) struct Listed {
    pub tab: TaskTab,
    /// What someone searches for, or nothing.
    pub query: String,
    /// The list is narrowed by a search, a state, a computer or a project.
    pub filtered: bool,
    /// The title of the task that is open.
    pub selected: Option<String>,
    /// Open computer tasks. Those that need someone come first.
    pub open: Vec<Item>,
    /// How many of them wait for an answer, and how many for a look.
    pub waiting: usize,
    pub ready: usize,
    pub suggestions: Vec<Item>,
    /// What runs by the clock on this computer.
    pub schedules: Vec<Item>,
}

fn rank(status: TaskStatus) -> (u8, view::State) {
    match status {
        TaskStatus::NeedsInput => (0, view::State::Waiting),
        TaskStatus::Ready => (1, view::State::Ready),
        TaskStatus::Failed | TaskStatus::Stopped => (2, view::State::Idle),
        TaskStatus::Offline => (3, view::State::Offline),
        TaskStatus::Open => (4, view::State::Todo),
        TaskStatus::Resolved => (4, view::State::Done),
        TaskStatus::Working => (5, view::State::Working),
        TaskStatus::Watching => (5, view::State::Watching),
    }
}

impl TaskPanel {
    /// Turns the list to one of its tabs.
    pub(crate) fn turn_to(&mut self, tab: TaskTab) {
        self.tab = tab;
        self.review_on_narrow = false;
    }

    /// Opens the form of a new task with this name in it. Words that someone
    /// already wrote there stay. `account` is "Work" or "Personal" when the
    /// request named one.
    pub(crate) fn add_named(&mut self, name: String, account: Option<&str>) {
        if !self.adding.unfinished() {
            self.adding.name = name;
            self.adding.account = TaskAccount::named(account.unwrap_or_default());
        }
        self.adding.open();
    }

    /// Whether the form of a new task is open, and whether it keeps words that
    /// are not saved.
    pub(crate) fn adding(&self) -> (bool, bool) {
        (self.adding.shows, self.adding.unfinished())
    }

    /// Every task again, without a search or a filter.
    pub(crate) fn show_all(&mut self) {
        self.front.find.close();
        self.filter = None;
        self.device = None;
        self.project = None;
        self.turn_to(TaskTab::All);
    }

    /// What Geni says about the list that shows. `host` names this computer.
    pub(crate) fn listed(&self, sessions: &[Session], host: &str) -> Listed {
        let row = |target: TaskTarget, title: &str, computer: &str, status| {
            let (order, state) = rank(status);
            let item = Item {
                mark: Mark::State(state, view::phase(&target)),
                title: title.to_owned(),
                detail: computer.to_owned(),
                opens: Thing::Task(target),
            };
            (order, item)
        };
        let local = self.tasks.iter().filter(|task| !task.done).map(|task| {
            let status = task_status(task, sessions, &self.archived);
            row(TaskTarget::Local(task.id), &task.title, host, status)
        });
        let shared = self.shared.iter().filter_map(|task| {
            let status = task.activity.status;
            let open = status != TaskStatus::Resolved;
            open.then(|| row(task.key(), &task.title, &task.name, status))
        });
        let mut open: Vec<_> = local.chain(shared).collect();
        open.sort_by_key(|(order, _)| *order);
        let count = |order| open.iter().filter(|(one, _)| *one == order).count();
        let (waiting, ready) = (count(0), count(1));
        let open: Vec<_> = open.into_iter().map(|(_, item)| item).collect();
        let selected = match self.selected {
            Some(TaskTarget::Local(id)) => self.tasks.iter().find(|task| task.id == id),
            _ => None,
        };
        let suggestions = self.suggestions.waiting().map(|(text, meeting)| Item {
            mark: Mark::Icon(Symbol::GeniSpark),
            title: text.to_owned(),
            detail: meeting.to_owned(),
            opens: Thing::Suggestions,
        });
        let schedules = self.jobs.routines().into_iter().map(|routine| Item {
            mark: Mark::Icon(Symbol::Clock),
            title: routine.title,
            detail: routine.words,
            opens: Thing::Job(routine.job),
        });
        Listed {
            tab: self.tab,
            query: self.front.find.text().trim().to_owned(),
            filtered: !self.front.find.text().trim().is_empty()
                || self.filter.is_some()
                || self.device.is_some()
                || self.project.is_some(),
            selected: selected.map(|task| task.title.clone()),
            open,
            waiting,
            ready,
            suggestions: suggestions.collect(),
            schedules: schedules.collect(),
        }
    }
}
