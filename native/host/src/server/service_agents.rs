//! The reviewer receives no path or command. Only the source machine can
//! turn a fresh choice into a service job, under its existing profile.
use super::Host;
use crate::{
    geni::account::digest,
    workspace::{self, PhoneJob},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use togle_session::{
    AgentProfile, Provider, Reply, ScheduledJob, Service,
    service_agents::{Candidate, Change, LIMIT, REVIEW_SECONDS, Report, Request, Response, State},
};

struct Grant<'a> {
    device: &'a str,
    epoch: &'a str,
}
impl Grant<'_> {
    fn owner(&self, service: Service, key: &str, profile: String) -> Result<PhoneJob> {
        Ok(PhoneJob {
            device: self.device.into(),
            profile,
            binding: digest(("service-worker-v1", self.device, self.epoch, service, key))?,
        })
    }
}

struct Assignment {
    profile: AgentProfile,
    owner: Option<PhoneJob>,
    existing: Option<(u64, u64)>,
}
struct Options {
    report: Report,
    offers: BTreeMap<String, Assignment>,
}

fn standard_job(job: &ScheduledJob, zone: &str) -> bool {
    let s = &job.schedule;
    s.meeting.is_none()
        && s.timezone == zone
        && s.instructions == workspace::SERVICE_INSTRUCTIONS
        && s.service.is_some_and(|service| {
            let (time, repeat) = workspace::service_time(service);
            s.time == time && s.repeat == repeat
        })
}

impl Host {
    fn service_options(
        &mut self,
        folder: &Path,
        service: Service,
        grant: Option<&Grant<'_>>,
        confirmed_at: Option<i64>,
    ) -> Result<Options> {
        // A confirmation only verifies the reviewed account. It must not
        // initiate usage lookups on unrelated profiles or refresh its offer.
        let (issued, roster) = if let Some(issued) = confirmed_at {
            (issued, self.check_workers(folder, None)?)
        } else {
            (workspace::now(), self.service_workers(folder)?)
        };
        let jobs = self.workspace.scheduled_jobs(workspace::now());
        let mut choices = vec![];
        let mut offers = BTreeMap::new();
        for choice in roster
            .choices
            .into_iter()
            .filter(|c| {
                c.profile.provider == Provider::Codex
                    && AgentProfile::valid_shared_name(&c.profile.name)
                    && c.worker.name.len() <= 246
            })
            .take(LIMIT)
        {
            let profile = choice.profile.schedule_key();
            let worker = choice.worker;
            let owner = grant
                .map(|g| g.owner(service, &worker.key, profile.clone()))
                .transpose()?;
            let job = jobs.jobs.iter().find(|job| {
                job.schedule.service == Some(service)
                    && job.schedule.profile == profile
                    && (job.schedule.folder == folder
                        || job
                            .schedule
                            .folder
                            .canonicalize()
                            .is_ok_and(|p| p == folder))
            });
            let state = if let Some(job) = job {
                let delegated = self
                    .workspace
                    .phone_job(job.id, job.version)?
                    .map(|(o, _)| o);
                let active = job.latest.as_ref().is_some_and(|r| r.state.active());
                if !standard_job(job, &jobs.timezone) {
                    State::ManagedElsewhere
                } else if owner.is_some() && owner != delegated {
                    // A recertified device can ask to check its own paused
                    // connection again. It cannot take over another owner's.
                    if !active
                        && !job.enabled
                        && !job.enable_on_success
                        && owner
                            .as_ref()
                            .zip(delegated.as_ref())
                            .is_some_and(|(new, old)| {
                                new.device == old.device && new.profile == old.profile
                            })
                    {
                        State::Reauthorize
                    } else {
                        State::ManagedElsewhere
                    }
                } else if active {
                    State::Checking
                } else if job.enabled {
                    State::Scheduled
                } else if self.workspace.connected_service(job.id)
                    && job
                        .latest
                        .as_ref()
                        .is_some_and(|r| r.state == togle_session::JobState::Finished)
                {
                    State::Paused
                } else {
                    State::NeedsAccess
                }
            } else {
                State::Available
            };
            let existing = job.map(|job| (job.id, job.version));
            let offer = digest((
                "service-review-v1",
                self.instance,
                service,
                issued,
                &worker.key,
                &owner,
                &jobs.timezone,
                existing,
                state,
            ))?;
            offers.insert(
                offer.clone(),
                Assignment {
                    profile: choice.profile,
                    owner,
                    existing,
                },
            );
            choices.push(Candidate {
                key: worker.key,
                offer,
                name: worker.name,
                remaining: worker.remaining,
                ready: worker.automatic && !choice.service_busy && !roster.reading,
                state,
            });
        }
        let names: Vec<_> = choices.iter().map(|choice| choice.name.clone()).collect();
        for row in &mut choices {
            if names.iter().filter(|s| **s == row.name).count() > 1 {
                row.name.push_str(&format!(" · {}", &row.key[..6]));
            }
        }
        let report = Report {
            service,
            issued,
            timezone: jobs.timezone,
            choices,
            reading: roster.reading,
            folder: crate::credentials::redacted(
                folder
                    .file_name()
                    .and_then(|p| p.to_str())
                    .unwrap_or("Shared project"),
                64,
            ),
        };
        ensure!(report.valid(), "Could not prepare a service review.");
        Ok(Options { report, offers })
    }

