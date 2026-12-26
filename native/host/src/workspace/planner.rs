//! Meetings that the person creates, moves, renames and cancels on this computer.
//!
//! Everything private to a meeting stays when it leaves its calendar: the brief, the chat, sources and the recap. Only
//! `delete_meeting` removes them, after the person confirmed that.
use super::Workspace;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use togle_session::Meeting;
use togle_session::planner::direct::{DirectEvent, DirectLink};
use togle_session::planner::{Draft, Keeper};

/// Preparations without a time that nobody used are easy to forget.
const MOST_UNSCHEDULED: usize = 100;
pub(super) const MOST_MEETINGS: usize = 2_000;
const MOST_TASKS: usize = 40;
const MOST_ACCOUNTS: usize = 64;

pub(crate) const CHANGED: &str = "This meeting changed. Open the latest version.";

/// The agent accounts that the person allowed for one calendar. They end with the account behind the calendar.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Access {
    binding: String,
    accounts: Vec<String>,
}

/// What Geni learns about the meeting itself.
pub(super) fn invitation(meeting: &Meeting) -> String {
    let mut text = format!("Meeting: {}\n", meeting.title);
    if let Some(start) = meeting
        .starts_at
        .and_then(|start| chrono::DateTime::from_timestamp(start, 0))
    {
        let zone = super::zone();
        text.push_str(&format!(
            "When: {} ({zone}), {} minutes\n",
            start.with_timezone(&zone).format("%A, %B %-d, %Y %H:%M"),
            meeting.length()
        ));
    }
    if !meeting.guests.is_empty() {
        text.push_str(&format!("Guests: {}\n", meeting.guests.join(", ")));
    }
    if !meeting.agenda.is_empty() {
        text.push_str(&format!("Agenda: {}\n", meeting.agenda));
    }
    text
}

impl Workspace {
    /// A new meeting, or a reviewed change of the version that the person saw. `link` is the event of a connected
    /// calendar after the service confirmed it.
    pub fn plan_meeting(
        &mut self,
        existing: Option<(u64, u64)>,
        draft: Draft,
        link: Option<DirectLink>,
        now: i64,
    ) -> Result<Meeting> {
        // The service already has an event with a link, so nothing here may refuse it.
        if link.is_none() {
            if let Some(problem) = draft.problem(now) {
                anyhow::bail!(problem);
            }
            ensure!(
                draft.keeper == Keeper::Togle,
                "Connect this calendar first."
            );
        }
        let draft = draft.tidy();
        let mut records = self.records.clone();
        let Some((id, version)) = existing else {
            let unscheduled = |meeting: &&Meeting| {
                meeting.starts_at.is_none() && meeting.calendar.is_none() && !meeting.cancelled
            };
            ensure!(
                draft.start.is_some()
                    || records.meetings.iter().filter(unscheduled).count() < MOST_UNSCHEDULED,
                "Remove an unused preparation first."
            );
            ensure!(
                records.meetings.len() < MOST_MEETINGS,
                "This workspace has reached its meeting limit. Delete meetings you no longer need."
            );
            records.next_meeting += 1;
            let meeting = Meeting {
                minutes: Some(draft.minutes),
                direct: link,
                guests: draft.guests,
                agenda: draft.agenda.unwrap_or_default(),
                request: draft.request,
                ..Meeting::new(records.next_meeting, draft.title, draft.start)
            };
            records.meetings.push(meeting.clone());
            self.replace(records)?;
            return Ok(meeting);
        };
        let meeting = records
            .meetings
            .iter_mut()
            .find(|meeting| meeting.id == id)
            .context("This meeting no longer exists.")?;
        ensure!(meeting.version == version, CHANGED);
        ensure!(
            meeting.calendar.is_none(),
            "Change this event in its original calendar."
        );
        ensure!(
            meeting.direct.is_none() || link.is_some(),
            "Refresh the calendar before making changes."
        );
        if meeting.title != draft.title {
            // The brief was written for another title. Paired devices don't get it until it is reviewed again.
            meeting.stop_sharing();
            meeting.device_preparation = false;
            meeting.preparation_current = false;
            records.preparation_reviews.remove(&id);
        }
        meeting.title = draft.title;
        meeting.starts_at = draft.start;
        meeting.minutes = Some(draft.minutes);
        meeting.guests = draft.guests;
        meeting.cancelled = false;
        if link.is_some() {
            meeting.direct = link;
        } else if let Some(agenda) = draft.agenda {
            meeting.agenda = agenda;
        }
        meeting.version += 1;
        let saved = meeting.clone();
        self.replace(records)?;
        Ok(saved)
    }

