//! The changes of meetings that are on their way. A quick host answers in the
//! frame of the press. The answer of a slow one counts for its meeting later,
//! whatever the window shows by then.
use super::{Dialog, Preparation, agenda::Key};
use crate::launcher::refresh::Course;
use std::io;
use togle_native_host::Client;
use togle_native_terminal::pages::calendar::{MeetingAction, RecapText};
use togle_session::{Action, Meeting, Reply, planner::PlannerResult};

const BUSY: &str = "Togle is still saving the last change of this meeting. Try again soon.";

/// What someone changes, and what follows once the host has it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Then {
    /// An event gets a record of its own. An open one goes on with that.
    Kept,
    /// The same for something that someone wants to do with the event.
    Act(MeetingAction),
    /// Whether paired devices can ask for a brief.
    Devices(bool),
    /// Whether paired devices read the brief.
    Share(bool),
    /// The recap as someone wrote it.
    Recap(RecapText),
    /// A follow-up becomes a task, or goes to one that is there already.
    FollowUp { suggestion: u64, links: bool },
    /// This recording goes.
    Removal(u64),
    /// What a brief is made from. The brief can follow at once.
    Sources { prepares: bool },
}

/// Each meeting has one of these at a time: the host refuses a change of a
/// version that is not the last one.
pub(super) struct Change {
    of: Key,
    then: Then,
    course: Course<io::Result<Reply>>,
}

/// Something that waited for the record of an event. The page goes on with it
/// when the meeting still shows.
pub(super) struct Wish {
    of: Key,
    id: u64,
    action: MeetingAction,
    /// The page did not take it, so something else shows by now.
    passed: bool,
}

impl Then {
    /// Follow-ups go to their tasks one beside the other.
    fn beside(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::FollowUp { suggestion, .. },
                Self::FollowUp {
                    suggestion: other, ..
                },
            ) => suggestion != other,
            _ => false,
        }
    }

    /// What happens now, for the page of the meeting.
    fn words(&self) -> Option<&'static str> {
        Some(match self {
            Self::Act(_) => "Opening this event…",
            Self::Share(true) => "Sharing the excerpt…",
            Self::Share(false) => "Making the brief private…",
            Self::Sources { .. } => "Saving the sources…",
            Self::Kept
            | Self::Devices(_)
            | Self::Recap(_)
            | Self::FollowUp { .. }
            | Self::Removal(_) => return None,
        })
    }

    /// The host did something else than it was asked for.
    fn failed(&self, of: &Key) -> &'static str {
        match self {
            Self::Kept | Self::Act(_) if matches!(of, Key::Direct(_)) => {
                "Could not open this calendar event."
            }
            Self::Kept | Self::Act(_) | Self::Devices(_) | Self::Share(_) | Self::Recap(_) => {
                "Could not update the meeting."
            }
            Self::FollowUp { links: true, .. } => "Could not link this follow-up. Try again.",
            Self::FollowUp { .. } => "Could not add this follow-up to Tasks.",
            Self::Removal(_) => self.unconfirmed(),
            Self::Sources { .. } => "Could not save the sources. Try again.",
        }
    }

    /// The host may have it, but its answer never came.
    fn unconfirmed(&self) -> &'static str {
        match self {
            Self::Kept | Self::Act(_) => "Togle did not confirm this event. Open it again.",
            Self::Devices(_) | Self::Share(_) => {
                "Togle did not confirm this change. Check the meeting before you try again."
            }
            Self::Recap(_) => {
                "Togle did not confirm the recap. Check the meeting before you save it again."
            }
            Self::FollowUp { .. } => {
                "Togle did not confirm this follow-up. Check Tasks before you try again."
            }
            Self::Removal(_) => {
                "The removal is unconfirmed. Check the recording before you try again."
            }
            Self::Sources { .. } => {
                "Togle did not confirm the sources. Check the meeting before you save them again."
            }
        }
    }

    /// The meeting as it is now when the host says so, or what went wrong.
    pub(super) fn read(
        &self,
        of: &Key,
        reply: io::Result<Reply>,
    ) -> Result<Option<Meeting>, String> {
        let Ok(reply) = reply else {
            return Err(self.unconfirmed().into());
        };
        let failed = || Err(self.failed(of).to_owned());
        match reply {
            Reply::Error(error) => Err(error),
            Reply::Meeting(meeting) => match (self, of) {
                (Self::FollowUp { .. } | Self::Removal(_), _) | (_, Key::Direct(_)) => failed(),
                _ => Ok(Some(meeting)),
            },
            Reply::Planner(PlannerResult::Saved(Some(meeting))) => match (self, of) {
                (Self::Sources { .. }, _) => Ok(Some(*meeting)),
                (Self::FollowUp { links: true, .. }, _) => Ok(None),
                (Self::Kept | Self::Act(_), Key::Direct(event))
                    if meeting.direct.as_ref() == Some(event) =>
                {
                    Ok(Some(*meeting))
                }
                _ => failed(),
            },
            Reply::Planner(PlannerResult::Done) if matches!(self, Self::Removal(_)) => Ok(None),
            Reply::TaskSuggestionResolved { task } => match self {
                Self::FollowUp { links, .. } if *links || task.is_some() => Ok(None),
                _ => failed(),
            },
            _ => failed(),
        }
    }
}

