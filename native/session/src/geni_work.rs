//! What Geni reads, shows and offers to change while it answers. The computer
//! that runs Geni writes all of it. A client draws it and names a ticket.
use crate::{
    Outside, TerminalNeed, credentials,
    goals::{GoalSession, GoalState, GoalTarget, SessionUpdate},
};
use serde::{Deserialize, Serialize};

mod open;
mod place;
pub use open::{Open, Whole, danger};
pub use place::{DRAFT_LIMIT, Place, Show};

/// Sessions that an answer can link to.
pub const SOURCE_LIMIT: usize = 12;
/// Changes that one answer can offer.
pub const REVIEW_LIMIT: usize = 5;
pub const TEXT_LIMIT: usize = 4_000;
pub const REPLY_LIMIT: usize = 3;
pub const CHANGED: &str = "This changed since the review opened. Ask Geni to prepare it again.";

/// What Geni does while someone waits for an answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Sessions,
    Comparing,
    Usage,
    Meetings,
    Tasks,
    Inbox,
    Settings,
    Calls,
    #[default]
    #[serde(other)]
    Answering,
}

impl Stage {
    pub fn words(self) -> Option<&'static str> {
        Some(match self {
            Self::Sessions => "Reading agent updates",
            Self::Comparing => "Comparing agent progress",
            Self::Usage => "Checking usage",
            Self::Meetings => "Checking meeting details",
            Self::Tasks => "Reading your to-dos",
            Self::Inbox => "Reading your Inbox",
            Self::Settings => "Checking settings",
            Self::Calls => "Checking agent calls",
            Self::Answering => return None,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub stage: Stage,
    /// The part of the answer that exists so far.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The answer waits for whoever asked.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub done: bool,
}

/// What comes with an answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    /// Sessions the answer rests on. Each opens the original agent.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<GoalSession>,
    /// Changes that wait for a person. Nothing has happened yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<Review>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show: Option<Show>,
    /// Computers that did not answer in time. Their sessions are missing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

impl Outcome {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// One line of a review, such as "Runs on" and the computer's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub label: String,
    pub value: String,
}

impl Fact {
    pub fn new(label: &str, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }
}

/// Words a person can still change before the review is applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    pub label: String,
    pub value: String,
    pub hint: String,
    pub limit: usize,
}

/// A choice inside a review, such as the agent that does the work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub label: String,
    pub options: Vec<String>,
    pub picked: usize,
    /// The computer behind each option, when the choice decides that.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub computers: Vec<String>,
}

/// A change that a person reads before it happens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Review {
    pub ticket: String,
    pub title: String,
    /// On the button in the conversation that opens the review.
    pub button: String,
    /// The computer that runs Geni.
    pub geni: String,
    /// The computer that carries the change out.
    pub runs_on: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<Fact>,
    /// A command, a question or other exact words from an agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<Words>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub picks: Vec<Pick>,
    /// The sessions it changes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<GoalSession>,
    /// Whether someone can leave out some of these sessions.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub choose: bool,
    /// The last words of the only session that it changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// The session that keeps running, next to the one that stops.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep: Option<Box<Kept>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caution: Option<String>,
    pub confirm: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancel: Option<String>,
    #[serde(skip_serializing_if = "crate::is_false")]
    pub danger: bool,
    /// It cannot show everything, so it offers the session. Without `confirm`
    /// there is nothing else to press.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub open: bool,
    /// Prepares the same review from the latest state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<Wish>,
    /// The part of Togle that it changes. Without one it is about agents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

/// The session that a review leaves as it is, for a comparison.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub session: GoalSession,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

impl Review {
    /// The computer that carries the change out, after a person's choice.
    pub fn computer(&self, picks: &[usize]) -> &str {
        let chosen = self.picks.iter().enumerate().find_map(|(index, pick)| {
            let picked = picks.get(index).copied().unwrap_or(pick.picked);
            pick.computers.get(picked)
        });
        chosen.unwrap_or(&self.runs_on)
    }

    /// "Geni runs on DESK · This action runs on VEGA"
    pub fn computers(&self, assistant: &str, picks: &[usize]) -> String {
        let runs_on = self.computer(picks);
        if self.geni == runs_on {
            format!("{assistant} and this action run on {}", self.geni)
        } else {
            format!(
                "{assistant} runs on {} · This action runs on {runs_on}",
                self.geni
            )
        }
    }
}

