//! Editing and removal stay bound to the original device. A phone never
//! receives another device's job instructions, even for the same profile.
use super::{Host, Offer, Peer, PhoneJob, digest, repeated, shared_schedule};
use crate::{reach_setup::project_request_id, workspace::Workspace};
use anyhow::Result;
use chrono::DateTime;
use chrono_tz::Tz;
use serde_json::{Value, json};
use std::path::Path;
use togle_session::{
    ScheduledJob,
    schedules::{Create, JOB_LIMIT, Manage, ManagedReply, Management, Outcome, ScheduleRef},
};

impl Offer {
    pub(in crate::server) fn owned(&self, owner: &PhoneJob, device: &str) -> Option<&str> {
        if owner.device != device {
            return None;
        }
        let key = self
            .profiles
            .iter()
            .find(|(_, profile)| **profile == owner.profile)?
            .0;
        let proof = digest((device, &self.setup.grant, key)).ok()?;
        (owner.binding == proof).then_some(key)
    }

    pub(super) fn managed_jobs(
        &mut self,
        workspace: &Workspace,
        jobs: &[ScheduledJob],
        folder: &Path,
        device: &str,
        epoch: String,
    ) {
        for job in jobs
            .iter()
            .filter(|job| shared_schedule(job, folder))
            .take(JOB_LIMIT)
        {
            // Ownership survives a run. Disable actions while it is active
            // without invalidating an open menu when the result appears.
            if job.schedule.folder != folder || job.schedule.timezone != self.setup.timezone {
                continue;
            }
            if let Ok(Some((owner, _))) = workspace.phone_job(job.id, job.version)
                && self.owned(&owner, device).is_some()
            {
                self.setup.managed.push(ScheduleRef {
                    id: job.id,
                    version: job.version,
                    grant: epoch.clone(),
                });
            }
        }
    }

    fn draft(&self, job: ScheduledJob, owner: &PhoneJob, device: &str) -> Result<Create, Outcome> {
        let worker = self.owned(owner, device).ok_or(Outcome::Denied)?;
        let zone = self
            .setup
            .timezone
            .parse::<Tz>()
            .map_err(|_| Outcome::InvalidTime)?;
        // Editing a recurring job starts from the next occurrence. Showing
        // its original start date could silently schedule a time in the past.
        let first_day = job
            .next_at
            .and_then(|t| DateTime::from_timestamp(t, 0))
            .map(|at| at.with_timezone(&zone).format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| self.setup.day.clone());
        let row = job.schedule;
        let draft = Create {
            grant: self.setup.grant.clone(),
            worker: worker.to_owned(),
            title: row.title,
            instructions: row.instructions,
            first_day,
            time: row.time,
            timezone: row.timezone,
            repeat: row.repeat,
        };
        draft.validate()?;
        Ok(draft)
    }
}

impl Host {
    pub(in crate::server) fn manage_schedule(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Value> {
        let id = project_request_id(request, peer.now)?;
        let mut apply = || -> Result<ManagedReply, Outcome> {
            let change: Manage =
                serde_json::from_value(request["request"].clone()).map_err(|_| Outcome::Invalid)?;
            let offer = self
                .schedule_offer(folder, peer)
                .map_err(|_| Outcome::Unavailable)?
                .ok_or(Outcome::Denied)?;
            change.check(&offer.setup)?;
            let target = change.job.target;
            let device = &peer.pass.keys.device;
            let (owner, job) = self
                .workspace
                .phone_job(target.id, target.version)
                .map_err(|_| Outcome::Changed)?
                .ok_or(Outcome::Denied)?;
            if job.latest.as_ref().is_some_and(|run| run.state.active()) {
                return Err(Outcome::Changed);
            }
            if offer.owned(&owner, device).is_none() {
                return Err(Outcome::Denied);
            }
            let now = (peer.now / 1000) as i64;
            let replacement = match change.action {
                Management::Inspect => {
                    return offer
                        .draft(job, &owner, device)
                        .map(Box::new)
                        .map(ManagedReply::Draft);
                }
                Management::Save(task) => {
                    let (updated, schedule) = offer.schedule(device, folder, *task, now)?;
                    if updated != owner {
                        return Err(Outcome::Changed);
                    }
                    if self.workspace.scheduled_jobs(now).jobs.iter().any(|row| {
                        row.id != target.id
                            && shared_schedule(row, folder)
                            && repeated(row, &schedule)
                    }) {
                        return Err(Outcome::Duplicate);
                    }
                    Some(schedule)
                }
                Management::Remove => None,
            };
            if !self
                .reach_setup
                .access
                .reserve_reply(
                    peer.pass,
                    id,
                    request["at"].as_u64().unwrap_or_default(),
                    peer.now,
                )
                .map_err(|_| Outcome::Unavailable)?
            {
                return Err(Outcome::Changed);
            }
            if let Some(schedule) = replacement {
                self.workspace
                    .revise_phone_job(target.id, target.version, owner, schedule, now)
                    .map_err(|_| Outcome::Unavailable)?;
            } else {
                self.workspace
                    .remove_job(target.id, target.version)
                    .map_err(|_| Outcome::Unavailable)?;
            }
            Ok(ManagedReply::Done(Outcome::Saved))
        };
        let response = apply().unwrap_or_else(ManagedReply::Done);
        Ok(json!({"kind":"native-manage-schedule-report","n":id,"response":response}))
    }
}
