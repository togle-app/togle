//! A phone can propose work only in the project selected on the computer.
//! The computer maps one short-lived offer back to its local profile.
//! No command, path, executable or credential can arrive from the phone.
use super::{
    Host,
    schedule_offer::{Offer, repeated},
};
mod management;
use crate::{
    geni::account::digest,
    reach_setup::{
        Peer, project_request_id, schedule_creation_available, shared_schedule, shared_schedules,
    },
    workspace::PhoneJob,
};
use anyhow::Result;
use chrono::{NaiveDate, NaiveTime, TimeZone};
use chrono_tz::Tz;
use serde_json::{Value, json};
use std::path::Path;
use togle_session::{
    Schedule,
    schedules::{Create, Outcome},
};

fn review_time(day: &str, time: &str, zone: &str) -> Option<i64> {
    let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    let time = NaiveTime::parse_from_str(time, "%H:%M").ok()?;
    zone.parse::<Tz>()
        .ok()?
        .from_local_datetime(&day.and_time(time))
        .earliest()
        .map(|date| date.timestamp())
}

impl Offer {
    pub(super) fn schedule(
        &self,
        device: &str,
        folder: &Path,
        create: Create,
        now: i64,
    ) -> Result<(PhoneJob, Schedule), Outcome> {
        create.check(&self.setup)?;
        if review_time(&create.first_day, &create.time, &create.timezone).is_none_or(|at| at <= now)
        {
            return Err(Outcome::InvalidTime);
        }
        let profile = self.profiles.get(&create.worker).ok_or(Outcome::Changed)?;
        let owner = PhoneJob {
            device: device.into(),
            profile: profile.clone(),
            binding: digest((device, &create.grant, &create.worker))
                .map_err(|_| Outcome::Unavailable)?,
        };
        let schedule = Schedule {
            profile: profile.clone(),
            folder: folder.to_owned(),
            title: create.title,
            instructions: create.instructions,
            first_day: create.first_day,
            time: create.time,
            repeat: create.repeat,
            timezone: create.timezone,
            service: None,
            meeting: None,
        };
        Ok((owner, schedule))
    }
}

impl Host {
    pub(super) fn schedule_offer(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
    ) -> Result<Option<Offer>> {
        self.review_schedule_offer(folder, peer, None)
    }

    // Only a current scheduling grant can request a fresh reading.
    pub(super) fn review_schedule_offer(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        review: Option<&str>,
    ) -> Result<Option<Offer>> {
        if !schedule_creation_available() {
            return Ok(None);
        }
        let Some(grant) = self
            .reach_setup
            .access
            .creation_grant(peer.book, peer.pass, folder)?
        else {
            return Ok(None);
        };
        let now = (peer.now / 1000) as i64;
        let report = self.workspace.scheduled_jobs(now);
        let active = review == Some(grant.as_str());
        let mut offer = self.schedule_choices(folder, grant, &report.timezone, now, active)?;
        if let Some(epoch) = self
            .reach_setup
            .access
            .schedule_epoch(peer.book, peer.pass, folder)?
        {
            offer.managed_jobs(
                &self.workspace,
                &report.jobs,
                folder,
                &peer.pass.keys.device,
                epoch,
            );
        }
        Ok(offer.setup.valid().then_some(offer))
    }

    pub(super) fn include_schedule_setup(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        report: &mut Value,
        review: Option<&str>,
    ) {
        if let Ok(Some(offer)) = self.review_schedule_offer(folder, peer, review) {
            let setup = match self.shares_usage(folder, peer) {
                true => offer.setup,
                false => offer.setup.without_usage(),
            };
            report["schedule_setup"] = json!(setup);
        }
    }