/// What a person decided in a review.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Decision {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub picks: Vec<usize>,
    /// Positions of the sessions that were left out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<usize>,
}

/// A page can prepare the same reviews as an answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "wish", rename_all = "snake_case")]
pub enum Wish {
    Message {
        target: GoalTarget,
    },
    Stop {
        target: GoalTarget,
        /// The session with the same work that keeps running.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep: Option<GoalTarget>,
    },
    Reply {
        target: GoalTarget,
        request: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choice: Option<usize>,
    },
    Decide {
        target: GoalTarget,
        request: String,
        allow: bool,
    },
    Yolo {
        target: GoalTarget,
        enabled: bool,
    },
    /// One answer for every session that asked the same question.
    Together {
        insight: String,
    },
    /// Work for an agent, now or later.
    Delegate {
        kind: Delegated,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sources: Vec<GoalTarget>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    CloseTodo {
        task: u64,
    },
}

/// Work that Geni can hand to an agent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delegated {
    /// Reads test results and finds what is missing before a release.
    Release,
    Inbox,
    #[default]
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// How far an answer is. The answer itself is collected as before.
    Watch {
        ticket: String,
    },
    Prepare {
        wish: Wish,
    },
    Apply {
        ticket: String,
        decision: Decision,
    },
    /// Another computer is still busy with it.
    Check {
        ticket: String,
    },
    Discard {
        ticket: String,
    },
    /// Decisions, alerts, what runs now and what happened.
    Overview,
    /// What happened before the activity of an overview that has `earlier`.
    Activity {
        /// The `next` of the answer before. Empty for the first one.
        before: String,
    },
    /// Every session that the asker may see, here and on paired computers.
    Sessions,
    /// One session with its last words and open questions.
    Session {
        target: GoalTarget,
    },
    Dismiss {
        insight: String,
    },
    /// These alerts were on the screen. They stay until they are resolved.
    Read {
        insights: Vec<String>,
    },
}

impl Request {
    /// Reads can be repeated. The rest needs a fresh request from a phone.
    pub fn writes(&self) -> bool {
        matches!(self, Self::Apply { .. } | Self::Dismiss { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Response {
    Progress {
        progress: Progress,
    },
    /// Ask again with this ticket. A paired computer has not answered.
    Checking {
        ticket: String,
    },
    Review {
        review: Box<Review>,
    },
    Overview {
        overview: Box<Overview>,
    },
    /// The newest first.
    Activity {
        entries: Vec<Entry>,
        /// Where the next request goes on, while there is more.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    Sessions {
        rows: Vec<SessionUpdate>,
        /// Paired computers still answer.
        #[serde(default, skip_serializing_if = "crate::is_false")]
        checking: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        missing: Vec<String>,
    },
    Session {
        detail: Box<Detail>,
    },
    Done {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        show: Option<Show>,
        /// A setting of the window itself. The window changes it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        setting: Option<Setting>,
    },
    /// Nothing happened.
    Changed {
        text: String,
        /// The review stays open, and only its input has to change.
        #[serde(default, skip_serializing_if = "crate::is_false")]
        kept: bool,
    },
}

/// A setting that a person allowed Geni to change, such as "theme".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    pub field: String,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsightKind {
    Duplicate,
    Blocked,
    Failure,
    Waiting,
    Question,
    Result,
    Schedule,
    Capacity,
    Overlap,
    Meeting,
    #[serde(other)]
    Suggestion,
}

impl InsightKind {
    pub fn words(self) -> &'static str {
        match self {
            Self::Duplicate => "Matching work",
            Self::Blocked => "Blocked",
            Self::Failure => "Needs attention",
            Self::Waiting => "Waiting for you",
            Self::Question => "Shared question",
            Self::Result => "Agent report",
            Self::Schedule => "Agent call",
            Self::Capacity => "Allowance",
            Self::Overlap => "Possible conflict",
            Self::Meeting => "Coming up",
            Self::Suggestion => "Geni suggests",
        }
    }
}

/// Something that needs a person, found on this computer without a model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Insight {
    pub id: String,
    pub kind: InsightKind,
    /// Lower comes first. Up to 2 is urgent.
    pub priority: u8,
    pub title: String,
    pub detail: String,
    /// On its button.
    pub action: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<GoalSession>,
    /// What the button prepares. Without it the button opens the session or `show`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wish: Option<Wish>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Show>,
    /// A check before a release meeting, offered next to the alert.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub later: Option<Later>,
    /// Nobody has seen it yet.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub unread: bool,
}

impl Insight {
    pub fn urgent(&self) -> bool {
        self.priority <= 2
    }

