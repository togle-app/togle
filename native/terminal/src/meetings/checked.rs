//! The result of a coding session that private answers in a meeting can use.
//! Someone sees what it says before the meeting starts, and the host looks
//! again at every question whether the meeting may still use it.
use super::{Preparation, recap::there};
use crate::launcher::refresh::Course;
use togle_native_host::Client;
use togle_session::{
    Action, Meeting, MeetingSourceId, Reply, Task,
    planner::{
        PlannerCommand, PlannerResult,
        sources::{SourceChoice, SourceKind, SourceList},
    },
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Checked {
    pub session: u64,
    /// The task that it works on, or else its own name.
    pub title: String,
    /// What it says now.
    pub says: String,
}

impl Checked {
    fn of(choice: &SourceChoice, title: &str) -> Option<Self> {
        let MeetingSourceId::Agent(session) = choice.id else {
            return None;
        };
        Some(Self {
            session,
            title: title.trim().to_owned(),
            says: choice.summary.trim().to_owned(),
        })
    }
}

/// One result, or nothing when no session clearly belongs to the meeting: the
/// last session that someone chose for it, or else the last one of its task.
fn belongs(meeting: &Meeting, list: &SourceList, tasks: &[Task]) -> Option<Checked> {
    let coding = |choice: &&SourceChoice| choice.kind == SourceKind::Coding;
    let latest = |rows: Vec<&SourceChoice>| {
        let mut rows = rows;
        rows.sort_by_key(|choice| choice.at);
        rows.pop().cloned()
    };
    let choices = || list.choices.iter().filter(coding);
    let chosen = choices().filter(|choice| list.selected.contains(&choice.id));
    if let Some(choice) = latest(chosen.collect()) {
        return Checked::of(&choice, &choice.title);
    }
    let task = there(meeting, "", tasks)?;
    let own = |choice: &&SourceChoice| match choice.id {
        MeetingSourceId::Agent(session) => task.sessions.contains(&session),
        MeetingSourceId::Inbox(_) => false,
    };
    let choice = latest(choices().filter(own).collect())?;
    Checked::of(&choice, &task.title)
}

fn sources_of(host: &mut Client, id: u64) -> Option<SourceList> {
    let command = PlannerCommand::Sources { id };
    match host.call(Action::Planner { command }) {
        Ok(Reply::Planner(PlannerResult::Sources(list))) => Some(list),
        _ => None,
    }
}

/// The sources and the tasks that a result can come from.
pub(super) type Finds = Course<Option<(SourceList, Vec<Task>)>>;

impl Preparation {
    /// Looks for the result that someone can share with a meeting before it
    /// starts. The dialog is there already.
    pub(super) fn find_checked(&self, client: &mut Client, id: u64) -> Option<Finds> {
        let able = self.able.planner && client.supports_meeting_results();
        able.then(|| {
            Course::read(client, move |host| {
                let list = sources_of(host, id)?;
                // Without the tasks, a session that someone chose still counts.
                let tasks = match host.call(Action::Tasks) {
                    Ok(Reply::Tasks(tasks)) => tasks,
                    _ => Vec::new(),
                };
                Some((list, tasks))
            })
        })
    }

    /// What came of it, once.
    pub(super) fn found_checked(
        &self,
        client: &Client,
        finds: &mut Option<Finds>,
        id: Option<u64>,
    ) -> Option<Checked> {
        let end = finds.as_ref()?.take(client)?;
        *finds = None;
        let (list, tasks) = end.ok()??;
        belongs(self.meeting(id?)?, &list, &tasks)
    }

    /// Whether the meeting may still use it.
    pub(super) fn still_shared(&self, client: &mut Client, id: u64, one: &Checked) -> bool {
        if !self.able.planner || !client.supports_meeting_results() {
            return false;
        }
        let list = sources_of(client, id);
        let source = MeetingSourceId::Agent(one.session);
        list.is_some_and(|list| list.choices.iter().any(|choice| choice.id == source))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(session: u64, title: &str, at: i64) -> SourceChoice {
        SourceChoice {
            id: MeetingSourceId::Agent(session),
            kind: SourceKind::Coding,
            provider: None,
            title: title.into(),
            detail: String::new(),
            summary: format!("Agent: {title} is done."),
            at,
            version: String::new(),
        }
    }

    fn task(id: u64, title: &str, sessions: &[u64]) -> Task {
        serde_json::from_value(serde_json::json!({
            "id": id, "version": 1, "title": title, "notes": "", "done": false, "sessions": sessions
        }))
        .unwrap()
    }

    #[test]
    fn only_a_session_that_belongs_to_the_meeting_is_offered() {
        let mut meeting = Meeting::new(3, "Friday release review".into(), None);
        let mut list = SourceList {
            meeting: 3,
            version: 1,
            choices: vec![
                choice(7, "Run the checks", 20),
                choice(8, "Run them again", 30),
                choice(9, "Other work", 40),
            ],
            selected: Vec::new(),
        };
        let tasks = [
            task(1, "Friday release", &[7, 8]),
            task(2, "Release notes", &[9]),
        ];
        let found = |meeting: &Meeting, list: &SourceList| {
            belongs(meeting, list, &tasks).map(|one| (one.session, one.title))
        };
        assert_eq!(found(&meeting, &list), Some((8, "Friday release".into())));
        // A session that someone chose for the meeting goes first.
        list.selected = vec![MeetingSourceId::Agent(9)];
        assert_eq!(found(&meeting, &list), Some((9, "Other work".into())));
        // Without a task that fits, nothing is guessed.
        list.selected.clear();
        meeting.title = "Team standup".into();
        assert_eq!(found(&meeting, &list), None);
        meeting.tasks = vec![2];
        assert_eq!(found(&meeting, &list), Some((9, "Release notes".into())));
        list.choices.pop();
        assert_eq!(found(&meeting, &list), None);
    }
}
