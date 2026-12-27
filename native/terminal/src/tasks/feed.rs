//! The tasks of all computers in one order, which the list and the arrows
//! over a task share. Also how the rows of a list fold and move.
use super::{HERE, SharedTask, TaskRows, TaskStamp, TaskStatus, TaskTarget, task_order, task_time};
use eframe::egui::Id;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
};
use togle_native_terminal::{
    pages::tasks::{Mark, Row},
    ui::{motion::Curve, task_age},
    view::{self, State},
};

pub(super) struct FeedRow<'a> {
    pub key: TaskTarget,
    title: &'a str,
    /// The paired computer that has it.
    computer: Option<&'a str>,
    /// Its agent is gone.
    unavailable: bool,
    sessions: &'a [u64],
    pub status: TaskStatus,
    updated: u64,
    order: u64,
}

/// How a page draws where a task stands, and what it says.
pub(crate) fn stands(status: TaskStatus) -> (State, &'static str) {
    let state = match status {
        TaskStatus::NeedsInput | TaskStatus::Failed => State::Waiting,
        TaskStatus::Working => State::Working,
        TaskStatus::Watching => State::Watching,
        TaskStatus::Ready => State::Ready,
        TaskStatus::Open => State::Todo,
        TaskStatus::Resolved => State::Done,
        TaskStatus::Stopped => State::Idle,
        TaskStatus::Offline => State::Offline,
    };
    (state, status.summary())
}

impl FeedRow<'_> {
    pub fn sessions(&self) -> &[u64] {
        self.sessions
    }

    /// The heading that the agent of this task has in the list of sessions.
    pub fn subject(&self, of: impl Fn(u64) -> Option<String>) -> Option<String> {
        self.sessions.iter().find_map(|id| of(*id))
    }

    pub fn row(&self, now: u64) -> Row {
        let key = self.key.name();
        let (state, words) = stands(self.status);
        let place = match self.computer {
            Some(name) => name,
            None if self.unavailable => "Session unavailable",
            None => HERE,
        };
        Row {
            mark: Mark::State(state, view::phase(&key)),
            title: self.title.to_owned(),
            state: Some((state, words.to_owned())),
            detail: place.to_owned(),
            time: task_age(self.updated, now).unwrap_or_default(),
            away: 0.,
            key,
        }
    }
}

/// Keep exact device identities, even for two tasks with the same number.
/// The stable sort preserves each source's tie-breaks for simultaneous changes.
pub(super) fn combined<'a>(
    local: TaskRows<'a>,
    shared: Vec<&'a SharedTask>,
    stamps: &BTreeMap<u64, TaskStamp>,
    sessions: &[togle_session::Session],
) -> Vec<FeedRow<'a>> {
    let local = local.into_iter().map(|(task, status)| FeedRow {
        key: TaskTarget::Local(task.id),
        title: &task.title,
        computer: None,
        unavailable: status == TaskStatus::Open
            && !task.sessions.is_empty()
            && !sessions
                .iter()
                .any(|row| task.sessions.contains(&row.id) && super::active_agent(row)),
        sessions: &task.sessions,
        status,
        updated: task_time(task, stamps.get(&task.id)),
        order: task_order(task, stamps.get(&task.id)),
    });
    let shared = shared.into_iter().map(|task| FeedRow {
        key: task.key(),
        title: &task.title,
        computer: Some(&task.name),
        unavailable: false,
        sessions: &[],
        status: task.activity.status,
        updated: task.activity.updated_at,
        order: task.activity.moved_at,
    });
    let mut all: Vec<_> = local.chain(shared).collect();
    all.sort_by_key(|row| Reverse(row.order));
    all
}

/// The groups that someone closed. While a list has a filter it keeps others,
/// and they start open, so no match hides.
#[derive(Debug, Default)]
pub(crate) struct Folds {
    closed: Vec<String>,
    filter: Option<Id>,
    hidden: Vec<String>,
}

impl Folds {
    /// Folds with these groups closed.
    pub fn of(closed: Vec<String>) -> Self {
        Self {
            closed,
            ..Self::default()
        }
    }

    pub fn closed(&self) -> &[String] {
        &self.closed
    }

    /// The groups that are closed under this filter.
    pub fn state(&self, filter: Option<Id>) -> &[String] {
        match filter {
            None => &self.closed,
            Some(_) if self.filter == filter => &self.hidden,
            Some(_) => &[],
        }
    }

    /// Whether a group shows its rows.
    pub fn is_open(&self, key: &str, filter: Option<Id>) -> bool {
        let mut closed = self.state(filter).iter();
        !closed.any(|closed| closed == key)
    }

    pub fn turn(&mut self, key: &str, filter: Option<Id>) {
        let open = self.is_open(key, filter);
        if self.filter != filter {
            self.filter = filter;
            self.hidden.clear();
        }
        let closed = match filter {
            None => &mut self.closed,
            Some(_) => &mut self.hidden,
        };
        closed.retain(|closed| closed != key);
        if open {
            closed.push(key.to_owned());
        }
    }
}

/// How long a row takes to its new place, in seconds.
const TIME: f64 = 0.280;

/// Where the rows of a list stand. One that gets another place moves there.
#[derive(Default)]
pub(crate) struct Moves {
    order: Option<Id>,
    rows: HashMap<String, Stand>,
}

struct Stand {
    /// From the top of the list.
    place: f32,
    /// How far away the row was when it began to move, and when that was.
    from: f32,
    since: f64,
}

impl Stand {
    fn away(&self, now: f64) -> f32 {
        let part = ((now - self.since) / TIME) as f32;
        self.from * (1. - Curve::Sorting.at(part))
    }
}

impl Moves {
    /// How far a row is from its place now.
    pub fn away(&self, key: &str, now: f64) -> f32 {
        self.rows.get(key).map_or(0., |row| row.away(now))
    }

    pub fn moving(&self, now: f64) -> bool {
        self.rows.values().any(|row| row.away(now) != 0.)
    }

    /// Takes the places that the rows have now. Returns whether one of them
    /// begins to move. In another `order` of the list, after a filter or a
    /// closed group, every row is in its place at once.
    pub fn follow(
        &mut self,
        places: impl Iterator<Item = (String, f32)>,
        order: Id,
        now: f64,
        still: bool,
    ) -> bool {
        let before = std::mem::take(&mut self.rows);
        let moves = !still && self.order == Some(order);
        self.order = Some(order);
        let mut begins = false;
        for (key, place) in places {
            let known = before.get(&key).filter(|_| moves);
            let (from, since) = match known {
                Some(row) if (row.place - place).abs() > 0.5 => {
                    begins = true;
                    (row.place + row.away(now) - place, now)
                }
                Some(row) => (row.from, row.since),
                None => (0., now),
            };
            self.rows.insert(key, Stand { place, from, since });
        }
        begins
    }
}

#[cfg(test)]
mod tests;