    /// The badge and the conversation count the same alerts. A meeting or an
    /// allowance that can wait only stands in Activity.
    pub fn notable(&self) -> bool {
        !matches!(self.kind, InsightKind::Meeting | InsightKind::Capacity) || self.priority < 6
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Later {
    pub label: String,
    pub wish: Wish,
}

/// A reviewed change or a report, kept for the Activity page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub at: u64,
    pub label: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<GoalTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Show>,
}

/// An agent run that started from a schedule or from Geni.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub title: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<GoalTarget>,
}

/// Requests to the AI connection since midnight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Today {
    pub requests: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    /// Agent reports that answered again instead of a new run.
    pub reused: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overview {
    /// The computer that runs Geni.
    pub host: String,
    pub headline: String,
    pub caption: String,
    /// Unix time in milliseconds of the last answer or background check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_answer: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today: Option<Today>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<Run>,
    /// Unix time in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_run: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub insights: Vec<Insight>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub activity: Vec<Entry>,
    /// More happened before. `Request::Activity` reads it.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub earlier: bool,
    /// Paired computers still answer.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub checking: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

/// What the owner of a session tells about it. An older computer sends none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Marks {
    /// The same first request in the same project gives the same mark.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The agent account, when its owner gave it a name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub need: Option<TerminalNeed>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<Open>,
    /// Something waits that is not in `open`.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub more: bool,
    /// Messages that wait for the agent.
    #[serde(skip_serializing_if = "is_zero")]
    pub queued: usize,
    /// A turn runs that can be stopped.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub can_stop: bool,
    /// A message is taken now or when the turn ends.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub takes: bool,
    /// Tests, builds or a release run in this turn.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub checking: bool,
    /// Names the turn and its open questions. New output leaves it as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yolo: Option<bool>,
    /// No agent of Togle runs it now. It can be read, and continued in
    /// Agents.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub resting: bool,
    /// It is a Geni session there, so no other one leads it.
    #[serde(skip_serializing_if = "crate::is_false")]
    pub leads: bool,
    /// Where a conversation is open that Togle did not start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outside: Option<Outside>,
}

impl Marks {
    pub const OPEN: usize = 4;

    /// What the session does now, in words for a person.
    pub fn status(&self, state: GoalState) -> &'static str {
        if let Some(outside) = self.outside {
            return match (outside, state) {
                (Outside::Saved, _) => "Saved conversation",
                (Outside::Background, _) => "Runs in the background",
                (Outside::Terminal, GoalState::Waiting) => "Waits in another terminal",
                (Outside::Terminal, GoalState::Working) => "Works in another terminal",
                (Outside::Terminal, _) => "Open in another terminal",
                (Outside::Window, GoalState::Waiting) => "Waits in another app",
                (Outside::Window, GoalState::Working) => "Works in another app",
                (Outside::Window, _) => "Open in another app",
            };
        }
        if self.resting {
            return "Stopped";
        }
        match state {
            GoalState::Waiting => match self.need {
                Some(TerminalNeed::Approval) => "Waiting for approval",
                Some(TerminalNeed::Answer) => "Waiting for an answer",
                Some(TerminalNeed::SignIn) => "Needs sign-in",
                Some(TerminalNeed::Input) | None => "Waiting for you",
            },
            GoalState::Working if self.checking => "Working, checks run",
            GoalState::Working => "Working",
            GoalState::Idle => "Finished its turn",
            GoalState::Terminal => "Status unknown, open its terminal",
        }
    }

    /// Without terminal access a viewer can read about the turn, but cannot
    /// answer, stop or steer it.
    pub fn read_only(&mut self) {
        self.open.clear();
        self.more = false;
        self.can_stop = false;
        self.takes = false;
        self.yolo = None;
    }

