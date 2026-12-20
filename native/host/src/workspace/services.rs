use super::Workspace;
use crate::services::{Check, Checked};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
use std::path::PathBuf;
use togle_session::{
    AgentProfile, JobRun, JobState, Repeat, Schedule, ScheduledJob, Service, ServiceReport,
    ServiceRows,
};

impl Workspace {
    pub fn connect_service(
        &mut self,
        profile: AgentProfile,
        service: Service,
        folder: PathBuf,
        recurring: bool,
        at: i64,
    ) -> Result<ScheduledJob> {
        let folder = std::fs::canonicalize(folder).context("Choose an existing project folder")?;
        let key = profile.schedule_key();
        ensure!(
            !self
                .records
                .jobs
                .iter()
                .any(|job| job.schedule.service == Some(service)
                    && job.schedule.profile == key
                    && (job.schedule.folder == folder
                        || std::fs::canonicalize(&job.schedule.folder)
                            .is_ok_and(|previous| previous == folder))),
            "This service is already connected to that profile in this project"
        );
        let date = self.scheduled_jobs(at);
        let (time, repeat) = if service == Service::Calendar {
            ("00:00", Repeat::Every30Minutes)
        } else {
            ("09:00", Repeat::Weekdays)
        };
        self.save_job_with_setup(
            None,
            None,
            Schedule {
                title: format!("{} · {}", service.label(), profile.label()),
                instructions: "Review unresolved requests and upcoming deadlines.".into(),
                profile: key,
                folder,
                first_day: date.today,
                time: time.into(),
                timezone: date.timezone,
                repeat,
                service: Some(service),
                meeting: None,
            },
            at,
            recurring,
        )
    }

    pub fn service_report(&self, job: u64) -> Vec<ServiceReport> {
        self.records
            .reports
            .get(&job)
            .cloned()
            .into_iter()
            .collect()
    }

    pub fn fail_service_check(&mut self, job: u64, run: JobRun, retryable: bool) -> Result<()> {
        let mut records = self.records.clone();
        let schedule = records
            .jobs
            .iter_mut()
            .find(|record| record.id == job)
            .context("This service connection is no longer available")?;
        let previous = schedule
            .latest
            .as_mut()
            .filter(|current| current.id == run.id && current.state.active())
            .context("The service check is no longer active")?;
        *previous = run;
        schedule.enable_on_success = false;
        if !retryable {
            schedule.enabled = false;
            schedule.version += 1;
        }
        self.replace(records)
    }

    pub fn publish_service_check(
        &mut self,
        job: u64,
        mut run: JobRun,
        request: &Check,
        report: Checked,
        at: i64,
    ) -> Result<()> {
        let mut records = self.records.clone();
        let schedule = records
            .jobs
            .iter_mut()
            .find(|record| record.id == job)
            .context("This service connection is no longer available")?;
        let previous_run = schedule
            .latest
            .as_mut()
            .filter(|latest| latest.id == run.id && latest.state.active())
            .context("The service check is no longer active")?;
        if report.binding.is_none()
            && records.bindings.contains_key(&job)
            && matches!(&report.rows, ServiceRows::Inbox { items } if !items.is_empty())
        {
            run.state = JobState::Failed;
            run.notice = Some(
                "The service account could not be verified. Check the selected profile.".into(),
            );
            *previous_run = run;
            schedule.enabled = false;
            schedule.enable_on_success = false;
            schedule.version += 1;
            return self.replace(records);
        }
        if let Some(binding) = report.binding {
            if records
                .bindings
                .get(&job)
                .is_some_and(|previous| previous != &binding)
            {
                run.state = JobState::Failed;
                run.notice = Some("The connected account changed. Review the CLI profile and create a new connection.".into());
                *previous_run = run;
                schedule.enabled = false;
                schedule.enable_on_success = false;
                schedule.version += 1;
                return self.replace(records);
            }
            records.bindings.insert(job, binding);
        }
        let mut rows = report.rows;
        if let ServiceRows::Calendar { events, complete } = &mut rows
            && let Some(ServiceReport {
                rows:
                    ServiceRows::Calendar {
                        events: previous, ..
                    },
                ..
            }) = records.reports.get(&job)
        {
            let (from, to) = request.range();
            let known: BTreeSet<_> = events.iter().map(|event| event.remote.as_str()).collect();
            let mut keep: Vec<_> = previous
                .iter()
                .filter(|event| {
                    !known.contains(event.remote.as_str())
                        && (!*complete || event.start >= to || event.end <= from)
                })
                .cloned()
                .collect();
            events.append(&mut keep);
            events.sort_by_key(|event| event.start);
        }
        records.reports.insert(
            job,
            ServiceReport {
                job,
                updated_at: at,
                rows,
            },
        );
        if std::mem::take(&mut schedule.enable_on_success) {
            if records.bindings.contains_key(&job) {
                schedule.next_at = super::scheduling::next(&schedule.schedule, at)?;
                schedule.enabled = schedule.next_at.is_some();
            } else {
                run.notice =
                    Some("Checked once. Recurring checks need a verified service account.".into());
            }
            schedule.version += 1;
        }
        *previous_run = run;
        self.replace(records)
    }
}
