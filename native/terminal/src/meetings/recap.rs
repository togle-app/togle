//! What stays of a meeting that is over, and what becomes of its follow-ups.
use super::{Dialog, Preparation, agenda::Key, changes::Then, live::Drafted};
use eframe::egui;
use std::collections::BTreeSet;
use togle_native_host::Client;
use togle_native_terminal::{
    pages::calendar::{
        FollowStep, FollowUp, RecapAction, RecapEdit, RecapField, RecapText, recap_edit,
    },
    theme::palette,
    view,
};
use togle_session::{
    Action, Meeting, MeetingAudio, MeetingRecap, Reply, Task, TaskSuggestion,
    planner::{PlannerCommand, PlannerResult},
};

const MOST: usize = 6_000;

/// What someone writes, from the meeting as it was then.
pub(super) struct Draft {
    meeting: u64,
    version: u64,
    typed: RecapText,
}

impl Draft {
    pub fn new(meeting: &Meeting) -> Self {
        let recap = meeting.recap.as_ref();
        Self {
            meeting: meeting.id,
            version: meeting.version,
            typed: RecapText {
                recap: recap.map_or_else(String::new, |recap| recap.text.clone()),
                tasks: recap.map_or_else(String::new, |recap| recap.follow_ups.join("\n")),
            },
        }
    }

    /// Starts with what Geni suggests.
    pub fn with(mut self, drafted: Option<&Drafted>) -> Self {
        if let Some(drafted) = drafted {
            self.typed.recap.clone_from(&drafted.text);
            self.typed.tasks = drafted.follow_ups.join("\n");
        }
        self
    }

    fn lines(&self) -> Vec<String> {
        let lines = self.typed.tasks.lines().map(str::trim);
        let lines = lines.filter(|line| !line.is_empty());
        lines.map(str::to_owned).collect()
    }

    /// Why it can't be saved now. `ready` says that a recording is finished.
    fn problem(&self, version: Option<u64>, ready: bool) -> Option<&'static str> {
        let lines = self.lines();
        let valid = lines.len() <= 20 && lines.iter().all(|line| line.chars().count() <= 300);
        if version != Some(self.version) {
            Some("This meeting changed. Reopen the recap to review the latest notes.")
        } else if self.typed.recap.chars().count() > MOST {
            Some("Shorten the recap to 6,000 characters.")
        } else if !valid {
            Some("Add up to 20 follow-ups of 300 characters each.")
        } else if !ready {
            Some("Finish recording before saving the recap.")
        } else {
            None
        }
    }
}

/// What a press on a follow-up does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    /// Opens its task.
    Open(u64),
    /// Turns the suggestion into a task, or gives it to the task that is
    /// there.
    Add { suggestion: u64, there: Option<u64> },
}

fn words(text: &str) -> BTreeSet<String> {
    let text = text.to_lowercase();
    let words = text.split(|letter: char| !letter.is_alphanumeric());
    let words = words.filter(|word| word.chars().count() > 3);
    words.map(str::to_owned).collect()
}

/// An open task that a follow-up could belong to: one of the meeting, or one
/// that shares at least two words with it.
pub(super) fn there<'a>(meeting: &Meeting, text: &str, tasks: &'a [Task]) -> Option<&'a Task> {
    let about = words(&format!("{} {text}", meeting.title));
    let open = tasks.iter().filter(|task| !task.done);
    let scored = open.filter_map(|task| {
        let common = words(&task.title).intersection(&about).count();
        let own = meeting.tasks.contains(&task.id);
        (own || common >= 2).then_some((own, common, task.id, task))
    });
    let best = scored.max_by_key(|(own, common, id, _)| (*own, *common, *id));
    best.map(|(.., task)| task)
}

/// The follow-ups that wait, then the ones that went to a task.
pub(super) fn follow_ups(
    meeting: &Meeting,
    recap: &MeetingRecap,
    suggestions: &[TaskSuggestion],
    tasks: &[Task],
) -> Vec<FollowUp> {
    let waiting = recap.follow_ups.iter().map(|text| {
        let known = suggestions.iter();
        let mut known = known.filter(|row| row.meeting == meeting.id && row.text == *text);
        FollowUp {
            text: text.clone(),
            step: match known.next() {
                Some(_) => {
                    let task = there(meeting, text, tasks);
                    FollowStep::Offer(task.map(|task| task.title.clone()))
                }
                None => FollowStep::Nothing,
            },
        }
    });
    let added = recap.added.iter().map(|row| FollowUp {
        text: row.text.clone(),
        step: if tasks.iter().any(|task| task.id == row.task) {
            FollowStep::Task("Open task".into())
        } else {
            FollowStep::Gone("Linked task unavailable on this device.".into())
        },
    });
    waiting.chain(added).collect()
}