    /// Another computer's words are data. Only short plain text gets in.
    pub fn valid(&self) -> bool {
        let digest = |mark: &Option<String>| {
            mark.as_deref().is_none_or(|mark| {
                mark.len() == 64 && mark.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        };
        digest(&self.task)
            && digest(&self.turn)
            && self.account.as_deref().is_none_or(|name| plain(name, 60))
            && self.queued <= 99
            && self.open.len() <= Self::OPEN
            && self.open.iter().all(Open::valid)
    }
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

/// One message of a session, as evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub user: bool,
    pub text: String,
    /// Another session wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<Box<crate::collab::Party>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub session: GoalSession,
    /// The computer the agent runs on.
    pub host: String,
    pub updated_at: u64,
    #[serde(default)]
    pub marks: Marks,
    /// The last messages, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Line>,
    /// Names the oldest message above when there are earlier ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier: Option<String>,
    /// Messages that wait for the agent, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<String>,
    /// Tokens in the context, and how many fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<(u64, u64)>,
}

impl Detail {
    pub const MESSAGES: usize = 12;
    pub const LINE: usize = 800;
    pub const QUEUE: usize = 20;
    pub const QUEUED: usize = 300;

    /// Another computer's words are data. Only short plain text gets in.
    pub fn valid(&self) -> bool {
        self.marks.valid()
            && self.messages.len() <= Self::MESSAGES
            && self
                .messages
                .iter()
                .all(|line| plain(&line.text, Self::LINE + 1))
            && self.queue.len() <= Self::QUEUE
            && self.queue.iter().all(|text| plain(text, Self::QUEUED + 1))
            && self.earlier.as_deref().is_none_or(|id| plain(id, 200))
    }
}

pub(crate) fn plain(text: &str, most: usize) -> bool {
    text.chars().count() <= most
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        && !credentials::contains_secret(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_computer_can_add_stages_and_alerts() {
        let stage = serde_json::from_value::<Stage>(serde_json::json!("reading_mail")).unwrap();
        assert_eq!(stage, Stage::Answering);
        assert_eq!(stage.words(), None);
        let kind = serde_json::from_value::<InsightKind>(serde_json::json!("weather")).unwrap();
        assert_eq!(kind, InsightKind::Suggestion);
        let review = serde_json::json!({
            "ticket":"1","title":"Send message","button":"Review message","geni":"DESK",
            "runs_on":"VEGA","confirm":"Send message","extra":true
        });
        let review: Review = serde_json::from_value(review).unwrap();
        assert_eq!(
            review.computers("Geni", &[]),
            "Geni runs on DESK · This action runs on VEGA"
        );
        let mut here = Review {
            runs_on: "DESK".into(),
            ..review
        };
        let words = "Nora and this action run on DESK";
        assert_eq!(here.computers("Nora", &[]), words);
        // The choice of an agent also decides about the computer.
        here.picks = vec![Pick {
            label: "Agent".into(),
            options: vec!["Codex on DESK".into(), "Codex on VEGA".into()],
            picked: 1,
            computers: vec!["DESK".into(), "VEGA".into()],
        }];
        assert_eq!(here.computer(&[]), "VEGA");
        assert_eq!(here.computers("Nora", &[0]), words);
    }

    #[test]
    fn an_empty_outcome_adds_nothing_to_an_answer() {
        let empty = Outcome::default();
        assert!(empty.is_empty());
        assert_eq!(serde_json::to_value(&empty).unwrap(), serde_json::json!({}));
        let partial = Outcome {
            missing: vec!["VEGA".into()],
            ..empty
        };
        assert!(!partial.is_empty());
    }

    #[test]
    fn marks_from_another_computer_are_short_plain_and_free_of_secrets() {
        let open = Open {
            id: "1".into(),
            question: true,
            text: "Which region should the test use?".into(),
            choices: vec!["US".into(), "EU".into()],
            ..Open::default()
        };
        let marks = Marks {
            task: Some("a".repeat(64)),
            account: Some("Work".into()),
            open: vec![open.clone()],
            ..Default::default()
        };
        assert!(marks.valid());
        let broken = [
            Marks {
                task: Some("short".into()),
                ..marks.clone()
            },
            Marks {
                open: vec![open.clone(); Marks::OPEN + 1],
                ..marks.clone()
            },
            Marks {
                open: vec![Open {
                    text: "password=example-secret-value".into(),
                    ..open.clone()
                }],
                ..marks.clone()
            },
            Marks {
                open: vec![Open {
                    text: "\u{1b}[2J".into(),
                    ..open
                }],
                ..marks
            },
        ];
        assert!(broken.iter().all(|marks| !marks.valid()));
    }
}
