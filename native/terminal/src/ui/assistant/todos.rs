//! What Geni says while it works through someone's to-dos, one task after
//! the reply to the one before.
use togle_session::checks::Automatic;

/// How the task that runs stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TodoProgress {
    Works,
    Waits,
    Ready,
}

/// What Geni answers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TodoAnswer {
    pub lines: Vec<String>,
    /// The task that "Open task" shows.
    pub open: Option<u64>,
    /// "Stop after this task" can still do something.
    pub stops: bool,
}

impl TodoAnswer {
    pub fn said(words: &str) -> Self {
        Self {
            lines: vec![words.to_owned()],
            ..Self::default()
        }
    }

    /// What Geni says about a request that the computer took. `task` is its
    /// title and progress. It is missing while nobody read it yet, and empty
    /// when it is gone.
    pub fn running(run: &Automatic, task: Option<Option<(&str, TodoProgress)>>) -> Self {
        let Some(task) = task else {
            return Self::said("Checking your tasks and agent…");
        };
        let Some((title, progress)) = task else {
            return Self::said("This task is no longer available.");
        };
        let words = if let Some(error) = &run.error {
            format!("I stopped before starting another task. {error}")
        } else if run.stopped {
            "I won’t start another task.".into()
        } else {
            match progress {
                TodoProgress::Works if run.more => format!(
                    "I’m working on “{title}”. I’ll continue with the remaining tasks as each one finishes."
                ),
                TodoProgress::Works => format!("I’m working on “{title}”."),
                TodoProgress::Ready if run.started == 1 => "The result is ready to review.".into(),
                TodoProgress::Ready => format!("{} tasks are ready to review.", run.started),
                TodoProgress::Waits => "This task needs your attention.".into(),
            }
        };
        let mut lines = vec![words];
        if run.extra > 0 {
            lines.push("I can handle 12 at a time. The other tasks will stay on your list.".into());
        }
        Self {
            lines,
            open: Some(run.last),
            stops: run.more,
        }
    }
}
