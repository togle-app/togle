//! The schedules as Scheduled shows them, and what someone changes there. This
//! computer's own come from its report, paired ones from what their computers
//! share.
use super::{
    Asker, Ends, FAILED, JobPanel, Target, WAIT, Wish, Workers, completed, paired, removal, report,
};
use crate::launcher::refresh::Errand;
use crate::tasks::TaskDevice;
use std::collections::{BTreeMap, BTreeSet};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        accounts::account,
        jobs::{
            Cadence, Change, Checks, Plan, PlanKey, Run, RunState, check_times,
            checks::{due, past},
            named,
            older::Older,
            rules::{self, Computer, Request, Resolved},
        },
    },
    ui::schedule::local_stamp,
};
use togle_session::{
    Action, AgentProfile, JobRun, JobState, Repeat, Reply, Schedule, ScheduledJob, ScheduledJobs,
    Service, TaskAccount,
    schedules::{Create, NEEDS_READING},
};

const UNREAD: &str = "Could not read scheduled tasks.";
const READING: &str = "Reading the schedules. Try again in a moment.";
const GONE: &str = "This task changed. Please try again.";
const NO_AGENT: &str = "Choose an available agent on this computer and account.";
const OLD_HOST: &str = "Update Togle on this computer to repeat a task weekly.";
/// The runs that the page of a schedule lists first, and how many more come
/// with each press.
const RUNS: usize = 12;
const MORE_RUNS: usize = 24;
/// Where this computer stands in the list of computers.
const THIS: usize = 0;
/// The host makes one task of a run, however often someone asks for it.
const NO_TASK: &str = "Togle did not confirm the task. Add the follow-up again.";
/// The most characters of a report that the page shows.
const REPORT: usize = 600;

/// What the window learned beside the report.
#[derive(Default)]
pub(super) struct Cache {
    /// The name and the tool of each agent that can run a schedule here, by
    /// its key.
    agents: BTreeMap<String, (String, String)>,
    /// The key and the name of each agent here, to choose the one of a new
    /// schedule from, and the folder where it works.
    starters: Vec<(String, String)>,
    folder: String,
    /// The answer of a finished run, by its number. None when there is none.
    answers: BTreeMap<u64, Option<String>>,
    /// The answers that the host still looks for.
    reads: BTreeMap<u64, Errand>,
    /// The schedules of which someone wanted to see earlier runs.
    opened: BTreeMap<u64, Opened>,
    /// The runs that the host makes a task of now.
    tasks: BTreeMap<u64, Errand>,
}

/// The runs of one schedule as far back as someone looked.
struct Opened {
    /// How many the page lists.
    shown: usize,
    runs: BTreeMap<u64, JobRun>,
    /// The ones that someone started by hand.
    manual: BTreeSet<u64>,
    /// The first run ever is among them.
    complete: bool,
    /// The next part of them is on its way.
    read: Option<Errand>,
}

impl Cache {
    /// The host still makes a task of a run.
    pub(super) fn waits(&self) -> bool {
        !self.tasks.is_empty()
    }

    /// The agent of a new schedule of this account. One that can run it
    /// automatically comes first, then one with the account's name.
    fn agent(&self, account: TaskAccount) -> Option<String> {
        let fitting = self.starters.iter();
        fitting
            .filter(|(_, name)| account.takes(name))
            .min_by_key(|(key, name)| {
                let automatic = AgentProfile::supports_recurring_checks(key);
                (!automatic, !account.owns(name))
            })
            .map(|(key, _)| key.clone())
    }
}

impl JobPanel {
    /// Whether the schedules of this computer were read once.
    pub(crate) fn known(&self) -> bool {
        self.report.is_some()
    }

