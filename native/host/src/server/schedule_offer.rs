//! Shared worker selection, host clock and duplicate detection for the
//! paired schedule editor and the desktop and phone Geni reviews.
use super::Host;
use crate::credentials::redacted;
use anyhow::{Context, Result};
use chrono::DateTime;
use chrono_tz::Tz;
use std::{collections::BTreeMap, path::Path};
use togle_session::{
    AgentProfile, Schedule, ScheduledJob,
    schedules::{Setup, WORKER_LIMIT},
};
pub(super) struct Offer {
    pub(super) setup: Setup,
    pub(super) profiles: BTreeMap<String, String>,
}

pub(super) fn repeated(job: &ScheduledJob, proposed: &Schedule) -> bool {
    if job.next_at.is_none() {
        return false;
    }
    let other = &job.schedule;
    (other.folder == proposed.folder
        || other
            .folder
            .canonicalize()
            .is_ok_and(|path| path == proposed.folder))
        && other.profile == proposed.profile
        && other.repeat == proposed.repeat
        && other.instructions.trim() == proposed.instructions
        && other.time == proposed.time
        && other.timezone == proposed.timezone
        && (other.repeat != togle_session::Repeat::Once || other.first_day == proposed.first_day)
}

impl Host {
    pub(super) fn schedule_choices(
        &mut self,
        folder: &Path,
        grant: String,
        zone: &str,
        now: i64,
        review: bool,
    ) -> Result<Offer> {
        let zone = zone.parse::<Tz>()?;
        let suggested = (now + 600 + 899).div_euclid(900) * 900;
        let time = DateTime::from_timestamp(suggested, 0)
            .context("Invalid host clock")?
            .with_timezone(&zone);
        let roster = if review {
            self.schedule_workers(folder)?
        } else {
            self.check_workers(folder, None)?
        };
        let mut can_refresh = false;
        let mut workers = Vec::new();
        let mut profiles = BTreeMap::new();
        for choice in roster
            .choices
            .into_iter()
            .filter(|choice| AgentProfile::valid_shared_name(&choice.profile.name))
            .take(WORKER_LIMIT)
        {
            let mut worker = choice.worker;
            if worker.name.len() > 246 {
                continue;
            }
            can_refresh |= choice.can_refresh;
            worker.automatic &= !choice.busy;
            profiles.insert(worker.key.clone(), choice.profile.schedule_key());
            workers.push(worker);
        }
        super::checks::label_workers(&mut workers);
        let setup = Setup {
            managed: Vec::new(),
            grant,
            timezone: zone.name().into(),
            folder: redacted(
                folder
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Shared project"),
                64,
            ),
            workers,
            reading: roster.reading,
            can_refresh,
            reserve: togle_session::checks::RESERVE,
            day: time.format("%Y-%m-%d").to_string(),
            time: time.format("%H:%M").to_string(),
        };

        Ok(Offer { setup, profiles })
    }
}
