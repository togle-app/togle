//! Resolve a reviewed worker on the host. The client receives no executable,
//! profile directory or credential details.
use super::{Host, allowance::Status};
use crate::{geni::account::digest, local, workspace};
use anyhow::Result;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};
use togle_session::{AgentProfile, Provider, checks::Worker};

pub(in crate::server) struct Choice {
    pub worker: Worker,
    pub profile: AgentProfile,
    pub program: PathBuf,
    pub busy: bool,
    pub service_busy: bool,
    pub can_refresh: bool,
}

#[derive(Default)]
pub(in crate::server) struct Roster {
    pub choices: Vec<Choice>,
    pub reading: bool,
}

enum Refresh<'a> {
    None,
    ServiceReview,
    ScheduleReview,
    Assigned(&'a str),
}

impl Host {
    pub(in crate::server) fn check_workers(
        &mut self,
        folder: &Path,
        ignore: Option<u64>,
    ) -> Result<Roster> {
        self.worker_roster(folder, ignore, Refresh::None)
    }

    pub(in crate::server) fn service_workers(&mut self, folder: &Path) -> Result<Roster> {
        self.worker_roster(folder, None, Refresh::ServiceReview)
    }
    pub(in crate::server) fn schedule_workers(&mut self, folder: &Path) -> Result<Roster> {
        self.worker_roster(folder, None, Refresh::ScheduleReview)
    }

    pub(in crate::server) fn assigned_workers(
        &mut self,
        folder: &Path,
        profile: &str,
    ) -> Result<Roster> {
        self.worker_roster(folder, None, Refresh::Assigned(profile))
    }
    fn worker_roster(
        &mut self,
        folder: &Path,
        ignore: Option<u64>,
        refresh: Refresh<'_>,
    ) -> Result<Roster> {
        let project = digest((folder, local::project_id(folder)?))?;
        let now = workspace::now();
        let reserve = self.control.reserve();
        let mut reading = match refresh {
            Refresh::ServiceReview | Refresh::ScheduleReview => self.meter.review_settling(),
            Refresh::None => self.meter.settling(),
            // A job spends the allowance, so it waits for the newest count.
            Refresh::Assigned(_) => self.meter.report().pending,
        };
        let mut busy = BTreeSet::new();
        for (id, journal) in &self.cli {
            if Some(*id) != ignore {
                let session = journal.live();
                if !session.ended
                    && (session.working || session.waiting > 0)
                    && let Some(profile) = session.cli
                {
                    busy.insert(profile.schedule_key());
                }
            }
        }
        let mut reserved = BTreeSet::new();
        for job in self.workspace.scheduled_jobs(now).jobs {
            if job.schedule.service.is_some() {
                reserved.insert(job.schedule.profile.clone());
            }
            if job.latest.is_some_and(|run| run.state.active()) {
                busy.insert(job.schedule.profile);
            }
        }
        let mut choices = Vec::new();
        let chosen = local::offers::chosen();
        let providers: &[Provider] = if matches!(refresh, Refresh::ServiceReview) {
            &Provider::WORKERS[..]
        } else {
            &Provider::ALL[..]
        };
        for provider in providers.iter().copied() {
            let Some(program) = local::executable(provider) else {
                continue;
            };
            let Ok(meta) = fs::metadata(&program) else {
                continue;
            };
            let executable = (&program, meta.len(), meta.modified().ok());
            let Ok(mut profiles) = local::read_profiles(provider) else {
                continue;
            };
            // Among equals the one that someone chose for its account runs.
            profiles.sort_by_key(|profile| !chosen.contains(&profile.schedule_key()));
            for profile in profiles {
                let account = local::account(provider, &profile.id)?;
                let home = &account.home;
                let Ok((generation, signed_in)) = crate::cli::worker_binding(&account) else {
                    continue;
                };
                let key = digest((&generation, &executable, &project, &profile.name))?;
                let mut allowance = if provider == Provider::Codex {
                    self.meter.allowance(&profile.id, now, signed_in, reserve)
                } else {
                    Default::default()
                };
                let unavailable = busy.contains(&profile.schedule_key())
                    || self.ensure_sign_in_idle(home).is_err();
                // Never start account helpers while listing Agents, reading
                // another device's tasks or rechecking a grant. An eligible
                // live reading is private to this exact profile and project.
                let reserved = reserved.contains(&profile.schedule_key());
                let mut can_refresh = false;
                let requested = match refresh {
                    Refresh::None => false,
                    Refresh::ServiceReview => AgentProfile::valid_shared_name(&profile.name),
                    Refresh::ScheduleReview => {
                        !reserved && AgentProfile::valid_shared_name(&profile.name)
                    }
                    Refresh::Assigned(id) => id == profile.schedule_key(),
                };
                if allowance.can_refresh
                    && !unavailable
                    && let Some(cache_key) = crate::codex::allowance_key(&account, &key)
                {
                    match self.checks.allowance.get(
                        &mut self.profiles,
                        &profile.id,
                        cache_key,
                        now,
                        requested,
                    ) {
                        Status::Waiting if requested => {
                            reading = true;
                            can_refresh = !reserved;
                        }
                        Status::Waiting | Status::Available => can_refresh = !reserved,
                        Status::Remaining(left) => {
                            allowance.remaining = Some(left);
                            allowance.verified = true;
                        }
                        _ => {}
                    }
                }
                let name = crate::credentials::redacted(&profile.label(), 120);
                choices.push(Choice {
                    worker: Worker {
                        key,
                        name,
                        remaining: allowance.remaining,
                        automatic: allowance.verified
                            && allowance.remaining.is_some_and(|left| left > reserve),
                    },
                    service_busy: unavailable,
                    can_refresh,
                    busy: unavailable || reserved,
                    profile,
                    program: program.clone(),
                });
            }
        }
        choices.sort_by_key(|entry| {
            (
                !entry.worker.automatic,
                std::cmp::Reverse(entry.worker.remaining),
            )
        });
        Ok(Roster { choices, reading })
    }
}