    /// Keeps what only the frame with the agents knows, and reads two more
    /// reports of finished runs.
    pub(crate) fn learn(&mut self, client: &mut Client, workers: Workers<'_>) {
        let profiles = workers.profiles.iter();
        self.cache.agents = profiles
            .clone()
            .map(|profile| {
                let tool = profile.provider.label().to_owned();
                (profile.schedule_key(), (profile.name.clone(), tool))
            })
            .collect();
        self.cache.starters = workers
            .profiles
            .iter()
            .map(|profile| (profile.schedule_key(), profile.name.clone()))
            .collect();
        workers.folder.clone_into(&mut self.cache.folder);
        let Some(report) = &self.report else {
            return;
        };
        let missing: Vec<(u64, u64)> = report
            .jobs
            .iter()
            .filter(|job| job.schedule.service.is_none() && job.schedule.meeting.is_none())
            .flat_map(|job| {
                let all = runs_of(report, job.id, job.latest.as_ref());
                let page = self.cache.opened.contains_key(&job.id);
                let page = page.then(|| self.page_of(report, job.id, job.latest.as_ref()).0);
                all.chain(page.into_iter().flatten())
            })
            .filter(|run| run.state == JobState::Finished)
            .filter(|run| !self.cache.answers.contains_key(&run.id))
            .filter_map(|run| Some((run.id, run.session?)))
            .take(2)
            .collect();
        let reads = &mut self.cache.reads;
        for (run, session) in missing {
            let ask = Action::CodexChat { session };
            reads
                .entry(run)
                .or_insert_with(|| Errand::start(client, ask));
        }
        reads.retain(|run, read| {
            let Some(reply) = read.take(client) else {
                return true;
            };
            let answer = match reply {
                Ok(Reply::Chat(chat)) => report::last_answer(chat.messages),
                _ => None,
            };
            self.cache.answers.insert(*run, answer);
            false
        });
    }

    /// The schedules as the pages show them.
    pub(crate) fn plans(&self) -> Vec<Plan> {
        let mut plans = Vec::new();
        if let Some(report) = &self.report {
            let jobs = report.jobs.iter();
            // An agent whose checks ended stays connected, without a schedule.
            let jobs =
                jobs.filter(|job| job.schedule.meeting.is_none() && !report.has_ended(job.id));
            plans.extend(jobs.map(|job| self.plan_here(report, job)));
            let past = report.past_jobs.iter();
            plans.extend(past.filter_map(|(&id, title)| self.removed_plan(report, id, title)));
        }
        let paired = self.group.all();
        plans.extend(paired.iter().map(|(shown, current)| {
            let (pairing, id) = (shown.entry.device, shown.entry.id);
            let draft = self.group.draft(pairing, id);
            plan_paired(shown, *current, draft, self.group.older(pairing, id))
        }));
        plans.extend(self.away.iter().cloned().map(|mut plan| {
            if let PlanKey::Checks { pairing, .. } = &plan.key {
                plan.server = self.group.is_server(pairing);
            }
            plan
        }));
        plans
    }

    fn computer_name(&self) -> String {
        match self.group.computer.trim() {
            "" => "This computer".into(),
            name => name.to_owned(),
        }
    }

    fn plan_here(&self, report: &ScheduledJobs, job: &ScheduledJob) -> Plan {
        let schedule = &job.schedule;
        // A background agent without a next check is paused, never over.
        let recent = completed(job) && schedule.service.is_none();
        let online = self.unread.is_none();
        let waits = self.waits(job.id);
        let free = online && waits.is_none() && !removal::busy(job);
        let service = schedule.service.is_some();
        let (account, tool) = self
            .cache
            .agents
            .get(&schedule.profile)
            .cloned()
            .unwrap_or_else(|| ("Profile unavailable".into(), String::new()));
        let day =
            |at: i64| local_stamp(at, &schedule.timezone).map(|time| time.date_naive().to_string());
        let active = job.enabled || job.enable_on_success;
        // A time that passed has nothing left to resume.
        let stuck = !active
            && (service || !recent)
            && !AgentProfile::supports_recurring_checks(&schedule.profile);
        let checks = schedule
            .service
            .map(|service| self.checks(report, job, service));
        let title = match &checks {
            Some(checks) => checks.title(),
            None => schedule.title.clone(),
        };
        let (runs, earlier) = self.page_of(report, job.id, job.latest.as_ref());
        Plan {
            key: PlanKey::Here(job.id),
            title,
            computer: self.computer_name(),
            server: false,
            account,
            tool,
            folder: schedule.folder.display().to_string(),
            instructions: Some(schedule.instructions.clone()),
            cadence: rules::cadence(schedule.repeat),
            at: schedule.time.clone(),
            zone: schedule.timezone.clone(),
            next: (!recent).then(|| {
                job.next_at
                    .and_then(day)
                    .unwrap_or_else(|| schedule.first_day.clone())
            }),
            active,
            access: (!online).then(|| UNREAD.into()),
            blocked: waits.map(str::to_owned).or_else(|| {
                stuck.then(|| match service {
                    true => "Automatic checks need a Codex profile with verified allowance. Check this service manually.".into(),
                    false => NEEDS_READING.into(),
                })
            }),
            editable: !service,
            runnable: free,
            runs: self.runs_here(report, job.id, runs),
            earlier,
            reading: self.reads_earlier(job.id),
            checks,
        }
    }

