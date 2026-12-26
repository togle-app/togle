//! What changed in the list of tasks since a window last asked. A list of
//! thousands of tasks goes over once, and then only what is different.
use super::Workspace;
use anyhow::{Result, anyhow};
use std::collections::{BTreeMap, HashMap};
use togle_session::{Task, TaskChanges, TaskMark};

/// One answer stays far below the largest message.
const PART: usize = 1024 * 1024;
/// What a window without parts still reads.
const WHOLE: usize = 3 * 1024 * 1024;

pub(super) struct Log {
    /// Another run of the host counts anew.
    host: u64,
    next: u64,
    /// The last change of each task, also of one that is gone.
    at: HashMap<u64, u64>,
    order: BTreeMap<u64, u64>,
}

impl Log {
    pub fn new(tasks: impl Iterator<Item = u64>) -> Result<Self> {
        let mut host = [0; 8];
        getrandom::fill(&mut host).map_err(|_| anyhow!("Could not identify this host"))?;
        let mut log = Self {
            // Every reader of JSON takes it as a whole number.
            host: u64::from_le_bytes(host) >> 11,
            next: 0,
            at: HashMap::new(),
            order: BTreeMap::new(),
        };
        log.changed(tasks);
        Ok(log)
    }

    pub fn changed(&mut self, tasks: impl IntoIterator<Item = u64>) {
        for task in tasks {
            self.next += 1;
            if let Some(before) = self.at.insert(task, self.next) {
                self.order.remove(&before);
            }
            self.order.insert(self.next, task);
        }
    }

    pub fn compare(&mut self, before: &[Task], after: &[Task]) {
        let known: HashMap<_, _> = before.iter().map(|task| (task.id, task)).collect();
        let there: HashMap<_, _> = after.iter().map(|task| (task.id, ())).collect();
        let changed = after
            .iter()
            .filter(|task| known.get(&task.id).is_none_or(|known| known != task));
        let changed = changed.map(|task| task.id);
        let gone = before.iter().map(|task| task.id);
        let gone = gone.filter(|id| !there.contains_key(id));
        let all: Vec<_> = changed.chain(gone).collect();
        self.changed(all);
    }

    pub fn version(&self) -> u64 {
        self.next
    }
}

impl Workspace {
    /// The tasks that changed after `since`, or all of them. A long answer
    /// comes in parts.
    pub fn task_changes(&self, since: Option<TaskMark>) -> TaskChanges {
        let since = since.filter(|mark| mark.host == self.list.host && mark.at <= self.list.next);
        let mut answer = TaskChanges {
            mark: since.unwrap_or(TaskMark {
                host: self.list.host,
                at: 0,
            }),
            all: since.is_none(),
            tasks: Vec::new(),
            gone: Vec::new(),
            more: false,
        };
        let from = answer.mark.at;
        if from == self.list.next {
            return answer;
        }
        let tasks: HashMap<_, _> = self.records.tasks.iter().map(|one| (one.id, one)).collect();
        let mut size = 0;
        for (&at, id) in self.list.order.range(from + 1..) {
            if size > PART {
                answer.more = true;
                return answer;
            }
            match tasks.get(id) {
                Some(task) => {
                    size += weight(task);
                    answer.tasks.push(self.with_links((*task).clone()));
                }
                None if from > 0 => {
                    size += 24;
                    answer.gone.push(*id);
                }
                // The window never heard of it.
                None => {}
            }
            answer.mark.at = at;
        }
        answer.mark.at = self.list.next;
        answer
    }

    /// Changes whenever a task does.
    pub fn task_version(&self) -> u64 {
        self.list.version()
    }

    /// All tasks for a window that knows no parts. When they don't fit into
    /// one message, the open ones and the latest come first.
    pub fn whole_tasks(&self) -> Vec<Task> {
        let mut tasks = self.tasks();
        if tasks.iter().map(weight).sum::<usize>() <= WHOLE {
            return tasks;
        }
        let mut order: Vec<_> = tasks
            .iter()
            .map(|task| (task.done, std::cmp::Reverse(task.updated_at), task.id))
            .collect();
        order.sort_unstable();
        let mut size = 0;
        let sizes: HashMap<_, _> = tasks.iter().map(|task| (task.id, weight(task))).collect();
        let fits = |(.., id): &(bool, _, u64)| {
            size += sizes[id];
            size <= WHOLE
        };
        let kept: HashMap<_, _> = order
            .into_iter()
            .take_while(fits)
            .map(|(.., id)| (id, ()))
            .collect();
        tasks.retain(|task| kept.contains_key(&task.id));
        tasks
    }
}

/// About how long a task is as JSON. Marks in its text can double it.
fn weight(task: &Task) -> usize {
    let marks = |text: &str| {
        let special = text
            .bytes()
            .filter(|byte| *byte < b' ' || matches!(byte, b'"' | b'\\'));
        text.len() + special.count() * 5
    };
    200 + marks(&task.title) + marks(&task.notes) + task.sessions.len() * 20
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(workspace: &Workspace, list: &mut (Option<TaskMark>, Vec<Task>)) -> usize {
        let mut parts = 0;
        loop {
            let answer = workspace.task_changes(list.0);
            let more = answer.more;
            answer.apply(&mut list.0, &mut list.1);
            parts += 1;
            if !more {
                return parts;
            }
        }
    }

    #[test]
    fn a_window_gets_all_tasks_once_and_then_only_what_changed() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let mut records = workspace.records.clone();
        for id in 1..=2_000 {
            records.tasks.push(Task {
                id,
                version: 1,
                title: format!("Task {id}"),
                notes: "\"quoted\" ".repeat(200),
                done: id > 40,
                updated_at: Some(id as i64),
                sessions: Vec::new(),
                links_version: None,
                account: Default::default(),
            });
        }
        records.next_task = 2_000;
        workspace.replace(records)?;
        let mut list = (None, Vec::new());
        assert!(read(&workspace, &mut list) > 2);
        assert_eq!(list.1, workspace.tasks());
        // A quiet second costs nothing.
        let quiet = workspace.task_changes(list.0);
        assert!(!quiet.all && quiet.tasks.is_empty() && quiet.gone.is_empty());
        workspace.save_task(Some(7), Some(1), "Changed".into(), String::new(), true)?;
        workspace.link_session(9, 1, None, 55, true)?;
        workspace.remove_task(12, 1, None)?;
        let added = workspace.save_task(None, None, "New".into(), String::new(), false)?;
        let changes = workspace.task_changes(list.0);
        assert_eq!(changes.tasks.len(), 3);
        assert_eq!(changes.gone, [12]);
        read(&workspace, &mut list);
        assert_eq!(list.1, workspace.tasks());
        assert_eq!(list.1.last().unwrap().id, added.id);
        // An older window reads the open ones and the latest in one message.
        let whole = workspace.whole_tasks();
        assert!(serde_json::to_vec(&whole)?.len() < 4 * 1024 * 1024);
        assert!(whole.len() < 1_999 && whole.iter().filter(|task| !task.done).count() >= 39);
        // Another run of the host starts over.
        let again = Workspace::open(root.path())?;
        assert!(again.task_changes(list.0).all);
        read(&again, &mut list);
        assert_eq!(list.1, again.tasks());
        Ok(())
    }
}
