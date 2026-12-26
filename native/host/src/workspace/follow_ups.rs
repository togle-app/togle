use super::Workspace;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BTreeSet;
use togle_session::{AddedFollowUp, Meeting, MeetingRecap, Task, TaskSuggestion};

/// So many suggestions show at once, those of the latest meetings first. The
/// others follow when someone decided about these.
const SHOWN: usize = 300;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct FollowUp {
    id: u64,
    pub(super) text: String,
    state: FollowUpState,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FollowUpState {
    Suggested,
    Dismissed,
    Added(u64),
}

impl Workspace {
    pub(super) fn pending_follow_ups(&self, meeting: u64) -> impl Iterator<Item = &FollowUp> {
        self.records
            .meeting_follow_ups
            .get(&meeting)
            .into_iter()
            .flatten()
            .filter(|row| row.state == FollowUpState::Suggested)
    }

    /// The follow-ups of a meeting that went to a task.
    pub(super) fn added_follow_ups(&self, meeting: u64) -> Vec<AddedFollowUp> {
        let rows = self.records.meeting_follow_ups.get(&meeting);
        let rows = rows.into_iter().flatten();
        rows.filter_map(|row| match row.state {
            FollowUpState::Added(task) => Some(AddedFollowUp {
                text: row.text.clone(),
                task,
            }),
            _ => None,
        })
        .collect()
    }

    pub fn task_suggestions(&self) -> Vec<TaskSuggestion> {
        let mut rows: Vec<_> = self
            .records
            .meetings
            .iter()
            .filter_map(|meeting| meeting.recap.as_ref().map(|recap| (meeting, recap.at)))
            .collect();
        rows.sort_by_key(|(meeting, at)| (Reverse(*at), Reverse(meeting.id)));
        rows.into_iter()
            .flat_map(|(meeting, _)| {
                let account = self.records.calendar_account(meeting.calendar.as_ref());
                self.pending_follow_ups(meeting.id)
                    .map(move |row| TaskSuggestion {
                        id: row.id,
                        meeting: meeting.id,
                        meeting_title: meeting.title.clone(),
                        text: row.text.clone(),
                        account: Some(account),
                    })
            })
            .take(SHOWN)
            .collect()
    }

    pub fn save_meeting_recap(
        &mut self,
        id: u64,
        version: u64,
        text: String,
        follow_ups: Vec<String>,
        at: i64,
    ) -> Result<Meeting> {
        let text = text.trim();
        ensure!(
            !text.is_empty()
                && text.chars().count() <= 6_000
                && text
                    .chars()
                    .all(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t')),
            "Enter a recap of up to 6,000 characters"
        );
        let lines = reviewed_lines(follow_ups)?;
        let mut records = self.records.clone();
        let meeting = records
            .meetings
            .iter_mut()
            .find(|meeting| meeting.id == id)
            .context("Unknown meeting")?;
        ensure!(
            meeting.version == version,
            "This meeting changed. Reopen the recap to review the current notes."
        );
        meeting.version = meeting
            .version
            .checked_add(1)
            .context("Meeting version overflow")?;
        meeting.recap = Some(MeetingRecap {
            text: text.into(),
            at,
            ..MeetingRecap::default()
        });

        let previous = records.meeting_follow_ups.entry(id).or_default();
        let mut pending = Vec::new();
        for text in lines {
            let key = text.to_lowercase();
            if let Some(index) = previous
                .iter()
                .position(|row| row.text.to_lowercase() == key)
            {
                if previous[index].state == FollowUpState::Suggested {
                    let mut row = previous.remove(index);
                    row.text = text;
                    pending.push(row);
                }
                continue;
            }
            records.next_follow_up = records
                .next_follow_up
                .checked_add(1)
                .context("Follow-up ID overflow")?;
            pending.push(FollowUp {
                id: records.next_follow_up,
                text,
                state: FollowUpState::Suggested,
            });
        }
        previous.retain(|row| row.state != FollowUpState::Suggested);
        previous.append(&mut pending);
        self.replace(records)?;
        self.meeting(id)
    }

    pub fn resolve_task_suggestion(&mut self, id: u64, add: bool) -> Result<Option<Task>> {
        let (meeting_id, row) = self
            .records
            .meeting_follow_ups
            .iter()
            .find_map(|(meeting, rows)| {
                rows.iter()
                    .find(|row| row.id == id)
                    .map(|row| (*meeting, row))
            })
            .context("This suggestion changed. Review the current follow-ups.")?;
        match row.state {
            FollowUpState::Added(task) if add => {
                return Ok(self
                    .records
                    .tasks
                    .iter()
                    .find(|item| item.id == task)
                    .cloned()
                    .map(|task| self.with_links(task)));
            }
            FollowUpState::Dismissed if !add => return Ok(None),
            FollowUpState::Suggested => {}
            _ => anyhow::bail!("This suggestion changed. Review the current follow-ups."),
        }
        let meeting = self
            .records
            .meetings
            .iter()
            .find(|meeting| meeting.id == meeting_id)
            .context("Unknown meeting")?;
        let account = self.records.calendar_account(meeting.calendar.as_ref());
        let mut records = self.records.clone();
        let task = if add {
            Some(Self::insert_task(
                &mut records,
                Task {
                    id: 0,
                    version: 1,
                    title: row.text.clone(),
                    notes: format!("Meeting follow-up: {}", meeting.title),
                    done: false,
                    updated_at: None,
                    sessions: Vec::new(),
                    links_version: None,
                    account,
                },
            )?)
        } else {
            None
        };
        let saved = records
            .meeting_follow_ups
            .get_mut(&meeting_id)
            .and_then(|rows| rows.iter_mut().find(|row| row.id == id))
            .context("This suggestion changed. Review the current follow-ups.")?;
        saved.state = task.as_ref().map_or(FollowUpState::Dismissed, |task| {
            FollowUpState::Added(task.id)
        });
        self.replace(records)?;
        Ok(task)
    }

    /// A follow-up goes to a task that is there already, which then belongs to the meeting. It goes there once.
    #[cfg_attr(not(feature = "geni-api"), allow(dead_code))]
    pub fn link_task_suggestion(&mut self, id: u64, task: u64) -> Result<Meeting> {
        const CHANGED: &str = "This suggestion changed. Review the current follow-ups.";
        let mut records = self.records.clone();
        let mut rows = records.meeting_follow_ups.iter_mut();
        let (meeting, row) = rows
            .find_map(|(meeting, rows)| Some((*meeting, rows.iter_mut().find(|row| row.id == id)?)))
            .context(CHANGED)?;
        if row.state == FollowUpState::Added(task) {
            return self.meeting(meeting);
        }
        ensure!(row.state == FollowUpState::Suggested, CHANGED);
        row.state = FollowUpState::Added(task);
        super::planner::set_task(&mut records, meeting, task, true)?;
        self.replace(records)?;
        self.meeting(meeting)
    }
}

fn reviewed_lines(lines: Vec<String>) -> Result<Vec<String>> {
    const INVALID: &str = "Enter up to 20 follow-ups of 300 characters each, one per line";
    ensure!(lines.len() <= 20, INVALID);
    let mut known = BTreeSet::new();
    let mut reviewed = Vec::new();
    for line in lines {
        ensure!(
            line.chars().all(|ch| !ch.is_control() || ch == '\t'),
            INVALID
        );
        let text = line.split_whitespace().collect::<Vec<_>>().join(" ");
        ensure!(!text.is_empty() && text.chars().count() <= 300, INVALID);
        if known.insert(text.to_lowercase()) {
            reviewed.push(text);
        }
    }
    Ok(reviewed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewed_recap_suggestions_add_once_and_stay_dismissed_after_restart() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let meeting = workspace.save_meeting(None, None, "Launch review".into(), None, None)?;
        assert!(workspace.task_suggestions().is_empty());
        let saved = workspace.save_meeting_recap(
            meeting.id,
            meeting.version,
            "The team agreed on the launch checklist.".into(),
            vec![
                "Review the checklist".into(),
                " review   THE checklist ".into(),
                "Confirm the release date".into(),
            ],
            10,
        )?;
        let suggestions = workspace.task_suggestions();
        assert_eq!(suggestions.len(), 2);
        assert_eq!(suggestions[0].meeting_title, "Launch review");
        assert_eq!(
            saved.recap.as_ref().unwrap().follow_ups,
            ["Review the checklist", "Confirm the release date"]
        );
        assert!(workspace.meetings()[0].recap.is_none());
        assert!(
            workspace
                .save_meeting_recap(meeting.id, meeting.version, "Stale".into(), Vec::new(), 11)
                .is_err()
        );

        let added = workspace
            .resolve_task_suggestion(suggestions[0].id, true)?
            .unwrap();
        let repeated = workspace
            .resolve_task_suggestion(suggestions[0].id, true)?
            .unwrap();
        assert_eq!(added.id, repeated.id);
        assert_eq!(added.notes, "Meeting follow-up: Launch review");
        assert!(
            workspace
                .resolve_task_suggestion(suggestions[1].id, false)?
                .is_none()
        );
        assert!(
            workspace
                .resolve_task_suggestion(suggestions[1].id, true)
                .is_err()
        );

        let mut workspace = Workspace::open(root.path())?;
        assert_eq!(workspace.tasks().len(), 1);
        assert!(workspace.task_suggestions().is_empty());
        let recap = workspace.save_meeting_recap(
            meeting.id,
            saved.version,
            "Reviewed again".into(),
            vec![
                "REVIEW THE CHECKLIST".into(),
                "Confirm the release date".into(),
                "Update the launch notes".into(),
            ],
            12,
        )?;
        assert_eq!(recap.recap.unwrap().follow_ups, ["Update the launch notes"]);
        let pending = workspace.task_suggestions();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].text, "Update the launch notes");
        assert_eq!(workspace.tasks().len(), 1);

        // It goes to the task that is there, once, and that task then belongs to the meeting.
        assert!(workspace.link_task_suggestion(pending[0].id, 99).is_err());
        assert_eq!(workspace.task_suggestions().len(), 1);
        let linked = workspace.link_task_suggestion(pending[0].id, added.id)?;
        assert_eq!(linked.tasks, [added.id]);
        let recap = linked.recap.as_ref().unwrap();
        assert!(recap.follow_ups.is_empty());
        let texts: Vec<_> = recap.added.iter().map(|row| row.text.as_str()).collect();
        assert_eq!(texts, ["Review the checklist", "Update the launch notes"]);
        let again = workspace.link_task_suggestion(pending[0].id, added.id)?;
        assert_eq!(again.version, linked.version);
        assert_eq!(workspace.tasks().len(), 1);
        Ok(())
    }
}
