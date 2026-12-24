//! Shared task list presentation. Navigation and writes always use caller-owned
//! IDs. A display project is never interpreted as a path or a session key.
use super::TaskStatus;
use std::collections::BTreeMap;
use unicode_normalization::UnicodeNormalization;

pub fn task_project(folder: &str) -> Option<String> {
    folder
        .trim()
        .rsplit(['/', '\\'])
        .find(|name| !name.is_empty())
        .map(|name| name.nfc().collect())
}

pub fn task_age(updated_at: u64, now: u64) -> Option<String> {
    if updated_at == 0 || updated_at > now.saturating_add(60_000) {
        return None;
    }
    Some(match now.saturating_sub(updated_at) / 60_000 {
        0 => "now".into(),
        minutes @ 1..60 => format!("{minutes}m"),
        minutes @ 60..1440 => format!("{}h", minutes / 60),
        minutes @ 1440..10080 => format!("{}d", minutes / 1440),
        minutes => format!("{}w", minutes / 10080),
    })
}

#[derive(Clone, Debug)]
pub struct TaskActivity {
    pub status: TaskStatus,
    pub project: Option<String>,
    /// When it came to stand as it does.
    pub updated_at: u64,
    /// When it last moved up in its list.
    pub moved_at: u64,
    search: String,
    linked: bool,
}

impl TaskActivity {
    pub fn plain(done: bool) -> Self {
        Self {
            status: if done {
                TaskStatus::Resolved
            } else {
                TaskStatus::Open
            },
            project: None,
            updated_at: 0,
            moved_at: 0,
            search: String::new(),
            linked: false,
        }
    }
    pub fn agent(
        status: TaskStatus,
        updated_at: u64,
        folder: &str,
        title: &str,
        account: Option<&str>,
    ) -> Self {
        let project = task_project(folder);
        let search = format!(
            "{} {} {}",
            title,
            account.unwrap_or(""),
            project.as_deref().unwrap_or("")
        )
        .nfc()
        .collect::<String>()
        .to_lowercase();
        Self {
            status,
            project,
            updated_at,
            moved_at: updated_at,
            search,
            linked: true,
        }
    }
    /// The caller normalizes the query and chosen tag once per frame.
    pub fn matches(
        &self,
        title: &str,
        device: &str,
        query: &str,
        filter: Option<TaskStatus>,
        project: Option<&str>,
    ) -> bool {
        filter.is_none_or(|filter| filter.includes(self.status))
            && project.is_none_or(|tag| {
                self.project
                    .as_ref()
                    .is_some_and(|name| name.to_lowercase() == tag)
            })
            && (query.is_empty()
                || self.search.contains(query)
                || title.to_lowercase().contains(query)
                || device.to_lowercase().contains(query)
                || self.status.summary().to_lowercase().contains(query))
    }
}

#[derive(Clone, Copy)]
struct Seen {
    status: TaskStatus,
    at: u64,
    moved: u64,
}

/// Keep the displayed time of the most recent state transition. A routine
/// refresh may update a session's last-seen time without changing the task.
#[derive(Clone)]
pub struct TaskHistory<K> {
    rows: BTreeMap<K, Seen>,
}

impl<K> Default for TaskHistory<K> {
    fn default() -> Self {
        Self {
            rows: BTreeMap::new(),
        }
    }
}

