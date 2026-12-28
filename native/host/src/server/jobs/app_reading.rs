//! A check that reads through an app of its profile's Codex. Togle reads, and
//! the agent of the check gets what came back, with no tools. Which account is
//! read is the person's choice.

use super::JobDispatch;
use crate::{
    cli::reading::{
        self, Rights, apps,
        links::{Account, Links},
    },
    local,
    server::Host,
    services::{self, Check, Way},
    workspace::Workspace,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    path::Path,
    sync::mpsc::{Receiver, TryRecvError},
};
use togle_session::{
    AgentProfile, JobState, Provider, Reply, ScheduledJob, ScheduledJobs, Service,
    source_links::CHANGED,
};

/// The read that a check waits for.
pub(super) struct AppRead {
    answer: Receiver<apps::Answer>,
    app: &'static apps::App,
    owner: String,
    /// What the person asked for.
    review: String,
    /// What the agent gets when this Codex can't be asked about apps.
    usual: (String, Rights),
}

/// What to ask, and for whose choice of an account.
pub(super) type Through = (apps::Ask, String);

impl AppRead {
    pub(super) fn start(
        (ask, owner): Through,
        review: String,
        usual: (String, Rights),
    ) -> Result<Self> {
        Ok(Self {
            app: ask.app,
            answer: apps::fetch(ask)?,
            owner,
            review,
            usual,
        })
    }
}

/// The choice of an account counts for one profile and service.
fn owner(profile: &str, service: Service) -> String {
    format!("{profile}|{}", service.key())
}

impl Host {
    /// What to ask the profile's app, when this check takes that way. That is a
    /// Codex check of mail or a calendar that read through the app before, or
    /// for whose service Togle can identify no server in the settings.
    pub(super) fn app_ask(
        &self,
        job: u64,
        profile: &AgentProfile,
        home: &Path,
        folder: &Path,
        service: Service,
        check: &mut Check,
    ) -> Result<Option<Through>> {
        let codex = profile.provider == Provider::Codex;
        let Some(app) = apps::app_for(service).filter(|_| codex) else {
            return Ok(None);
        };
        let links = Links::new(&self.data);
        let owner = owner(&profile.schedule_key(), service);
        let scope = services::account_scope(service, job);
        let verified = self.workspace.service_account(job);
        let bound = links.bound(job, &owner)?;
        check.way.owner.clone_from(&owner);
        check.way.noted = links.servers(job, &owner)?;
        // A chosen account of the app stays. Until then a check keeps the server
        // that verified it, or takes one that may hold what it reads.
        if bound.is_none() && reading::through_server(home, service, &check.way.noted) {
            links.withdraw(job, &owner)?;
            return Ok(None);
        }
        // What a server verified gives way to an account that the person chose.
        check.way.replaces = bound
            .as_ref()
            .zip(verified)
            .filter(|(bound, verified)| services::digest(&scope, &bound.tenant) != *verified)
            .map(|(_, verified)| verified.to_owned());
        let server_before = bound.is_none()
            && verified.is_some()
            && check.way.noted.is_empty()
            && reading::has_server(home, "");
        let (from, to) = check.window()?;
        let ask = apps::Ask {
            app,
            service,
            program: local::executable(Provider::Codex)
                .context("Install Codex on this host first")?,
            home: home.to_owned(),
            folder: reading::folder(Provider::Codex, folder)?,
            settings: reading::server_arguments(home)?,
            from,
            to,
            bound,
            verified: verified.map(|digest| (scope, digest.to_owned())),
            server_before,
        };
        Ok(Some((ask, owner)))
    }

    /// Starts the agents of the checks whose app has answered.
    pub(super) fn tell_from_apps(&mut self) {
        let mut answers = Vec::new();
        for dispatch in self.jobs.values_mut() {
            if !dispatch.ruled() {
                continue;
            }
            let Some(read) = &dispatch.app else {
                continue;
            };
            match read.answer.try_recv() {
                Ok(answer) => answers.push((dispatch.run.id, dispatch.job, answer)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    let notice = "Togle couldn’t finish reading the app. Try again shortly.";
                    let answer = apps::Answer::Not {
                        notice: Some(notice.into()),
                        passes: true,
                    };
                    answers.push((dispatch.run.id, dispatch.job, answer));
                }
            }
        }
        for (run, job, answer) in answers {
            let version = self.workspace.job_version(job);
            let current = version.is_some_and(|version| self.phone_job_current(job, version));
            let links = Links::new(&self.data);
            if let Some(dispatch) = self.jobs.get_mut(&run) {
                dispatch.read_app(answer, current, &links);
            }
        }
    }

    /// The account of an app that the person picked for this check.
    pub(in crate::server) fn bound_account(&self, job: &ScheduledJob) -> Option<Account> {
        let owner = owner(&job.schedule.profile, job.schedule.service?);
        Links::new(&self.data).bound(job.id, &owner).ok().flatten()
    }

