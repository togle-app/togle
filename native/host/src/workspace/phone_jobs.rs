//! Jobs delegated by a phone need their original grant and worker on
//! every launch. The on-disk marker is deliberately not an agent profile.
//! Even an older host that ignores phone_jobs cannot run the job.
use super::Workspace;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
#[cfg(feature = "reach-setup")]
use std::collections::BTreeSet;
#[cfg(any(test, all(feature = "geni-api", feature = "reach-setup")))]
use togle_session::Schedule;
use togle_session::ScheduledJob;

pub(crate) const PHONE_PROFILE: &str = "paired:schedule";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct PhoneJob {
    pub device: String,
    pub binding: String,
    pub profile: String,
}

/// Who has the checks of a connection after someone verified it again.
#[cfg(feature = "geni-api")]
pub(crate) enum Renewal {
    /// The phone that set them up, with its new right.
    Device(PhoneJob),
    /// The computer that runs them.
    Computer,
}

impl Workspace {
    pub(super) fn display_job(&self, job: &ScheduledJob) -> ScheduledJob {
        let mut row = job.clone();
        if row.schedule.profile == PHONE_PROFILE
            && let Some(owner) = self.records.phone_jobs.get(&row.id)
        {
            row.schedule.profile.clone_from(&owner.profile);
        }
        row
    }

    pub(crate) fn phone_job(
        &self,
        id: u64,
        version: u64,
    ) -> Result<Option<(PhoneJob, ScheduledJob)>> {
        let job = self
            .records
            .jobs
            .iter()
            .find(|job| job.id == id && job.version == version)
            .context("The schedule changed. Review it again.")?;
        let owner = self.records.phone_jobs.get(&id);
        ensure!(
            owner.is_some() == (job.schedule.profile == PHONE_PROFILE),
            "The phone schedule must be reviewed again on the computer."
        );
        Ok(owner.map(|owner| (owner.clone(), self.display_job(job))))
    }

    #[cfg(feature = "reach-setup")]
    pub(crate) fn pause_phone_jobs(&mut self, device: &str) -> Result<()> {
        self.pause_from_device(device, togle_session::WorkspaceView::Tasks)
    }

