use super::Workspace;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeDelta, TimeZone, Weekday};
use chrono_tz::Tz;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_session::{JobRun, JobState, Repeat, Schedule, ScheduledJob, ScheduledJobs};

const MAX_JOBS: usize = 40;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

impl Workspace {
    pub fn scheduled_jobs(&self, at: i64) -> ScheduledJobs {
        let zone = iana_time_zone::get_timezone()
            .ok()
            .and_then(|zone| zone.parse::<Tz>().ok())
            .unwrap_or(chrono_tz::UTC);
        let today = DateTime::from_timestamp(at, 0).map_or_else(String::new, |stamp| {
            stamp.with_timezone(&zone).date_naive().to_string()
        });
        ScheduledJobs {
            jobs: self.records.jobs.clone(),
            today,
            timezone: zone.name().into(),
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
        mut schedule: Schedule,
        at: i64,
        enable_on_success: bool,
    ) -> Result<ScheduledJob> {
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
            if row.schedule.folder != schedule.folder
                || row.schedule.profile != schedule.profile
                || row.schedule.service != schedule.service
            {
                records.bindings.remove(&id);
                records.reports.remove(&id);
                row.latest = None;
                if schedule.service.is_some() {
                    row.enabled = false;
                }
            }
            row.schedule = schedule;
            row.enable_on_success = false;
            row.next_at = Some(next_at);
            row.version += 1;
            row.clone()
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
            records.jobs.push(row.clone());
            row
        };
        self.replace(records)?;
        Ok(job)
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
        if enabled && job.schedule.service.is_some() {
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
        let job = job.clone();
        self.replace(records)?;
        Ok(job)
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
            .cloned()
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
        job.latest = Some(run.clone());
        job.version += 1;
        let schedule = job.schedule.clone();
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
}
