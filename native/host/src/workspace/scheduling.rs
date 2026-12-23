use super::{Records, Workspace};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeDelta, TimeZone, Weekday};
use chrono_tz::Tz;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_session::{JobRun, JobState, Repeat, Schedule, ScheduledJob, ScheduledJobs, Service};

const MAX_JOBS: usize = 40;
const MAX_ARCHIVED_RUNS: usize = 100;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

/// The time zone of this computer.
pub fn zone() -> Tz {
    iana_time_zone::get_timezone()
        .ok()
        .and_then(|zone| zone.parse::<Tz>().ok())
        .unwrap_or(chrono_tz::UTC)
}

impl Workspace {
    pub fn scheduled_jobs(&self, at: i64) -> ScheduledJobs {
        let zone = zone();
        let today = DateTime::from_timestamp(at, 0).map_or_else(String::new, |stamp| {
            stamp.with_timezone(&zone).date_naive().to_string()
        });
        ScheduledJobs {
            jobs: self
                .records
                .jobs
                .iter()
                .map(|job| self.display_job(job))
                .collect(),
            phone_jobs: self.records.phone_jobs.keys().copied().collect(),
            calendar_disconnect: true,
            schedule_removal: true,
            agent_removal: true,
            past_jobs: self.records.past_jobs.clone(),
            today,
            timezone: zone.name().into(),
            history: self.records.job_history.clone(),
        }
    }

    pub fn save_job(
        &mut self,
        id: Option<u64>,
        version: Option<u64>,
        schedule: Schedule,
        at: i64,
    ) -> Result<ScheduledJob> {
        self.save_job_with_setup(id, version, schedule, at, false)
    }

    pub(super) fn save_job_with_setup(
        &mut self,
        id: Option<u64>,
        version: Option<u64>,
        schedule: Schedule,
        at: i64,
        enable_on_success: bool,
    ) -> Result<ScheduledJob> {
        self.save_job_internal(id, version, schedule, at, enable_on_success, None)
    }

    pub(super) fn save_job_internal(
        &mut self,
        id: Option<u64>,
        version: Option<u64>,
        mut schedule: Schedule,
        at: i64,
        enable_on_success: bool,
        owner: Option<super::PhoneJob>,
    ) -> Result<ScheduledJob> {
        ensure!(
            schedule.profile != super::phone_jobs::PHONE_PROFILE,
            "Choose an agent profile"
        );
        ensure!(
            schedule.meeting.is_none(),
            "Manage a meeting job from Meetings"
        );
        validate(&mut schedule)?;
        let next_at = next(&schedule, at)?.context("Choose a schedule time in the future")?;
        let mut records = self.records.clone();
        let job = if let Some(id) = id {
            let row = records
                .jobs
                .iter_mut()
                .find(|job| job.id == id)
                .context("Unknown scheduled job")?;
            ensure!(
                Some(row.version) == version,
                "The schedule changed in another window"
            );
            ensure!(
                !row.latest.as_ref().is_some_and(|run| run.state.active()),
                "Wait for the current run to finish"
            );
            ensure!(
                row.schedule.meeting == schedule.meeting,
                "Manage a meeting job from Meetings"
            );
            // A local edit adopts the job. A phone edit must preserve the
            // original owner, project, worker, history and on-disk marker.
            if let Some(owner) = &owner {
                ensure!(
                    records.phone_jobs.get(&id) == Some(owner)
                        && row.schedule.profile == super::phone_jobs::PHONE_PROFILE
                        && owner.profile == schedule.profile
                        && row.schedule.folder == schedule.folder
                        && row.schedule.service.is_none()
                        && schedule.service.is_none(),
                    "The scheduled job belongs to another computer or account"
                );
                schedule.profile = super::phone_jobs::PHONE_PROFILE.into();
            } else if let Some(previous) = records.phone_jobs.remove(&id) {
                row.schedule.profile = previous.profile;
            }
            if row.schedule.folder != schedule.folder
                || row.schedule.profile != schedule.profile
                || row.schedule.service != schedule.service
            {
                records.bindings.remove(&id);
                records.reports.remove(&id);
                records.inbox_marks.remove(&id);
                records.inbox.forget(id);
                records.job_history.remove(&id);
                row.latest = None;
                if schedule.service.is_some() {
                    row.enabled = false;
                }
            }
            row.schedule = schedule;
            row.enable_on_success = false;
            row.next_at = Some(next_at);
            row.version += 1;
            let mut display = row.clone();
            if let Some(owner) = owner {
                display.schedule.profile = owner.profile;
            }
            display
        } else {
            ensure!(version.is_none(), "A new job has no previous version");
            ensure!(
                records.jobs.len() < MAX_JOBS,
                "This Native Dev workspace has reached its scheduled job limit"
            );
            records.next_job += 1;
            let row = ScheduledJob {
                id: records.next_job,
                version: 1,
                enabled: schedule.service.is_none() && schedule.meeting.is_none(),
                enable_on_success,
                schedule,
                next_at: Some(next_at),
                latest: None,
            };
            let mut stored = row.clone();
            if let Some(owner) = owner {
                stored.schedule.profile = super::phone_jobs::PHONE_PROFILE.into();
                records.phone_jobs.insert(stored.id, owner);
            }
            records.jobs.push(stored);
            row
        };
        self.replace(records)?;
        Ok(job)
    }

