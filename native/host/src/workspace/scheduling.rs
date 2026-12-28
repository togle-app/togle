use super::{Records, Workspace};
use crate::archive::Row;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeDelta, TimeZone, Weekday};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::PoisonError;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_session::{
    AgentProfile, EarlierRuns, JobRun, JobState, Repeat, Schedule, ScheduledJob, ScheduledJobs,
    Service, Task, TaskAccount,
    reading::{Hold, hold},
};

/// So many of the latest runs stay with the schedules. The ones before them
/// are in the archive.
const RECENT_RUNS: usize = 100;
/// The runs of one page of older ones.
const RUN_PAGE: usize = 60;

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
        let mut history = self.records.job_history.clone();
        // A removed schedule keeps its last run in sight.
        let gone = self.records.past_jobs.keys();
        for job in gone.filter(|job| !self.records.job_history.contains_key(job)) {
            history.extend(self.last_archived(*job).map(|run| (*job, vec![run])));
        }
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
            ended: Some(self.records.ended_checks.iter().copied().collect()),
            past_jobs: self.records.past_jobs.clone(),
            today,
            timezone: zone.name().into(),
            history,
            manual_runs: self.records.manual_runs.iter().copied().collect(),
            run_tasks: self.run_tasks(),
            follow_ups: true,
            earlier: self.earlier_counts(),
            github: self.records.github.clone(),
            limits: true,
            source_links: Default::default(),
            account_terminals: Default::default(),
        }
    }

    /// The report tasks that still exist.
    fn run_tasks(&self) -> std::collections::BTreeMap<u64, u64> {
        if self.records.run_tasks.is_empty() {
            return Default::default();
        }
        let tasks: HashSet<_> = self.records.tasks.iter().map(|row| row.id).collect();
        let kept = |task: &u64| tasks.contains(task);
        self.records
            .run_tasks
            .iter()
            .filter(|(_, task)| kept(task))
            .map(|(&run, &task)| (run, task))
            .collect()
    }

    /// Drops what stays of a removed schedule.
    pub fn forget_schedule(&mut self, id: u64) -> Result<()> {
        ensure!(
            !self.records.jobs.iter().any(|job| job.id == id),
            "Remove the schedule before its history"
        );
        let mut records = self.records.clone();
        records.forget_runs(id);
        records.past_jobs.remove(&id);
        self.replace(records)
    }

    /// A task to read the report of a run. The same run gets the same task.
    /// `account_of` gives the account of the agent with a schedule key.
    pub fn add_run_task(
        &mut self,
        run: u64,
        account_of: impl FnOnce(&str) -> TaskAccount,
    ) -> Result<Task> {
        if let Some(&task) = self.run_tasks().get(&run) {
            let task = self.tasks().into_iter().find(|row| row.id == task);
            return task.context("Unknown task");
        }
        let job = self
            .records
            .jobs
            .iter()
            .find(|job| {
                let latest = job.latest.iter();
                let history = self.records.job_history.get(&job.id);
                latest
                    .chain(history.into_iter().flatten())
                    .any(|one| one.id == run && one.state == JobState::Finished)
                    || self
                        .earlier_run(job.id, run)
                        .is_some_and(|one| one.state == JobState::Finished)
            })
            .context("This report changed. Reopen the schedule.")?;
        let mut title = format!("Review report · {}", job.schedule.title);
        if let Some((end, _)) = title.char_indices().nth(480) {
            title.truncate(end);
        }
        let account = account_of(&job.schedule.profile);
        let task = self.save_task_for(None, None, title, String::new(), false, Some(account))?;
        let mut records = self.records.clone();
        let kept: HashSet<_> = records.tasks.iter().map(|task| task.id).collect();
        records.run_tasks.retain(|_, task| kept.contains(task));
        records.run_tasks.insert(run, task.id);
        self.replace(records)?;
        Ok(task)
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
            "Manage a meeting job from Calendar"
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
                "Manage a meeting job from Calendar"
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
            let moved = row.schedule.profile != schedule.profile
                || row.schedule.service != schedule.service;
            let before = moved.then(|| row.schedule.clone());
            if row.schedule.folder != schedule.folder || moved {
                records.bindings.remove(&id);
                records.reports.remove(&id);
                records.inbox_marks.remove(&id);
                records.inbox.forget(id);
                records.job_history.remove(&id);
                records.forgotten.push(id);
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
            if let Some(before) = before {
                super::services::pause_briefing(&mut records, id, &before);
            }
            display
        } else {
            ensure!(version.is_none(), "A new job has no previous version");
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
            "Manage a meeting job from Calendar"
        );
        // Its meetings must let go of it first.
        ensure!(
            job.schedule.service != Some(Service::Calendar),
            "Unassign this agent in Connected tools"
        );
        ensure!(
            !job.latest.as_ref().is_some_and(|run| run.state.active()),
            "Wait for the current run to finish"
        );
        if job.schedule.service.is_some() {
            super::services::forget_agent(&mut records, id);
            super::services::pause_briefing(&mut records, id, &job.schedule);
            return self.replace(records);
        }
        if let Some(last) = job.latest {
            archive_run(&mut records, id, last);
        }
        if records.job_history.contains_key(&id) || self.earlier_counts().contains_key(&id) {
            records.past_jobs.insert(id, job.schedule.title);
        }
        self.replace(records)
    }

    /// Ends the checks of a background agent. It stays connected, and its
    /// last report, runs and chat stay too.
    pub fn end_checks(&mut self, id: u64, version: u64) -> Result<()> {
        let mut records = self.records.clone();
        let job = records
            .jobs
            .iter_mut()
            .find(|job| job.id == id)
            .context("This schedule is no longer available")?;
        ensure!(
            job.version == version,
            "The schedule changed in another window"
        );
        ensure!(
            job.schedule.service.is_some() && job.schedule.meeting.is_none(),
            "Only a background agent has checks"
        );
        ensure!(
            !job.latest.as_ref().is_some_and(|run| run.state.active()),
            "Wait for the current run to finish"
        );
        job.enabled = false;
        job.enable_on_success = false;
        job.version += 1;
        records.ended_checks.insert(id);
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
            "Prepare the meeting from Calendar"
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
        if enabled {
            records.ended_checks.remove(&id);
        }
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
            "Prepare the meeting from Calendar"
        );
        Ok(())
    }

    /// Whether the job can only read. A brief for a meeting and a check
    /// through GitHub CLI get no tools. Any other check needs an agent that
    /// can be held to the tools that read.
    pub(crate) fn only_reads(&self, id: u64) -> bool {
        let Some(job) = self.records.jobs.iter().find(|job| job.id == id) else {
            return false;
        };
        let profile = self.display_job(job).schedule.profile;
        let held = hold(AgentProfile::scheduled_provider(&profile)) == Hold::Tools;
        job.schedule.meeting.is_some()
            || job.schedule.service.is_some() && (held || self.records.github.contains_key(&id))
    }

    /// Where a task on a schedule works and which agent does it. None for a
    /// check of a service and for a brief.
    #[cfg(feature = "geni-api")]
    pub(crate) fn work_of(&self, id: u64) -> Option<(std::path::PathBuf, String)> {
        let job = self.records.jobs.iter().find(|job| job.id == id)?;
        let schedule = self.display_job(job).schedule;
        // A check that can do more than read is still no task.
        let task = schedule.service.is_none() && schedule.meeting.is_none();
        task.then_some((schedule.folder, schedule.profile))
    }

    pub(crate) fn job_version(&self, id: u64) -> Option<u64> {
        let job = self.records.jobs.iter().find(|job| job.id == id)?;
        Some(job.version)
    }

    /// The check that is due first. The ones in `waits` let the others run.
    pub fn due(&self, at: i64, waits: &BTreeSet<u64>) -> Option<ScheduledJob> {
        self.records
            .jobs
            .iter()
            .filter(|job| {
                job.enabled
                    && job.next_at.is_some_and(|when| when <= at)
                    && !job.latest.as_ref().is_some_and(|run| run.state.active())
                    && !waits.contains(&job.id)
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
            // Check status shows the time we tried, including when the host
            // just woke up. The last successful report has its own timestamp.
            if job.schedule.service.is_some() {
                at
            } else {
                due
            }
        } else {
            at
        };
        if let Some(source) = records.github.get_mut(&id) {
            source.trouble = None;
        }
        records.next_run += 1;
        if !scheduled {
            records.manual_runs.insert(records.next_run);
        }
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
        crate::save::now(|| self.replace(records))?;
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
}

/// A run in the archive.
#[derive(Serialize, Deserialize)]
struct Earlier {
    run: JobRun,
    /// Someone started it by hand.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    manual: bool,
}

fn shelf(job: u64) -> String {
    format!("run/{job}")
}

impl Records {
    /// The history of a schedule goes, also the part in the archive.
    pub(super) fn forget_runs(&mut self, job: u64) {
        self.job_history.remove(&job);
        self.forgotten.push(job);
    }
}

impl Workspace {
    /// Moves all but the latest runs into the archive. They stay when it
    /// can't take them. Returns whether any moved.
    pub(super) fn move_earlier_runs(&self, records: &mut Records) -> bool {
        let count: usize = records.job_history.values().map(Vec::len).sum();
        if count <= RECENT_RUNS {
            return false;
        }
        let mut ids: Vec<_> = records.job_history.values().flatten().collect();
        ids.sort_unstable_by_key(|run| run.id);
        let first = ids[count - RECENT_RUNS].id;
        let mut rows = Vec::new();
        for (&job, runs) in &records.job_history {
            for run in runs.iter().filter(|run| run.id < first) {
                let earlier = Earlier {
                    run: run.clone(),
                    manual: records.manual_runs.contains(&run.id),
                };
                let Ok(body) = serde_json::to_vec(&earlier) else {
                    return false;
                };
                let row = Row {
                    place: run.id.cast_signed(),
                    id: run.id.to_string(),
                    body,
                };
                rows.push((shelf(job), row));
            }
        }
        let rows = rows
            .iter()
            .map(|(shelf, row)| (shelf.as_str(), row.clone()));
        if self.archive.keep(rows).is_err() {
            return false;
        }
        for runs in records.job_history.values_mut() {
            runs.retain(|run| run.id >= first);
        }
        records.job_history.retain(|_, runs| !runs.is_empty());
        let latest = records.jobs.iter().filter_map(|job| job.latest.as_ref());
        let latest: HashSet<_> = latest.map(|run| run.id).collect();
        records
            .manual_runs
            .retain(|run| *run >= first || latest.contains(run));
        true
    }

    /// Called once the records no longer name these schedules' runs.
    pub(super) fn forget_earlier_runs(&mut self, jobs: Vec<u64>, moved: bool) {
        let changed = moved || !jobs.is_empty();
        self.records.forgotten.extend(jobs);
        let archive = &self.archive;
        // What the disk refuses is tried again with the next change.
        self.records
            .forgotten
            .retain(|job| archive.forget(&shelf(*job)).is_err());
        if changed {
            *self
                .earlier_runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    fn earlier_counts(&self) -> BTreeMap<u64, u64> {
        let mut known = self
            .earlier_runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if known.is_none() {
            let Ok(counts) = self.archive.counts("run/") else {
                return BTreeMap::new();
            };
            let count = |(shelf, runs): (String, u64)| {
                let job = shelf.strip_prefix("run/")?.parse().ok()?;
                Some((job, runs))
            };
            *known = Some(counts.into_iter().filter_map(count).collect());
        }
        known.clone().unwrap_or_default()
    }

    fn last_archived(&self, job: u64) -> Option<JobRun> {
        let rows = self.archive.page(&shelf(job), None, 1, usize::MAX).ok()?;
        let last: Earlier = serde_json::from_slice(&rows.first()?.body).ok()?;
        Some(last.run)
    }

    fn earlier_run(&self, job: u64, run: u64) -> Option<JobRun> {
        let row = self.archive.get(&shelf(job), &run.to_string()).ok()??;
        serde_json::from_slice::<Earlier>(&row.body)
            .ok()
            .map(|one| one.run)
    }

    /// A page of runs before this one, the newest first.
    pub fn earlier_runs(&self, job: u64, before: Option<u64>) -> Result<EarlierRuns> {
        let before = before.map(|run| (run.cast_signed(), run.to_string()));
        let before = before.as_ref().map(|(place, id)| (*place, id.as_str()));
        let mut rows = self
            .archive
            .page(&shelf(job), before, RUN_PAGE + 1, 1024 * 1024)?;
        let mut page = EarlierRuns {
            more: rows.len() > RUN_PAGE,
            ..EarlierRuns::default()
        };
        rows.truncate(RUN_PAGE);
        for row in rows {
            let Earlier { run, manual } = serde_json::from_slice(&row.body)?;
            if manual {
                page.manual.push(run.id);
            }
            page.runs.push(run);
        }
        Ok(page)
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
        let runs = match schedule.repeat {
            Repeat::Weekdays => !matches!(day.weekday(), Weekday::Sat | Weekday::Sun),
            Repeat::Weekly => day.weekday() == first.weekday(),
            _ => true,
        };
        if runs {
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
        assert_eq!(
            workspace
                .due(other.next_at.unwrap(), &Default::default())
                .unwrap()
                .id,
            other.id
        );
        workspace.remove_job(other.id, other.version)?;
        assert!(
            workspace
                .due(other.next_at.unwrap(), &Default::default())
                .is_none()
        );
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
        // Many later runs move it into the archive. It stays readable there.
        let mut records = workspace.records.clone();
        for i in 0..RECENT_RUNS {
            run.id = (i + 2) as u64;
            archive_run(&mut records, new_job.id, run.clone());
        }
        workspace.replace(records)?;
        let mut workspace = Workspace::open(root.path())?;
        assert!(!workspace.records.job_history.contains_key(&first.id));
        let report = workspace.scheduled_jobs(at);
        assert_eq!(report.past_jobs[&first.id], "Project weekly summary");
        assert_eq!(report.earlier[&first.id], 1);
        assert_eq!(report.history[&first.id][0].session, Some(32));
        let page = workspace.earlier_runs(first.id, None)?;
        assert_eq!((page.runs[0].id, page.runs[0].session), (1, Some(32)));
        assert_eq!(page.manual, [1]);
        // A run of a schedule that is still here can become a task.
        assert_eq!(report.earlier.len(), 1);
        assert!(!page.more);
        workspace.forget_schedule(first.id)?;
        assert!(workspace.earlier_runs(first.id, None)?.runs.is_empty());
        assert!(workspace.scheduled_jobs(at).earlier.is_empty());
        Ok(())
    }

    #[test]
    fn a_briefing_pauses_when_its_account_gets_another_agent() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let at = now();
        let plan = |title: &str, profile: &str, service| Schedule {
            title: title.into(),
            instructions: "Read it".into(),
            profile: profile.into(),
            folder: root.path().to_owned(),
            first_day: "2099-01-01".into(),
            time: "09:00".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Daily,
            meeting: None,
            service,
        };
        let email = Some(Service::Email);
        let save = |workspace: &mut Workspace, schedule| {
            workspace.save_job(None, None, schedule, at).unwrap()
        };
        let work = save(&mut workspace, plan("Email · Work · Codex", "a", email));
        let slack = save(
            &mut workspace,
            plan("Slack · Work · Codex", "a", Some(Service::Slack)),
        );
        let own = save(&mut workspace, plan("Email · Personal · Codex", "b", email));
        let brief = save(&mut workspace, plan("Work morning brief", "a", None));
        let other = save(&mut workspace, plan("Personal morning brief", "b", None));
        let runs = |workspace: &Workspace, id| {
            let mut jobs = workspace.records.jobs.iter();
            jobs.find(|job| job.id == id).unwrap().enabled
        };

        // Another tool of the account changes nothing for the briefing.
        workspace.remove_job(slack.id, slack.version)?;
        assert!(runs(&workspace, brief.id));
        // A new title keeps the agent.
        let named = plan("Email · Work", "a", email);
        let work = workspace.save_job(Some(work.id), Some(work.version), named, at)?;
        assert!(runs(&workspace, brief.id));
        let moved = plan("Email · Work", "c", email);
        let work = workspace.save_job(Some(work.id), Some(work.version), moved, at)?;
        assert!(!runs(&workspace, brief.id));
        assert!(runs(&workspace, other.id), "The other account goes on.");

        // Someone looked at it and turned it on again. A second agent for the
        // same source keeps it going, the last one doesn't.
        let version = |workspace: &Workspace| {
            let mut jobs = workspace.records.jobs.iter();
            jobs.find(|job| job.id == brief.id).unwrap().version
        };
        let seen = version(&workspace);
        workspace.enable_job(brief.id, seen, true, at)?;
        let second = save(
            &mut workspace,
            plan("Email · Work · Claude Code", "d", email),
        );
        workspace.remove_job(work.id, work.version)?;
        assert!(runs(&workspace, brief.id));
        workspace.remove_job(second.id, second.version)?;
        assert!(!runs(&workspace, brief.id));
        workspace.remove_job(own.id, own.version)?;
        assert!(!runs(&workspace, other.id));
        Ok(())
    }

    #[test]
    fn a_weekly_run_is_taken_once_and_moves_a_week() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = Workspace::open(root.path())?;
        let stamp = |value| DateTime::parse_from_rfc3339(value).unwrap().timestamp();
        let schedule = Schedule {
            title: "Inspect builds".into(),
            instructions: "Inspect builds".into(),
            profile: "work".into(),
            folder: root.path().to_owned(),
            // A Tuesday.
            first_day: "2026-09-15".into(),
            time: "09:16".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Weekly,
            meeting: None,
            service: None,
        };
        let job = workspace.save_job(None, None, schedule, stamp("2026-09-15T09:15:00Z"))?;
        let due = stamp("2026-09-15T09:16:00Z");
        assert_eq!(job.next_at, Some(due));
        assert!(workspace.due(due - 1, &Default::default()).is_none());
        workspace.claim(job.id, job.version, due, true, None)?;
        assert!(workspace.due(due, &Default::default()).is_none());
        let next = workspace.scheduled_jobs(due).jobs[0].next_at;
        assert_eq!(next, Some(stamp("2026-09-22T09:16:00Z")));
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
        assert!(reopened.due(due, &Default::default()).is_none());
        assert!(
            reopened
                .claim(job.id, job.version, due, true, None)
                .is_err()
        );
        let monday = stamp("2026-03-30T07:00:00Z");
        assert_eq!(job.next_at, Some(monday));
        assert_eq!(
            reopened.due(monday, &Default::default()).unwrap().id,
            job.id
        );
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