    /// What the page of a background agent says about its source.
    fn checks(&self, report: &ScheduledJobs, job: &ScheduledJob, service: Service) -> Checks {
        let schedule = &job.schedule;
        let computer = self.computer_name();
        let zone = schedule.timezone.parse().unwrap_or(chrono_tz::UTC);
        let now = chrono::Utc::now();
        let mut runs = runs_of(report, job.id, job.latest.as_ref());
        let updated = runs.find(|run| run.state == JobState::Finished);
        let agents = &self.cache.agents;
        let agent = agents.get(&schedule.profile).map(|(name, _)| name.as_str());
        let folder = schedule.folder.file_name();
        let folder = folder.map(|name| name.to_string_lossy().into_owned());
        let worker = [
            Some(computer.as_str()),
            folder.as_deref(),
            Some(agent.unwrap_or("Profile unavailable")),
        ];
        let next = match job.next_at.filter(|_| job.enabled) {
            Some(at) => due(at, zone, now),
            None if job.enable_on_success => "After this check".into(),
            None => "Paused".into(),
        };
        let fixed = match () {
            () if removal::end(report, job).is_none() => {
                Some("Update Togle on this computer to remove this agent.")
            }
            () if removal::busy(job) => Some("Wait for the current check to finish."),
            () => None,
        };
        Checks {
            service,
            account: account(&schedule.title, Some(service)),
            when: format!("{} · {}", check_times(service), schedule.timezone),
            updated: updated.map_or_else(|| "No report yet".into(), |run| past(run.at, zone, now)),
            next,
            worker: worker.into_iter().flatten().collect::<Vec<_>>().join(" · "),
            computer,
            fixed: fixed.map(str::to_owned),
        }
    }

    /// What stays of a schedule that was removed before its history could go.
    fn removed_plan(&self, report: &ScheduledJobs, id: u64, title: &str) -> Option<Plan> {
        let (runs, earlier) = self.page_of(report, id, None);
        let last = *runs.first()?;
        let at = local_stamp(last.at, &report.timezone)?;
        Some(Plan {
            key: PlanKey::Here(id),
            title: title.to_owned(),
            computer: self.computer_name(),
            server: false,
            account: String::new(),
            tool: String::new(),
            folder: String::new(),
            instructions: None,
            cadence: Cadence::Once,
            at: at.format("%H:%M").to_string(),
            zone: report.timezone.clone(),
            next: None,
            active: false,
            access: None,
            blocked: None,
            editable: false,
            runnable: false,
            runs: self.runs_here(report, id, runs),
            earlier,
            reading: self.reads_earlier(id),
            checks: None,
        })
    }

