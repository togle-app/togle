//! What the last checks of the shared sources say. A revoked source disappears
//! from it.
use togle_session::{JobState, group_reports::CheckStatus};

struct Line {
    host: String,
    check: CheckStatus,
}
#[derive(Default)]
pub struct CheckList(Vec<Line>);

fn status(check: &CheckStatus) -> &'static str {
    match check.state {
        Some(JobState::Starting | JobState::Working) => "Checking…",
        Some(JobState::Skipped) => "Last check skipped",
        Some(JobState::Failed) => "Last check failed",
        Some(JobState::Interrupted) => "Last check interrupted",
        _ if check.partial => "Partial calendar",
        _ if check.checked_at.is_none() => "No results yet",
        _ if !check.enabled => "Recurring checks off",
        _ => "Scheduled",
    }
}

impl CheckList {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn shared(&mut self, origin: super::Origin<'_>, checks: &[CheckStatus]) {
        self.0.extend(checks.iter().map(|check| Line {
            host: origin.name.to_owned(),
            check: check.clone(),
        }));
    }

    /// What to say about each source that needs a look, such as
    /// "Work · VEGA · Last check failed".
    pub fn troubles(&self) -> Vec<String> {
        let rows = self.0.iter().filter(|line| line.check.attention());
        rows.map(|line| {
            let source = &line.check.source;
            format!("{source} · {} · {}", line.host, status(&line.check))
        })
        .collect()
    }
}
