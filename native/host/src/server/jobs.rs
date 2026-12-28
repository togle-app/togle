//! One CLI invocation per reserved occurrence. Tasks have a viewable
//! transcript. A service or meeting returns its private result directly
//! to the corresponding workspace record.
use super::{
    Host,
    account_agents::{self, AccountRun, Over},
};
use crate::{
    cli::reading::Rights,
    github::{self, Found},
    local,
    services::Check,
};
use anyhow::{Context, Result};
use std::sync::mpsc::{Receiver, TryRecvError};
#[cfg(feature = "geni-api")]
use togle_session::{
    AgentProfile,
    schedules::{NEEDS_READING, below_reserve},
};
use togle_session::{
    JobRun, JobState, Provider, ScheduledJob,
    github::Trouble,
    reading,
    schedules::{ACCESS_CHANGED, MISSED, OTHER_SERVICE},
};

pub(super) struct JobDispatch {
    pub(super) job: u64,
    pub(super) run: JobRun,
    pub(super) batch: Option<crate::cli::Batch>,
    answer: Option<String>,
    persist: bool,
    check: Option<Check>,
    /// What to say when the agent of the check reaches nothing, while the
    /// settings of its profile show why.
    unlisted: Option<String>,
    pub(super) meeting: Option<u64>,
    /// What the person asked for, while GitHub CLI still looks. The agent
    /// starts with its answer.
    looks: Option<(Receiver<Result<Found, Trouble>>, String)>,
    trouble: Option<Trouble>,
    /// The run belongs to an account agent.
    account: Option<AccountRun>,
    /// While Codex says whether this run may go on with its conversation.
    rules: Option<Receiver<bool>>,
    /// While Togle reads an app of the profile. The agent starts with what
    /// came back.
    app: Option<app_reading::AppRead>,
    /// The app wasn't read, and whether another try may work.
    refused: Option<bool>,
    /// The person has to choose which account the check reads.
    choosing: bool,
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
    fn recording_meeting(&self) -> bool {
        #[cfg(feature = "voice")]
        {
            self.voice.recording_meeting().is_some()
        }
        #[cfg(not(feature = "voice"))]
        {
            false
        }
    }

    /// Whether the phone that saved a schedule may still have it run. A
    /// schedule of this computer always may.
    pub(super) fn phone_job_current(&mut self, id: u64, version: u64) -> bool {
        let Ok(found) = self.workspace.phone_job(id, version) else {
            return false;
        };
        let Some((owner, job)) = found else {
            return true;
        };
        #[cfg(all(feature = "reach-setup", feature = "geni-api"))]
        let current = match job.schedule.service {
            Some(service) => self.service_current(&owner, &job.schedule.folder, service),
            None => self.phone_schedule_current(&owner, &job.schedule.folder),
        }
        .unwrap_or(false);
        #[cfg(not(all(feature = "reach-setup", feature = "geni-api")))]
        let current = {
            let _ = (owner, job);
            false
        };
        current
    }

    /// Whether the phone that saved a schedule is in the group of another Togle
    /// service. That group comes back with its service, so the schedule stays on.
    fn phone_job_apart(&self, id: u64, version: u64) -> bool {
        #[cfg(feature = "reach-setup")]
        {
            let found = self.workspace.phone_job(id, version).ok().flatten();
            found.is_some_and(|(owner, _)| {
                let standing = self.reach_setup.standing();
                standing.is_ok_and(|standing| !standing.knows(&owner.device))
            })
        }
        #[cfg(not(feature = "reach-setup"))]
        {
            let _ = (id, version);
            false
        }
    }

    /// A stored job from a phone is a delegation, not an unrestricted
    /// desktop job. Resume and immediate Run must use the same binding as
    /// a scheduled launch, even after a restart or a new phone pairing.
    fn verify_phone_job(&mut self, id: u64, version: u64, now: i64, immediate: bool) -> Result<()> {
        let Some((_, job)) = self.workspace.phone_job(id, version)? else {
            return Ok(());
        };
        if !self.phone_job_current(id, version) {
            anyhow::ensure!(!self.phone_job_apart(id, version), OTHER_SERVICE);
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
            if !self.workspace.only_reads(id) {
                self.lets_agents_work()?;
            }
            #[cfg(feature = "geni-api")]
            if let Some(problem) = self.unfit(id) {
                anyhow::bail!(problem);
            }
        }
        self.workspace.enable_job(id, version, enabled, now)
    }