    /// Keep the same run and session identifiers. Retain no launch configuration
    /// for a removed job, even when a previous report is still available. An
    /// Inbox agent also takes its updates and its chat with it.
    pub fn remove_job(&mut self, id: u64, version: u64) -> Result<()> {
        let mut records = self.records.clone();
        let index = records
            .jobs
            .iter()
            .position(|job| job.id == id)
            .context("This schedule is no longer available")?;
        let job = records.jobs.remove(index);
        records.phone_jobs.remove(&id);
        ensure!(
            job.version == version,
            "The schedule changed in another window"
        );
        ensure!(
            job.schedule.meeting.is_none(),
            "Manage a meeting job from Meetings"
        );
        // Its meetings must let go of it first.
        ensure!(
            job.schedule.service != Some(Service::Calendar),
            "Remove this agent in Tasks → Scheduled"
        );
        ensure!(
            !job.latest.as_ref().is_some_and(|run| run.state.active()),
            "Wait for the current run to finish"
        );
        if job.schedule.service.is_some() {
            super::services::forget_agent(&mut records, id);
            return self.replace(records);
        }
        if let Some(last) = job.latest {
            archive_run(&mut records, id, last);
        }
        if records.job_history.contains_key(&id) {
            records.past_jobs.insert(id, job.schedule.title);
        }
        self.replace(records)
    }

    pub fn enable_job(
        &mut self,
        id: u64,
        version: u64,
        enabled: bool,
        at: i64,
    ) -> Result<ScheduledJob> {
        let mut records = self.records.clone();
        let job = records
            .jobs
            .iter_mut()
            .find(|job| job.id == id)
            .context("Unknown scheduled job")?;
        ensure!(
            job.version == version,
            "The schedule changed in another window"
        );
        ensure!(
            !enabled || job.schedule.meeting.is_none(),
            "Prepare the meeting from Meetings"
        );
        if enabled && job.schedule.service.is_some() {
            ensure!(
                togle_session::AgentProfile::supports_recurring_checks(
                    &self.display_job(job).schedule.profile
                ),
                "Automatic checks need a Codex profile with verified allowance. Check this service manually."
            );
            ensure!(
                records.bindings.contains_key(&id)
                    && records.reports.contains_key(&id)
                    && job
                        .latest
                        .as_ref()
                        .is_some_and(|run| run.state == JobState::Finished),
                "Complete a successful service check before enabling recurring checks"
            );
        }
        job.enabled = enabled;
        job.enable_on_success = false;
        if enabled && job.next_at.is_none_or(|due| due <= at) {
            job.next_at =
                Some(next(&job.schedule, at)?.context("Edit the schedule to choose a new time")?);
        }
        job.version += 1;
        let job = self.display_job(job);
        self.replace(records)?;
        Ok(job)
    }

    pub(crate) fn check_manual_job(&self, id: u64) -> Result<()> {
        let job = self
            .records
            .jobs
            .iter()
            .find(|job| job.id == id)
            .context("Unknown scheduled job")?;
        ensure!(
            job.schedule.meeting.is_none(),
            "Prepare the meeting from Meetings"
        );
        Ok(())
    }

