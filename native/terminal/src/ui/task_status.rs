//! Where a task stands, and the ring that shows it.
use super::SessionStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TaskStatus {
    NeedsInput,
    Working,
    /// The turn of its agent is over, and a command that it started runs on.
    Watching,
    Ready,
    Open,
    Resolved,
    Failed,
    Stopped,
    Offline,
}

impl TaskStatus {
    pub fn linked(state: &str, waiting: bool) -> Self {
        // Silence, a fresh prompt and cancelling a turn are all idle. Only
        // the agent can confirm a result. A stale question must never win
        // over a failure, disconnect or exit on a different device.
        Self::of_agent(SessionStatus::from_report(state, waiting), false)
    }

    /// An idle agent that has never produced a reply leaves the task open.
    pub fn local(session: &togle_session::Session) -> Self {
        // An unread badge may belong to an earlier turn. Only old hosts
        // that lack a status need the legacy idle fallback.
        let legacy = session.agent_status.is_none();
        Self::of_agent(SessionStatus::from_local(session), legacy)
    }

    fn of_agent(status: SessionStatus, idle_answer: bool) -> Self {
        match status {
            SessionStatus::Waiting => Self::NeedsInput,
            SessionStatus::Failed => Self::Failed,
            SessionStatus::Working => Self::Working,
            SessionStatus::Watching => Self::Watching,
            SessionStatus::Ready => Self::Ready,
            SessionStatus::Idle if idle_answer => Self::Ready,
            SessionStatus::Idle => Self::Open,
            SessionStatus::Stopped => Self::Stopped,
            SessionStatus::Offline => Self::Offline,
        }
    }

    /// What the task shows when its session may be archived. Such a session
    /// asks for nothing and has no result to look at. It can still work.
    pub fn kept(self, archived: bool) -> Self {
        match self {
            Self::Working | Self::Watching | Self::Resolved => self,
            _ if archived => Self::Open,
            _ => self,
        }
    }

    pub fn includes(self, status: Self) -> bool {
        self == status
            || (self == Self::Open && !matches!(status, Self::Resolved | Self::NeedsInput))
    }

    /// Whether the task moves up in its list when it goes from this state to
    /// `next`. It does when someone has to act on it, or did. An agent that
    /// starts, finishes or loses contact leaves every row in its place.
    pub fn rises_to(self, next: Self) -> bool {
        matches!(next, Self::NeedsInput | Self::Failed)
            || matches!(self, Self::Open | Self::Resolved)
            || matches!(next, Self::Open | Self::Resolved)
    }

    pub const ALL: [Self; 5] = [
        Self::NeedsInput,
        Self::Working,
        Self::Ready,
        Self::Open,
        Self::Resolved,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsInput => "Needs input",
            Self::Working => "Working",
            Self::Watching => "Waiting",
            Self::Ready => "Ready for review",
            Self::Open => "Open tasks",
            Self::Resolved => "Resolved",
            Self::Failed => "Needs attention",
            Self::Stopped => "Stopped",
            Self::Offline => "Offline",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Open => "To do",
            Self::Resolved => "Done",
            _ => self.label(),
        }
    }
}