    /// The runs that the page of a schedule lists, the newest first, and
    /// whether there are earlier ones.
    fn page_of<'a>(
        &'a self,
        report: &'a ScheduledJobs,
        job: u64,
        latest: Option<&'a JobRun>,
    ) -> (Vec<&'a JobRun>, bool) {
        let opened = self.cache.opened.get(&job);
        let seen = opened.into_iter().flat_map(|opened| opened.runs.values());
        let recent = runs_of(report, job, latest);
        let all: BTreeMap<_, _> = seen.chain(recent).map(|run| (run.id, run)).collect();
        let shown = opened.map_or(RUNS, |opened| opened.shown);
        let complete = opened.is_some_and(|opened| opened.complete);
        let kept = !complete && report.earlier.contains_key(&job);
        let more = all.len() > shown || kept;
        (all.into_values().rev().take(shown).collect(), more)
    }

    fn runs_here(&self, report: &ScheduledJobs, job: u64, runs: Vec<&JobRun>) -> Vec<Run> {
        let opened = self.cache.opened.get(&job);
        let manual = |run: &JobRun| {
            report.manual_runs.contains(&run.id)
                || opened.is_some_and(|opened| opened.manual.contains(&run.id))
        };
        let runs = runs.into_iter();
        runs.map(|run| self.run_here(report, run, manual(run)))
            .collect()
    }

    fn reads_earlier(&self, job: u64) -> bool {
        let opened = self.cache.opened.get(&job);
        opened.is_some_and(|opened| opened.read.is_some())
    }

    /// Lists more runs of a schedule. The host reads the oldest ones when
    /// someone gets that far, and they show once it did.
    pub(crate) fn show_earlier(
        &mut self,
        client: &mut Client,
        key: &PlanKey,
    ) -> Result<(), String> {
        if let PlanKey::Paired { pairing, id } = key {
            return self.group.show_earlier(client, pairing, *id);
        }
        let (PlanKey::Here(id), Some(report)) = (key, &self.report) else {
            return Ok(());
        };
        let latest = report.jobs.iter().find(|job| job.id == *id);
        let latest = latest.and_then(|job| job.latest.as_ref());
        let opened = self.cache.opened.entry(*id).or_insert_with(|| Opened {
            shown: RUNS,
            runs: BTreeMap::new(),
            manual: BTreeSet::new(),
            complete: !report.earlier.contains_key(id),
            read: None,
        });
        if opened.read.is_some() {
            return Ok(());
        }
        for run in runs_of(report, *id, latest) {
            opened.runs.insert(run.id, run.clone());
        }
        let shown = opened.shown + MORE_RUNS;
        if opened.runs.len() < shown && !opened.complete {
            let before = opened.runs.keys().next().copied();
            let ask = Action::EarlierRuns { job: *id, before };
            opened.read = Some(Errand::start(client, ask));
        } else {
            opened.shown = shown;
        }
        self.runs_answered(client);
        Ok(())
    }

    /// Takes in what the host said about single runs.
    pub(super) fn runs_answered(&mut self, client: &Client) {
        for opened in self.cache.opened.values_mut() {
            let read = opened.read.as_ref();
            let Some(reply) = read.and_then(|read| read.take(client)) else {
                continue;
            };
            opened.read = None;
            match reply {
                Ok(Reply::EarlierRuns(page)) => {
                    opened.complete = !page.more;
                    opened.manual.extend(page.manual);
                    for run in page.runs {
                        // The report can know something newer about it.
                        opened.runs.entry(run.id).or_insert(run);
                    }
                    opened.shown += MORE_RUNS;
                }
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some(UNREAD.into()),
            }
        }
        let mut made = Vec::new();
        self.cache
            .tasks
            .retain(|run, task| match task.take(client) {
                Some(reply) => {
                    made.push((*run, reply));
                    false
                }
                None => true,
            });
        for (run, reply) in made {
            self.refreshed = None;
            match reply {
                Ok(Reply::Task(task)) => {
                    if let Some(report) = &mut self.report {
                        report.run_tasks.insert(run, task.id);
                    }
                }
                Ok(Reply::Error(error)) => self.error = Some(error),
                Ok(_) => self.error = Some(FAILED.into()),
                Err(_) => self.error = Some(NO_TASK.into()),
            }
        }
    }

    /// Whether the host still makes a task of this run.
    pub(crate) fn makes_task(&self, run: &str) -> bool {
        run.parse::<u64>()
            .is_ok_and(|run| self.cache.tasks.contains_key(&run))
    }

    /// What leaves the report stays with a schedule of which someone looks at
    /// earlier runs.
    pub(super) fn keep_opened(&mut self, report: &ScheduledJobs) {
        self.cache.opened.retain(|id, opened| {
            let job = report.jobs.iter().find(|job| job.id == *id);
            for run in runs_of(report, *id, job.and_then(|job| job.latest.as_ref())) {
                opened.runs.insert(run.id, run.clone());
            }
            job.is_some() || report.past_jobs.contains_key(id)
        });
    }

    fn run_here(&self, report: &ScheduledJobs, run: &JobRun, manual: bool) -> Run {
        let answer = self.cache.answers.get(&run.id);
        let summary = match answer {
            Some(Some(text)) => shortened(text),
            _ => run.notice.clone().unwrap_or_else(|| {
                let words = match run.state {
                    JobState::Starting | JobState::Working => "The agent is working on it.",
                    JobState::Finished if answer.is_none() && run.session.is_some() => {
                        "Reading the report…"
                    }
                    JobState::Finished => "No report available.",
                    JobState::Failed => "The run failed.",
                    JobState::Interrupted => "The run was interrupted.",
                    JobState::Skipped => "The run was skipped.",
                };
                words.into()
            }),
        };
        let finished = run.state == JobState::Finished;
        Run {
            key: run.id.to_string(),
            state: run_state(run.state),
            scheduled: report.follow_ups.then_some(!manual),
            when: stamp(run.at, &report.timezone),
            summary,
            task: report.run_tasks.get(&run.id).copied(),
            follow_up: report.follow_ups && finished,
            session: run.session.is_some(),
        }
    }

    /// Whether this computer or a paired one runs the schedule.
    pub(crate) fn runs_on(&self, plan: &Plan, device: &TaskDevice) -> bool {
        match (&plan.key, device) {
            (PlanKey::Here(_), device) => self.is_at(None, device),
            (PlanKey::Paired { pairing, .. }, device) => self.is_at(Some(pairing), device),
            (PlanKey::Checks { pairing, .. }, TaskDevice::Shared(device)) => pairing == device,
            (PlanKey::Checks { .. }, TaskDevice::Local) => false,
        }
    }

    /// Whether a pairing, or none for this computer, belongs to the device.
    pub(super) fn is_at(&self, pairing: Option<&str>, device: &TaskDevice) -> bool {
        match device {
            TaskDevice::Local => pairing.is_none(),
            TaskDevice::Shared(device) => {
                pairing.and_then(|pairing| self.group.device_of(pairing)) == Some(device)
            }
        }
    }

    /// Changes one schedule. The words say why it could not. A change of this
    /// computer can still be on its way then, and [`Self::take_made`] and
    /// [`Self::take_removed`] say what became of it.
    pub(crate) fn change(
        &mut self,
        client: &mut Client,
        key: &PlanKey,
        change: Change,
    ) -> Result<(), String> {
        match key {
            PlanKey::Here(id) => self.change_here(client, *id, change),
            PlanKey::Paired { pairing, id } => match change {
                Change::Edit(words) => {
                    let found = self.resolve(client, &words, "", Some(key))?;
                    self.group.save(pairing, *id, &found)
                }
                Change::FollowUp(_) => Err(GONE.into()),
                change => self.group.act(pairing, *id, &change),
            },
            PlanKey::Checks { .. } => Err(GONE.into()),
        }
    }

    fn change_here(&mut self, client: &mut Client, id: u64, change: Change) -> Result<(), String> {
        if let Change::FollowUp(run) = change {
            let run = run.parse().map_err(|_| GONE)?;
            let tasks = self.cache.tasks.entry(run);
            tasks.or_insert_with(|| Errand::start(client, Action::AddRunTask { run }));
            self.runs_answered(client);
            return Ok(());
        }
        if let Change::Edit(words) = change {
            let key = PlanKey::Here(id);
            let found = self.resolve(client, &words, "", Some(&key))?;
            let to = (Asker::Edit, words);
            return self.save_here(client, &found, Some(id), TaskAccount::Work, to);
        }
        let report = self.report.as_ref().ok_or(READING)?;
        let job = report.jobs.iter().find(|job| job.id == id).ok_or(GONE)?;
        let version = job.version;
        if self.rests(&Target::Here(id)) {
            return Err(WAIT.into());
        }
        match change {
            Change::Pause | Change::Resume => {
                let enabled = change == Change::Resume;
                let action = Action::SetScheduleEnabled {
                    id,
                    version,
                    enabled,
                };
                self.try_send(client, |panel, client| panel.send(client, action))
            }
            Change::Run => {
                let action = Action::RunScheduledJob { id, version };
                self.try_send(client, |panel, client| panel.send(client, action))
            }
            Change::Remove => {
                let action = removal::end(report, job).ok_or(FAILED)?;
                // An agent that stays connected keeps what it found.
                let forgets = report.follow_ups && !matches!(action, Action::EndChecks { .. });
                self.try_send(client, |panel, client| {
                    panel.send_removal(client, id, action, forgets);
                })
            }
            Change::Edit(_) | Change::FollowUp(_) => Ok(()),
        }
    }

    /// Schedules what a sentence asks for. [`Self::take_made`] says what
    /// became of it. Someone can ask before the list is there. Then the
    /// request goes out as soon as it is, so nobody has to ask twice.
    pub(crate) fn schedule(&mut self, client: &mut Client, wish: Wish) {
        if self.wish.is_some() || self.rests(&Target::New) {
            self.tell(wish.asker, wish.words, Err(WAIT.into()));
            return;
        }
        self.wish = Some(wish);
        if self.report.is_none() {
            self.unread = None;
            self.refreshed = None;
        }
        self.grant(client);
    }

    /// Sends what someone asked for before the list was there.
    pub(super) fn grant(&mut self, client: &mut Client) {
        if self.report.is_none() && self.unread.is_none() {
            return;
        }
        let Some(wish) = self.wish.take() else {
            return;
        };
        if let Err(problem) = self.create(client, &wish) {
            self.tell(wish.asker, wish.words, Err(problem));
        }
    }

    /// The computer that a new task with these words would run on.
    pub(crate) fn destination(
        &self,
        client: &Client,
        words: &str,
        account: TaskAccount,
    ) -> Option<String> {
        let known: Vec<_> = self
            .computers(client, account)
            .ok()?
            .into_iter()
            .map(|(computer, _)| computer)
            .collect();
        let at = rules::destination(words, &known, Some(THIS))?;
        Some(known[at].name.clone())
    }

    fn create(&mut self, client: &mut Client, wish: &Wish) -> Result<(), String> {
        if let (None, Some(problem)) = (&self.report, &self.unread) {
            return Err(problem.clone());
        }
        let (words, account) = (&wish.words, wish.account);
        let computers = self.computers(client, account)?;
        let chosen = wish.on.as_ref().and_then(|on| {
            let mut pairings = computers.iter().map(|(_, pairing)| pairing.as_deref());
            pairings.position(|pairing| self.is_at(pairing, on))
        });
        let found = self.resolve_for(client, words, &wish.details, None, chosen, account)?;
        let to = (wish.asker, words.clone());
        match computers.into_iter().nth(found.computer) {
            Some((_, None)) => self.save_here(client, &found, None, account, to),
            Some((_, Some(pairing))) => {
                self.group.create(&pairing, &found, account)?;
                self.tell(to.0, to.1, Ok(None));
                Ok(())
            }
            None => Err(GONE.into()),
        }
    }

    /// This computer and the paired ones, each with its pairing.
    fn computers(
        &self,
        client: &Client,
        account: TaskAccount,
    ) -> Result<Vec<(Computer, Option<String>)>, String> {
        let report = self.report.as_ref().ok_or(READING)?;
        let jobs = report.jobs.iter();
        let paired = client.supports_paired_schedules();
        let hosts = if paired {
            self.group.hosts()
        } else {
            Default::default()
        };
        // A server is the preferred computer. Without one it is this one.
        let server = hosts.iter().position(|host| host.server);
        let this = Computer {
            name: self.computer_name(),
            this: true,
            preferred: server.is_none(),
            now: rules::now_in(&report.timezone),
            zone: report.timezone.clone(),
            folder: self.cache.folder.clone(),
            closed: self.unread.as_ref().map(|_| UNREAD.into()),
            agent: self.cache.agent(account).is_none().then(|| NO_AGENT.into()),
            schedules: jobs.filter(|job| job.schedule.meeting.is_none()).count(),
        };
        let mut all = vec![(this, None)];
        if paired {
            all.extend(hosts.into_iter().enumerate().map(|(at, host)| {
                let mut computer = rules::paired_computer(
                    host.name,
                    host.setup,
                    host.offline,
                    host.schedules,
                    account,
                );
                computer.preferred = server == Some(at);
                (computer, Some(host.pairing.to_owned()))
            }));
        }
        Ok(all)
    }

    fn resolve(
        &self,
        client: &Client,
        words: &str,
        details: &str,
        editing: Option<&PlanKey>,
    ) -> Result<Resolved, String> {
        self.resolve_for(client, words, details, editing, None, TaskAccount::Work)
    }

    /// `preferred` takes the request when the words name no computer.
    fn resolve_for(
        &self,
        client: &Client,
        words: &str,
        details: &str,
        editing: Option<&PlanKey>,
        preferred: Option<usize>,
        account: TaskAccount,
    ) -> Result<Resolved, String> {
        let computers: Vec<Computer> = self
            .computers(client, account)?
            .into_iter()
            .map(|(computer, _)| computer)
            .collect();
        let plans = self.plans();
        let editing = match editing {
            Some(key) => Some(plans.iter().find(|plan| plan.key == *key).ok_or(GONE)?),
            None => None,
        };
        let request = Request {
            words,
            details,
            editing,
            preferred,
        };
        rules::resolve(request, &computers, &plans)
    }

    /// Saves on this computer. `id` names the schedule that changes. The
    /// answer goes to the one who asked, with the words.
    fn save_here(
        &mut self,
        client: &mut Client,
        found: &Resolved,
        id: Option<u64>,
        account: TaskAccount,
        (asker, words): (Asker, String),
    ) -> Result<(), String> {
        if found.repeat == Repeat::Weekly && !client.supports_weekly_schedules() {
            return Err(OLD_HOST.into());
        }
        let report = self.report.as_ref().ok_or(READING)?;
        let old = match id {
            Some(id) => {
                let job = report.jobs.iter().find(|job| job.id == id);
                Some(job.ok_or(GONE)?)
            }
            None => None,
        };
        let schedule = Schedule {
            title: found.title.clone(),
            instructions: found.instructions.clone(),
            profile: match old {
                Some(job) => job.schedule.profile.clone(),
                None => self.cache.agent(account).ok_or(NO_AGENT)?,
            },
            folder: old.map_or_else(
                || self.cache.folder.clone().into(),
                |job| job.schedule.folder.clone(),
            ),
            first_day: found.day.clone(),
            time: found.at.clone(),
            timezone: report.timezone.clone(),
            repeat: found.repeat,
            service: None,
            meeting: None,
        };
        let action = Action::SaveScheduledJob {
            id,
            version: old.map(|job| job.version),
            schedule,
        };
        let target = id.map_or(Target::New, Target::Here);
        if self.rests(&target) {
            return Err(WAIT.into());
        }
        let (ends, says) = (Ends::Words(asker, words), "Saving the schedule…");
        self.start_course(client, target, ends, says, |host| host.call(action));
        Ok(())
    }

    /// Fetches what a paired computer keeps of a schedule, before someone
    /// edits it.
    pub(crate) fn prepare(&mut self, key: &PlanKey) {
        if let PlanKey::Paired { pairing, id } = key {
            self.group.inspect(pairing, *id);
        }
    }
}