impl Preparation {
    /// Sends a change, once. False when another one of this meeting is still
    /// on its way.
    pub(super) fn send_change(
        &mut self,
        client: &mut Client,
        of: Key,
        then: Then,
        steps: impl FnOnce(&mut Client) -> io::Result<Reply> + Send + 'static,
    ) -> bool {
        let mut others = self.changes.iter().filter(|one| one.of == of);
        if others.any(|one| !one.then.beside(&then)) {
            self.error = Some(BUSY.into());
            return false;
        }
        self.error = None;
        if let Key::Saved(id) = of {
            self.live.trouble(id, None);
        }
        let course = Course::start(client, steps);
        self.changes.push(Change { of, then, course });
        true
    }

    /// Gives an event its record. One request is enough for everything that
    /// someone wants from it meanwhile.
    pub(super) fn keep_event(&mut self, client: &mut Client, key: &Key, then: Then) -> bool {
        if let Some(one) = self.changes.iter_mut().find(|one| one.of == *key) {
            if then == Then::Kept || one.then == then {
                return true;
            }
            if one.then == Then::Kept {
                one.then = then;
                return true;
            }
            self.error = Some(BUSY.into());
            return false;
        }
        let Some(action) = self.record_action(client, key) else {
            return false;
        };
        self.send_change(client, key.clone(), then, move |host| host.call(action))
    }

    /// Takes the answers that are there.
    pub(super) fn settle_changes(&mut self, client: &mut Client) {
        let mut at = 0;
        while at < self.changes.len() {
            let Some(end) = self.changes[at].course.take(client) else {
                at += 1;
                continue;
            };
            let change = self.changes.remove(at);
            self.changed(client, change, end.and_then(|end| end));
        }
    }

    fn changed(&mut self, client: &mut Client, change: Change, reply: io::Result<Reply>) {
        let Change { of, then, .. } = change;
        self.refreshed = None;
        let meeting = match then.read(&of, reply) {
            Ok(meeting) => meeting,
            Err(problem) => {
                self.refused(&of, &then, problem);
                return;
            }
        };
        let id = meeting.as_ref().map(|meeting| meeting.id).or(of.saved());
        if let Some(meeting) = meeting {
            self.keep(meeting);
        }
        let Some(id) = id else { return };
        if self.event.as_ref() == Some(&of) {
            self.event = None;
            self.read(Some(id));
        }
        match then {
            Then::Kept | Then::Devices(_) | Then::Share(false) => {}
            Then::Act(action) => self.wish(of, id, action),
            Then::Share(true) => {
                self.review.take_if(|review| review.meeting == id);
            }
            Then::Recap(sent) => self.recap_saved(id, &sent),
            Then::FollowUp { suggestion, .. } => {
                self.suggestions.retain(|one| one.id != suggestion);
            }
            Then::Removal(_) => {
                self.audio_action(client, id, Action::MeetingAudio { id });
                self.tell("The recording is removed.");
            }
            Then::Sources { prepares } => {
                if self.chooses(id) {
                    self.dialog = None;
                }
                if prepares {
                    self.wish(of, id, MeetingAction::Prepare);
                }
            }
        }
    }

