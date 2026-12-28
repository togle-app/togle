//! Schedule requests may only operate on a current job exposed to the same
//! phone. A version is consumed by the workspace before any process starts.
use super::Host;
use crate::{
    reach_setup::{Peer, project_request_id, shared_schedule},
    workspace::Workspace,
};
use anyhow::Result;
use serde_json::{Value, json};
#[cfg(test)]
use std::path::Path;
use togle_session::{
    JobState,
    schedules::{
        Action, Availability, Change, HISTORY_LIMIT, Outcome, RunSummary, Runs, RunsQuery,
    },
};

fn check(
    workspace: &Workspace,
    folder: &crate::reach_setup::SharedFolder,
    grant: Option<&str>,
    now: i64,
    request: &Value,
) -> Result<Change, Outcome> {
    let grant = grant.ok_or(Outcome::Denied)?;
    let change = serde_json::from_value::<Change>(request.clone()).map_err(|_| Outcome::Invalid)?;
    let target = &change.target;
    if !target.valid() || target.grant != grant {
        return Err(Outcome::Denied);
    }
    let current = workspace
        .scheduled_jobs(now)
        .jobs
        .into_iter()
        .filter(|job| shared_schedule(job, folder))
        .find(|job| job.id == target.id)
        .ok_or(Outcome::Denied)?;
    if current.version != target.version {
        return Err(Outcome::Changed);
    }
    let availability = Availability::new(
        current.enabled,
        current.schedule.repeat,
        current.next_at,
        current.latest.as_ref().map(|run| run.state),
    );
    if !availability.allows(change.action) {
        return Err(Outcome::Changed);
    }
    Ok(change)
}

/// The runs before the ones that a report has, for a device with the right to
/// this schedule. Like the report, they say when and how a run ended.
fn earlier(
    workspace: &Workspace,
    folder: &crate::reach_setup::SharedFolder,
    grant: Option<&str>,
    now: i64,
    request: &Value,
) -> Result<Option<Runs>> {
    let query = serde_json::from_value::<RunsQuery>(request.clone()).ok();
    let query = query.filter(|query| {
        query.target.valid() && grant.is_some_and(|grant| query.target.grant == grant)
    });
    let Some(RunsQuery { target, before }) = query else {
        return Ok(None);
    };
    let scheduled = workspace.scheduled_jobs(now);
    let mut jobs = scheduled.jobs.iter();
    let job = jobs.find(|job| job.id == target.id && shared_schedule(job, folder));
    let Some(job) = job else {
        return Ok(None);
    };
    let previous = scheduled.history.get(&job.id).into_iter().flatten().rev();
    let recent = job.latest.iter().chain(previous);
    let mut runs: Vec<_> = match before {
        None => recent.skip(HISTORY_LIMIT).cloned().collect(),
        Some(before) => recent.filter(|run| run.id < before).cloned().collect(),
    };
    let mut more = scheduled.earlier.contains_key(&job.id);
    if runs.is_empty() {
        let page = workspace.earlier_runs(job.id, before)?;
        (runs, more) = (page.runs, page.more);
    }
    Ok(Some(Runs {
        next: runs.last().filter(|_| more).map(|run| run.id),
        runs: runs
            .iter()
            .map(|run| RunSummary {
                at: run.at,
                state: run.state,
            })
            .collect(),
    }))
}