    /// Whether a meeting on the calendar answers this request of a message.
    pub fn answered(&self, request: &str) -> bool {
        self.records
            .meetings
            .iter()
            .any(|meeting| !meeting.cancelled && meeting.request.as_deref() == Some(request))
    }

    /// Takes a meeting off the calendar. It stays under Saved when something private belongs to it.
    pub fn cancel_meeting(
        &mut self,
        id: u64,
        version: u64,
        has_talk: bool,
    ) -> Result<Option<Meeting>> {
        let mut records = self.records.clone();
        let at = records
            .meetings
            .iter()
            .position(|meeting| meeting.id == id)
            .context("This meeting no longer exists.")?;
        let meeting = &mut records.meetings[at];
        ensure!(meeting.version == version, CHANGED);
        ensure!(
            meeting.calendar.is_none(),
            "Change this event in its original calendar."
        );
        let kept = meeting.starts_at.is_some() || has_talk || meeting.has_private();
        let saved = if kept {
            detach(meeting);
            Some(meeting.clone())
        } else {
            records.meetings.remove(at);
            forget(&mut records, id);
            None
        };
        self.replace(records)?;
        Ok(saved)
    }

    /// The checks of calendars that agents read.
    pub fn calendar_jobs(&self) -> impl Iterator<Item = &togle_session::ScheduledJob> {
        self.records
            .jobs
            .iter()
            .filter(|job| job.schedule.service == Some(togle_session::Service::Calendar))
    }

    pub fn folder(&self) -> &std::path::Path {
        self.path.parent().unwrap_or(&self.path)
    }

    pub fn can_delete_meeting(&self, id: u64, version: u64) -> Result<()> {
        let meeting = self
            .records
            .meetings
            .iter()
            .find(|meeting| meeting.id == id)
            .context("This meeting no longer exists.")?;
        ensure!(meeting.version == version, CHANGED);
        ensure!(
            !meeting
                .preparation_job
                .and_then(|job| self.records.jobs.iter().find(|row| row.id == job))
                .and_then(|job| job.latest.as_ref())
                .is_some_and(|run| run.state.active()),
            "Wait until its preparation is finished."
        );
        Ok(())
    }

    /// Removes a meeting and everything private about it. Recordings are the caller's part.
    pub fn delete_meeting(&mut self, id: u64, version: u64) -> Result<()> {
        self.can_delete_meeting(id, version)?;
        let mut records = self.records.clone();
        records.meetings.retain(|meeting| meeting.id != id);
        forget(&mut records, id);
        self.replace(records)
    }

    pub fn link_meeting_task(&mut self, id: u64, task: u64, linked: bool) -> Result<Meeting> {
        let mut records = self.records.clone();
        let saved = set_task(&mut records, id, task, linked)?;
        self.replace(records)?;
        Ok(saved)
    }

    /// The private record of an event in a connected calendar. The first look at it creates the record.
    pub fn open_direct(&mut self, link: DirectLink, event: &DirectEvent) -> Result<Meeting> {
        if let Some(meeting) = self
            .records
            .meetings
            .iter()
            .find(|meeting| meeting.direct.as_ref() == Some(&link))
        {
            return self.meeting(meeting.id);
        }
        self.plan_meeting(None, event.draft(), Some(link), 0)
    }

