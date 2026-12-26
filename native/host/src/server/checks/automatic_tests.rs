//! One request works through the to-dos on a real terminal, writer lock,
//! transcript, usage scan, saved queue and project. No provider is contacted.
use super::{
    automatic, delivery,
    tests::{allowance, due, event, finish_delivery, rescan, rollout, wait},
    workers::Choice,
    *,
};
use crate::{local, workspace::Workspace};
use serde_json::json;
use std::{env, fs, process::Command};
use togle_session::{
    AgentProfile, Provider, Session,
    checks::{Automatic, Worker},
    geni_manage::{Command as Keep, PAUSED, READ_ONLY, WorkerAccess},
};

const CHILD: &str = "TOGLE_TEST_WORK_CHILD";

fn agents(of: &[(&str, Provider)]) -> Roster {
    let choice = |(name, provider): &(&str, Provider)| Choice {
        worker: Worker {
            key: (*name).to_owned(),
            name: (*name).to_owned(),
            remaining: Some(60),
            automatic: true,
        },
        profile: AgentProfile {
            id: (*name).to_owned(),
            name: (*name).to_owned(),
            provider: *provider,
        },
        program: PathBuf::new(),
        busy: false,
        service_busy: false,
        can_refresh: false,
    };
    Roster {
        choices: of.iter().map(choice).collect(),
        reading: false,
    }
}

#[test]
fn a_request_takes_one_account_and_an_open_task_keeps_its_own() {
    let task = |id, account| Task {
        id,
        version: 1,
        title: format!("Check the form {id}"),
        notes: String::new(),
        done: false,
        updated_at: None,
        sessions: Vec::new(),
        links_version: None,
        account,
    };
    let tasks = [task(1, TaskAccount::Personal), task(2, TaskAccount::Work)];
    let taken = |only, account| {
        let wanted = automatic::Wanted { only, account };
        let (items, _) = automatic::chosen(&tasks, wanted).ok()?;
        Some(items.iter().map(|item| item.task).collect::<Vec<_>>())
    };
    assert_eq!(taken(None, TaskAccount::Work), Some(vec![2]));
    assert_eq!(taken(None, TaskAccount::Personal), Some(vec![1]));
    assert_eq!(taken(Some(1), TaskAccount::Work), Some(vec![1]));
}

#[test]
fn a_task_goes_to_an_agent_of_its_own_account() {
    let picked = |of: &[(&str, Provider)], account| {
        automatic::choose(agents(of), account, false, 20)
            .map(|choice| choice.worker.name)
            .map_err(|error| error.to_string())
    };
    let both = [("Personal", Provider::Codex), ("Work", Provider::Codex)];
    assert_eq!(picked(&both, TaskAccount::Work), Ok("Work".into()));
    assert_eq!(picked(&both, TaskAccount::Personal), Ok("Personal".into()));
    // The account's name counts before the tool, and a plain name serves both.
    let mixed = [("Default", Provider::Codex), ("Work", Provider::Claude)];
    assert_eq!(picked(&mixed, TaskAccount::Work), Ok("Work".into()));
    assert_eq!(picked(&mixed, TaskAccount::Personal), Ok("Default".into()));
    let private = [("Personal", Provider::Codex)];
    assert_eq!(
        picked(&private, TaskAccount::Work),
        Err(automatic::NO_AGENT.into())
    );
}

