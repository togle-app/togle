//! A published report and the latest run can be different. Keep both visible
//! without attaching profile IDs, provider errors, instructions or controls.
use super::Page;
use crate::{
    JobState, ScheduledJob, Service, ServiceReport, ServiceRows,
    github::{GithubSource, is_repository},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckStatus {
    pub source: String,
    pub service: Service,
    pub state: Option<JobState>,
    pub checked_at: Option<i64>,
    pub enabled: bool,
    pub next_at: Option<i64>,
    pub partial: bool,
    /// How often another agent took the source over there. Conversations
    /// about what an earlier agent found don't belong to this one.
    #[serde(default, skip_serializing_if = "first")]
    pub assignment: u64,
    /// Its schedule on that computer. An older host does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<u64>,
    /// It has a schedule that waits for someone to resume it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// It reads through the GitHub CLI of its computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<GithubSource>,
    /// Its computer keeps the agent to tools that read. An older one does not
    /// say it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

fn first(times: &u64) -> bool {
    *times == 0
}

impl CheckStatus {
    /// Only the host knows whether checks that don't run wait or ended.
    pub fn from_job(
        job: &ScheduledJob,
        source: String,
        published: Option<&ServiceReport>,
    ) -> Option<Self> {
        let service = job.schedule.service?;
        let source = if source.trim().is_empty()
            || source.len() > 1024
            || source.chars().any(char::is_control)
        {
            service.label().to_owned()
        } else {
            source
        };
        let report = published.filter(|r| r.job == job.id);
        Some(Self {
            source,
            service,
            state: job.latest.as_ref().map(|run| run.state),
            checked_at: report.map(|r| r.updated_at),
            enabled: job.enabled,
            next_at: if job.enabled { job.next_at } else { None },
            partial: report.is_some_and(|r| {
                matches!(
                    r.rows,
                    ServiceRows::Calendar {
                        complete: false,
                        ..
                    }
                )
            }),
            assignment: 0,
            job: Some(job.id),
            paused: false,
            github: None,
            held: false,
        })
    }
    pub fn attention(&self) -> bool {
        self.partial
            || matches!(
                self.state,
                Some(JobState::Failed | JobState::Interrupted | JobState::Skipped)
            )
    }
}

pub(super) fn valid(list: &[CheckStatus], page: Page) -> bool {
    list.len() <= 40
        && list.iter().all(|c| {
            crate::service_agents::page(c.service) == page
                && !c.source.trim().is_empty()
                && c.source.len() <= 1024
                && !c.source.chars().any(char::is_control)
                && c.checked_at
                    .is_some_and(|at| (1..=253_402_300_799).contains(&at))
                && c.next_at
                    .is_none_or(|at| c.enabled && (1..=253_402_300_799).contains(&at))
                && !(c.enabled && c.paused)
                && (!c.partial || page == Page::Meetings)
                && c.github.as_ref().is_none_or(|source| {
                    c.service == Service::Github && is_repository(&source.repository)
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_published_status_on_the_correct_page_is_shareable() {
        let mut row = CheckStatus {
            service: Service::Calendar,
            source: "Work calendar".into(),
            checked_at: Some(12),
            next_at: None,
            state: Some(JobState::Skipped),
            enabled: false,
            partial: false,
            assignment: 0,
            job: None,
            paused: true,
            github: None,
            held: false,
        };
        let allowed = |r: &CheckStatus| valid(std::slice::from_ref(r), Page::Meetings);
        assert!(allowed(&row) && row.attention());
        assert!(!valid(std::slice::from_ref(&row), Page::Inbox));
        assert!(!valid(&vec![row.clone(); 41], Page::Meetings));
        row.state = Some(JobState::Finished);
        assert!(!row.attention());
        row.partial = true;
        assert!(allowed(&row) && row.attention());
        row.next_at = Some(15);
        assert!(!allowed(&row));
        row.enabled = true;
        assert!(!allowed(&row), "it runs or it is paused");
        row.paused = false;
        assert!(allowed(&row));
        row.checked_at = None;
        assert!(!allowed(&row));
        row.checked_at = Some(12);
        row.source = "Mail\nspoof".into();
        assert!(!allowed(&row));
    }
}