impl Host {
    pub(super) fn paired_schedule_runs(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Value> {
        let id = project_request_id(request, peer.now)?;
        let access = &mut self.reach_setup.access;
        let epoch = access.schedule_epoch(peer.book, peer.pass, folder)?;
        let now = (peer.now / 1000) as i64;
        let runs = earlier(
            &self.workspace,
            folder,
            epoch.as_deref(),
            now,
            &request["request"],
        )?;
        Ok(json!({"kind":"native-schedule-runs-report","n":id,"response":runs}))
    }

    pub(super) fn paired_schedule(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Value> {
        let id = project_request_id(request, peer.now)?;
        let now = (peer.now / 1000) as i64;
        let epoch = self
            .reach_setup
            .access
            .schedule_epoch(peer.book, peer.pass, folder)?;
        let checked = check(
            &self.workspace,
            folder,
            epoch.as_deref(),
            now,
            &request["request"],
        );
        // A lost acknowledgement must not cause a second launch, including
        // across reconnects or host restarts.
        if checked.is_ok()
            && !self.reach_setup.access.reserve_reply(
                peer.pass,
                id,
                request["at"].as_u64().unwrap_or_default(),
                peer.now,
            )?
        {
            return Ok(
                json!({"kind":"native-schedule-change-report","n":id,"response":Outcome::Changed}),
            );
        }
        let result = match checked {
            Ok(Change {
                target,
                action: Action::Run,
            }) => match self.dispatch_job(target.id, target.version, now, false, None) {
                Ok(run) if run.state == JobState::Failed => Outcome::Failed,
                Ok(_) => Outcome::Started,
                Err(_) => self.refused(target.id),
            },
            Ok(Change { target, action }) => {
                match self.enable_schedule(target.id, target.version, action == Action::Resume, now)
                {
                    Ok(_) => Outcome::Saved,
                    Err(_) => self.refused(target.id),
                }
            }
            Err(result) => result,
        };
        Ok(json!({"kind":"native-schedule-change-report","n":id,"response":result}))
    }

    /// Says it when the agent has too little left. Anything else can only be
    /// read on the computer.
    fn refused(&mut self, id: u64) -> Outcome {
        #[cfg(feature = "geni-api")]
        if self.unfit(id).is_some() {
            return Outcome::Capacity;
        }
        let _ = id;
        Outcome::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Repeat, Schedule};

    #[test]
    fn a_phone_must_have_this_grant_project_version_and_an_idle_job_to_run() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path().canonicalize()?;
        let mut workspace = Workspace::open(&folder)?;
        let now = 1_800_000_000;
        let job = workspace.save_job(
            None,
            None,
            Schedule {
                title: "Release".into(),
                instructions: "Private instructions".into(),
                profile: "work".into(),
                folder: folder.clone(),
                first_day: "2039-04-08".into(),
                time: "10:15".into(),
                timezone: "UTC".into(),
                repeat: Repeat::Daily,
                service: None,
                meeting: None,
            },
            now,
        )?;
        let grant = "f".repeat(32);
        let request =
            json!({"target":{"id":job.id,"version":job.version,"grant":grant},"action":"run"});
        let check_job = |w: &Workspace, p: &Path, g: Option<&str>, r: &Value| {
            check(w, &crate::reach_setup::SharedFolder::test(p), g, now, r)
        };
        assert!(check_job(&workspace, &folder, Some(&grant), &request).is_ok());
        assert_eq!(
            check_job(&workspace, &folder, None, &request).unwrap_err(),
            Outcome::Denied
        );
        assert_eq!(
            check_job(&workspace, &folder, Some(&"a".repeat(32)), &request).unwrap_err(),
            Outcome::Denied
        );
        assert_eq!(
            check_job(&workspace, &folder.join("other"), Some(&grant), &request).unwrap_err(),
            Outcome::Denied
        );
        let mut changed = request.clone();
        changed["folder"] = "another".into();
        assert_eq!(
            check_job(&workspace, &folder, Some(&grant), &changed).unwrap_err(),
            Outcome::Invalid
        );
        let (_, run) = workspace.claim(job.id, job.version, now, false, None)?;
        assert!(run.state.active());
        assert_eq!(
            check_job(&workspace, &folder, Some(&grant), &request).unwrap_err(),
            Outcome::Changed
        );
        let mut latest = request.clone();
        latest["target"]["version"] = (job.version + 1).into();
        assert_eq!(
            check_job(&workspace, &folder, Some(&grant), &latest).unwrap_err(),
            Outcome::Changed
        );
        latest["action"] = "pause".into();
        assert!(check_job(&workspace, &folder, Some(&grant), &latest).is_ok());
        workspace.enable_job(job.id, job.version + 1, false, now)?;
        assert_eq!(
            check_job(&workspace, &folder, Some(&grant), &latest).unwrap_err(),
            Outcome::Changed
        );
        Ok(())
    }

    /// CHK-09, on the computer that owns the schedule.
    #[test]
    fn a_device_pauses_and_resumes_one_schedule_and_its_time_stays() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path().canonicalize()?;
        let mut workspace = Workspace::open(&folder)?;
        let now = 1_800_000_000;
        let mut save = |title: &str, time: &str| {
            let schedule = Schedule {
                title: title.into(),
                instructions: "Private instructions".into(),
                profile: "work".into(),
                folder: folder.clone(),
                first_day: "2039-04-08".into(),
                time: time.into(),
                timezone: "Europe/Berlin".into(),
                repeat: Repeat::Weekdays,
                service: None,
                meeting: None,
            };
            workspace.save_job(None, None, schedule, now)
        };
        let job = save("Summarize release changes", "16:30")?;
        let other = save("Check the builds", "09:00")?;
        let grant = "f".repeat(32);
        let mut version = job.version;
        for action in ["pause", "resume"] {
            let target = json!({"id": job.id, "version": version, "grant": grant});
            let request = json!({"target": target, "action": action});
            let change = check(
                &workspace,
                &crate::reach_setup::SharedFolder::test(&folder),
                Some(&grant),
                now,
                &request,
            );
            let Change { target, action } = change.expect("The page shows its latest state.");
            let enabled = action == Action::Resume;
            workspace.enable_job(target.id, target.version, enabled, now)?;
            // The same request does nothing a second time.
            let again = check(
                &workspace,
                &crate::reach_setup::SharedFolder::test(&folder),
                Some(&grant),
                now,
                &request,
            );
            assert_eq!(again.unwrap_err(), Outcome::Changed);
            let jobs = workspace.scheduled_jobs(now).jobs;
            let find = |id| jobs.iter().find(|job| job.id == id).unwrap();
            let changed = find(job.id);
            assert_eq!(changed.enabled, enabled);
            assert_eq!(changed.schedule, job.schedule);
            assert_eq!(changed.next_at, job.next_at);
            assert_eq!(find(other.id).version, other.version);
            assert!(find(other.id).enabled);
            version = changed.version;
        }
        Ok(())
    }

