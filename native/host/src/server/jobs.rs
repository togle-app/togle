//! One CLI invocation per reserved occurrence. Tasks have a viewable
//! transcript. A service or meeting returns its private result directly
//! to the corresponding workspace record.
use super::Host;
use crate::{local, services::Check};
use anyhow::{Context, Result};
use togle_session::{JobRun, JobState, ScheduledJob};

pub(super) struct JobDispatch {
    pub(super) job: u64,
    pub(super) run: JobRun,
    pub(super) batch: Option<crate::cli::Batch>,
    answer: Option<String>,
    persist: bool,
    check: Option<Check>,
    pub(super) meeting: Option<u64>,
}

/// Store a fingerprint of the reviewed input and host setup. No credential
/// content or account path is added to the workspace or to a shared report.
pub(super) fn preparation_key(job: &ScheduledJob) -> Result<String> {
    use sha2::{Digest, Sha256};
    let schedule = &job.schedule;
    let profile = local::scheduled_profile(&schedule.profile)?;
    let account = local::account(profile.provider, &profile.id)?;
    let setup = crate::cli::ProfileBinding::record(&account)?;
    let folder = schedule.folder.canonicalize()?;
    let project = local::project_id(&folder)?;
    let program = local::executable(profile.provider)
        .context("Install the selected CLI before allowing device preparation.")?
        .canonicalize()?;
    let file = program.metadata()?;
    let review = serde_json::to_vec(&(
        "meeting-preparation-v1",
        job.id,
        schedule,
        profile.name,
        setup,
        folder,
        project,
        program,
        file.len(),
        file.modified()?,
    ))?;
    Ok(format!("{:x}", Sha256::digest(review)))
}

impl Host {
    /// A stored job from a phone is a delegation, not an unrestricted
    /// desktop job. Resume and immediate Run must use the same binding as
    /// a scheduled launch, even after a restart or a new phone pairing.
    fn verify_phone_job(&mut self, id: u64, version: u64, now: i64, immediate: bool) -> Result<()> {
        let Some((owner, job)) = self.workspace.phone_job(id, version)? else {
            return Ok(());
        };
        #[cfg(all(feature = "reach-setup", feature = "geni-api"))]
        let current = match job.schedule.service {
            Some(service) => self.service_current(&owner, &job.schedule.folder, service),
            None => self.phone_schedule_current(&owner, &job.schedule.folder),
        }
        .unwrap_or(false);
        #[cfg(not(all(feature = "reach-setup", feature = "geni-api")))]
        let current = {
            let _ = owner;
            false
        };
        if !current {
            if job.enabled || job.enable_on_success {
                self.workspace.enable_job(id, version, false, now)?;
            }
            anyhow::bail!(
                "Phone access, the shared project or the agent changed. Review this schedule on the computer."
            );
        }
        if immediate {
            #[cfg(feature = "geni-api")]
            let ready = if job.schedule.service.is_some() {
                self.service_ready(&job)?
            } else {
                self.ordinary_ready(&job)?
            };
            #[cfg(not(feature = "geni-api"))]
            let ready = self.ordinary_ready(&job)?;
            anyhow::ensure!(ready, "Checking subscription allowance. Try again shortly.");
        }
        Ok(())
    }

    pub(super) fn enable_schedule(
        &mut self,
        id: u64,
        version: u64,
        enabled: bool,
        now: i64,
    ) -> Result<ScheduledJob> {
        if enabled {
            self.verify_phone_job(id, version, now, false)?;
        }
        self.workspace.enable_job(id, version, enabled, now)
    }

    pub(super) fn dispatch_job(
        &mut self,
        id: u64,
        version: u64,
        at: i64,
        automatic: bool,
        skip: Option<String>,
    ) -> Result<JobRun> {
        self.verify_phone_job(id, version, at, !automatic && skip.is_none())?;
        let (schedule, mut run) = self.workspace.claim(id, version, at, automatic, skip)?;
        let meeting = schedule.meeting;
        if !run.state.active() {
            return Ok(run);
        }
        let mut batch = None;
        let mut check = None;
        // Send while the host still holds the reviewed grant. The child
        // reads stdin and will never receive a second copy of this prompt.
        let started = (|| -> Result<()> {
            let profile = local::scheduled_profile(&schedule.profile)?;
            let home = local::home(profile.provider, &profile.id)?;
            self.ensure_sign_in_idle(&home)?;
            let private = schedule.service.is_some() || meeting.is_some();
            let prompt = if let Some(service) = schedule.service {
                let request = Check::new(service, id, at)?;
                let text = request.instructions(&schedule.instructions)?;
                check = Some(request);
                text
            } else {
                schedule.instructions
            };
            let operation = crate::cli::Batch::new(
                self.cli_ids.reserve()?,
                profile,
                schedule.folder,
                id,
                schedule.title,
                private,
            )?;
            run.session = operation.archived().then_some(operation.session().id);
            batch.insert(operation).send(prompt)
        })();
        match started {
            Ok(()) => run.state = JobState::Working,
            Err(error) => {
                run.state = JobState::Failed;
                run.notice = Some(error.to_string());
            }
        }
        let persist = self.workspace.update_run(run.clone()).is_err();
        if !run.state.active()
            && let Some(batch) = batch.take()
            && batch.archived()
        {
            self.saved.push(batch.completed_session());
        }
        if run.state.active() || persist {
            self.jobs.insert(
                run.id,
                JobDispatch {
                    job: id,
                    batch,
                    answer: None,
                    run: run.clone(),
                    persist,
                    check,
                    meeting,
                },
            );
        }
        Ok(run)
    }