    /// Everything that someone wrote is still there.
    fn refused(&mut self, of: &Key, then: &Then, problem: String) {
        let id = of.saved();
        match (then, &mut self.dialog) {
            (Then::Sources { .. }, Some(Dialog::Sources(choice))) if Some(choice.meeting) == id => {
                choice.problem = Some(problem);
                return;
            }
            // The panel of a meeting that just ended has both.
            (Then::Recap(_) | Then::FollowUp { .. }, _) => {
                if let Some(id) = id {
                    self.live.trouble(id, Some(problem.clone()));
                }
            }
            _ => {}
        }
        self.error = Some(problem);
    }

    fn wish(&mut self, of: Key, id: u64, action: MeetingAction) {
        self.wishes.push(Wish {
            of,
            id,
            action,
            passed: false,
        });
    }

    /// What someone wanted from the meeting that shows now.
    pub(super) fn wished(&mut self, shown: &Key) -> Option<(u64, MeetingAction)> {
        let mut wishes = self.wishes.iter();
        let at = wishes.position(|one| one.of == *shown || shown.saved() == Some(one.id))?;
        let wish = self.wishes.remove(at);
        Some((wish.id, wish.action))
    }

    /// What someone wanted before they went on to something else.
    pub(super) fn passed(&mut self) -> Vec<(u64, MeetingAction)> {
        let all = std::mem::take(&mut self.wishes);
        let (passed, waits): (Vec<_>, Vec<_>) = all.into_iter().partition(|one| one.passed);
        self.wishes = waits;
        for one in &mut self.wishes {
            one.passed = true;
        }
        let passed = passed.into_iter().map(|one| (one.id, one.action));
        passed.collect()
    }

    fn change_of(&self, of: &Key) -> impl Iterator<Item = &Then> {
        let changes = self.changes.iter().filter(move |one| one.of == *of);
        changes.map(|one| &one.then)
    }

    /// A change of this meeting is on its way.
    pub(super) fn changing(&self, id: u64) -> bool {
        self.change_of(&Key::Saved(id)).next().is_some()
    }

