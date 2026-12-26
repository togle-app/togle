//! The reviewer receives no path or command. Only the source machine can
//! turn a fresh choice into a service job, under its existing profile.
use super::Host;
use crate::{
    cli::reading::has_server,
    geni::account::digest,
    github::{self, Tool},
    local,
    workspace::{self, PhoneJob, Renewal},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use togle_session::{
    AgentProfile, Provider, Reply, ScheduledJob, Service,
    github::GithubCli,
    reading,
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
    /// The phone that set it up lost its right, so this computer takes the
    /// checks over with the next one that someone starts here.
    takes: bool,
    /// The repository that the check reads through GitHub CLI.
    repository: Option<String>,
    /// The check has another source until now.
    changes: bool,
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
        let (cli, repositories) = self.github_choices(folder, service, confirmed_at.is_none());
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
            // Without a schedule there is nothing to resume or to end.
            let ended = |job: &ScheduledJob| jobs.has_ended(job.id) && !job.enable_on_success;
            let mut takes = false;
            let state = if let Some(job) = job {
                let delegated = self
                    .workspace
                    .phone_job(job.id, job.version)?
                    .map(|(o, _)| o);
                let active = job.latest.as_ref().is_some_and(|r| r.state.active());
                takes = grant.is_none()
                    && delegated.is_some()
                    && !active
                    && !job.enabled
                    && !job.enable_on_success
                    && !self.phone_job_current(job.id, job.version);
                if !standard_job(job, &jobs.timezone) {
                    State::ManagedElsewhere
                } else if takes && !jobs.has_ended(job.id) {
                    // Nobody checked the connection since the right was
                    // taken back, so there is nothing to resume.
                    State::Reauthorize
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
                    if ended(job) {
                        State::Available
                    } else {
                        State::Paused
                    }
                } else {
                    State::NeedsAccess
                }
            } else {
                State::Available
            };
            // Someone chose the source of this check. Another one is only an
            // offer, and only while nothing depends on the first.
            let source = job.and_then(|job| self.workspace.github_repository(job.id));
            let source = source.map(str::to_owned);
            let free = match job {
                None => local::home(Provider::Codex, &choice.profile.id)
                    .is_ok_and(|home| !has_server(&home, "github")),
                Some(job) => {
                    matches!(state, State::NeedsAccess | State::Available)
                        && !job.enabled
                        && !job.enable_on_success
                }
            };
            let mut others: Vec<Option<String>> = Vec::new();
            if free {
                others.extend(repositories.iter().cloned().map(Some));
                if source.is_some() {
                    others.push(None);
                }
                others.retain(|other| *other != source);
            }
            let own = matches!(
                state,
                State::Checking | State::Scheduled | State::Paused | State::NeedsAccess
            );
            let checks = job
                .filter(|job| own && !ended(job) && self.workspace.connected_service(job.id))
                .map(|job| job.id);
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
            let ready = worker.automatic && !choice.service_busy && !roster.reading;
            offers.insert(
                offer.clone(),
                Assignment {
                    profile: choice.profile.clone(),
                    owner: owner.clone(),
                    existing,
                    takes,
                    repository: source.clone(),
                    changes: false,
                },
            );
            // A choice keeps its key once the check has this source.
            let key_of = |source: &Option<String>| match source {
                None => Ok(worker.key.clone()),
                Some(_) => digest(("service-source-v1", &worker.key, source)),
            };
            let name_of = |source: &Option<String>| match source {
                None => worker.name.clone(),
                Some(repository) => Candidate::through_github(&worker.name, repository),
            };
            others.retain(|other| name_of(other).len() <= 246);
            let reviewed = offer.clone();
            choices.push(Candidate {
                key: key_of(&source)?,
                offer,
                name: name_of(&source),
                remaining: worker.remaining,
                ready,
                state,
                checks,
                job: job.map(|job| job.id),
                github: source,
            });
            for repository in others {
                let key = key_of(&repository)?;
                let offer = digest(("service-source-v1", &reviewed, &key))?;
                offers.insert(
                    offer.clone(),
                    Assignment {
                        profile: choice.profile.clone(),
                        owner: owner.clone(),
                        existing,
                        takes,
                        repository: repository.clone(),
                        changes: existing.is_some(),
                    },
                );
                choices.push(Candidate {
                    key,
                    offer,
                    name: name_of(&repository),
                    remaining: worker.remaining,
                    ready,
                    state: State::Available,
                    checks: None,
                    job: None,
                    github: repository,
                });
            }
        }
        choices.truncate(LIMIT);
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
            tools: Some(
                reading::tools(service)
                    .iter()
                    .map(|tool| (*tool).to_owned())
                    .collect(),
            ),
            cli,
            reserve: self.control.reserve(),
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

    /// What this computer can offer with GitHub CLI, and for which
    /// repositories of the project. A confirmation asks nothing again.
    fn github_choices(
        &mut self,
        folder: &Path,
        service: Service,
        look: bool,
    ) -> (Option<GithubCli>, Vec<String>) {
        if service != Service::Github {
            return (None, Vec::new());
        }
        let state = match self.github.tool(look) {
            None => GithubCli::Looking,
            Some(Tool::Missing) => GithubCli::Missing,
            Some(Tool::SignedOut) => GithubCli::SignedOut,
            Some(Tool::Ready) => {
                let found = github::repositories(folder);
                if !found.is_empty() {
                    return (Some(GithubCli::Ready), found);
                }
                GithubCli::NoRepository
            }
        };
        (Some(state), Vec::new())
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
            Change::Remove => {
                let (id, version) = selected.existing.context("Connection changed")?;
                self.workspace.end_checks(id, version)?;
            }
            Change::Schedule | Change::CheckOnce => {
                let recurring = change == Change::Schedule;
                let (id, version) = if let Some((id, mut version)) = selected.existing {
                    if selected.changes {
                        version = self.workspace.change_source(
                            id,
                            version,
                            selected.repository.clone(),
                        )?;
                    }
                    let renew = if selected.takes {
                        Some(Renewal::Computer)
                    } else {
                        (choice.state == State::Reauthorize)
                            .then_some(selected.owner)
                            .flatten()
                            .map(Renewal::Device)
                    };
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
                        selected.repository,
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
        let response = match apply().unwrap_or(Response::Unavailable) {
            Response::Options(report) if !self.shares_usage(folder, peer) => {
                Response::Options(report.without_usage())
            }
            response => response,
        };
        Ok(json!({"kind":"native-service-agent-report","n":id,"response":response}))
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

#[cfg(test)]
mod source;
#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "reach-setup"))]
#[path = "service_agents/withdrawn.rs"]
mod withdrawn;
