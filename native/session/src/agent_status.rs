//! The status visible on a terminal, in a session list and on a linked task.
//! It describes work. It never grants a lease or authorizes a reply.
use crate::{ProgramExit, Session};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Waiting,
    Failed,
    Working,
    Watching,
    Ready,
    Idle,
    Stopped,
    Offline,
}

impl AgentStatus {
    /// Earlier clients send a state string and a separate list of requests.
    pub fn from_report(state: &str, pending: bool) -> Self {
        match state {
            "stopped" | "ended" => Self::Stopped,
            "offline" => Self::Offline,
            "failed" | "error" => Self::Failed,
            "waiting" => Self::Waiting,
            _ if pending => Self::Waiting,
            "working" | "running" => Self::Working,
            "watching" => Self::Watching,
            "ready" => Self::Ready,
            _ => Self::Idle,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Failed => "failed",
            Self::Working => "working",
            Self::Watching => "watching",
            Self::Ready => "ready",
            Self::Idle => "idle",
            Self::Stopped => "stopped",
            Self::Offline => "offline",
        }
    }
}

impl Session {
    pub fn set_agent_status(&mut self, status: AgentStatus) {
        self.agent_status = Some(status);
        self.working = status == AgentStatus::Working;
        self.waiting = if status == AgentStatus::Waiting {
            self.waiting.max(1)
        } else {
            0
        };
    }

    /// The host can finish or lose a process between two screen snapshots.
    /// A conversation in an external application has no local process.
    pub fn agent_status(&self) -> AgentStatus {
        use AgentStatus::*;
        if self.ended && self.outside.is_none() {
            return match self.program.as_ref().and_then(|p| p.exit) {
                Some(ProgramExit::Failed(_)) => Failed,
                _ if self.agent_status == Some(Failed) => Failed,
                _ => Stopped,
            };
        }
        if let Some(status) = self.agent_status {
            return status;
        }
        if self.waiting > 0 {
            Waiting
        } else if self.working {
            Working
        } else if self.commands_running {
            Watching
        } else if self.new_turn.is_some() {
            Ready
        } else {
            Idle
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row() -> Session {
        serde_json::from_value(json!({"id":12,"pid":15,"folder":"work"})).unwrap()
    }

    #[test]
    fn local_and_paired_agents_have_one_vocabulary() {
        use AgentStatus::*;
        let mut session = row();
        for status in [
            Idle, Working, Waiting, Watching, Ready, Failed, Offline, Stopped,
        ] {
            session.set_agent_status(status);
            let json = serde_json::to_value(&session).unwrap();
            assert_eq!(json["agent_status"], status.as_str());
            assert_eq!(json["working"], status == Working);
            assert_eq!(json["waiting"], u16::from(status == Waiting));
            assert_eq!(
                AgentStatus::from_report(status.as_str(), session.waiting > 0),
                status
            );
            let restored: Session = serde_json::from_value(json).unwrap();
            assert_eq!(restored.agent_status(), status);
        }
    }

    #[test]
    fn old_hosts_and_a_terminal_ending_during_a_question() {
        use AgentStatus::*;
        let mut s = row();
        s.working = true;
        s.waiting = 2;
        assert_eq!(s.agent_status(), Waiting);
        s.set_agent_status(Waiting);
        assert_eq!(s.waiting, 2);
        s.ended = true;
        assert_eq!(s.agent_status(), Stopped);
        s.outside = Some(crate::Outside::Terminal);
        assert_eq!(s.agent_status(), Waiting);
        assert_eq!(AgentStatus::from_report("offline", true), Offline);
        assert_eq!(AgentStatus::from_report("working", true), Waiting);
        assert_eq!(AgentStatus::from_report("idle", false), Idle);
    }
}
