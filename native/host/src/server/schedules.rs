//! Schedule requests may only operate on a current job exposed to the same
//! phone. A version is consumed by the workspace before any process starts.
use super::Host;
use crate::{
    reach_setup::{Peer, project_request_id, shared_schedule},
    workspace::Workspace,
};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;
use togle_session::{
    JobState,
    schedules::{Action, Availability, Change, JOB_LIMIT, Outcome},
};

fn check(
    workspace: &Workspace,
    folder: &Path,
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
        .take(JOB_LIMIT)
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

impl Host {
    pub(super) fn paired_schedule(
        &mut self,
        folder: &Path,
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
                Err(_) => Outcome::Unavailable,
            },
            Ok(Change { target, action }) => {
                match self.enable_schedule(target.id, target.version, action == Action::Resume, now)
                {
                    Ok(_) => Outcome::Saved,
                    Err(_) => Outcome::Unavailable,
                }
            }
            Err(result) => result,
        };
        Ok(json!({"kind":"native-schedule-change-report","n":id,"response":result}))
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
        let check_job =
            |w: &Workspace, p: &Path, g: Option<&str>, r: &Value| check(w, p, g, now, r);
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
}
