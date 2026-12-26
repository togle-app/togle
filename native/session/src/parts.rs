//! Long lists go over in parts: the tasks as changes since the last look, and
//! older history a page at a time.
use crate::{JobRun, Task};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// How far a window knows the tasks of a host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskMark {
    pub host: u64,
    pub at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TaskChanges {
    pub mark: TaskMark,
    /// These replace everything that the window knew.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub all: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<Task>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<u64>,
    /// There is more after this mark.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub more: bool,
}

impl TaskChanges {
    /// Brings a list up to date. Returns whether anything is different.
    pub fn apply(self, mark: &mut Option<TaskMark>, tasks: &mut Vec<Task>) -> bool {
        *mark = Some(self.mark);
        if self.all {
            *tasks = self.tasks;
            return true;
        }
        if self.tasks.is_empty() && self.gone.is_empty() {
            return false;
        }
        if !self.gone.is_empty() {
            let gone: HashSet<_> = self.gone.into_iter().collect();
            tasks.retain(|task| !gone.contains(&task.id));
        }
        let places = tasks.iter().enumerate();
        let places: HashMap<_, _> = places.map(|(place, task)| (task.id, place)).collect();
        for task in self.tasks {
            match places.get(&task.id) {
                Some(&place) => tasks[place] = task,
                None => tasks.push(task),
            }
        }
        true
    }
}

/// Runs of one schedule before the ones in its report, the newest first.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct EarlierRuns {
    pub runs: Vec<JobRun>,
    /// The ones that someone started by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub manual: Vec<u64>,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub more: bool,
}
