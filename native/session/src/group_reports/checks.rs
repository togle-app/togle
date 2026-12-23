//! A published report and the latest run can be different. Keep both visible
//! without attaching profile IDs, provider errors, instructions or controls.
use super::Page;
use crate::{JobState, ScheduledJob, Service, ServiceReport, ServiceRows};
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
}

impl CheckStatus {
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
                && (!c.partial || page == Page::Meetings)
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
        row.checked_at = None;
        assert!(!allowed(&row));
        row.checked_at = Some(12);
        row.source = "Mail\nspoof".into();
        assert!(!allowed(&row));
    }
}