/// What stands behind the row with this number.
pub(super) fn target(
    meeting: &Meeting,
    recap: &MeetingRecap,
    suggestions: &[TaskSuggestion],
    tasks: &[Task],
    at: usize,
) -> Option<Target> {
    let Some(text) = recap.follow_ups.get(at) else {
        let row = recap.added.get(at - recap.follow_ups.len())?;
        return Some(Target::Open(row.task));
    };
    let mut known = suggestions.iter();
    let known = known.find(|row| row.meeting == meeting.id && row.text == *text)?;
    Some(Target::Add {
        suggestion: known.id,
        there: there(meeting, text, tasks).map(|task| task.id),
    })
}

impl Preparation {
    /// Turns a follow-up into a task.
    pub(super) fn add_follow_up(&mut self, client: &mut Client, meeting: u64, suggestion: u64) {
        let action = Action::ResolveTaskSuggestion {
            id: suggestion,
            add: true,
        };
        let then = Then::FollowUp {
            suggestion,
            links: false,
        };
        let of = Key::Saved(meeting);
        self.send_change(client, of, then, move |host| host.call(action));
    }

    /// Gives a follow-up to a task that is there already, once.
    pub(super) fn link_follow_up(
        &mut self,
        client: &mut Client,
        meeting: u64,
        suggestion: u64,
        task: u64,
    ) {
        let once = self.able.reviews;
        let command = if once {
            PlannerCommand::FollowUp { suggestion, task }
        } else {
            // An older host links the task and forgets the suggestion.
            PlannerCommand::Task {
                id: meeting,
                task,
                linked: true,
            }
        };
        let then = Then::FollowUp {
            suggestion,
            links: true,
        };
        self.send_change(client, Key::Saved(meeting), then, move |host| {
            let reply = host.call(Action::Planner { command })?;
            let linked = matches!(&reply, Reply::Planner(PlannerResult::Saved(Some(_))));
            if once || !linked {
                return Ok(reply);
            }
            host.call(Action::ResolveTaskSuggestion {
                id: suggestion,
                add: false,
            })
        });
    }

    /// Saves what someone wrote. The dialog closes once the host has it.
    pub(super) fn save_recap(&mut self, client: &mut Client, draft: &Draft) {
        let action = Action::SaveMeetingRecap {
            id: draft.meeting,
            version: draft.version,
            text: draft.typed.recap.clone(),
            follow_ups: draft.lines(),
        };
        let then = Then::Recap(draft.typed.clone());
        let of = Key::Saved(draft.meeting);
        self.send_change(client, of, then, move |host| host.call(action));
    }

    /// The host has the recap. Words that someone wrote since then stay in
    /// the dialog, as a change of the recap that is saved now.
    pub(super) fn recap_saved(&mut self, id: u64, sent: &RecapText) {
        self.live.saved(id);
        self.note(id, "Recap saved");
        self.tell("Meeting recap ready");
        let version = self.meeting(id).map(|meeting| meeting.version);
        let Some(Dialog::Recap(draft)) = &mut self.dialog else {
            return;
        };
        if draft.meeting != id {
            return;
        }
        if draft.typed == *sent {
            self.dialog = None;
        } else if let Some(version) = version {
            draft.version = version;
        }
    }