/// The runs of one schedule, the newest first.
fn runs_of<'a>(
    report: &'a ScheduledJobs,
    job: u64,
    latest: Option<&'a JobRun>,
) -> impl Iterator<Item = &'a JobRun> {
    let history = report.history.get(&job);
    latest
        .into_iter()
        .chain(history.into_iter().flat_map(|runs| runs.iter().rev()))
}

/// `older` has the runs once someone looks further back, and whether more of
/// them are on their way.
fn plan_paired(
    shown: &paired::Shown<'_>,
    current: bool,
    draft: Option<&Create>,
    older: Option<(&Older, bool)>,
) -> Plan {
    let entry = &shown.entry;
    let offline = format!("{} is offline. Missed runs are skipped.", entry.name);
    let access = (!current).then_some(offline);
    let Some(details) = &entry.job.details else {
        return Plan {
            access,
            ..named(entry)
        };
    };
    let (runs, more, reading) = match older {
        Some((older, reading)) => (&older.runs, older.more(details), reading),
        None => (&details.history, details.earlier, false),
    };
    let id = details.target.id;
    let day =
        |at: i64| local_stamp(at, &details.timezone).map(|time| time.date_naive().to_string());
    Plan {
        key: PlanKey::Paired {
            pairing: entry.device.to_owned(),
            id,
        },
        title: entry.job.title.clone(),
        computer: entry.name.to_owned(),
        server: entry.server,
        // A paired computer does not say which of its agents has it.
        account: String::new(),
        tool: String::new(),
        folder: String::new(),
        instructions: draft.map(|draft| draft.instructions.clone()),
        cadence: rules::cadence(details.repeat),
        at: details.time.clone(),
        zone: details.timezone.clone(),
        next: entry.job.next.filter(|_| !entry.recent).and_then(day),
        active: entry.job.enabled,
        access,
        blocked: None,
        editable: entry.managed() && current && !entry.recent,
        runnable: shown.can.run == Some(true),
        runs: runs
            .iter()
            .map(|run| Run {
                key: format!("at {}", run.at),
                state: run_state(run.state),
                scheduled: None,
                when: stamp(run.at, &details.timezone),
                summary: details.summary(run, entry.name),
                task: None,
                follow_up: false,
                session: false,
            })
            .collect(),
        // Only a computer in reach can send more.
        earlier: current && more,
        reading,
        checks: None,
    }
}

