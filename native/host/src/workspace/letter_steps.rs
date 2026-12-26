//! The next steps in letters, each as a task that someone can add. A step that
//! someone added or dismissed does not come back while its letter still asks
//! for the same.
use super::{Records, Task, Workspace, inbox::LetterForTask};
use crate::services::digest;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use togle_session::{
    InboxItem, InboxTarget, InboxUpdateRef, LetterSuggestion, ServiceRows, TASK_TITLE_LIMIT,
};

const GONE: &str = "Suggestion changed. Check its source and try again.";
/// Only the steps of the latest reports are looked up.
const MAX_DECIDED: usize = 20_000;

/// What someone decided, by the agent that found the letter.
#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub(super) struct Decided {
    job: u64,
    step: String,
}

impl Decided {
    pub(super) fn of(&self, job: u64) -> bool {
        self.job == job
    }
}

/// A letter that asks for something.
struct Step {
    suggestion: LetterSuggestion,
    target: InboxTarget,
    /// The task that someone made of the letter.
    task: Option<u64>,
    /// Nobody took care of the letter yet.
    open: bool,
    urgent: bool,
    at: i64,
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Names the step of this letter. A letter without a thread goes by its title.
fn name(job: u64, item: &InboxItem, text: &str) -> Result<String> {
    let letter = match &item.thread {
        Some(thread) => ("thread", thread),
        None => ("title", &item.title),
    };
    let words = serde_json::to_string(&(job, letter, text))?;
    Ok(digest("letter-step", &words))
}

impl Records {
    fn decided(&self, step: &str) -> bool {
        let mut decided = self.inbox.notes.decided.iter();
        decided.any(|one| one.step == step)
    }

    fn decide(&mut self, job: u64, step: &str) {
        let decided = &mut self.inbox.notes.decided;
        decided.retain(|one| one.step != step);
        decided.push(Decided {
            job,
            step: step.into(),
        });
        let excess = decided.len().saturating_sub(MAX_DECIDED);
        decided.drain(..excess);
    }
}

impl Workspace {
    fn letter_steps(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        for (job, report) in self.service_snapshots() {
            let service = job.schedule.service.filter(|service| service.is_inbox());
            let (Some(service), ServiceRows::Inbox { items }) = (service, &report.rows) else {
                continue;
            };
            let notes = self.letter_notes(report).into_iter();
            for (index, (item, (_, task))) in items.iter().zip(notes).enumerate() {
                let text = one_line(&item.next);
                let Ok(id) = name(job.id, item, &text) else {
                    continue;
                };
                if text.is_empty() {
                    continue;
                }
                let update = InboxUpdateRef {
                    job: job.id,
                    checked_at: report.updated_at,
                    published_run: report.published_run,
                    index,
                    version: item.state_version,
                };
                steps.push(Step {
                    target: InboxTarget {
                        job: job.id,
                        version: job.version,
                        update: Some(update),
                    },
                    task,
                    open: !item.handled,
                    urgent: item.urgent,
                    at: item.received.unwrap_or(report.updated_at),
                    suggestion: LetterSuggestion {
                        id,
                        text: text.chars().take(TASK_TITLE_LIMIT).collect(),
                        letter: one_line(&item.title),
                        sender: item.sender.as_deref().map(one_line),
                        due: item.due.as_deref().map(one_line),
                        service,
                        account: self.records.job_account(job.id),
                        thread: item.thread.clone(),
                        update,
                    },
                });
            }
        }
        steps
    }

    /// The steps that nobody decided on, the urgent ones and then the latest
    /// first.
    pub fn letter_suggestions(&self) -> Vec<LetterSuggestion> {
        let mut steps = self.letter_steps();
        steps.retain(|step| {
            step.open && step.task.is_none() && !self.records.decided(&step.suggestion.id)
        });
        steps.sort_by_key(|step| (!step.urgent, Reverse(step.at)));
        steps.into_iter().map(|step| step.suggestion).collect()
    }