    /// Returns whether the dialog stays.
    pub(super) fn show_recap(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        draft: &mut Draft,
    ) -> bool {
        let mut meetings = self.meetings.iter();
        let Some(meeting) = meetings.find(|meeting| meeting.id == draft.meeting) else {
            return false;
        };
        let audio = self.audio.as_ref().filter(|(id, _)| *id == draft.meeting);
        let ready = audio.is_some_and(|(_, audio)| MeetingAudio::can_review_recap(audio));
        let saves = self.saves_recap(draft.meeting);
        let problem = draft.problem(Some(meeting.version), ready);
        // The answer to this very change can be behind a list that has it.
        let problem = problem.filter(|_| !saves);
        let page = RecapEdit {
            title: meeting.title.clone(),
            problem: self.error.clone().or_else(|| problem.map(str::to_owned)),
            ready: problem.is_none() && !saves && !draft.typed.recap.trim().is_empty(),
            saves,
        };
        let p = palette(&ctx.style().visuals);
        let focused = ctx.memory(egui::Memory::focused);
        let fields = [RecapField::Recap, RecapField::Tasks];
        let focused = fields.into_iter().find(|one| Some(one.id()) == focused);
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = egui::Id::new("meeting-recap");
        let dialog = recap_edit(p, &page, &mut draft.typed, focused, app);
        let seen = view::dialog(ctx, id, narrow, dialog);
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                RecapAction::Close => {
                    self.error = None;
                    return false;
                }
                RecapAction::Save => self.save_recap(client, draft),
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::AddedFollowUp;

    fn task(id: u64, title: &str) -> Task {
        serde_json::from_value(serde_json::json!({
            "id": id, "version": 1, "title": title, "notes": "", "done": false
        }))
        .unwrap()
    }

    fn meeting() -> Meeting {
        let mut meeting = Meeting::new(7, "Storefront release".into(), Some(0));
        meeting.recap = Some(MeetingRecap {
            text: "We ship on Friday.".into(),
            at: 0,
            follow_ups: vec!["Confirm the final CSV export with Leo".into()],
            added: vec![AddedFollowUp {
                text: "Tell the team".into(),
                task: 3,
            }],
        });
        meeting
    }

    #[test]
    fn a_recap_is_saved_once_and_newer_words_stay() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| {
            let mut saved = meeting();
            saved.version = 5;
            Some(Reply::Meeting(saved))
        });
        let (mut client, _window) = host.client();
        let mut page = Preparation {
            meetings: vec![meeting()],
            ..Default::default()
        };
        let mut draft = Draft::new(&meeting());
        page.save_recap(&mut client, &draft);
        assert!(page.saves_recap(7) && page.has_unfinished_input());
        draft.typed.recap.push_str(" Leo tells the team.");
        page.dialog = Some(Dialog::Recap(draft));
        host.hold(false);
        Held::until(|| {
            page.settle_changes(&mut client);
            page.changes.is_empty().then_some(())
        });
        let Some(Dialog::Recap(draft)) = page.dialog.take() else {
            panic!("the words are gone");
        };
        assert_eq!(draft.version, 5);
        assert!(draft.typed.recap.ends_with("Leo tells the team."));
        assert_eq!(host.asked(), ["SaveMeetingRecap"]);
        // Without new words the dialog is done.
        page.dialog = Some(Dialog::Recap(Draft::new(&meeting())));
        page.recap_saved(7, &Draft::new(&meeting()).typed);
        assert!(page.dialog.is_none());
    }

    #[test]
    fn a_follow_up_becomes_one_task() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| {
            let task = Some(task(5, "Confirm the CSV export"));
            Some(Reply::TaskSuggestionResolved { task })
        });
        let (mut client, _window) = host.client();
        let meeting = meeting();
        let text = meeting.recap.as_ref().unwrap().follow_ups[0].clone();
        let mut page = Preparation {
            suggestions: vec![TaskSuggestion {
                id: 11,
                meeting: 7,
                meeting_title: String::new(),
                text: text.clone(),
                account: None,
            }],
            meetings: vec![meeting],
            ..Default::default()
        };
        page.add_follow_up(&mut client, 7, 11);
        page.add_follow_up(&mut client, 7, 11);
        assert_eq!(page.joins(7, &text), Some("Adding to Tasks…"));
        host.hold(false);
        Held::until(|| {
            page.settle_changes(&mut client);
            page.changes.is_empty().then_some(())
        });
        assert_eq!(page.joins(7, &text), None);
        assert!(page.suggestions.is_empty());
        assert_eq!(host.asked(), ["ResolveTaskSuggestion"]);
    }

    #[test]
    fn a_follow_up_goes_to_one_task_and_then_opens_it() {
        let meeting = meeting();
        let recap = meeting.recap.clone().unwrap();
        let suggestions = [TaskSuggestion {
            id: 11,
            meeting: 7,
            meeting_title: String::new(),
            text: recap.follow_ups[0].clone(),
            account: None,
        }];
        let tasks = [
            task(3, "Tell the team"),
            task(4, "Fix the CSV export dates"),
            task(5, "Update the storefront release export"),
        ];
        let rows = follow_ups(&meeting, &recap, &suggestions, &tasks);
        // Two words in common are not enough when another task has three.
        let release = "Update the storefront release export".to_owned();
        assert_eq!(rows[0].step, FollowStep::Offer(Some(release)));
        assert_eq!(rows[1].step, FollowStep::Task("Open task".into()));
        let at = |at| target(&meeting, &recap, &suggestions, &tasks, at);
        let there = Some(5);
        let suggestion = 11;
        assert_eq!(at(0), Some(Target::Add { suggestion, there }));
        assert_eq!((at(1), at(2)), (Some(Target::Open(3)), None));

        // Without its task or its suggestion there is nothing to press.
        let rows = follow_ups(&meeting, &recap, &[], &tasks[1..2]);
        assert_eq!(rows[0].step, FollowStep::Nothing);
        assert!(matches!(rows[1].step, FollowStep::Gone(_)));
        assert_eq!(target(&meeting, &recap, &[], &tasks, 0), None);
        let rows = follow_ups(&meeting, &recap, &suggestions, &tasks[..2]);
        assert_eq!(rows[0].step, FollowStep::Offer(None));
    }

    #[test]
    fn a_recap_waits_for_the_recording_and_keeps_to_its_limits() {
        let meeting = meeting();
        let mut draft = Draft::new(&meeting);
        assert_eq!(draft.lines(), ["Confirm the final CSV export with Leo"]);
        let version = Some(meeting.version);
        assert_eq!(draft.problem(version, true), None);
        assert!(draft.problem(version, false).unwrap().contains("recording"));
        assert!(draft.problem(Some(9), true).unwrap().contains("changed"));
        draft.typed.tasks = "a\n".repeat(21);
        assert!(
            draft
                .problem(version, true)
                .unwrap()
                .contains("20 follow-ups")
        );
        draft.typed.tasks = "a".repeat(301);
        assert!(draft.problem(version, true).is_some());
        draft.typed.tasks.clear();
        draft.typed.recap = "a".repeat(MOST + 1);
        assert!(draft.problem(version, true).unwrap().contains("6,000"));
    }
}
