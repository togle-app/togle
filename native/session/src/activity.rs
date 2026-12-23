//! Read-only activity for Ask Geni. Callers supply only sessions and jobs
//! visible in the requesting device's current scope. No CLI receives input.
use crate::{GeniConnection, ScheduledJob, Session};
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeniActivity {
    pub working: usize,
    pub waiting: usize,
    pub idle: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jobs: Option<UpcomingJobs>,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpcomingJobs {
    pub enabled: usize,
    pub next: Option<i64>,
}

impl GeniActivity {
    pub fn count<'a>(sessions: impl IntoIterator<Item = &'a Session>) -> Self {
        let mut activity = Self::default();
        for session in sessions {
            if !session.agent_item() || session.ended {
                continue;
            }
            if session.waiting != 0 {
                activity.waiting += 1;
            } else if session.working {
                activity.working += 1;
            } else {
                activity.idle += 1;
            }
        }
        activity
    }

    pub fn with_jobs<'a>(mut self, jobs: impl IntoIterator<Item = &'a ScheduledJob>) -> Self {
        let mut upcoming = UpcomingJobs::default();
        for job in jobs.into_iter().filter(|job| job.enabled) {
            upcoming.enabled += 1;
            if let Some(at) = job.next_at {
                upcoming.next = Some(upcoming.next.map_or(at, |previous| previous.min(at)));
            }
        }
        self.jobs = Some(upcoming);
        self
    }
}

impl GeniConnection {
    /// A display label must never carry the private profile ID or credential.
    pub fn display_model(&self) -> Option<&str> {
        self.chat_model
            .as_ref()
            .and_then(|selection| selection.id.as_deref())
            .or(self.model.as_deref())
            .or_else(|| self.profile.as_ref().map(|_| "Codex · ChatGPT account"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn activity_counts_each_live_master_once_and_ignores_shells_and_history() {
        let root: Session = serde_json::from_value(json!({"id":1,"pid":101,"folder":"work",
            "cli":{"provider":"codex","name":"Shared","id":"profile"}}))
        .unwrap();
        let mut rows = vec![root; 8];
        for (i, row) in rows.iter_mut().enumerate() {
            row.id = (i + 1) as u64;
        }
        rows[1].working = true;
        rows[2].waiting = 1;
        rows[2].working = true;
        rows[3].ended = true;
        rows[4].sign_in = true;
        rows[5].cli = None;
        rows[6].parent = Some(1);
        rows[6].cli = None;
        rows[7].parent = Some(2);
        assert_eq!(
            GeniActivity::count(&rows),
            GeniActivity {
                waiting: 1,
                working: 1,
                idle: 1,
                jobs: None
            }
        );
        let value = serde_json::to_string(&GeniActivity::count(&rows)).unwrap();
        assert!(!value.contains("profile") && !value.contains("jobs"));
    }
}