    #[test]
    fn a_device_reads_all_runs_in_parts_and_only_with_its_right() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path().canonicalize()?;
        let mut workspace = Workspace::open(&folder)?;
        let now = 1_800_000_000;
        let schedule = Schedule {
            title: "Release".into(),
            instructions: "Private instructions".into(),
            profile: "work".into(),
            folder: folder.clone(),
            first_day: "2039-04-08".into(),
            time: "10:15".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Daily,
            service: None,
            meeting: None,
        };
        let mut job = workspace.save_job(None, None, schedule, now)?;
        let grant = "f".repeat(32);
        let count = 250;
        for run in 0..count {
            let (_, mut run) = workspace.claim(job.id, job.version, now + run, false, None)?;
            run.state = JobState::Finished;
            workspace.update_run(run)?;
            job = workspace.scheduled_jobs(now).jobs.remove(0);
        }
        let report = workspace.scheduled_jobs(now);
        let mut seen: Vec<_> = job
            .latest
            .iter()
            .chain(report.history[&job.id].iter().rev())
            .take(HISTORY_LIMIT)
            .map(|run| run.at)
            .collect();
        let ask = |folder: &Path, grant: &str, held: Option<&str>, before: Option<u64>| {
            let query = RunsQuery {
                target: togle_session::schedules::ScheduleRef {
                    id: job.id,
                    version: 1,
                    grant: grant.into(),
                },
                before,
            };
            earlier(
                &workspace,
                &crate::reach_setup::SharedFolder::test(folder),
                held,
                now,
                &json!(query),
            )
        };
        let (mut before, mut parts) = (None, 0);
        loop {
            let part = ask(&folder, &grant, Some(&grant), before)?.expect("It has the right.");
            assert!(part.valid() && !part.runs.is_empty());
            seen.extend(part.runs.iter().map(|run| run.at));
            parts += 1;
            before = part.next;
            if before.is_none() {
                break;
            }
        }
        let all: Vec<_> = (0..count).rev().map(|run| now + run).collect();
        assert_eq!(seen, all);
        assert!(parts > 1);
        // Another grant, no grant, another folder and other words get nothing.
        let other = "a".repeat(32);
        assert_eq!(ask(&folder, &other, Some(&grant), None)?, None);
        assert_eq!(ask(&folder, &grant, None, None)?, None);
        assert_eq!(
            ask(&folder.join("other"), &grant, Some(&grant), None)?,
            None
        );
        let words = json!({"target": {"id": job.id}, "folder": "/"});
        assert_eq!(
            earlier(
                &workspace,
                &crate::reach_setup::SharedFolder::test(&folder),
                Some(&grant),
                now,
                &words
            )?,
            None
        );
        Ok(())
    }
}