    /// The devices whose schedules still run here.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn devices_with_schedules(&self) -> BTreeSet<String> {
        let jobs = self.records.jobs.iter();
        let runs = jobs.filter(|job| job.enabled || job.enable_on_success);
        let owners = runs.filter_map(|job| self.records.phone_jobs.get(&job.id));
        owners.map(|owner| owner.device.clone()).collect()
    }

    /// Pauses everything that a device which left the group has scheduled.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn pause_all_from_device(&mut self, device: &str) -> Result<()> {
        self.pause_jobs_of(device, |_| true)
    }

    #[cfg(feature = "reach-setup")]
    pub(crate) fn pause_from_device(
        &mut self,
        device: &str,
        view: togle_session::WorkspaceView,
    ) -> Result<()> {
        use togle_session::{Service, WorkspaceView as View};
        let affects = |job: &ScheduledJob| match view {
            View::Inbox => job.schedule.service.is_some_and(Service::is_inbox),
            View::Calendar => job.schedule.service == Some(Service::Calendar),
            View::InboxAgents | View::GithubAgents | View::CalendarAgents => job
                .schedule
                .service
                .is_some_and(|service| service.setup_permission() == view),
            View::Tasks | View::ScheduleCreation | View::ScheduleControl => {
                job.schedule.service.is_none()
            }
            _ => false,
        };
        self.pause_jobs_of(device, affects)
    }

    #[cfg(feature = "reach-setup")]
    fn pause_jobs_of(
        &mut self,
        device: &str,
        affects: impl Fn(&ScheduledJob) -> bool,
    ) -> Result<()> {
        let mut records = self.records.clone();
        let mut changed = false;
        for job in &mut records.jobs {
            if (job.enabled || job.enable_on_success)
                && affects(job)
                && records
                    .phone_jobs
                    .get(&job.id)
                    .is_some_and(|owner| owner.device == device)
            {
                job.version += 1;
                job.enabled = false;
                job.enable_on_success = false;
                changed = true;
            }
        }
        if changed {
            self.replace(records)?;
        }
        Ok(())
    }

    #[cfg(any(test, all(feature = "reach-setup", feature = "geni-api")))]
    pub(crate) fn revise_phone_job(
        &mut self,
        id: u64,
        version: u64,
        owner: PhoneJob,
        schedule: Schedule,
        at: i64,
    ) -> Result<ScheduledJob> {
        self.save_job_internal(Some(id), Some(version), schedule, at, false, Some(owner))
    }
    #[cfg(any(test, all(feature = "reach-setup", feature = "geni-api")))]
    pub(crate) fn save_phone_job(
        &mut self,
        owner: PhoneJob,
        schedule: Schedule,
        at: i64,
    ) -> Result<ScheduledJob> {
        ensure!(
            schedule.service.is_none()
                && schedule.meeting.is_none()
                && !owner.profile.is_empty()
                && owner.profile != PHONE_PROFILE
                && owner.profile == schedule.profile
                && !owner.device.is_empty()
                && owner.binding.len() == 64
                && owner.binding.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid phone schedule"
        );
        self.save_job_internal(None, None, schedule, at, false, Some(owner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::Repeat;

    /// SRC-06. Taking back the setup of background checks pauses the ones that
    /// the phone set up, and only those of that kind.
    #[cfg(feature = "reach-setup")]
    #[test]
    fn taking_back_the_setup_of_checks_pauses_them() -> Result<()> {
        use togle_session::{AgentProfile, Provider, Service, WorkspaceView};
        let root = tempfile::tempdir()?;
        let now = 1_800_000_000;
        let mut workspace = Workspace::open(root.path())?;
        let profile = AgentProfile {
            provider: Provider::Codex,
            id: "work".into(),
            name: "Work".into(),
        };
        let owner = PhoneJob {
            device: "phone".into(),
            binding: "a".repeat(64),
            profile: profile.schedule_key(),
        };
        let folder = root.path().to_owned();
        workspace.connect_for(
            profile,
            Service::Email,
            folder,
            true,
            now,
            Some(owner),
            None,
        )?;
        let before = workspace.scheduled_jobs(now).jobs.remove(0);
        workspace.pause_from_device("phone", WorkspaceView::CalendarAgents)?;
        assert_eq!(
            workspace.scheduled_jobs(now).jobs[0].version,
            before.version
        );
        workspace.pause_from_device("phone", WorkspaceView::InboxAgents)?;
        let paused = workspace.scheduled_jobs(now).jobs.remove(0);
        assert!(!paused.enabled && !paused.enable_on_success);
        assert_eq!(paused.version, before.version + 1);
        Ok(())
    }

    #[test]
    fn removing_a_grant_pauses_only_its_jobs_and_old_hosts_cannot_launch_them() -> Result<()> {
        let root = tempfile::tempdir()?;
        let now = 1_800_000_000;
        let mut workspace = Workspace::open(root.path())?;
        let schedule = Schedule {
            title: "Read test results".into(),
            instructions: "Read the report".into(),
            profile: "profile-7".into(),
            folder: root.path().to_owned(),
            time: "12:00".into(),
            first_day: "2040-01-08".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Daily,
            service: None,
            meeting: None,
        };
        let owner = PhoneJob {
            device: "phone".into(),
            binding: "a".repeat(64),
            profile: schedule.profile.clone(),
        };
        let job = workspace.save_phone_job(owner.clone(), schedule.clone(), now)?;
        let local = workspace.save_job(None, None, schedule.clone(), now)?;
        let mut changed = schedule.clone();
        changed.time = "16:15".into();
        let mut other = owner.clone();
        other.device = "another".into();
        assert!(
            workspace
                .revise_phone_job(local.id, local.version, owner.clone(), changed.clone(), now)
                .is_err()
        );
        assert!(
            workspace
                .revise_phone_job(job.id, job.version, other, changed.clone(), now)
                .is_err()
        );
        let edited =
            workspace.revise_phone_job(job.id, job.version, owner.clone(), changed.clone(), now)?;
        assert_eq!(edited.id, job.id);
        assert_eq!(edited.version, job.version + 1);
        assert_eq!(edited.schedule, changed);
        assert!(
            workspace
                .revise_phone_job(job.id, job.version, owner.clone(), changed, now)
                .is_err()
        );
        let job = edited;
        assert_eq!(job.schedule.profile, schedule.profile);
        let mut workspace = Workspace::open(root.path())?;
        let raw = &workspace.records.jobs[0];
        assert_eq!(raw.schedule.profile, PHONE_PROFILE);
        assert!(crate::local::scheduled_profile(&raw.schedule.profile).is_err());
        let report = workspace.scheduled_jobs(now);
        assert_eq!(report.phone_jobs, vec![job.id]);
        assert_eq!(report.jobs[0].schedule.profile, schedule.profile);
        assert_eq!(workspace.phone_job(job.id, job.version)?.unwrap().0, owner);
        assert!(workspace.phone_job(local.id, local.version)?.is_none());
        #[cfg(feature = "reach-setup")]
        {
            workspace.pause_phone_jobs("another")?;
            assert!(workspace.scheduled_jobs(now).jobs[0].enabled);
            workspace.pause_phone_jobs("phone")?;
            let report = workspace.scheduled_jobs(now);
            assert!(!report.jobs[0].enabled && report.jobs[1].enabled);
            assert!(workspace.phone_job(job.id, job.version).is_err());
        }
        let version = workspace.scheduled_jobs(now).jobs[0].version;
        let adopted = workspace.save_job(Some(job.id), Some(version), schedule.clone(), now)?;
        assert!(workspace.phone_job(adopted.id, adopted.version)?.is_none());
        assert_eq!(adopted.schedule.profile, schedule.profile);
        let new = workspace.save_phone_job(owner, schedule, now)?;
        workspace.remove_job(new.id, new.version)?;
        assert!(workspace.records.phone_jobs.is_empty());
        Ok(())
    }
}