fn run_state(state: JobState) -> RunState {
    match state {
        JobState::Starting => RunState::Starting,
        JobState::Working => RunState::Working,
        JobState::Finished => RunState::Ready,
        JobState::Failed => RunState::Failed,
        JobState::Interrupted => RunState::Interrupted,
        JobState::Skipped => RunState::Skipped,
    }
}

/// The day and the time of a run in the zone of its computer.
fn stamp(at: i64, zone: &str) -> String {
    local_stamp(at, zone).map_or_else(
        || "Date unavailable".into(),
        |time| time.format("%Y-%m-%d %H:%M").to_string(),
    )
}

/// The start of a report, ending at a word.
fn shortened(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(REPORT) {
        Some((end, _)) => {
            let cut = &text[..end];
            let cut = cut
                .rsplit_once(char::is_whitespace)
                .map_or(cut, |(kept, _)| kept);
            format!("{cut}…")
        }
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests;

impl JobPanel {
    /// The session of a run of this computer, to open it.
    pub(crate) fn run_session(&self, key: &PlanKey, run: &str) -> Option<report::RunSession> {
        let PlanKey::Here(job) = key else {
            return None;
        };
        let report = self.report.as_ref()?;
        let latest = report.jobs.iter().find(|row| row.id == *job);
        let latest = latest.and_then(|row| row.latest.as_ref());
        let (runs, _) = self.page_of(report, *job, latest);
        let found = runs.into_iter().find(|row| row.id.to_string() == run)?;
        found
            .session
            .map(|session| report::RunSession { job: *job, session })
    }
}