    pub fn due(&self, at: i64) -> Option<ScheduledJob> {
        self.records
            .jobs
            .iter()
            .filter(|job| {
                job.enabled
                    && job.next_at.is_some_and(|when| when <= at)
                    && !job.latest.as_ref().is_some_and(|run| run.state.active())
            })
            .min_by_key(|job| job.next_at)
            .map(|job| self.display_job(job))
    }

    pub fn claim(
        &mut self,
        id: u64,
        version: u64,
        at: i64,
        scheduled: bool,
        skip: Option<String>,
    ) -> Result<(Schedule, JobRun)> {
        let mut records = self.records.clone();
        let job = records
            .jobs
            .iter_mut()
            .find(|job| job.id == id)
            .context("Unknown scheduled job")?;
        ensure!(
            job.version == version,
            "The schedule changed in another window"
        );
        ensure!(
            !job.latest.as_ref().is_some_and(|run| run.state.active()),
            "This job already has a run in progress"
        );
        let when = if scheduled {
            let due = job
                .next_at
                .filter(|due| *due <= at && job.enabled)
                .context("This job is not due")?;
            job.next_at = if job.schedule.repeat == Repeat::Once {
                None
            } else {
                next(&job.schedule, at.max(due))?
            };
            due
        } else {
            at
        };
        records.next_run += 1;
        let run = JobRun {
            id: records.next_run,
            at: when,
            state: if skip.is_some() {
                JobState::Skipped
            } else {
                JobState::Starting
            },
            session: None,
            notice: skip,
        };
        let previous = job.latest.replace(run.clone());
        job.version += 1;
        let schedule = self.display_job(job).schedule;
        if schedule.meeting.is_none()
            && let Some(previous) = previous
        {
            archive_run(&mut records, id, previous);
        }
        // Reserve the occurrence and move its schedule forward before creating a provider thread.
        self.replace(records)?;
        Ok((schedule, run))
    }

    pub fn update_run(&mut self, run: JobRun) -> Result<()> {
        let mut records = self.records.clone();
        let job = records
            .jobs
            .iter_mut()
            .find(|job| {
                job.latest
                    .as_ref()
                    .is_some_and(|current| current.id == run.id && current.state.active())
            })
            .context("The run is no longer active")?;
        if !run.state.active() {
            job.enable_on_success = false;
        }
        job.latest = Some(run);
        self.replace(records)
    }
}

fn archive_run(records: &mut Records, job: u64, mut run: JobRun) {
    if let Some(notice) = &mut run.notice
        && let Some((limit, _)) = notice.char_indices().nth(480)
    {
        notice.truncate(limit);
        notice.push('…');
    }
    records.job_history.entry(job).or_default().push(run);
    if records.job_history.values().map(Vec::len).sum::<usize>() > MAX_ARCHIVED_RUNS
        && let Some((&oldest, _)) = records
            .job_history
            .iter()
            .filter_map(|(job, runs)| runs.first().map(|run| (job, run.id)))
            .min_by_key(|(_, id)| *id)
    {
        let runs = records
            .job_history
            .get_mut(&oldest)
            .expect("selected history exists");
        runs.remove(0);
        if runs.is_empty() {
            records.job_history.remove(&oldest);
            records.past_jobs.remove(&oldest);
        }
    }
}

pub(super) fn validate(schedule: &mut Schedule) -> Result<()> {
    schedule.title = schedule.title.trim().to_owned();
    schedule.instructions = schedule.instructions.trim().to_owned();
    ensure!(
        !schedule.title.is_empty()
            && schedule.title.len() <= 180
            && !schedule.title.chars().any(char::is_control),
        "Enter a job title up to 180 bytes"
    );
    ensure!(
        !schedule.instructions.is_empty()
            && schedule.instructions.len() <= 12_000
            && schedule
                .instructions
                .chars()
                .all(|ch| !ch.is_control() || matches!(ch, '\n' | '\t')),
        "Enter job instructions up to 12 KB"
    );
    ensure!(
        schedule.folder.is_absolute() && schedule.folder.is_dir(),
        "Choose an existing project folder"
    );
    Ok(())
}