impl<K: Ord> TaskHistory<K> {
    pub fn observe<'a>(&mut self, rows: impl Iterator<Item = (K, &'a mut TaskActivity)>, now: u64) {
        let mut current = BTreeMap::new();
        for (key, activity) in rows {
            let previous = self.rows.remove(&key);
            let status = activity.status;
            if !activity.linked
                && status != TaskStatus::Resolved
                && let Some(seen) = previous
                && seen.status != TaskStatus::Resolved
            {
                activity.moved_at = seen.moved;
                current.insert(key, seen);
                continue;
            }
            let reported = activity.updated_at.min(now);
            let known = |at: u64| if at > 0 { at } else { reported };
            let (at, moved) = match previous {
                None => (reported, reported),
                Some(seen) if seen.status == status => (known(seen.at), known(seen.moved)),
                Some(seen) if seen.status.rises_to(status) => (now, now),
                Some(seen) => (now, known(seen.moved)),
            };
            activity.updated_at = at;
            activity.moved_at = moved;
            current.insert(key, Seen { status, at, moved });
        }
        self.rows = current;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_use_the_disclosed_folder_name_and_never_the_parent_path() {
        let row = TaskActivity::agent(
            TaskStatus::Working,
            1,
            r"C:\private\Café\",
            "Review",
            Some("Personal"),
        );
        assert_eq!(row.project.as_deref(), Some("Café"));
        assert_eq!(task_project("/tmp/Café").as_deref(), row.project.as_deref());
        for word in ["review", "personal", "café", "working", "lab", "feature"] {
            assert!(row.matches("Feature", "Lab", word, Some(TaskStatus::Open), Some("café")));
        }
        assert!(!row.matches("Feature", "Lab", "private", None, None));
        assert!(!row.matches("Feature", "Lab", "", Some(TaskStatus::Ready), None));
        assert!(!row.matches("Feature", "Lab", "", None, Some("different")));
        assert!(!TaskStatus::Open.includes(TaskStatus::NeedsInput));
        assert!(!TaskStatus::Open.includes(TaskStatus::Resolved));
        assert!(TaskStatus::Open.includes(TaskStatus::Ready));
        assert!(TaskStatus::Open.includes(TaskStatus::Stopped));
        assert_eq!(TaskStatus::linked("failed", false), TaskStatus::Failed);
        assert_eq!(TaskStatus::linked("failed", true), TaskStatus::Failed);
        assert_eq!(TaskStatus::linked("stopped", true), TaskStatus::Stopped);
        assert_eq!(TaskStatus::linked("offline", true), TaskStatus::Offline);
        assert_eq!(TaskStatus::linked("working", true), TaskStatus::NeedsInput);
        assert_eq!(TaskStatus::linked("idle", false), TaskStatus::Open);
        assert_eq!(TaskStatus::linked("ready", false), TaskStatus::Ready);
    }

    #[test]
    fn updates_preserve_time_on_a_poll_and_a_temporary_loss_of_contact() {
        let mut history = TaskHistory::default();
        let mut a = TaskActivity::agent(TaskStatus::Working, 5, "project", "Review", None);
        let mut b = TaskActivity::agent(TaskStatus::Ready, 7, "project", "Review", None);
        let mut update = |a: &mut TaskActivity, b: &mut TaskActivity, now| {
            history.observe([(("a", 7), a), (("b", 7), b)].into_iter(), now)
        };
        update(&mut a, &mut b, 8);
        a.updated_at = 10;
        update(&mut a, &mut b, 12);
        assert_eq!((a.updated_at, b.updated_at), (5, 7));
        let mut hidden = TaskActivity::plain(false);
        update(&mut hidden, &mut b, 13);
        assert_eq!(hidden.updated_at, 0);
        a.updated_at = 14;
        update(&mut a, &mut b, 15);
        assert_eq!(a.updated_at, 5);
        a.status = TaskStatus::NeedsInput;
        update(&mut a, &mut b, 16);
        assert_eq!((a.updated_at, b.updated_at), (16, 7));
        assert_eq!((a.moved_at, b.moved_at), (16, 7));
        // The end of a turn, and the next one, have a time but no new place.
        for (status, now) in [(TaskStatus::Working, 17), (TaskStatus::Ready, 18)] {
            a.status = status;
            update(&mut a, &mut b, now);
            assert_eq!((a.updated_at, a.moved_at), (now, 16));
        }
        let mut away = TaskActivity::plain(false);
        update(&mut away, &mut b, 19);
        assert_eq!((away.updated_at, away.moved_at), (0, 16));
        a.status = TaskStatus::Resolved;
        update(&mut a, &mut b, 20);
        assert_eq!(a.moved_at, 20);
        assert_eq!(task_age(0, 1), None);
        assert_eq!(task_age(1, 605_000_000).as_deref(), Some("1w"));
    }
}

/// Searching temporarily reveals both groups. Folding a result affects
/// only that search. Clearing the last filter restores the original layout.
#[derive(Clone)]
pub struct TaskFolds {
    pub important_open: bool,
    pub resolved_open: bool,
    results: Option<(egui::Id, [bool; 2])>,
}
impl Default for TaskFolds {
    fn default() -> Self {
        Self {
            important_open: true,
            resolved_open: false,
            results: None,
        }
    }
}
impl TaskFolds {
    pub fn visible(&self, filter: Option<egui::Id>) -> [bool; 2] {
        match filter {
            None => [self.important_open, self.resolved_open],
            Some(id) => self
                .results
                .filter(|(key, _)| *key == id)
                .map_or([true, true], |(_, state)| state),
        }
    }

    pub fn headings(&mut self, filter: Option<egui::Id>) -> [&mut bool; 2] {
        if let Some(id) = filter {
            let (key, state) = self.results.get_or_insert((id, [true, true]));
            if *key != id {
                *key = id;
                *state = [true, true];
            }
            let [important, resolved] = state;
            [important, resolved]
        } else {
            self.results = None;
            [&mut self.important_open, &mut self.resolved_open]
        }
    }
}

#[cfg(test)]
mod fold_tests {
    use super::TaskFolds;
    #[test]
    fn search_and_filters_preserve_the_original_folds_and_pager() {
        let mut folds = TaskFolds::default();
        assert_eq!(folds.visible(None), [true, false]);
        let first = Some(egui::Id::new("search"));
        let second = Some(egui::Id::new("search and filter"));
        assert_eq!(folds.visible(first), [true, true]);
        *folds.headings(first)[0] = false;
        assert_eq!(folds.visible(first), [false, true]);
        assert_eq!(folds.visible(second), [true, true]);
        *folds.headings(second)[1] = false;
        assert_eq!(folds.visible(first), [true, true]);
        folds.headings(None);
        assert_eq!(folds.visible(None), [true, false]);
        assert_eq!(folds.visible(second), [true, true]);
    }
}
