//! The turns from before the ones that a computer reports all the time. They
//! show once someone asks for them, and only while the computer shares them.
use togle_native_reach::{ChatLine, DeviceChat};
use togle_native_terminal::ui::Earlier;
use togle_session::keep_older;

const FAILED: &str = "Could not load earlier messages.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Step {
    #[default]
    Idle,
    /// Someone asked. Another request may still run.
    Wanted,
    Reading,
}

#[derive(Default)]
pub(in crate::phone) struct History {
    page: Option<DeviceChat>,
    step: Step,
    problem: Option<String>,
}

impl History {
    pub fn page(&self) -> Option<&DeviceChat> {
        self.page.as_ref()
    }

    pub fn lines(&self) -> &[ChatLine] {
        self.page.as_ref().map_or(&[], |page| &page.activity)
    }

    /// The line that the computer can read on from.
    pub fn before<'a>(&'a self, chat: &'a DeviceChat) -> Option<&'a str> {
        let page = self.page.as_ref();
        let first = page.map_or(&chat.earlier, |page| &page.earlier);
        first.as_deref().filter(|_| chat.history_allowed)
    }

    pub fn state(&self, chat: &DeviceChat) -> Earlier {
        match self.before(chat) {
            None => Earlier::Complete,
            Some(_) if self.step != Step::Idle => Earlier::Reading,
            Some(_) if self.problem.is_some() => Earlier::Failed,
            Some(_) => Earlier::Offered,
        }
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn want(&mut self) {
        self.step = Step::Wanted;
        self.problem = None;
    }

    /// Where to read now, when someone waits for it.
    pub fn next(&mut self, chat: &DeviceChat) -> Option<String> {
        if self.step != Step::Wanted {
            return None;
        }
        let cursor = self.before(chat).map(str::to_owned);
        self.step = match cursor {
            Some(_) => Step::Reading,
            None => Step::Idle,
        };
        cursor
    }

    pub fn answered(&mut self, mut page: DeviceChat, chat: &DeviceChat) {
        self.step = Step::Idle;
        if !page.history_allowed {
            *self = Self::default();
            return;
        }
        let notice = page.history_notice.take();
        let leads_on = page.task == chat.task
            && page.conversation == chat.conversation
            && page.earlier.as_deref() != self.before(chat);
        if notice.is_some() || !leads_on {
            self.problem = Some(notice.unwrap_or_else(|| FAILED.to_owned()));
            return;
        }
        if let Some(loaded) = self.page.take() {
            page.activity.extend(loaded.activity);
        }
        self.page = Some(page);
    }

    /// Someone leaves the page. What it asked for no longer comes.
    pub fn rest(&mut self) {
        self.step = Step::Idle;
        self.problem = None;
    }

    /// The request did not get through.
    pub fn failed(&mut self) {
        if self.step != Step::Idle {
            self.step = Step::Idle;
            self.problem = Some(FAILED.to_owned());
        }
    }

    /// A new report takes the place of `last`.
    pub fn follow(&mut self, last: &mut DeviceChat, next: &DeviceChat) {
        if last.task != next.task || last.conversation != next.conversation {
            *self = Self::default();
            return;
        }
        let Some(page) = &mut self.page else {
            return;
        };
        let before = std::mem::take(&mut last.activity);
        let leads_up = next.history_allowed
            && keep_older(&mut page.activity, before, &next.activity, |line| {
                line.cursor.as_deref()
            });
        if !leads_up {
            *self = Self::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(lines: std::ops::Range<u32>, earlier: Option<&str>) -> DeviceChat {
        let line = |n: u32| json!({"kind": "you", "text": n.to_string(), "cursor": n.to_string()});
        serde_json::from_value(json!({
            "task": "1", "conversation": "one", "history_allowed": true, "earlier": earlier,
            "activity": lines.map(line).collect::<Vec<_>>()
        }))
        .unwrap()
    }

    fn texts(history: &History) -> Vec<&str> {
        history
            .lines()
            .iter()
            .map(|line| line.text.as_str())
            .collect()
    }

    #[test]
    fn older_turns_lead_up_to_the_latest_report() {
        let mut history = History::default();
        let mut chat = report(6..9, Some("6"));
        assert_eq!(history.state(&chat), Earlier::Offered);
        assert!(history.next(&chat).is_none());
        history.want();
        assert_eq!(history.state(&chat), Earlier::Reading);
        assert_eq!(history.next(&chat).as_deref(), Some("6"));
        assert!(history.next(&chat).is_none(), "one request at a time");
        history.answered(report(3..6, Some("3")), &chat);
        assert_eq!(texts(&history), ["3", "4", "5"]);
        // The report moves on. What leaves it stays on the screen.
        let next = report(8..11, Some("8"));
        history.follow(&mut chat, &next);
        assert_eq!(texts(&history), ["3", "4", "5", "6", "7"]);
        history.want();
        assert_eq!(history.next(&next).as_deref(), Some("3"));
        history.answered(report(0..3, None), &next);
        assert_eq!(texts(&history).len(), 8);
        assert_eq!(history.state(&next), Earlier::Complete);
        // With some missing in between, the old part no longer belongs here.
        let mut last = next;
        history.follow(&mut last, &report(40..43, Some("40")));
        assert!(history.page().is_none());
    }

    #[test]
    fn a_page_that_does_not_come_can_be_asked_for_again() {
        let mut history = History::default();
        let chat = report(6..9, Some("6"));
        history.failed();
        assert_eq!(history.state(&chat), Earlier::Offered);
        for answer in [None, Some(report(6..9, Some("6")))] {
            history.want();
            let _ = history.next(&chat);
            match answer {
                Some(same) => history.answered(same, &chat),
                None => history.failed(),
            }
            assert_eq!(history.state(&chat), Earlier::Failed);
            assert_eq!(history.problem(), Some(FAILED));
        }
        let mut gone = report(3..6, None);
        gone.history_notice = Some("This part of Chat is no longer available.".into());
        history.want();
        history.answered(gone, &chat);
        assert!(
            history
                .problem()
                .is_some_and(|text| text.starts_with("This part"))
        );
        let mut other = report(3..6, None);
        other.history_allowed = false;
        history.answered(other, &chat);
        assert!(history.problem().is_none() && history.lines().is_empty());
    }

    #[test]
    fn a_page_that_someone_left_asks_again() {
        let chat = report(6..9, Some("6"));
        let mut history = History::default();
        history.answered(report(3..6, Some("3")), &chat);
        history.want();
        history.rest();
        assert_eq!(history.state(&chat), Earlier::Offered);
        assert_eq!(history.lines().len(), 3);
    }

    #[test]
    fn another_conversation_starts_without_the_old_turns() {
        let mut history = History::default();
        let mut chat = report(6..9, Some("6"));
        history.answered(report(3..6, None), &chat);
        assert_eq!(history.lines().len(), 3);
        let mut next = report(6..9, Some("6"));
        next.conversation = Some("two".into());
        history.follow(&mut chat, &next);
        assert!(history.lines().is_empty());
        assert_eq!(history.state(&next), Earlier::Offered);
        next.history_allowed = false;
        assert_eq!(history.state(&next), Earlier::Complete);
    }
}