#[test]
fn one_request_works_through_the_to_dos() -> Result<()> {
    if let Some(directory) = env::var_os(CHILD) {
        let root = PathBuf::from(directory);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        ensure!(
            root.join("isolated-test").is_file() && !root.join("geni-connection.json").exists()
        );
        return exercise(&root);
    }
    if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        eprintln!("Set TOGLE_GHOSTTY_VT to run the automatic task rehearsal");
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir(&root)?;
    fs::write(root.join("isolated-test"), b"")?;
    let exe = crate::cli::scripted::terminal_agent(dir.path())?;
    let child = Command::new(env::current_exe()?)
        .args([
            "--exact",
            "server::checks::automatic_tests::one_request_works_through_the_to_dos",
            "--nocapture",
        ])
        .env(CHILD, &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CODEX", &exe)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .status()?;
    ensure!(
        child.success() && root.join("completed").exists(),
        "The automatic task rehearsal failed"
    );
    Ok(())
}

struct Rig {
    host: Host,
    home: PathBuf,
    folder: PathBuf,
    context: String,
    /// The writer of the next agent that starts.
    next: u8,
    agents: Vec<Session>,
}

impl Rig {
    fn task(&mut self, title: &str) -> Result<Task> {
        self.host
            .workspace
            .save_task(None, None, title.into(), String::new(), false)
    }

    fn ask(&mut self, command: CheckCommand) -> Result<CheckView> {
        rescan(&mut self.host, &self.folder)?;
        let folder = Some(self.folder.clone());
        self.host.task_checks(&self.context, folder, None, command)
    }

    fn progress(&mut self) -> Result<Option<Automatic>> {
        let folder = Some(self.folder.clone());
        let view = self
            .host
            .task_checks(&self.context, folder, None, CheckCommand::Progress)?;
        assert!(view.items.is_empty() && view.workers.is_empty());
        Ok(view.automatic)
    }

    fn writer(&mut self) -> Result<String> {
        self.next += 1;
        let id = format!("12345678-1234-4000-8000-0000000001{:02}", self.next);
        fs::write(self.home.join("fixture-writer"), &id)?;
        Ok(id)
    }

    /// Delivers the task that just started and returns its transcript.
    fn delivered(&mut self, id: &str, task: &Task) -> Result<PathBuf> {
        let log = rollout(&self.home, id, &self.folder)?;
        let session = finish_delivery(&mut self.host, &self.home, task)?;
        self.agents.push(session);
        Ok(log)
    }

    /// The agent reads the request, answers and ends its turn.
    fn reply(&mut self, log: &Path, task: &Task) -> Result<()> {
        let session = self.agents.last().context("No agent")?.id;
        let words = format!("Nora · on your behalf\n{}", task.title);
        event(log, json!({"type":"user_message","message":words}))?;
        event(log, json!({"type":"agent_message","message":"Done"}))?;
        event(log, json!({"type":"task_complete"}))?;
        allowance(log, 25)?;
        let host = &self.host;
        wait(
            || {
                let chat = host.cli[&session].chat();
                chat.ready && chat.messages.len() == 2
            },
            "the reply",
        )
    }

    fn unassigned(&self, task: &Task) -> bool {
        let tasks = self.host.workspace.tasks();
        tasks
            .iter()
            .any(|row| row.id == task.id && row.sessions.is_empty())
    }

    /// Runs the host until the request has nothing left to start.
    fn over(&mut self) -> Result<Automatic> {
        let mut last = None;
        for _ in 0..450 {
            self.host.tick_checks();
            last = self.progress()?;
            if last.as_ref().is_some_and(|run| !run.more) {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let run = last.context("No request")?;
        ensure!(!run.more, "The request still waits: {run:?}");
        Ok(run)
    }

    /// Asks for the work and returns the transcript of its first task.
    fn work(&mut self, first: &Task) -> Result<PathBuf> {
        let id = self.writer()?;
        self.ask(CheckCommand::Work { task: None })?;
        self.delivered(&id, first)
    }

    /// Gives the host time in which it must start nothing.
    fn settle(&mut self) {
        for _ in 0..30 {
            self.host.tick_checks();
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn starting(&mut self) -> Result<()> {
        let host = &mut self.host;
        wait(
            || {
                host.tick_checks();
                host.checks.pending.is_some()
            },
            "the next task",
        )
    }
}

/// The next task of a request starts only while what the request relied on
/// still holds. `waiting` is open and has no agent yet.
fn rechecks(rig: &mut Rig, log: &Path, waiting: Task, profile: &str) -> Result<()> {
    allowance(log, 25)?;

    // A live meeting starts before the reply.
    let kettle = rig.task("Review the kettle")?;
    let log = rig.work(&waiting)?;
    rig.host.checks.meeting = true;
    rig.reply(&log, &waiting)?;
    assert_eq!(rig.over()?.error.as_deref(), Some(automatic::MEETING));
    assert!(rig.unassigned(&kettle));
    let early = rig.ask(CheckCommand::Work { task: None });
    assert_eq!(early.unwrap_err().to_string(), automatic::MEETING);
    rig.host.checks.meeting = false;
    rig.settle();
    assert!(rig.unassigned(&kettle), "The person asks again");

    // Agents may only read now, or Geni is paused: neither a new request nor
    // the next task of this one starts an agent.
    let iron = rig.task("Review the iron")?;
    let log = rig.work(&kettle)?;
    let access = |access| Keep::Workers { access };
    rig.host.control.run(access(WorkerAccess::ReadOnly), 1)?;
    rig.reply(&log, &kettle)?;
    assert_eq!(rig.over()?.error.as_deref(), Some(READ_ONLY));
    assert!(rig.unassigned(&iron));
    let early = rig.ask(CheckCommand::Work { task: None });
    assert_eq!(early.unwrap_err().to_string(), READ_ONLY);
    rig.host.control.run(access(WorkerAccess::AskFirst), 1)?;
    rig.host.control.run(Keep::Pause { paused: true }, 1)?;
    let early = rig.ask(CheckCommand::Work { task: None });
    assert_eq!(early.unwrap_err().to_string(), PAUSED);
    rig.host.control.run(Keep::Pause { paused: false }, 1)?;
    rig.settle();
    assert!(rig.unassigned(&iron), "The person asks again");

    // The queue's proof of the phone's access is no longer the current one.
    // Access that goes off and on gets a new proof, as the test of the grant
    // shows.
    let lamp = rig.task("Review the lamp")?;
    let log = rig.work(&iron)?;
    let mut store = rig.host.geni.check_store()?;
    let queue = store.plan.queue.as_mut().context("No queue")?;
    queue.phone = Some(Phone {
        device: "phone".into(),
        grant: "before".into(),
    });
    store.save("Test phone request", false)?;
    rig.reply(&log, &iron)?;
    assert_eq!(rig.over()?.error.as_deref(), Some(automatic::MOVED));
    assert!(rig.unassigned(&lamp));
    assert!(rig.host.geni.check_store()?.plan.queue.is_none());

    // Geni moves to another account before the reply.
    let heater = rig.task("Review the heater")?;
    let log = rig.work(&lamp)?;
    let other = local::save(Provider::Codex, None, "Other test")?;
    let home = local::home(Provider::Codex, &other.id)?;
    fs::write(home.join("auth.json"), b"{}")?;
    rig.host.geni.use_profile(other.id)?;
    rig.reply(&log, &lamp)?;
    rig.settle();
    assert!(rig.unassigned(&heater));
    // Back on the first account, the old request does not go on either.
    let back = rig.host.geni.use_profile(profile.to_owned())?;
    rig.context = back.context.context("Missing test account")?;
    due(&mut rig.host)?;
    assert!(rig.unassigned(&heater));
    let plan = rig.host.geni.check_store()?.plan;
    assert!(plan.queue.is_none());
    assert_eq!(plan.note, delivery::CHANGED);
    Ok(())
}

fn exercise(root: &Path) -> Result<()> {
    let host = Host::new(Workspace::open(root)?, root.to_owned())?;
    let profile = local::save(Provider::Codex, None, "Queue test")?;
    let home = local::home(Provider::Codex, &profile.id)?;
    let folder = root.join("Project");
    fs::create_dir(&folder)?;
    let folder = folder.canonicalize()?;
    fs::write(home.join("auth.json"), b"{}")?;
    let context = host
        .geni
        .use_profile(profile.id.clone())?
        .context
        .context("Missing test account")?;
    let saved = host.geni.connection()?.assistant.context("No assistant")?;
    host.geni.rename_assistant(
        &context,
        togle_session::assistant::Rename {
            at: saved.at,
            name: "Nora".into(),
        },
        false,
    )?;
    let budget = rollout(&home, "12345678-1234-4000-8000-000000000000", &folder)?;
    allowance(&budget, 25)?;
    let mut rig = Rig {
        host,
        home,
        folder,
        context,
        next: 0,
        agents: Vec::new(),
    };

    // Nothing to do, and a task that is not there.
    let none = rig.ask(CheckCommand::Work { task: None });
    assert_eq!(
        none.unwrap_err().to_string(),
        automatic::none(TaskAccount::Work)
    );
    let not = rig.ask(CheckCommand::Work { task: Some(999) });
    assert_eq!(not.unwrap_err().to_string(), automatic::NOT_THIS);

    // To-do checks are off, and stay off when the request is over.
    let at = rig.ask(CheckCommand::Open)?.at;
    rig.ask(CheckCommand::Save {
        at,
        frequency: Frequency::Off,
        batch: None,
    })?;

    let first = rig.task("Review the desktop")?;
    let own = rig.host.workspace.save_task_for(
        None,
        None,
        "Plan the weekend trip".into(),
        String::new(),
        false,
        Some(TaskAccount::Personal),
    )?;
    let second = rig.task("Review the phone")?;
    let id = rig.writer()?;
    let view = rig.ask(CheckCommand::Work { task: None })?;
    assert!(view.starting);
    let run = view.automatic.context("No request")?;
    assert_eq!((run.last, run.started, run.extra), (first.id, 1, 0));
    assert!(run.more && !run.stopped && run.error.is_none());
    let log = rig.delivered(&id, &first)?;
    // A task that arrives later is not part of the request.
    let later = rig.task("Review the server")?;
    // The same request again starts nothing.
    let again = rig.ask(CheckCommand::Work { task: None })?;
    assert_eq!(again.automatic.context("No request")?.request, run.request);
    assert!(rig.unassigned(&second));
    for _ in 0..3 {
        rig.host.tick_checks();
    }
    assert!(rig.unassigned(&second), "Nothing starts without the reply");

    let id = rig.writer()?;
    rig.reply(&log, &first)?;
    rig.starting()?;
    let log = rig.delivered(&id, &second)?;
    let done = rig.over()?;
    assert_eq!((done.last, done.started), (second.id, 2));
    assert!(done.error.is_none() && !done.stopped);
    rig.reply(&log, &second)?;
    // A reply that arrives again starts nothing.
    event(&log, json!({"type":"task_complete"}))?;
    rig.settle();
    assert!(rig.unassigned(&later));
    assert_eq!(rig.host.geni.check_store()?.plan.frequency, Frequency::Off);

    // The request for work left the reminder alone. Its own request takes only it.
    assert!(rig.unassigned(&own));
    let id = rig.writer()?;
    let view = rig.ask(CheckCommand::WorkPersonal)?;
    let private = view.automatic.context("No request")?;
    assert_eq!(
        (private.last, private.started, private.more),
        (own.id, 1, false)
    );
    assert_ne!(private.request, run.request);
    let log = rig.delivered(&id, &own)?;
    rig.reply(&log, &own)?;
    assert!(rig.unassigned(&later));
    let gone = rig.ask(CheckCommand::WorkPersonal);
    assert_eq!(
        gone.unwrap_err().to_string(),
        automatic::none(TaskAccount::Personal)
    );

    // Only the chosen task.
    let other = rig.task("Review the tablet")?;
    let id = rig.writer()?;
    let view = rig.ask(CheckCommand::Work {
        task: Some(later.id),
    })?;
    let one = view.automatic.context("No request")?;
    assert_eq!((one.last, one.more), (later.id, false));
    assert_ne!(one.request, run.request);
    let log = rig.delivered(&id, &later)?;
    rig.reply(&log, &later)?;
    assert!(rig.unassigned(&other));

    // Stop. Another request's id does nothing.
    let next = rig.task("Review the watch")?;
    let id = rig.writer()?;
    let view = rig.ask(CheckCommand::Work { task: None })?;
    let run = view.automatic.context("No request")?;
    let log = rig.delivered(&id, &other)?;
    rig.ask(CheckCommand::StopWork {
        request: "someone-else".into(),
    })?;
    assert!(rig.progress()?.context("No request")?.more);
    let view = rig.ask(CheckCommand::StopWork {
        request: run.request,
    })?;
    let stopped = view.automatic.context("No request")?;
    assert!(stopped.stopped && !stopped.more);
    assert!(view.queued.is_empty());
    rig.reply(&log, &other)?;
    rig.settle();
    assert!(
        rig.unassigned(&next),
        "The running task stays, the next one waits"
    );

    // A task that changed stops the request before it starts.
    let held = rig.task("Review the fridge")?;
    let id = rig.writer()?;
    rig.ask(CheckCommand::Work { task: None })?;
    let log = rig.delivered(&id, &next)?;
    rig.host.workspace.save_task(
        Some(held.id),
        Some(held.version),
        "Review the freezer".into(),
        String::new(),
        false,
    )?;
    rig.reply(&log, &next)?;
    let ended = rig.over()?;
    assert_eq!(
        ended.error.as_deref(),
        Some(togle_session::checks::TASK_CHANGED)
    );
    assert!(rig.unassigned(&held));

    // A plan below the reserve starts nothing more.
    let last = rig.task("Review the oven")?;
    let id = rig.writer()?;
    rig.ask(CheckCommand::Work { task: None })?;
    let tasks = rig.host.workspace.tasks();
    let first_of = tasks.iter().find(|task| task.id == held.id).context("")?;
    let log = rig.delivered(&id, first_of)?;
    let session = rig.agents.last().context("No agent")?.id;
    let words = format!("Nora · on your behalf\n{}", first_of.title);
    event(&log, json!({"type":"user_message","message":words}))?;
    event(&log, json!({"type":"agent_message","message":"Done"}))?;
    allowance(&log, 95)?;
    event(&log, json!({"type":"task_complete"}))?;
    rescan(&mut rig.host, &rig.folder)?;
    let host = &rig.host;
    wait(|| host.cli[&session].chat().ready, "the reply")?;
    let ended = rig.over()?;
    assert!(
        ended
            .error
            .as_deref()
            .is_some_and(|why| why.contains("reserve")),
        "{ended:?}"
    );
    assert!(rig.unassigned(&last));
    let low = rig.ask(CheckCommand::Work { task: None });
    assert!(low.unwrap_err().to_string().contains("20% reserve"));

    // The saved reserve counts for requests and for scheduled work, which
    // starts only with an agent that may start by itself.
    let by_itself = |rig: &mut Rig| -> Result<bool> {
        rescan(&mut rig.host, &rig.folder)?;
        let roster = rig.host.check_workers(&rig.folder, None)?;
        Ok(roster.choices.iter().any(|row| row.worker.automatic))
    };
    allowance(&log, 75)?;
    assert!(by_itself(&mut rig)?);
    let percent = 30;
    rig.host.control.run(Keep::Reserve { percent }, 1)?;
    assert!(!by_itself(&mut rig)?);
    let kept = rig.ask(CheckCommand::Work { task: None });
    assert_eq!(
        kept.unwrap_err().to_string(),
        "Wait for an allowance above the 30% reserve."
    );
    assert!(rig.unassigned(&last));

    rechecks(&mut rig, &log, last, &profile.id)?;

    let agents: Vec<_> = rig.agents.iter().map(|session| session.id).collect();
    for session in agents {
        rig.host.stop_terminal(session)?;
    }
    fs::write(root.join("completed"), b"")?;
    Ok(())
}