    /// Why the agent of a task can't go on by itself now. An old reading is no
    /// reason, because the host takes a new one before each run.
    #[cfg(feature = "geni-api")]
    pub(super) fn unfit(&mut self, id: u64) -> Option<String> {
        let (folder, profile) = self.workspace.work_of(id)?;
        if !AgentProfile::supports_recurring_checks(&profile) {
            return Some(NEEDS_READING.into());
        }
        let reserve = self.control.reserve();
        let roster = self.check_workers(&folder, None).ok()?;
        let mut choices = roster.choices.iter();
        let choice = choices.find(|choice| choice.profile.schedule_key() == profile)?;
        let left = choice.worker.remaining?;
        (left <= reserve).then(|| below_reserve(reserve))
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
        if !automatic && skip.is_none() {
            self.free_account_terminal(id)?;
        }
        if !automatic && !self.workspace.only_reads(id) {
            self.lets_agents_work()?;
        }
        let (schedule, mut run) = self.workspace.claim(id, version, at, automatic, skip)?;
        let meeting = schedule.meeting;
        if !run.state.active() {
            return Ok(run);
        }
        let mut batch = None;
        let mut check = None;
        let mut unlisted = None;
        let mut looks = None;
        let mut account = None;
        let mut rules = None;
        let mut app = None;
        // Send while the host still holds the reviewed grant. The child
        // reads stdin and will never receive a second copy of this prompt.
        let started = (|| -> Result<()> {
            let profile = local::scheduled_profile(&schedule.profile)?;
            let home = local::home(profile.provider, &profile.id)?;
            self.ensure_sign_in_idle(&home)?;
            let private = schedule.service.is_some() || meeting.is_some();
            let repository = self.workspace.github_repository(id).map(str::to_owned);
            let mut rights = Rights::Profile;
            let mut through_app = None;
            let mut review = String::new();
            let prompt = if let Some(service) = schedule.service {
                let mut request = Check::new(service, id, at)?;
                if repository.is_none() {
                    let folder = &schedule.folder;
                    let ask = self.app_ask(id, &profile, &home, folder, service, &mut request)?;
                    through_app = ask;
                    review.clone_from(&schedule.instructions);
                }
                let text = if repository.is_some() {
                    schedule.instructions
                } else {
                    request.instructions(&schedule.instructions)?
                };
                rights = Rights::Reading(reading::tools(service));
                if profile.provider == Provider::Codex {
                    let noted = &request.way.noted;
                    unlisted = crate::cli::reading::unlisted(&home, service, noted);
                }
                check = Some(request);
                text
            } else {
                if meeting.is_some() {
                    // The brief has everything it may use in its question.
                    rights = Rights::Reading(&[]);
                }
                schedule.instructions
            };
            let own = match schedule.service.is_some() && meeting.is_none() {
                true => self.account_run(id, profile.provider),
                false => None,
            };
            // A run with tools keeps no conversation. Before any other keeps
            // one or goes on with one, Codex says whether the limits of the
            // account terminal hold.
            let keeps = repository.is_some() || through_app.is_some();
            let view = (own.is_some() && keeps)
                .then(|| self.view_of(&home, &schedule.folder).ok())
                .flatten();
            let operation = crate::cli::Batch::new(
                self.cli_ids.reserve()?,
                profile,
                schedule.folder,
                id,
                schedule.title,
                private,
            )?;
            run.session = operation.archived().then_some(operation.session().id);
            let operation = batch.insert(operation);
            match (own, view) {
                (Some((thread, run)), Some(view)) => {
                    operation.keep_conversation(thread)?;
                    account = Some(run);
                    rules = Some(account_agents::ask_beside(view));
                }
                // Its account agent learns that this run kept none.
                (Some((_, run)), None) if !keeps => account = Some(run),
                _ => {}
            }
            match (repository, through_app) {
                (Some(repository), _) => looks = Some((github::fetch(repository)?, prompt)),
                (None, Some(ask)) => {
                    app = Some(app_reading::AppRead::start(ask, review, (prompt, rights))?);
                }
                (None, None) => operation.send(prompt, rights)?,
            }
            Ok(())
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
                    unlisted,
                    meeting,
                    looks,
                    choosing: false,
                    trouble: None,
                    account,
                    rules,
                    app,
                    refused: None,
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
        if !choice.worker.automatic {
            let reserve = self.control.reserve();
            let left = choice.worker.remaining;
            anyhow::bail!(match left.filter(|left| *left <= reserve) {
                Some(_) => below_reserve(reserve),
                None => NEEDS_READING.into(),
            });
        }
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

    /// Starts the agents of the checks for which GitHub CLI has an answer. A
    /// device whose access ended in the meantime gets no report.
    fn tell_from_github(&mut self) {
        let mut answers = Vec::new();
        for dispatch in self.jobs.values_mut() {
            if !dispatch.ruled() {
                continue;
            }
            let Some((asked, _)) = &dispatch.looks else {
                continue;
            };
            match asked.try_recv() {
                Ok(answer) => answers.push((dispatch.run.id, dispatch.job, answer)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    answers.push((dispatch.run.id, dispatch.job, Err(Trouble::Slow)));
                }
            }
        }
        for (run, job, answer) in answers {
            let version = self.workspace.job_version(job);
            let current = version.is_some_and(|version| self.phone_job_current(job, version));
            let repository = self.workspace.github_repository(job).map(str::to_owned);
            if let Some(dispatch) = self.jobs.get_mut(&run) {
                dispatch.begin(answer, current, repository.as_deref());
            }
        }
    }

    pub(super) fn tick_jobs(&mut self) {
        if self.shutting_down {
            return;
        }
        self.tell_from_github();
        self.note_account_threads();
        self.tell_from_apps();
        #[cfg(feature = "reach-setup")]
        self.remote_signins.retain(|_, login| {
            login.active();
            login.retained()
        });
        #[cfg(feature = "reach-setup")]
        if self.device_check.elapsed() >= super::device_work::CHECK {
            self.device_check = std::time::Instant::now();
            self.check_device_work();
        }
        let at = crate::workspace::now();
        #[cfg(feature = "geni-api")]
        self.finish_allowance_reads(at);
        self.inbox.poll(&mut self.workspace);
        self.turns.finished(
            self.cli
                .iter()
                .filter_map(|(&id, journal)| journal.take_finished_turn().then_some(id)),
        );
        for waiting in self.cli.values().filter_map(crate::cli::Journal::advance) {
            // Its editor may take a second. Nobody else waits for that.
            let task = std::thread::Builder::new().name("togle-queue".into());
            let _ = task.spawn(move || waiting.release());
        }
        let mut over = Vec::new();
        for job in self.jobs.values_mut() {
            if job.run.state.active() {
                job.advance();
                if !job.run.state.active()
                    && let Some(batch) = job.batch.take()
                {
                    if let Some(run) = job.account.take() {
                        let report = job.check.as_ref().zip(job.answer.as_deref());
                        let other = report.is_some_and(|(request, answer)| {
                            request.parse(answer).is_ok_and(|report| {
                                let binding = report.binding.as_ref();
                                self.workspace.reads_other_account(job.job, binding)
                            })
                        });
                        over.push(Over {
                            job: job.job,
                            run,
                            thread: batch.conversation(),
                            kept: batch.kept(),
                            other,
                        });
                    }
                    if batch.archived() {
                        self.saved.push(batch.completed_session());
                    }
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
                        Ok(report) => {
                            let run = job.run.clone();
                            let published = self
                                .workspace
                                .publish_service_check(job.job, run, request, report, at);
                            if published.is_ok() {
                                let (data, workspace) = (&self.data, &self.workspace);
                                let (id, run) = (job.job, job.run.id);
                                app_reading::note_servers(data, workspace, id, run, &request.way);
                            }
                            published
                        }
                        Err(error) => {
                            job.run.state = JobState::Failed;
                            let unlisted = job.unlisted.clone();
                            let unlisted =
                                unlisted.filter(|_| error.is::<crate::services::NoAccess>());
                            job.run.notice = unlisted.or_else(|| Some(error.to_string()));
                            self.workspace.fail_service_check(
                                job.job,
                                job.run.clone(),
                                error.is::<crate::services::TemporaryFailure>(),
                            )
                        }
                    }
                } else if let Some(trouble) = job.trouble {
                    self.workspace
                        .fail_github_check(job.job, job.run.clone(), trouble)
                } else if job.choosing {
                    self.workspace.await_choice(job.job, job.run.clone())
                } else if let Some(passes) = job.refused {
                    self.workspace
                        .fail_service_check(job.job, job.run.clone(), passes)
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
        for over in over {
            self.check_is_over(over);
        }
        // Someone may have turned Geni off or lets agents only read. A time
        // that comes before the host knows stays open.
        if !self.control.known() {
            return;
        }
        let waits = self.checks_that_wait(at);
        if let Some(job) = self.workspace.due(at, &waits) {
            // Check delegation before requesting even an allowance refresh.
            // Dispatch validates it again after any asynchronous read.
            if !self.phone_job_current(job.id, job.version) {
                // The time passes without a run, and the schedule pauses.
                let apart = self.phone_job_apart(job.id, job.version);
                let why = if apart { OTHER_SERVICE } else { ACCESS_CHANGED };
                let skip = Some(why.into());
                if let Ok((_, run)) = self.workspace.claim(job.id, job.version, at, true, skip) {
                    let version = self.workspace.job_version(job.id);
                    if let Some(version) = version.filter(|_| !apart) {
                        let _ = self.workspace.enable_job(job.id, version, false, at);
                    }
                    debug_assert!(!run.state.active());
                }
                return;
            }
            let skip = if missed(&job, at) {
                Some(MISSED.into())
            } else if job.schedule.service.is_none() && self.recording_meeting() {
                Some("A live meeting was in progress.".into())
            } else if job.schedule.service.is_some() {
                #[cfg(feature = "geni-api")]
                match self.service_ready(&job) {
                    Ok(true) => None,
                    Ok(false) => return,
                    Err(error) => Some(error.to_string()),
                }
                #[cfg(not(feature = "geni-api"))]
                Some("Togle cannot verify service allowance.".into())
            } else if job.schedule.meeting.is_some() {
                // Meeting briefs are single, reviewed requests, never unattended jobs.
                Some("Request a new preparation from Calendar.".into())
            } else if let Some(why) = self.control.read_only() {
                Some(why.into())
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

/// Only recurring service reads can catch up. They still need the normal
/// access, profile and allowance checks. Claim advances past all missed slots.
fn missed(job: &ScheduledJob, at: i64) -> bool {
    let check = job.schedule.service.is_some()
        && job.schedule.meeting.is_none()
        && job.schedule.repeat != togle_session::Repeat::Once;
    !check && job.next_at.is_some_and(|due| at.saturating_sub(due) > 900)
}

impl JobDispatch {
    /// Whether it is known how this run may start. Without every limit it goes
    /// on with no conversation, and its account agent stays as it was.
    fn ruled(&mut self) -> bool {
        let Some(asked) = &self.rules else {
            return true;
        };
        let held = match asked.try_recv() {
            Err(TryRecvError::Empty) => return false,
            held => held == Ok(true),
        };
        self.rules = None;
        if !held && let Some(batch) = self.batch.as_mut() {
            batch.keep_nothing();
            self.account = None;
        }
        true
    }

    /// Gives the agent what GitHub CLI told, as data and with no tools.
    fn begin(&mut self, answer: Result<Found, Trouble>, current: bool, repository: Option<&str>) {
        let Some((_, review)) = self.looks.take() else {
            return;
        };
        let started = (|| -> Result<()> {
            anyhow::ensure!(current, "Access changed.");
            let repository = repository.context("This connection changed. Review it again.")?;
            let found = answer.map_err(|trouble| {
                self.trouble = Some(trouble);
                anyhow::anyhow!(trouble.words(repository, "this computer"))
            })?;
            let check = self.check.take().context("The check is gone")?;
            let check = self.check.insert(check.of_github(found));
            let prompt = check.instructions(&review)?;
            let batch = self.batch.as_mut().context("The agent is gone")?;
            batch.send(prompt, Rights::Reading(&[]))
        })();
        if let Err(error) = started {
            self.run.state = JobState::Failed;
            self.run.notice = Some(error.to_string());
            self.batch = None;
            self.persist = true;
        }
    }

    fn advance(&mut self) {
        if self.looks.is_some() || self.app.is_some() {
            return;
        }
        let Some(batch) = self.batch.as_mut() else {
            self.run.state = JobState::Interrupted;
            return;
        };
        match batch.poll() {
            Ok(Some(answer)) => {
                if let Some(check) = &mut self.check {
                    check.way.called = batch.called();
                }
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

mod app_reading;
#[cfg(test)]
mod unwatched;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{services::Checked, workspace::Workspace};
    use togle_session::{AgentProfile, Provider, Repeat, Service, ServiceRows};

    #[test]
    fn an_enabled_service_checks_once_after_sleep() -> Result<()> {
        let at = 1_789_459_200;
        for service in Service::INBOX.into_iter().chain([Service::Calendar]) {
            let folder = tempfile::tempdir()?;
            let mut workspace = Workspace::open(folder.path())?;
            let profile = AgentProfile {
                provider: Provider::Codex,
                id: "fixture".into(),
                name: "Fixture".into(),
            };
            let job =
                workspace.connect_service(profile, service, folder.path().into(), true, at)?;
            let back = at + 7 * 86_400;
            // A new connection cannot catch up before its first verified read.
            assert!(workspace.due(back, &Default::default()).is_none());
            let (_, mut run) = workspace.claim(job.id, job.version, at, false, None)?;
            run.state = JobState::Finished;
            let rows = match service {
                Service::Calendar => ServiceRows::Calendar {
                    events: vec![],
                    complete: true,
                },
                _ => ServiceRows::Inbox { items: vec![] },
            };
            workspace.publish_service_check(
                job.id,
                run,
                &Check::new(service, job.id, at)?,
                Checked {
                    rows,
                    binding: Some("fixture".into()),
                },
                at,
            )?;
            drop(workspace);
            let mut workspace = Workspace::open(folder.path())?;
            let due = workspace
                .due(back, &Default::default())
                .expect("an overdue service check");
            assert!(!missed(&due, back));
            let (_, mut run) = workspace.claim(due.id, due.version, back, true, None)?;
            assert_eq!(run.at, back);
            assert_eq!(run.state, JobState::Starting);
            // The last verified report survives an unsuccessful catch-up.
            run.state = JobState::Failed;
            workspace.fail_service_check(job.id, run, true)?;
            assert_eq!(workspace.service_report(job.id)[0].updated_at, at);
            assert!(workspace.due(back, &Default::default()).is_none());
            let next = workspace.scheduled_jobs(back).jobs[0].next_at.unwrap();
            assert!(next > back);
            let job = workspace
                .due(next, &Default::default())
                .expect("the next recurring check");
            workspace.enable_job(job.id, job.version, false, next)?;
            assert!(workspace.due(next + 86_400, &Default::default()).is_none());
        }
        Ok(())
    }

    #[test]
    fn no_schedule_runs_before_the_host_knows_the_choices_about_geni() -> Result<()> {
        const DAY: i64 = 86_400;
        let root = tempfile::tempdir()?;
        let choices = root.path().join("geni-control.json");
        std::fs::write(&choices, b"half a fi")?;
        let past = crate::workspace::now() - 3 * DAY;
        let mut workspace = Workspace::open(root.path())?;
        let schedule = togle_session::Schedule {
            title: "Read the checks".into(),
            instructions: "Read the checks on GitHub".into(),
            profile: "fixture".into(),
            folder: root.path().into(),
            first_day: workspace.scheduled_jobs(past + DAY).today,
            time: "23:00".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Once,
            service: None,
            meeting: None,
        };
        let id = workspace.save_job(None, None, schedule, past)?.id;
        let mut host = Host::new(workspace, root.path().to_owned())?;
        let latest = |host: &Host| {
            let jobs = host.workspace.scheduled_jobs(past).jobs;
            jobs.into_iter().find(|job| job.id == id).unwrap().latest
        };
        host.tick_jobs();
        assert!(latest(&host).is_none());
        assert!(host.lets_agents_work().is_err());

        std::fs::write(&choices, b"{}")?;
        host.tick_jobs();
        let run = latest(&host).expect("a missed run");
        assert_eq!(run.notice.as_deref(), Some(MISSED));
        Ok(())
    }

    #[test]
    fn tasks_and_one_time_jobs_keep_their_deadline() {
        let mut job = ScheduledJob {
            id: 1,
            version: 1,
            enabled: true,
            enable_on_success: false,
            next_at: Some(100),
            latest: None,
            schedule: togle_session::Schedule {
                title: "Read the checks".into(),
                instructions: "Read the checks on GitHub".into(),
                profile: "fixture".into(),
                folder: "fixture".into(),
                first_day: "2026-09-15".into(),
                time: "09:00".into(),
                timezone: "UTC".into(),
                repeat: Repeat::Daily,
                service: None,
                meeting: None,
            },
        };
        assert!(!missed(&job, 1000));
        assert!(missed(&job, 1001));
        job.schedule.repeat = Repeat::Once;
        assert!(missed(&job, 1001));
        job.schedule.service = Some(Service::Github);
        assert!(missed(&job, 1001));
    }
}