    /// Brings the saved meetings of a connected calendar up to date. Only a complete check shows that an event is gone.
    /// A meeting with a call or a recording `has_talk`, and stays.
    pub fn follow_direct(
        &mut self,
        keeper: Keeper,
        events: &[DirectEvent],
        checked: Option<(i64, i64)>,
        has_talk: &dyn Fn(u64) -> bool,
    ) -> Result<()> {
        let mut records = self.records.clone();
        let mut gone = Vec::new();
        let mut changed = false;
        for meeting in &mut records.meetings {
            let Some(link) = meeting.direct.as_ref().filter(|link| link.keeper == keeper) else {
                continue;
            };
            if let Some(event) = events.iter().find(|event| event.id == link.event) {
                let same = meeting.title == event.title
                    && meeting.starts_at == Some(event.start)
                    && meeting.minutes == Some(event.minutes)
                    && meeting.guests == event.guests;
                if !same {
                    if meeting.title != event.title {
                        meeting.preparation_current = false;
                    }
                    meeting.title.clone_from(&event.title);
                    meeting.starts_at = Some(event.start);
                    meeting.minutes = Some(event.minutes);
                    meeting.guests.clone_from(&event.guests);
                    meeting.version += 1;
                    changed = true;
                }
                continue;
            }
            // A past meeting is out of range, not gone. It keeps its day.
            let inside = checked.is_some_and(|(from, to)| {
                meeting
                    .starts_at
                    .is_some_and(|start| (from..to).contains(&start))
            });
            if inside {
                changed = true;
                if meeting.has_private() || has_talk(meeting.id) {
                    detach(meeting);
                } else {
                    gone.push(meeting.id);
                }
            }
        }
        if !changed {
            return Ok(());
        }
        records
            .meetings
            .retain(|meeting| !gone.contains(&meeting.id));
        for id in gone {
            forget(&mut records, id);
        }
        self.replace(records)
    }

    /// The person disconnected a calendar. Its events stay there, and private preparation stays here.
    pub fn leave_direct(&mut self, keeper: Keeper, has_talk: &dyn Fn(u64) -> bool) -> Result<()> {
        let mut records = self.records.clone();
        let mut gone = Vec::new();
        for meeting in &mut records.meetings {
            if !meeting
                .direct
                .as_ref()
                .is_some_and(|link| link.keeper == keeper)
            {
                continue;
            }
            if meeting.has_private() || has_talk(meeting.id) {
                detach(meeting);
            } else {
                gone.push(meeting.id);
            }
        }
        records
            .meetings
            .retain(|meeting| !gone.contains(&meeting.id));
        for id in gone {
            forget(&mut records, id);
        }
        self.replace(records)
    }
}

impl Workspace {
    /// The accounts that may supply sources. Permission for another sign-in in the same calendar doesn't count.
    pub fn allowed_accounts(&self, calendar: &str, binding: &str) -> Vec<String> {
        self.records
            .calendar_access
            .get(calendar)
            .filter(|access| access.binding == binding)
            .map(|access| access.accounts.clone())
            .unwrap_or_default()
    }

    pub fn allow_accounts(
        &mut self,
        calendar: String,
        binding: String,
        mut accounts: Vec<String>,
    ) -> Result<()> {
        accounts.sort();
        accounts.dedup();
        ensure!(
            accounts.len() <= MOST_ACCOUNTS,
            "Choose up to 64 agent profiles."
        );
        let mut records = self.records.clone();
        if accounts.is_empty() {
            records.calendar_access.remove(&calendar);
        } else {
            records
                .calendar_access
                .insert(calendar, Access { binding, accounts });
        }
        self.replace(records)
    }

    pub fn forget_access(&mut self, calendar: &str) -> Result<()> {
        if !self.records.calendar_access.contains_key(calendar) {
            return Ok(());
        }
        let mut records = self.records.clone();
        records.calendar_access.remove(calendar);
        self.replace(records)
    }

