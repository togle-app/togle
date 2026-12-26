//! Render reviews returned by the computer after the model responds.
//! Only an unexpired host receipt can supply confirmation controls.
use super::{Conversation, Duration, Instant};
use togle_session::{
    geni_workspace::{Answer, Control, Target},
    schedules::chat::{Confirm, Reply},
};

pub(super) struct Pending {
    since: Instant,
    ticket: String,
    action: Option<Confirm>,
    options: Vec<String>,
}

/// A schedule that waits for an answer, for a page that draws it itself.
pub struct ScheduleReview<'a> {
    /// Says yes, with the words of the button. None while there is a choice.
    pub confirm: Option<&'static str>,
    /// The workers to choose from. Their number is the answer.
    pub options: &'a [String],
    /// It took too long, so the host accepts no answer.
    pub expired: bool,
}

impl Pending {
    fn expired(&self) -> bool {
        self.since.elapsed() >= Duration::from_secs(900)
    }
}
impl Conversation {
    pub fn schedule_review(&self) -> Option<ScheduleReview<'_>> {
        self.schedule.as_ref().map(|pending| ScheduleReview {
            confirm: pending.action.map(Confirm::label),
            options: &pending.options,
            expired: pending.expired(),
        })
    }

    pub fn schedule_ticket(&self) -> Option<&str> {
        self.schedule
            .as_ref()
            .map(|pending| pending.ticket.as_str())
    }
    pub fn cancel_schedule(&mut self) {
        self.schedule = None;
    }
    pub fn workspace_answer(
        &mut self,
        prompt: String,
        answer: Answer,
        model: Option<String>,
    ) -> Option<Target> {
        let Answer {
            text,
            control,
            schedule,
        } = answer;
        let mut pending = None;
        let mut open = None;
        let status = match (control, schedule) {
            (Control::Open(target), None) => {
                open = Some(target);
                None
            }
            (Control::Schedule, Some(Reply::Note(note))) => Some(note),
            (
                Control::Schedule,
                Some(Reply::Review {
                    ticket,
                    description,
                    confirm,
                }),
            ) => {
                pending = Some(Pending {
                    since: Instant::now(),
                    ticket,
                    action: Some(confirm),
                    options: Vec::new(),
                });
                Some(description)
            }
            (
                Control::Schedule,
                Some(Reply::Choose {
                    ticket,
                    description,
                    workers,
                }),
            ) => {
                pending = Some(Pending {
                    since: Instant::now(),
                    ticket,
                    action: None,
                    options: workers,
                });
                Some(description)
            }
            (Control::ChooseAgain, _) => {
                pending = self.schedule.take();
                None
            }
            (Control::ReviewExpired, _) => Some("That review expired. Request a new one.".into()),
            _ => None,
        };
        self.workspace_turn(prompt, text, model, status);
        self.schedule = pending;
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_answer_or_chat_message_can_become_an_action() {
        let mut chat = Conversation::default();
        let offer = || Reply::Review {
            ticket: "one".into(),
            description: "Check time".into(),
            confirm: Confirm::Schedule,
        };
        chat.workspace_answer(
            "hello".into(),
            Answer {
                text: "Schedule".into(),
                control: Control::Answer,
                schedule: Some(offer()),
            },
            None,
        );
        assert!(chat.schedule_ticket().is_none());
        chat.workspace_answer(
            "review".into(),
            Answer {
                text: "Check the time.".into(),
                control: Control::Schedule,
                schedule: Some(offer()),
            },
            None,
        );
        assert_eq!(chat.schedule_ticket(), Some("one"));
        let plain = Answer {
            text: "yes".into(),
            control: Control::Answer,
            schedule: None,
        };
        chat.workspace_answer("other".into(), plain, None);
        assert!(chat.schedule_ticket().is_none());
    }
}