    pub(super) fn create_schedule(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Value> {
        let id = project_request_id(request, peer.now)?;
        let now = (peer.now / 1000) as i64;
        let mut create = || -> Result<(), Outcome> {
            let create: Create =
                serde_json::from_value(request["request"].clone()).map_err(|_| Outcome::Invalid)?;
            create.validate()?;
            let offer = self
                .schedule_offer(folder, peer)
                .map_err(|_| Outcome::Unavailable)?
                .ok_or(Outcome::Denied)?;
            let (owner, schedule) = offer.schedule(&peer.pass.keys.device, folder, create, now)?;
            let report = self.workspace.scheduled_jobs(now);
            let mut existing = report
                .jobs
                .iter()
                .filter(|job| shared_schedule(job, folder));
            if existing.any(|job| repeated(job, &schedule)) {
                return Err(Outcome::Duplicate);
            }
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
            self.workspace
                .save_phone_job(owner, schedule, now)
                .map_err(|_| Outcome::Unavailable)?;
            Ok(())
        };
        let outcome = create().map_or_else(|err| err, |()| Outcome::Saved);
        Ok(json!({"kind":"native-create-schedule-report","n":id,"response":outcome}))
    }

    /// Recheck membership, the grant, the folder identity, executable and
    /// profile generation even when the desktop requests an immediate run.
    pub(super) fn phone_schedule_current(
        &mut self,
        owner: &PhoneJob,
        folder: &Path,
    ) -> Result<bool> {
        let Some(grant) = self
            .reach_setup
            .current_schedule_grant(folder, &owner.device)?
        else {
            return Ok(false);
        };
        let roster = self.check_workers(folder, None)?;
        let Some(choice) = roster
            .choices
            .iter()
            .find(|choice| choice.profile.schedule_key() == owner.profile)
        else {
            return Ok(false);
        };
        Ok(digest((&owner.device, grant, &choice.worker.key))? == owner.binding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use togle_session::{Repeat, checks::Worker, schedules::Setup};
    #[test]
    fn an_existing_job_in_the_same_folder_cannot_be_submitted_twice() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut workspace = crate::workspace::Workspace::open(root.path())?;
        let project = root.path().join("Project");
        std::fs::create_dir(&project)?;
        let mut request = Schedule {
            profile: "profile-1".into(),
            folder: project.join("..").join("Project"),
            title: "Read tests".into(),
            instructions: "Review".into(),
            time: "09:00".into(),
            first_day: "2040-03-29".into(),
            timezone: "Europe/Berlin".into(),
            repeat: Repeat::Once,
            service: None,
            meeting: None,
        };
        let job = workspace.save_job(None, None, request.clone(), 1_800_000_000)?;
        request.folder = project.canonicalize()?;
        request.title = "Review tests".into();
        assert!(repeated(&job, &request));
        request.first_day = "2040-03-30".into();
        assert!(!repeated(&job, &request));
        request.first_day = "2040-03-29".into();
        request.profile = "profile-2".into();
        assert!(!repeated(&job, &request));
        Ok(())
    }
    #[test]
    fn daylight_saving_jump_cannot_move_a_phone_schedule_to_another_date() {
        assert!(review_time("2026-03-29", "02:15", "Europe/Berlin").is_none());
        assert!(review_time("2026-02-30", "12:30", "UTC").is_none());
        assert_eq!(
            review_time("2026-10-25", "02:30", "Europe/Berlin"),
            review_time("2026-10-25", "00:30", "UTC")
        );
    }
    #[test]
    fn the_offer_supplies_the_only_profile_and_folder_and_rejects_a_past_start() {
        let offer = Offer {
            setup: Setup {
                managed: vec![],
                reserve: 10,
                grant: "a".repeat(32),
                day: "2040-06-15".into(),
                time: "10:00".into(),
                folder: "Project".into(),
                timezone: "UTC".into(),
                reading: false,
                can_refresh: false,
                workers: vec![Worker {
                    key: "f".repeat(64),
                    name: "Planning".into(),
                    automatic: true,
                    remaining: Some(82),
                }],
            },
            profiles: BTreeMap::from([("f".repeat(64), "profile-7".into())]),
        };
        let create = Create {
            grant: offer.setup.grant.clone(),
            worker: offer.setup.workers[0].key.clone(),
            title: "Release".into(),
            instructions: "Review the release".into(),
            repeat: Repeat::Weekdays,
            timezone: "UTC".into(),
            time: "10:00".into(),
            first_day: "2040-06-15".into(),
        };
        let folder = Path::new("shared");
        let at = review_time(&create.first_day, &create.time, &create.timezone).unwrap();
        let (owner, job) = offer
            .schedule("phone", folder, create.clone(), at - 1)
            .unwrap();
        let (other, _) = offer
            .schedule("another", folder, create.clone(), at - 1)
            .unwrap();
        assert_ne!(owner.binding, other.binding);
        assert_eq!(offer.owned(&owner, "phone"), Some(create.worker.as_str()));
        assert!(offer.owned(&owner, "another").is_none());
        let mut stale = owner.clone();
        stale.binding = "0".repeat(64);
        assert!(offer.owned(&stale, "phone").is_none());
        assert_eq!(job.folder, folder);
        assert_eq!(job.profile, "profile-7");
        assert!(job.service.is_none() && job.meeting.is_none());
        assert_eq!(
            offer.schedule("phone", folder, create, at).unwrap_err(),
            Outcome::InvalidTime
        );
    }
}