    /// The meetings that have these words in a guest, the brief, the recap or the private chat.
    pub fn find_meetings(&self, query: &str) -> Vec<u64> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let has = |text: &str| text.to_lowercase().contains(&query);
        self.records
            .meetings
            .iter()
            .filter(|meeting| {
                has(&meeting.title)
                    || meeting.guests.iter().any(|guest| has(guest))
                    || meeting.preparation.as_deref().is_some_and(has)
                    || meeting.recap.as_ref().is_some_and(|recap| has(&recap.text))
                    || meeting.geni_history.iter().any(|row| has(&row.text))
            })
            .map(|meeting| meeting.id)
            .collect()
    }
}

fn detach(meeting: &mut Meeting) {
    meeting.guests.clear();
    meeting.direct = None;
    meeting.starts_at = None;
    meeting.cancelled = true;
    meeting.version += 1;
}

/// Links a task to a meeting, or takes it off.
pub(super) fn set_task(
    records: &mut super::Records,
    id: u64,
    task: u64,
    linked: bool,
) -> Result<Meeting> {
    ensure!(
        !linked || records.tasks.iter().any(|row| row.id == task),
        "This task is no longer in the list."
    );
    let tasks: Vec<_> = records.tasks.iter().map(|row| row.id).collect();
    let meeting = records
        .meetings
        .iter_mut()
        .find(|meeting| meeting.id == id)
        .context("This meeting no longer exists.")?;
    meeting
        .tasks
        .retain(|other| *other != task && tasks.contains(other));
    if linked {
        ensure!(
            meeting.tasks.len() < MOST_TASKS,
            "Link up to 40 tasks to one meeting."
        );
        meeting.tasks.push(task);
    }
    meeting.version += 1;
    Ok(meeting.clone())
}

