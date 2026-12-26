//! What someone has to confirm about a schedule, and why they can't any more.
use super::{Change, Plan};
use std::time::{Duration, Instant};
use togle_session::service_agents::REVIEW_SECONDS;

/// How long someone can confirm the removal of a background agent.
pub const REVIEW: Duration = Duration::from_secs(REVIEW_SECONDS as u64);
pub const CHANGED: &str = "The source, access or schedule changed. Review the latest details.";

/// A change that waits for a confirmation, and the schedule as someone saw it
/// then.
#[derive(Clone, Debug)]
pub struct Reviewed {
    pub plan: Plan,
    pub change: Change,
    pub at: Instant,
}

impl Reviewed {
    /// Why it can't be confirmed any more, or not now.
    pub fn issue(&self, now: &Plan) -> Option<String> {
        let source = now.checks.is_some();
        if source && self.at.elapsed() >= REVIEW {
            let words = "The removal review expired. Cancel and review the latest schedule.";
            return Some(words.into());
        }
        if stale(&self.plan, now) {
            return Some(
                if source {
                    CHANGED
                } else {
                    "The schedule changed. Review its latest status."
                }
                .into(),
            );
        }
        if self.change == Change::Remove {
            return now.access.clone();
        }
        (!now.runnable).then(|| {
            let why = now.access.clone().or_else(|| now.blocked.clone());
            why.unwrap_or_else(|| "It can't run now.".into())
        })
    }
}

/// Whether someone else changed the schedule since `before`.
pub fn stale(before: &Plan, now: &Plan) -> bool {
    before.active != now.active
        || before.at != now.at
        || before.cadence != now.cadence
        || before.title != now.title
        || before.folder != now.folder
        || (&before.account, &before.tool) != (&now.account, &now.tool)
        || before.instructions.is_some() && before.instructions != now.instructions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::jobs::{Cadence, Checks, PlanKey};

    /// A confirmation belongs to the schedule that someone saw, not to what
    /// another device made of it since.
    #[test]
    fn a_review_ends_when_its_schedule_changes() {
        let seen = Plan {
            key: PlanKey::Here(1),
            title: "report".into(),
            computer: "My computer".into(),
            server: false,
            account: "Work".into(),
            tool: "Codex".into(),
            folder: String::new(),
            instructions: Some("private words".into()),
            cadence: Cadence::Weekly,
            at: "09:00".into(),
            zone: "CET".into(),
            next: Some("2026-09-18".into()),
            active: true,
            access: None,
            blocked: None,
            editable: false,
            runnable: true,
            runs: Vec::new(),
            earlier: false,
            reading: false,
            checks: None,
        };
        let review = |change| Reviewed {
            plan: seen.clone(),
            change,
            at: Instant::now(),
        };
        let mut paused = seen.clone();
        paused.active = false;
        for change in [Change::Remove, Change::Run] {
            assert_eq!(review(change.clone()).issue(&seen), None);
            let issue = review(change).issue(&paused);
            assert_eq!(
                issue.as_deref(),
                Some("The schedule changed. Review its latest status.")
            );
        }
        // A run that ended since then changes nothing about the schedule.
        let mut ran = seen.clone();
        ran.next = Some("2026-09-25".into());
        assert_eq!(review(Change::Remove).issue(&ran), None);

        let checks = Checks {
            service: togle_session::Service::Email,
            account: "Work".into(),
            computer: "My computer".into(),
            when: String::new(),
            updated: String::new(),
            next: String::new(),
            worker: String::new(),
            fixed: None,
        };
        let mut source = seen.clone();
        source.checks = Some(checks);
        let mut old = review(Change::Remove);
        assert_eq!(old.issue(&source), None);
        old.at = Instant::now().checked_sub(REVIEW).unwrap();
        assert!(old.issue(&source).unwrap().contains("review expired"));
        source.active = false;
        let issue = review(Change::Remove).issue(&source).unwrap();
        assert_eq!(issue, CHANGED);
    }
}