    #[cfg(feature = "geni-api")]
    fn ordinary_ready(&mut self, job: &ScheduledJob) -> Result<bool> {
        let folder = job
            .schedule
            .folder
            .canonicalize()
            .context("The scheduled project is unavailable.")?;
        let roster = self.assigned_workers(&folder, &job.schedule.profile)?;
        if roster.reading {
            return Ok(false);
        }
        let choice = roster
            .choices
            .iter()
            .find(|choice| choice.profile.schedule_key() == job.schedule.profile)
            .context("The assigned CLI or its profile is unavailable.")?;
        anyhow::ensure!(
            choice.worker.automatic,
            "Scheduled work requires a recent subscription reading above the {}% reserve.",
            togle_session::checks::RESERVE
        );
        anyhow::ensure!(
            !choice.busy,
            "The assigned agent is busy or designated for service checks."
        );
        Ok(true)
    }

    #[cfg(not(feature = "geni-api"))]
    fn ordinary_ready(&mut self, _job: &ScheduledJob) -> Result<bool> {
        anyhow::bail!("This host cannot verify the subscription allowance.")
    }

    pub(super) fn tick_jobs(&mut self) {
        if self.shutting_down {
            return;
        }
        #[cfg(feature = "reach-setup")]
        self.remote_signins.retain(|_, login| {
            login.active();
            login.retained()
        });
        let at = crate::workspace::now();
        #[cfg(feature = "geni-api")]
        self.finish_allowance_reads(at);
        self.inbox.poll(&mut self.workspace);
        self.turns.finished(
            self.cli
                .iter()
                .filter_map(|(&id, journal)| journal.take_finished_turn().then_some(id)),
        );
        for journal in self.cli.values() {
            journal.advance();
        }
        for job in self.jobs.values_mut() {
            if job.run.state.active() {
                job.advance();
                if !job.run.state.active()
                    && let Some(batch) = job.batch.take()
                    && batch.archived()
                {
                    self.saved.push(batch.completed_session());
                }
                if !job.run.state.active() {
                    job.persist = true;
                }
            }
            if job.persist {
                let saved = if job.run.state == JobState::Finished
                    && let Some(request) = &job.check
                {
                    match job
                        .answer
                        .as_deref()
                        .context("The service agent did not return a final report")
                        .and_then(|text| request.parse(text))
                    {
                        Ok(report) => self.workspace.publish_service_check(
                            job.job,
                            job.run.clone(),
                            request,
                            report,
                            at,
                        ),
                        Err(error) => {
                            job.run.state = JobState::Failed;
                            job.run.notice = Some(error.to_string());
                            self.workspace.fail_service_check(
                                job.job,
                                job.run.clone(),
                                error.is::<crate::services::TemporaryFailure>(),
                            )
                        }
                    }
                } else if job.run.state == JobState::Finished
                    && let Some(meeting) = job.meeting
                {
                    if let Some(answer) = job
                        .answer
                        .as_deref()
                        .filter(|answer| !answer.trim().is_empty())
                    {
                        self.workspace
                            .publish_preparation(meeting, job.run.clone(), answer)
                    } else {
                        job.run.state = JobState::Failed;
                        job.run.notice =
                            Some("The preparing agent did not return an answer".into());
                        self.workspace.update_run(job.run.clone())
                    }
                } else {
                    self.workspace.update_run(job.run.clone())
                };
                if saved.is_ok() {
                    job.persist = false;
                }
            }
        }
        self.jobs
            .retain(|_, job| job.run.state.active() || job.persist);
        if let Some(job) = self.workspace.due(at) {
            // Check delegation before requesting even an allowance refresh.
            // Dispatch validates it again after any asynchronous read.
            if self
                .verify_phone_job(job.id, job.version, at, false)
                .is_err()
            {
                return;
            }
            let skip = if job.next_at.is_some_and(|due| at - due > 900) {
                Some("The scheduled time passed while the host was away.".into())
            } else if job.schedule.service.is_some() {
                #[cfg(feature = "geni-api")]
                match self.service_ready(&job) {
                    Ok(true) => None,
                    Ok(false) => return,
                    Err(error) => Some(error.to_string()),
                }
                #[cfg(not(feature = "geni-api"))]
                Some("The host cannot verify service allowance.".into())
            } else if job.schedule.meeting.is_some() {
                // Meeting briefs are single, reviewed requests, never unattended jobs.
                Some("Request a new preparation from Meetings.".into())
            } else {
                match self.ordinary_ready(&job) {
                    Ok(true) => None,
                    Ok(false) => return,
                    Err(error) => Some(error.to_string()),
                }
            };
            let _ = self.dispatch_job(job.id, job.version, at, true, skip);
        }
    }
}
impl JobDispatch {
    fn advance(&mut self) {
        let Some(batch) = self.batch.as_mut() else {
            self.run.state = JobState::Interrupted;
            return;
        };
        match batch.poll() {
            Ok(Some(answer)) => {
                self.answer = Some(answer);
                self.run.state = JobState::Finished;
            }
            Ok(None) => {}
            Err(error) => {
                self.run.state = JobState::Failed;
                self.run.notice = Some(error.to_string());
            }
        }
    }
}