    /// Makes a task of the step, or drops it. A second request finds the first
    /// task.
    pub fn resolve_letter_suggestion(&mut self, id: &str, add: bool) -> Result<Option<Task>> {
        let mut steps = self.letter_steps().into_iter();
        let step = steps.find(|step| step.suggestion.id == id).context(GONE)?;
        if let Some(task) = step.task.filter(|_| add) {
            let mut tasks = self.records.tasks.iter();
            let task = tasks.find(|row| row.id == task).cloned();
            return Ok(task.map(|task| self.with_links(task)));
        }
        let decided = self.records.decided(id);
        if decided && !add && step.task.is_none() {
            return Ok(None);
        }
        ensure!(step.open && !decided && step.task.is_none(), GONE);
        let job = step.target.job;
        let mut records = self.records.clone();
        records.decide(job, id);
        if !add {
            self.replace(records)?;
            return Ok(None);
        }
        let LetterForTask {
            channel, account, ..
        } = self.letter_for_task(step.target)?.context(GONE)?;
        let task = Self::insert_task(
            &mut records,
            Task {
                id: 0,
                version: 1,
                title: step.suggestion.text,
                notes: format!("Inbox follow-up: {}", step.suggestion.letter),
                done: false,
                updated_at: None,
                sessions: Vec::new(),
                links_version: None,
                account,
            },
        )?;
        records.inbox.link(channel, job, task.id);
        self.replace(records)?;
        Ok(Some(task))
    }
}

#[cfg(test)]
mod tests {
    use super::super::inbox::tests::{fixture, publish, target};
    use super::*;

    fn texts(workspace: &Workspace) -> Vec<String> {
        let rows = workspace.letter_suggestions().into_iter();
        rows.map(|row| row.text).collect()
    }

    #[test]
    fn a_step_becomes_one_task_and_does_not_come_back() -> Result<()> {
        let (root, mut workspace, job) = fixture()?;
        let rows = [
            ("a", "Send  the\nnotes"),
            ("b", "Book the room"),
            ("c", " "),
        ];
        publish(&mut workspace, job, &rows)?;
        assert_eq!(texts(&workspace), ["Send the notes", "Book the room"]);
        let first = workspace.letter_suggestions().remove(0);
        let added = workspace.resolve_letter_suggestion(&first.id, true)?;
        let added = added.context("missing task")?;
        assert_eq!(added.title, "Send the notes");
        assert_eq!(added.notes, "Inbox follow-up: Status");
        let again = workspace.resolve_letter_suggestion(&first.id, true)?;
        assert_eq!(again.map(|task| task.id), Some(added.id));
        assert!(
            workspace
                .resolve_letter_suggestion(&first.id, false)
                .is_err()
        );
        assert_eq!(workspace.tasks().len(), 1);
        // The letter itself shows the task, so nobody makes a second one.
        let letter = workspace.inbox_discussion(target(&workspace, job, Some(0)))?;
        assert_eq!(letter.task, Some(added.id));

        // Removing the task does not bring the idea back, and neither does the
        // next check or a restart.
        workspace.remove_task(added.id, added.version, None)?;
        publish(&mut workspace, job, &rows)?;
        let workspace = Workspace::open(root.path())?;
        assert_eq!(texts(&workspace), ["Book the room"]);
        Ok(())
    }

    #[test]
    fn a_dismissed_step_stays_away_until_the_letter_asks_for_something_else() -> Result<()> {
        let (_root, mut workspace, job) = fixture()?;
        publish(
            &mut workspace,
            job,
            &[("a", "Send the notes"), ("", "Reply")],
        )?;
        for row in workspace.letter_suggestions() {
            workspace.resolve_letter_suggestion(&row.id, false)?;
            assert!(
                workspace
                    .resolve_letter_suggestion(&row.id, false)?
                    .is_none()
            );
            assert!(workspace.resolve_letter_suggestion(&row.id, true).is_err());
        }
        publish(
            &mut workspace,
            job,
            &[("", "Reply"), ("a", "Send the notes")],
        )?;
        assert!(texts(&workspace).is_empty());
        publish(&mut workspace, job, &[("a", "Send the summary")])?;
        assert_eq!(texts(&workspace), ["Send the summary"]);
        assert!(workspace.tasks().is_empty());
        Ok(())
    }

    #[test]
    fn a_letter_that_is_done_or_has_a_task_suggests_nothing() -> Result<()> {
        let (_root, mut workspace, job) = fixture()?;
        publish(
            &mut workspace,
            job,
            &[("a", "Send the notes"), ("b", "Book the room")],
        )?;
        let first = workspace.letter_suggestions().remove(0);
        let done = target(&workspace, job, Some(0)).update.context("letter")?;
        workspace.set_inbox_handled(done, true)?;
        assert_eq!(texts(&workspace), ["Book the room"]);
        assert!(
            workspace
                .resolve_letter_suggestion(&first.id, true)
                .is_err()
        );
        let letter = target(&workspace, job, Some(1));
        let revision = workspace.inbox_discussion(letter)?.revision;
        workspace.create_inbox_task(letter, &revision, None)?;
        assert!(texts(&workspace).is_empty());
        Ok(())
    }
}