    /// The change that the page says something about.
    pub(super) fn under_way(&self, of: &Key) -> Option<&'static str> {
        self.change_of(of).find_map(Then::words)
    }

    /// What this becomes once the host has it. Someone sees it at once.
    pub(super) fn devices_to_be(&self, id: u64) -> Option<bool> {
        self.change_of(&Key::Saved(id)).find_map(|then| match then {
            Then::Devices(on) => Some(*on),
            _ => None,
        })
    }

    /// Whether paired devices read the brief soon.
    pub(super) fn shares_to_be(&self, id: u64) -> Option<bool> {
        self.change_of(&Key::Saved(id)).find_map(|then| match then {
            Then::Share(on) => Some(*on),
            _ => None,
        })
    }

    pub(super) fn saves_recap(&self, id: u64) -> bool {
        self.change_of(&Key::Saved(id))
            .any(|then| matches!(then, Then::Recap(_)))
    }

    pub(super) fn removes_clip(&self, id: u64, clip: u64) -> bool {
        self.change_of(&Key::Saved(id))
            .any(|then| *then == Then::Removal(clip))
    }

    /// What becomes of a follow-up now.
    pub(super) fn joins(&self, id: u64, text: &str) -> Option<&'static str> {
        self.change_of(&Key::Saved(id)).find_map(|then| {
            let Then::FollowUp { suggestion, links } = then else {
                return None;
            };
            let mut known = self.suggestions.iter();
            known.find(|row| row.id == *suggestion && row.text == text)?;
            Some(if *links {
                "Linking to the task…"
            } else {
                "Adding to Tasks…"
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{made_up_host::Held, meetings::Review};
    use togle_session::MeetingCalendar;

    fn meeting(id: u64) -> Meeting {
        Meeting::new(id, "Release planning".into(), None)
    }

    fn link() -> MeetingCalendar {
        MeetingCalendar {
            job: 3,
            event: "standup".into(),
        }
    }

    /// The host gives the event its record.
    fn host() -> Held {
        Held::start(|_| {
            let mut kept = meeting(9);
            kept.calendar = Some(link());
            Some(Reply::Meeting(kept))
        })
    }

    #[test]
    fn an_event_opens_at_once_and_gets_one_record() {
        let host = host();
        let (mut client, _window) = host.client();
        let mut page = Preparation::default();
        let key = Key::Event(link());
        page.open_elsewhere(&mut client, &key);
        page.open_elsewhere(&mut client, &key);
        for _ in 0..20 {
            page.settle_changes(&mut client);
            assert_eq!(page.event.as_ref(), Some(&key));
            assert!(page.view.open && page.selected.is_none());
            assert!(page.has_unfinished_input());
        }
        // What someone wants from it now needs no second request.
        assert!(page.keep_event(&mut client, &key, Then::Act(MeetingAction::Edit)));
        assert_eq!(page.under_way(&key), Some("Opening this event…"));
        host.hold(false);
        Held::until(|| {
            page.settle_changes(&mut client);
            page.changes.is_empty().then_some(())
        });
        assert_eq!((page.selected, page.event.as_ref()), (Some(9), None));
        let shown = Key::Saved(9);
        assert_eq!(page.wished(&shown), Some((9, MeetingAction::Edit)));
        assert_eq!(page.wished(&shown), None);
        assert_eq!(host.asked(), ["SaveMeeting"]);
    }

    #[test]
    fn a_late_record_leaves_the_page_that_shows_now() {
        let host = host();
        let (mut client, _window) = host.client();
        let mut page = Preparation {
            meetings: vec![meeting(7)],
            ..Default::default()
        };
        let key = Key::Event(link());
        page.open_elsewhere(&mut client, &key);
        page.keep_event(&mut client, &key, Then::Act(MeetingAction::Prepare));
        page.select(7);
        host.hold(false);
        Held::until(|| {
            page.settle_changes(&mut client);
            page.changes.is_empty().then_some(())
        });
        assert_eq!(page.selected, Some(7));
        assert!(page.meeting(9).is_some());
        // The page has the first say, and then it goes on without one.
        assert_eq!(page.wished(&Key::Saved(7)), None);
        assert!(page.passed().is_empty());
        assert_eq!(page.passed(), [(9, MeetingAction::Prepare)]);
        assert!(page.passed().is_empty());
    }

    #[test]
    fn a_refused_excerpt_comes_back_as_someone_wrote_it() {
        let host = Held::start(|_| Some(Reply::Error("The brief changed.".into())));
        let (mut client, _window) = host.client();
        let mut page = Preparation {
            meetings: vec![meeting(7)],
            selected: Some(7),
            ..Default::default()
        };
        page.review = Some(Review {
            meeting: 7,
            brief: "Agree on the date.".into(),
        });
        page.view.typed.meeting.excerpt = "The date is open.".into();
        let share = |page: &mut Preparation, client: &mut Client| {
            let action = Action::ShareMeetingPreparation {
                id: 7,
                version: 1,
                share: true,
                text: None,
            };
            page.change(client, 7, Then::Share(true), action);
        };
        share(&mut page, &mut client);
        assert_eq!(page.shares_to_be(7), Some(true));
        assert_eq!(page.error, None);
        share(&mut page, &mut client);
        assert_eq!(page.error.as_deref(), Some(BUSY));
        host.hold(false);
        Held::until(|| {
            page.settle_changes(&mut client);
            page.changes.is_empty().then_some(())
        });
        assert_eq!(page.shares_to_be(7), None);
        assert_eq!(page.error.as_deref(), Some("The brief changed."));
        assert!(page.review.is_some());
        assert_eq!(page.view.typed.meeting.excerpt, "The date is open.");
        assert_eq!(host.asked(), ["ShareMeetingPreparation"]);
    }

    #[test]
    fn a_change_without_an_answer_is_unconfirmed() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let mut page = Preparation {
            meetings: vec![meeting(7)],
            ..Default::default()
        };
        let action = Action::AllowDevicePreparation {
            id: 7,
            version: 1,
            allow: true,
        };
        page.change(&mut client, 7, Then::Devices(true), action);
        assert_eq!(page.devices_to_be(7), Some(true));
        host.hold(false);
        Held::until(|| {
            page.settle_changes(&mut client);
            page.changes.is_empty().then_some(())
        });
        assert_eq!(page.devices_to_be(7), None);
        let said = Then::Devices(true).unconfirmed();
        assert_eq!(page.error.as_deref(), Some(said));
        // Nobody sends it again.
        assert_eq!(host.asked(), ["AllowDevicePreparation"]);
    }
}