pub(super) fn next(schedule: &Schedule, after: i64) -> Result<Option<i64>> {
    let timezone = schedule
        .timezone
        .parse::<Tz>()
        .context("Enter an IANA time zone such as Europe/Berlin")?;
    let first = NaiveDate::parse_from_str(&schedule.first_day, "%Y-%m-%d")
        .context("Enter a date as YYYY-MM-DD")?;
    let time =
        NaiveTime::parse_from_str(&schedule.time, "%H:%M").context("Enter a time as HH:MM")?;
    if schedule.repeat == Repeat::Every30Minutes {
        let anchor = timezone
            .from_local_datetime(&first.and_time(time))
            .earliest()
            .context("The first check time does not exist in this time zone")?
            .timestamp();
        return Ok(Some(if after < anchor {
            anchor
        } else {
            after + 1_800 - (after - anchor) % 1_800
        }));
    }
    let current = DateTime::from_timestamp(after, 0).context("Invalid schedule timestamp")?;
    let mut day = if schedule.repeat == Repeat::Once {
        first
    } else {
        first.max(current.with_timezone(&timezone).date_naive())
    };
    for _ in 0..8 {
        if schedule.repeat != Repeat::Weekdays
            || !matches!(day.weekday(), Weekday::Sat | Weekday::Sun)
        {
            let wall = day.and_time(time);
            let local = timezone.from_local_datetime(&wall).earliest();
            if let Some(local) = local.filter(|local| local.timestamp() > after) {
                return Ok(Some(local.timestamp()));
            }
        }
        if schedule.repeat == Repeat::Once {
            break;
        }
        day = day
            .checked_add_signed(TimeDelta::days(1))
            .context("Schedule date is out of range")?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_idle_matching_schedule_can_be_removed_and_the_run_stays_readable() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let at = 1_800_000_000;
        let schedule = Schedule {
            title: "Project weekly summary".into(),
            instructions: "Review the completed changes.".into(),
            profile: "work".into(),
            folder: root.path().to_owned(),
            first_day: "2040-01-01".into(),
            time: "15:00".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Daily,
            meeting: None,
            service: None,
        };
        let first = workspace.save_job(None, None, schedule.clone(), at)?;
        let other = workspace.save_job(None, None, schedule.clone(), at)?;
        let (_, mut run) = workspace.claim(first.id, first.version, at, false, None)?;
        assert!(workspace.remove_job(first.id, first.version + 1).is_err());
        run.state = JobState::Finished;
        run.session = Some(32);
        workspace.update_run(run.clone())?;
        assert!(workspace.remove_job(first.id, first.version).is_err());
        workspace.remove_job(first.id, first.version + 1)?;
        assert!(workspace.remove_job(first.id, first.version + 1).is_err());
        drop(workspace);
        let mut workspace = Workspace::open(root.path())?;
        let report = workspace.scheduled_jobs(at);
        assert!(report.schedule_removal);
        assert_eq!(report.jobs.len(), 1);
        assert_eq!(report.jobs[0].id, other.id);
        assert_eq!(report.past_jobs[&first.id], schedule.title);
        assert_eq!(report.history[&first.id][0].id, run.id);
        assert_eq!(report.history[&first.id][0].session, Some(32));
        assert_eq!(workspace.due(other.next_at.unwrap()).unwrap().id, other.id);
        workspace.remove_job(other.id, other.version)?;
        assert!(workspace.due(other.next_at.unwrap()).is_none());
        assert!(
            !workspace
                .scheduled_jobs(at)
                .past_jobs
                .contains_key(&other.id)
        );
        let new_job = workspace.save_job(None, None, schedule, at)?;
        assert!(new_job.id > other.id);
        // A meeting and its calendar must use their own disconnect flow.
        let row = &mut workspace.records.jobs[0];
        row.schedule.meeting = Some(1);
        assert!(workspace.remove_job(new_job.id, new_job.version).is_err());
        workspace.records.jobs[0].schedule.meeting = None;
        workspace.records.jobs[0].schedule.service = Some(Service::Calendar);
        assert!(workspace.remove_job(new_job.id, new_job.version).is_err());
        for i in 0..MAX_ARCHIVED_RUNS {
            run.id = (i + 2) as u64;
            archive_run(&mut workspace.records, new_job.id, run.clone());
        }
        assert!(!workspace.records.past_jobs.contains_key(&first.id));
        assert!(!workspace.records.job_history.contains_key(&first.id));
        Ok(())
    }

    #[test]
    fn recorded_occurrence_is_not_replayed_after_restart() {
        let folder = tempfile::tempdir().unwrap();
        let stamp = |value| DateTime::parse_from_rfc3339(value).unwrap().timestamp();
        let mut workspace = Workspace::open(folder.path()).unwrap();
        let job = workspace
            .save_job(
                None,
                None,
                Schedule {
                    title: "Weekday review".into(),
                    instructions: "Read the test report".into(),
                    profile: "profile-1".into(),
                    folder: folder.path().to_owned(),
                    first_day: "2026-03-27".into(),
                    time: "09:00".into(),
                    timezone: "Europe/Berlin".into(),
                    repeat: Repeat::Weekdays,
                    service: None,
                    meeting: None,
                },
                stamp("2026-03-26T00:00:00Z"),
            )
            .unwrap();
        let due = stamp("2026-03-27T08:00:00Z");
        assert_eq!(job.next_at, Some(due));
        let (_, run) = workspace
            .claim(job.id, job.version, due, true, None)
            .unwrap();
        drop(workspace);
        let mut reopened = Workspace::open(folder.path()).unwrap();
        let job = reopened.scheduled_jobs(due).jobs.pop().unwrap();
        let interrupted = job.latest.unwrap();
        assert_eq!(interrupted.id, run.id);
        assert_eq!(interrupted.state, JobState::Interrupted);
        assert!(reopened.due(due).is_none());
        assert!(
            reopened
                .claim(job.id, job.version, due, true, None)
                .is_err()
        );
        let monday = stamp("2026-03-30T07:00:00Z");
        assert_eq!(job.next_at, Some(monday));
        assert_eq!(reopened.due(monday).unwrap().id, job.id);
    }

    #[test]
    fn completed_runs_survive_restart_until_the_schedule_scope_changes() {
        let folder = tempfile::tempdir().unwrap();
        let at = DateTime::parse_from_rfc3339("2026-03-26T00:00:00Z")
            .unwrap()
            .timestamp();
        let mut workspace = Workspace::open(folder.path()).unwrap();
        let mut schedule = Schedule {
            title: "Daily review".into(),
            instructions: "Read the test report".into(),
            profile: "profile-1".into(),
            folder: folder.path().to_owned(),
            first_day: "2026-03-27".into(),
            time: "09:00".into(),
            timezone: "Europe/Berlin".into(),
            repeat: Repeat::Daily,
            service: None,
            meeting: None,
        };
        let job = workspace
            .save_job(None, None, schedule.clone(), at)
            .unwrap();
        let (_, mut first) = workspace
            .claim(job.id, job.version, at, false, None)
            .unwrap();
        assert!(
            workspace
                .claim(job.id, job.version + 1, at + 1, false, None)
                .is_err()
        );
        first.state = JobState::Finished;
        first.session = Some(8);
        workspace.update_run(first.clone()).unwrap();
        let (_, second) = workspace
            .claim(
                job.id,
                job.version + 1,
                at + 2,
                false,
                Some("Skipped".into()),
            )
            .unwrap();
        drop(workspace);

        let mut workspace = Workspace::open(folder.path()).unwrap();
        let report = workspace.scheduled_jobs(at);
        assert_eq!(report.jobs[0].latest.as_ref().unwrap().id, second.id);
        assert_eq!(report.history[&job.id].len(), 1);
        assert_eq!(report.history[&job.id][0].id, first.id);
        assert_eq!(report.history[&job.id][0].session, Some(8));

        schedule.profile = "different-profile".into();
        workspace
            .save_job(Some(job.id), Some(report.jobs[0].version), schedule, at)
            .unwrap();
        assert!(workspace.scheduled_jobs(at).history.is_empty());
        assert!(workspace.scheduled_jobs(at).jobs[0].latest.is_none());
    }
}