    /// The scheduled jobs as the window of this computer gets them.
    pub(in crate::server) fn listed_jobs(&mut self) -> ScheduledJobs {
        let mut listed = self.workspace.scheduled_jobs(crate::workspace::now());
        let jobs: Vec<_> = listed
            .jobs
            .iter()
            .map(|job| {
                let schedule = &job.schedule;
                let service = schedule.service;
                let owner = service.map(|service| owner(&schedule.profile, service));
                (job.id, owner.unwrap_or_default())
            })
            .collect();
        // A file that can't be read shows no choice, and the check says why.
        listed.source_links = Links::new(&self.data).states(&jobs).unwrap_or_default();
        listed.account_terminals = self.account_terminals();
        listed
    }

    /// The person says which account a check reads.
    pub(in crate::server) fn choose_source_link(
        &mut self,
        id: u64,
        version: u64,
        offer: &str,
        key: &str,
    ) -> Result<Reply> {
        let jobs = self.workspace.scheduled_jobs(crate::workspace::now()).jobs;
        let job = jobs
            .into_iter()
            .find(|job| job.id == id && job.version == version)
            .context(CHANGED)?;
        ensure!(
            !job.latest.as_ref().is_some_and(|run| run.state.active()),
            "A check is running. Choose when it ends."
        );
        let service = job.schedule.service.context(CHANGED)?;
        let links = Links::new(&self.data);
        let owner = owner(&job.schedule.profile, service);
        let previous = links.bound(id, &owner)?;
        let workspace = &mut self.workspace;
        links.choose(id, &owner, offer, key, |account| {
            let scope = services::account_scope(service, id);
            let chosen = services::digest(&scope, &account.tenant);
            // Reports of another account of the app would refuse this one. What
            // a server read stays, because only the way to it changes.
            let of_another = previous.is_some_and(|previous| {
                let last = services::digest(&scope, &previous.tenant);
                last != chosen && workspace.service_account(id) == Some(last.as_str())
            });
            if of_another {
                workspace.forget_service_account(id)?;
            }
            Ok(())
        })?;
        Ok(Reply::SourceLink(links.state(id, &owner)?))
    }
}

/// Notes which servers a check read through, once its verified report is in.
/// The check goes on reading there while one of them is on, whatever its name
/// says.
pub(super) fn note_servers(data: &Path, workspace: &Workspace, job: u64, run: u64, way: &Way) {
    let verified = workspace.service_account(job).is_some()
        && workspace
            .service_report(job)
            .iter()
            .any(|report| report.published_run == Some(run));
    if verified && !way.called.is_empty() && !way.owner.is_empty() {
        // Without the note the words of the server still count.
        let _ = Links::new(data).keep_servers(job, &way.owner, &way.called);
    }
}

impl JobDispatch {
    /// Gives the agent what the app returned, as data and with no tools.
    fn read_app(&mut self, answer: apps::Answer, current: bool, links: &Links) {
        let Some(read) = self.app.take() else {
            return;
        };
        let started = (|| -> Result<()> {
            ensure!(current, "Access changed.");
            let batch = self.batch.as_mut().context("The agent is gone")?;
            let app = read.app;
            match answer {
                apps::Answer::Read {
                    account,
                    data,
                    whole,
                } => {
                    let tenant = account.tenant.clone();
                    links.bind(self.job, &read.owner, *account)?;
                    let check = self.check.take().context("The check is gone")?;
                    let check = check.of_app(app.name, tenant, data, whole);
                    let check = self.check.insert(check);
                    if let Some(note) = check.note() {
                        self.run.notice = Some(note.into());
                    }
                    self.unlisted = Some(format!(
                        "The agent couldn’t make a report from what {} returned. Check again.",
                        app.name
                    ));
                    batch.send(check.instructions(&read.review)?, Rights::Reading(&[]))
                }
                apps::Answer::Choose { accounts, changed } => {
                    links.offer(self.job, &read.owner, accounts)?;
                    self.choosing = true;
                    let account = app.account;
                    if changed {
                        bail!(
                            "The connections of this profile changed. Choose which {account} this check reads again."
                        );
                    }
                    bail!("Choose which {account} this check reads on the computer that runs it.");
                }
                // This Codex can't be asked about apps. A check of an account
                // that was chosen in the app waits for it, and any other goes
                // its usual way.
                apps::Answer::Not { notice: None, .. } => {
                    if links.bound(self.job, &read.owner)?.is_some() {
                        self.refused = Some(true);
                        bail!(
                            "Togle couldn’t ask Codex about the {} app. Try again shortly.",
                            app.name
                        );
                    }
                    let (prompt, rights) = read.usual;
                    batch.send(prompt, rights)
                }
                apps::Answer::Not {
                    notice: Some(notice),
                    passes,
                } => {
                    self.refused = Some(passes);
                    bail!(notice)
                }
            }
        })();
        if let Err(error) = started {
            self.run.state = JobState::Failed;
            self.run.notice = Some(error.to_string());
            self.batch = None;
            self.persist = true;
        }
    }
}

#[cfg(test)]
mod tests;