fn forget(records: &mut super::Records, id: u64) {
    records.meeting_evidence.remove(&id);
    records.preparation_reviews.remove(&id);
    records.meeting_follow_ups.remove(&id);
    // The one-time job of its brief has no other place where it is shown.
    let active = |job: &togle_session::ScheduledJob| {
        job.latest.as_ref().is_some_and(|run| run.state.active())
    };
    let jobs: Vec<_> = records
        .jobs
        .iter()
        .filter(|job| job.schedule.meeting == Some(id) && !active(job))
        .map(|job| job.id)
        .collect();
    records.jobs.retain(|job| !jobs.contains(&job.id));
    for job in jobs {
        records.forget_runs(job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::GeniChatMessage;

    const NOW: i64 = 1_800_000_000;

    fn draft(title: &str, start: Option<i64>, minutes: u32) -> Draft {
        Draft {
            title: title.into(),
            start,
            minutes,
            ..Default::default()
        }
    }

    fn event(id: &str, title: &str, start: i64) -> DirectEvent {
        DirectEvent {
            id: id.into(),
            keeper: Keeper::Google,
            revision: "1".into(),
            title: title.into(),
            start,
            minutes: 45,
            guests: vec!["dana@example.com".into()],
            read_only: false,
        }
    }

    fn link(id: &str) -> DirectLink {
        DirectLink {
            keeper: Keeper::Google,
            event: id.into(),
        }
    }

    #[test]
    fn a_meeting_has_a_time_and_a_length_and_can_be_moved() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let meeting =
            workspace.plan_meeting(None, draft(" Review ", Some(NOW + 600), 45), None, NOW)?;
        assert_eq!(
            (meeting.title.as_str(), meeting.minutes),
            ("Review", Some(45))
        );
        let moved = workspace.plan_meeting(
            Some((meeting.id, meeting.version)),
            draft("Review", Some(NOW + 7_200), 30),
            None,
            NOW,
        )?;
        assert_eq!((moved.starts_at, moved.length()), (Some(NOW + 7_200), 30));
        // A second window still has the old version.
        let stale = workspace.plan_meeting(
            Some((meeting.id, meeting.version)),
            draft("Other", None, 30),
            None,
            NOW,
        );
        assert_eq!(stale.unwrap_err().to_string(), CHANGED);
        for wrong in [draft("", None, 30), draft("Late", Some(NOW - 7_200), 30)] {
            assert!(workspace.plan_meeting(None, wrong, None, NOW).is_err());
        }
        let mut invited = draft("Review", Some(NOW + 600), 30);
        invited.keeper = Keeper::Outlook;
        let refused = workspace.plan_meeting(None, invited, None, NOW);
        assert_eq!(
            refused.unwrap_err().to_string(),
            "Connect this calendar first."
        );
        let workspace = Workspace::open(root.path())?;
        assert_eq!(workspace.meetings().len(), 1);
        assert_eq!(workspace.meeting(moved.id)?.minutes, Some(30));
        Ok(())
    }

    #[test]
    fn a_new_title_needs_a_new_review_of_the_brief_and_a_new_time_does_not() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let id = workspace
            .plan_meeting(None, draft("Review", Some(NOW + 600), 30), None, NOW)?
            .id;
        let meeting = &mut workspace.records.meetings[0];
        meeting.preparation = Some("The brief".into());
        meeting.preparation_current = true;
        meeting.share_preparation = true;
        let moved = workspace.plan_meeting(
            Some((id, 1)),
            draft("Review", Some(NOW + 900), 30),
            None,
            NOW,
        )?;
        assert!(moved.preparation_current && moved.share_preparation);
        let renamed = workspace.plan_meeting(
            Some((id, 2)),
            draft("Budget", Some(NOW + 900), 30),
            None,
            NOW,
        )?;
        assert!(!renamed.preparation_current && !renamed.share_preparation);
        assert_eq!(renamed.preparation.as_deref(), Some("The brief"));
        Ok(())
    }

    #[test]
    fn cancelling_keeps_what_was_prepared_and_deleting_removes_it() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let unused = workspace.plan_meeting(None, draft("Idea", None, 30), None, NOW)?;
        assert!(workspace.cancel_meeting(unused.id, 1, false)?.is_none());
        assert!(workspace.meetings().is_empty());

        let planned =
            workspace.plan_meeting(None, draft("Review", Some(NOW + 600), 30), None, NOW)?;
        workspace.add_meeting_exchange(
            planned.id,
            "What is open?".into(),
            "The price.".into(),
            "key".into(),
            false,
        )?;
        workspace.save_meeting_recap(
            planned.id,
            planned.version,
            "We agreed".into(),
            vec!["Send the list".into()],
            NOW,
        )?;
        let version = workspace.meeting(planned.id)?.version;
        let off = workspace
            .cancel_meeting(planned.id, version, false)?
            .unwrap();
        assert!(off.cancelled && off.starts_at.is_none() && off.has_private());
        assert_eq!(off.geni_history.len(), 2);
        // It can go back on the calendar with another time.
        let back = workspace.plan_meeting(
            Some((off.id, off.version)),
            draft("Review", Some(NOW + 1_200), 30),
            None,
            NOW,
        )?;
        assert!(!back.cancelled);
        assert_eq!(workspace.find_meetings(" the PRICE"), [back.id]);
        assert_eq!(workspace.find_meetings("agreed"), [back.id]);
        assert!(workspace.find_meetings(" ").is_empty());
        // The list says what a meeting holds without the texts themselves.
        let row = &workspace.meetings()[0];
        assert!(row.recap.is_none() && row.geni_history.is_empty());
        let holds = row.holds();
        assert!(holds.recap && holds.chat && !holds.brief && row.has_private());
        assert!(workspace.delete_meeting(back.id, back.version - 1).is_err());
        assert_eq!(workspace.task_suggestions().len(), 1);
        workspace.delete_meeting(back.id, back.version)?;
        assert!(workspace.meeting(back.id).is_err());
        assert!(workspace.task_suggestions().is_empty());
        let file = std::fs::read_to_string(root.path().join("workspace.json"))?;
        assert!(!file.contains("We agreed") && !file.contains("The price."));
        // The number is not given to another meeting.
        let next = workspace.plan_meeting(None, draft("Next", None, 30), None, NOW)?;
        assert!(next.id > back.id);
        Ok(())
    }

    #[test]
    fn unused_preparations_have_a_limit_and_planned_meetings_do_not_share_it() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        for index in 0..MOST_UNSCHEDULED {
            workspace.plan_meeting(None, draft(&format!("Idea {index}"), None, 30), None, NOW)?;
        }
        let full = workspace.plan_meeting(None, draft("One more", None, 30), None, NOW);
        assert_eq!(
            full.unwrap_err().to_string(),
            "Remove an unused preparation first."
        );
        workspace.plan_meeting(None, draft("Planned", Some(NOW + 600), 30), None, NOW)?;
        Ok(())
    }

    #[test]
    fn events_of_a_connected_calendar_carry_their_private_record_along() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let first = event("a", "Review", NOW + 600);
        let meeting = workspace.open_direct(link("a"), &first)?;
        assert_eq!(workspace.open_direct(link("a"), &first)?.id, meeting.id);
        let other = workspace.open_direct(link("b"), &event("b", "Lunch", NOW + 900))?;
        workspace.records.meetings[0].geni_history = vec![GeniChatMessage {
            user: true,
            text: "Ask about the price".into(),
        }];
        // A change that the calendar did not confirm is refused.
        let refused = workspace.plan_meeting(
            Some((meeting.id, meeting.version)),
            draft("Review", Some(NOW + 600), 30),
            None,
            NOW,
        );
        assert!(refused.is_err());
        let (id, version) = (Some(meeting.id), Some(meeting.version));
        let refused = workspace.save_meeting(id, version, "Price".into(), None, None);
        assert!(refused.is_err());

        let moved = event("a", "Price review", NOW + 4_000);
        let range = Some((NOW - 86_400, NOW + 86_400));
        // Part of a check says nothing about the events it leaves out.
        workspace.follow_direct(Keeper::Google, std::slice::from_ref(&moved), None, &|_| {
            false
        })?;
        assert_eq!(workspace.meetings().len(), 2);
        let saved = workspace.meeting(meeting.id)?;
        assert_eq!(
            (saved.title.as_str(), saved.starts_at),
            ("Price review", Some(NOW + 4_000))
        );
        let version = saved.version;
        workspace.follow_direct(Keeper::Google, &[moved], range, &|_| false)?;
        assert_eq!(workspace.meeting(meeting.id)?.version, version);
        // Nothing private belonged to the lunch.
        assert!(workspace.meeting(other.id).is_err());

        workspace.leave_direct(Keeper::Outlook, &|_| false)?;
        assert!(!workspace.meeting(meeting.id)?.cancelled);
        workspace.leave_direct(Keeper::Google, &|_| false)?;
        let saved = workspace.meeting(meeting.id)?;
        assert!(saved.cancelled && saved.guests.is_empty() && saved.direct.is_none());
        assert_eq!(saved.geni_history.len(), 1);
        Ok(())
    }

    #[test]
    fn tasks_stay_linked_until_they_are_gone() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let meeting = workspace.plan_meeting(None, draft("Review", None, 30), None, NOW)?;
        let mut tasks = Vec::new();
        for title in ["Send the list", "Call Dana"] {
            tasks.push(
                workspace
                    .save_task(None, None, title.into(), String::new(), false)?
                    .id,
            );
        }
        assert!(workspace.link_meeting_task(meeting.id, 99, true).is_err());
        workspace.link_meeting_task(meeting.id, tasks[0], true)?;
        workspace.link_meeting_task(meeting.id, tasks[0], true)?;
        workspace.remove_task(tasks[0], 1, None)?;
        let saved = workspace.link_meeting_task(meeting.id, tasks[1], true)?;
        assert_eq!(saved.tasks, [tasks[1]]);
        let saved = workspace.link_meeting_task(meeting.id, tasks[1], false)?;
        assert!(saved.tasks.is_empty());
        Ok(())
    }
}