    fn review_agent(
        &mut self,
        folder: &Path,
        grant: Option<&Grant<'_>>,
        request: Request,
    ) -> Result<Response> {
        let now = workspace::now();
        if !request.valid() {
            return Ok(Response::Changed);
        }
        let service = request.service;
        let Some(confirmed) = request.confirm else {
            return Ok(Response::Options(
                self.service_options(folder, service, grant, None)?.report,
            ));
        };
        if !(now - REVIEW_SECONDS..=now).contains(&confirmed.issued) {
            return Ok(Response::Changed);
        }
        let mut options = self.service_options(folder, service, grant, Some(confirmed.issued))?;
        let change = confirmed.change;
        let Some(choice) = options
            .report
            .choices
            .iter()
            .find(|row| row.offer == confirmed.offer && row.allows(change))
        else {
            return Ok(Response::Changed);
        };
        let selected = options
            .offers
            .remove(&confirmed.offer)
            .context("Review expired")?;
        match change {
            Change::Pause | Change::Resume => {
                let (id, version) = selected.existing.context("Connection changed")?;
                self.enable_schedule(id, version, change == Change::Resume, now)?;
            }
            Change::Schedule | Change::CheckOnce => {
                let recurring = change == Change::Schedule;
                let (id, version) = if let Some((id, version)) = selected.existing {
                    let renew = (choice.state == State::Reauthorize)
                        .then_some(selected.owner)
                        .flatten();
                    let version = if recurring || renew.is_some() {
                        self.workspace
                            .review_service_retry(id, version, recurring, renew)?
                    } else {
                        version
                    };
                    (id, version)
                } else {
                    let job = self.workspace.connect_for(
                        selected.profile,
                        service,
                        folder.into(),
                        recurring,
                        now,
                        selected.owner,
                    )?;
                    (job.id, job.version)
                };
                let run = self.dispatch_job(id, version, now, false, None)?;
                ensure!(run.state.active(), "The service check could not start");
            }
        }
        Ok(Response::Accepted(change))
    }

    pub(super) fn local_service_agent(
        &mut self,
        folder: PathBuf,
        request: Request,
    ) -> Result<Reply> {
        ensure!(folder.is_absolute(), "Choose a project folder.");
        let folder = folder
            .canonicalize()
            .context("Choose an existing project folder.")?;
        Ok(Reply::ServiceAgent(
            self.review_agent(&folder, None, request)
                .unwrap_or(Response::Unavailable),
        ))
    }

    #[cfg(feature = "reach-setup")]
    pub(super) fn paired_service_agent(
        &mut self,
        folder: &Path,
        peer: &crate::reach_setup::Peer<'_>,
        message: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        use serde_json::json;
        let id = crate::reach_setup::project_request_id(message, peer.now)?;
        let mut apply = || -> Result<Response> {
            let request: Request = serde_json::from_value(message["request"].clone())?;
            let device = &peer.pass.keys.device;
            let Some(epoch) =
                self.reach_setup
                    .current_worker_grant(folder, device, request.service)?
            else {
                return Ok(Response::Denied);
            };
            if !request.valid()
                || (request.confirm.is_some()
                    && !self.reach_setup.access.reserve_reply(
                        peer.pass,
                        id,
                        message["at"].as_u64().unwrap_or_default(),
                        peer.now,
                    )?)
            {
                return Ok(Response::Changed);
            }
            self.review_agent(
                folder,
                Some(&Grant {
                    device,
                    epoch: &epoch,
                }),
                request,
            )
        };
        Ok(
            json!({"kind":"native-service-agent-report","n":id,"response":apply().unwrap_or(Response::Unavailable)}),
        )
    }

    #[cfg(feature = "reach-setup")]
    pub(super) fn service_current(
        &mut self,
        owner: &PhoneJob,
        folder: &Path,
        service: Service,
    ) -> Result<bool> {
        let Some(epoch) = self
            .reach_setup
            .current_worker_grant(folder, &owner.device, service)?
        else {
            return Ok(false);
        };
        let grant = Grant {
            device: &owner.device,
            epoch: &epoch,
        };
        let roster = self.check_workers(folder, None)?;
        let Some(choice) = roster.choices.iter().find(|c| {
            c.profile.provider == Provider::Codex && c.profile.schedule_key() == owner.profile
        }) else {
            return Ok(false);
        };
        Ok(grant.owner(service, &choice.worker.key, owner.profile.clone())? == *owner)
    }

    pub(super) fn service_ready(&mut self, job: &ScheduledJob) -> Result<bool> {
        ensure!(
            togle_session::AgentProfile::supports_recurring_checks(&job.schedule.profile),
            "Automatic checks need a Codex profile with verified allowance. Check this service manually."
        );
        let folder = job.schedule.folder.canonicalize()?;
        let roster = self.assigned_workers(&folder, &job.schedule.profile)?;
        if roster.reading {
            return Ok(false);
        }
        let choice = roster
            .choices
            .iter()
            .find(|c| {
                c.profile.provider == Provider::Codex
                    && c.profile.schedule_key() == job.schedule.profile
            })
            .context("The service agent profile is unavailable.")?;
        ensure!(
            choice.worker.automatic && !choice.service_busy,
            "The service needs an idle profile with verified subscription allowance."
        );
        Ok(true)
    }
}
