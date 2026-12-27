//! Two agents in real terminals, with their accounts and records in a made-up
//! home. The program is a pretended one, and no provider is contacted.
#[cfg(feature = "reach-setup")]
pub(in crate::server) mod devices;

use super::*;
use crate::{local, workspace::Workspace};
use chrono::{DateTime, Utc};
use serde_json::json;
use std::{
    env, fs, io::Write, path::PathBuf, process::Command as Program, thread, time::SystemTime,
};
use togle_session::{
    Action, Provider,
    geni_manage::{Command as Manage, WorkerAccess},
    plans::Plans as Known,
};

const FIRST: &str = "12345678-1234-4000-8000-000000000011";
const SECOND: &str = "12345678-1234-4000-8000-000000000012";
const THIRD: &str = "12345678-1234-4000-8000-000000000013";

fn worker(provider: Provider, profile: &str, instruction: &str) -> Worker {
    Worker {
        provider,
        profile: profile.into(),
        instruction: instruction.into(),
    }
}

pub(super) fn kept(id: &str) -> Kept {
    let step = |worker| Step {
        worker,
        account: Some("Work".into()),
        task: None,
        session: None,
        report: None,
    };
    Kept {
        plan: Plan {
            id: id.into(),
            title: "Fix the checkout form".into(),
            folder: "/work/storefront".into(),
            project: "storefront".into(),
            implement: step(worker(Provider::Claude, "work", "Prepare a change.")),
            review: step(worker(Provider::Codex, "work", "Review the change.")),
            phase: Phase::Implement,
            paused: false,
            held: None,
            started: 100,
            changed: 100,
        },
        finished: false,
        opens: None,
        by: None,
    }
}

fn chat(value: serde_json::Value) -> Chat {
    let mut chat = json!({"messages": [], "ready": true, "working": false,
        "disconnected": false, "pending": [], "draft": {"text": "", "version": 1}, "queued": []});
    let given = value.as_object().unwrap().clone();
    chat.as_object_mut().unwrap().extend(given);
    serde_json::from_value(chat).unwrap()
}

#[test]
fn only_an_answer_ends_a_step() {
    let idle = || chat(json!({}));
    let waits =
        || chat(json!({"queued": [{"id": 1, "text": "Prepare a change.", "state": "queued"}]}));
    let stuck = || {
        chat(json!({"notice": "Open Terminal to finish setup.",
            "queued": [{"id": 1, "text": "Prepare a change.", "state": "queued"}]}))
    };
    let answered = || {
        chat(json!({"messages": [
            {"id": "1", "user": true, "text": "Prepare a change."},
            {"id": "2", "user": false, "text": "The form checks\n each field."},
        ]}))
    };
    let asked = || chat(json!({"messages": [{"id": "1", "user": true, "text": "Go on."}]}));
    // Words that stay here are not the words of the step.
    let kept_back = |why: &str| {
        let mut chat = answered();
        let row = json!({"id": 1, "text": "Read the report", "state": "queued", why: true});
        chat.queued = serde_json::from_value(json!([row])).unwrap();
        chat
    };
    let held = |held| Seen::Held(held);
    assert_eq!(seen(AgentStatus::Working, idle), Seen::Works);
    assert_eq!(seen(AgentStatus::Waiting, answered), held(Held::Waits));
    assert_eq!(seen(AgentStatus::Watching, answered), held(Held::Commands));
    assert_eq!(seen(AgentStatus::Failed, answered), held(Held::Failed));
    assert_eq!(seen(AgentStatus::Stopped, answered), held(Held::Ended));
    // The words of the step still wait while the agent starts.
    assert_eq!(seen(AgentStatus::Idle, waits), Seen::Works);
    assert_eq!(seen(AgentStatus::Ready, waits), Seen::Works);
    assert_eq!(seen(AgentStatus::Idle, stuck), held(Held::Waits));
    assert_eq!(seen(AgentStatus::Idle, answered), Seen::Rests);
    assert_eq!(seen(AgentStatus::Ready, asked), Seen::Done(None));
    assert_eq!(
        seen(AgentStatus::Ready, answered),
        Seen::Done(Some("The form checks each field.".into()))
    );
    for why in ["withheld", "apart"] {
        assert_eq!(seen(AgentStatus::Idle, || kept_back(why)), Seen::Rests);
        assert_eq!(
            seen(AgentStatus::Ready, || kept_back(why)),
            Seen::Done(Some("The form checks each field.".into())),
            "{why}"
        );
    }
}

#[test]
fn an_answer_is_kept_short_and_without_passwords() {
    let said = |text: &str| {
        last_words(&chat(
            json!({"messages": [{"id": "1", "user": false, "text": text}]}),
        ))
    };
    let long = said(&"word ".repeat(400)).unwrap();
    assert!(long.chars().count() <= REPORT + 1 && long.ends_with("word…"));
    assert_eq!(said(" \n"), None);
    let private = said("Use password=example-only to sign in.").unwrap();
    assert!(!private.contains("example-only"));
}

#[test]
fn a_plan_waits_for_the_agent_and_for_the_person() {
    let done = || Seen::Done(Some("Prepared.".into()));
    let mut plan = kept("first-plan");
    let next = |plan: &mut Kept, seen, lasts| go_on(plan, seen, lasts, false);
    assert_eq!(next(&mut plan, Seen::Works, Duration::ZERO), Next::Stay);
    // A question holds the plan until the agent works again.
    let asks = Seen::Held(Held::Waits);
    assert_eq!(next(&mut plan, asks, Duration::ZERO), Next::Stay);
    assert_eq!(plan.plan.held, Some(Held::Waits));
    assert_eq!(next(&mut plan, Seen::Rests, Duration::ZERO), Next::Stay);
    assert_eq!(plan.plan.held, None);
    assert_eq!(next(&mut plan, Seen::Rests, RESTED), Next::Stay);
    assert_eq!(plan.plan.held, Some(Held::Interrupted));
    // It has to look done for a while.
    assert_eq!(next(&mut plan, done(), Duration::ZERO), Next::Stay);
    assert_eq!((plan.finished, &plan.plan.held), (false, &None));
    assert_eq!(next(&mut plan, Seen::Done(None), SETTLED), Next::Stay);
    assert_eq!(next(&mut plan, done(), SETTLED), Next::HandOver);
    assert_eq!(plan.plan.implement.report.as_deref(), Some("Prepared."));

    // A pause holds the next step and keeps the answer, also when someone
    // closes the session.
    plan.plan.paused = true;
    assert_eq!(next(&mut plan, done(), SETTLED), Next::Stay);
    let ended = || Seen::Held(Held::Ended);
    assert_eq!(next(&mut plan, ended(), Duration::ZERO), Next::Stay);
    assert!(plan.finished && plan.plan.held.is_none());
    plan.plan.paused = false;
    assert_eq!(next(&mut plan, ended(), Duration::ZERO), Next::HandOver);
    // New words for the agent take its answer back.
    assert_eq!(next(&mut plan, Seen::Works, Duration::ZERO), Next::Stay);
    assert_eq!(next(&mut plan, ended(), Duration::ZERO), Next::Stay);
    assert_eq!(plan.plan.held, Some(Held::Ended));

    assert_eq!(go_on(&mut plan, done(), SETTLED, true), Next::Stay);
    assert_eq!(plan.plan.held, Some(Held::ReadOnly));
    plan.plan.phase = Phase::Review;
    assert_eq!(next(&mut plan, done(), SETTLED), Next::Show);
    plan.plan.phase = Phase::Stopped;
    assert_eq!(next(&mut plan, done(), SETTLED), Next::Stay);
}

#[test]
fn two_agents_work_on_a_goal_without_a_window() -> Result<()> {
    if let Some(directory) = env::var_os("TOGLE_TEST_PLANS_CHILD") {
        let root = PathBuf::from(directory);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        ensure!(root.join("isolated-test").is_file());
        return exercise(&root);
    }
    if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        eprintln!("Set TOGLE_GHOSTTY_VT to run the rehearsal of a plan");
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir(&root)?;
    fs::write(root.join("isolated-test"), b"")?;
    let exe = crate::cli::scripted::terminal_agent(dir.path())?;
    let child = Program::new(env::current_exe()?)
        .args([
            "--exact",
            "server::plans::tests::two_agents_work_on_a_goal_without_a_window",
            "--nocapture",
        ])
        .env("TOGLE_TEST_PLANS_CHILD", &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CODEX", &exe)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .status()?;
    ensure!(
        child.success() && root.join("completed").exists(),
        "The rehearsal of a plan failed"
    );
    Ok(())
}

/// One account, and the record of the conversation that its next agent has.
struct Account {
    home: PathBuf,
    thread: &'static str,
    record: PathBuf,
}

impl Account {
    fn new(home: &Path, thread: &'static str) -> Result<Self> {
        fs::write(home.join("fixture-writer"), thread)?;
        let today = DateTime::<Utc>::from(SystemTime::now());
        let days = home
            .join("sessions")
            .join(today.format("%Y/%m/%d").to_string());
        fs::create_dir_all(&days)?;
        let name = format!(
            "rollout-{}-{thread}.jsonl",
            today.format("%Y-%m-%dT%H-%M-%S")
        );
        Ok(Self {
            home: home.to_owned(),
            thread,
            record: days.join(name),
        })
    }

    /// The program writes the record once it runs.
    fn opens(&self, folder: &Path) -> Result<()> {
        let time = DateTime::<Utc>::from(SystemTime::now()).to_rfc3339();
        let about = json!({"type": "session_meta", "timestamp": time, "payload":
            {"timestamp": time, "id": self.thread, "source": "cli", "cwd": folder}});
        Ok(fs::write(&self.record, format!("{about}\n"))?)
    }

    fn event(&self, payload: serde_json::Value) -> Result<()> {
        let mut record = fs::OpenOptions::new().append(true).open(&self.record)?;
        let time = DateTime::<Utc>::from(SystemTime::now()).to_rfc3339();
        let row = json!({"type": "event_msg", "timestamp": time, "payload": payload});
        writeln!(record, "{row}")?;
        Ok(())
    }

    /// The lines that the agent with this process got at its prompt.
    fn got(&self, pid: u32) -> Vec<String> {
        let notes = fs::read_to_string(self.home.join(format!("fixture-{pid}.txt")));
        let notes = notes.unwrap_or_default();
        notes.lines().skip(3).map(str::to_owned).collect()
    }

    fn begins(&self, words: &str) -> Result<()> {
        self.event(json!({"type": "task_started"}))?;
        self.event(json!({"type": "user_message", "message": words}))
    }

    fn answers(&self, words: &str) -> Result<()> {
        self.event(json!({"type": "agent_message", "message": words}))?;
        self.event(json!({"type": "task_complete"}))
    }
}

struct Rehearsal {
    host: Host,
}

impl Rehearsal {
    fn tick(&mut self) {
        self.host.tick_jobs();
        self.host.tick_plans();
    }

    fn plan(&self, id: &str) -> Plan {
        self.host.plans.store.get(id).unwrap().plan.clone()
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) -> Result<()> {
        let started = Instant::now();
        while !done(self) {
            ensure!(
                started.elapsed() < Duration::from_secs(25),
                "Timed out waiting for {what}: {:?}",
                self.host.plans.store.plans().collect::<Vec<_>>()
            );
            self.tick();
            thread::sleep(Duration::from_millis(60));
        }
        Ok(())
    }

    fn ask(&mut self, command: Command) -> Result<Known> {
        self.host.plans(command)
    }

    fn pid(&self, id: &str, role: Role) -> u32 {
        let session = self.plan(id).step(role).session.unwrap();
        self.host.cli[&session].live().pid
    }

    fn task(&self, id: &str, role: Role) -> Task {
        let task = self.plan(id).step(role).task.unwrap();
        self.host.workspace.task(task).unwrap()
    }
}

fn exercise(root: &Path) -> Result<()> {
    let mut run = Rehearsal {
        host: Host::new(Workspace::open(root)?, root.to_owned())?,
    };
    let folder = root.join("Storefront");
    fs::create_dir(&folder)?;
    let [writes, reviews] = ["Writer", "Reviewer"].map(|name| {
        let profile = local::save(Provider::Codex, None, name).unwrap();
        let home = local::home(Provider::Codex, &profile.id).unwrap();
        fs::write(home.join("auth.json"), b"{}").unwrap();
        (profile.id, home)
    });
    let writer = Account::new(&writes.1, FIRST)?;
    let reviewer = Account::new(&reviews.1, SECOND)?;
    let draft = |id: &str| {
        Box::new(Draft {
            id: id.into(),
            title: "Fix the checkout form".into(),
            folder: folder.to_str().unwrap().into(),
            implement: worker(Provider::Codex, &writes.0, " Prepare a change. "),
            review: worker(Provider::Codex, &reviews.0, "Review the change."),
        })
    };

    // Nothing starts from a plan that is not complete.
    let mut same = draft("0000same0000");
    same.review = same.implement.clone();
    assert!(run.ask(Command::Start { plan: same }).is_err());
    let mut gone = draft("0000gone0000");
    gone.review.profile = "not-an-account".into();
    assert!(run.ask(Command::Start { plan: gone }).is_err());
    assert!(run.host.cli.is_empty() && run.host.workspace.tasks().is_empty());

    let id = "0123456789ab";
    let start = || Command::Start { plan: draft(id) };
    // With Worker access on Read only, nothing starts and the list answers.
    let workers = |run: &mut Rehearsal, access| -> Result<()> {
        let command = Manage::Workers { access };
        let response = run.host.request(1, Action::GeniManage { command })?;
        assert!(matches!(response, Reply::GeniManage(view) if view.control.workers == access));
        Ok(())
    };
    workers(&mut run, WorkerAccess::ReadOnly)?;
    assert!(run.ask(start()).is_err());
    assert!(run.ask(Command::List)?.read_only);
    assert!(run.host.cli.is_empty() && run.host.workspace.tasks().is_empty());
    workers(&mut run, WorkerAccess::AskFirst)?;
    let known = run.ask(start())?;
    assert_eq!(known.plans.len(), 1);
    assert_eq!(known.plans[0].project, "Storefront");
    // The same approval again starts nothing.
    run.ask(start())?;
    assert_eq!(
        (run.host.cli.len(), run.host.workspace.tasks().len()),
        (1, 1)
    );
    let task = run.task(id, Role::Implement);
    assert_eq!(task.title, "Implement · Fix the checkout form");
    let first = run.pid(id, Role::Implement);
    writer.opens(&folder)?;
    run.until("the instruction of the first agent", |_| {
        writer.got(first) == ["Prepare a change."]
    })?;
    writer.begins("Prepare a change.")?;

    // A pause lets the agent finish, and nobody follows it.
    run.ask(Command::Pause { id: id.into() })?;
    writer.answers("The form checks each field.")?;
    run.until("the answer of the first agent", |run| {
        run.host.plans.store.get(id).unwrap().finished
    })?;
    for _ in 0..5 {
        run.tick();
    }
    let paused = run.plan(id);
    assert!(paused.paused && paused.phase == Phase::Implement && run.host.cli.len() == 1);
    assert_eq!(
        paused.implement.report.as_deref(),
        Some("The form checks each field.")
    );

    // The second agent can't start. The plan stays where it is and says why.
    let moved = reviews.1.with_extension("moved");
    fs::rename(&reviews.1, &moved)?;
    run.ask(Command::Resume { id: id.into() })?;
    let held = run.plan(id);
    assert!(
        matches!(&held.held, Some(Held::NotStarted { role: Role::Review, text }) if !text.is_empty()),
        "{held:?}"
    );
    assert_eq!(held.phase, Phase::Implement);
    assert!(!run.task(id, Role::Implement).done && run.host.cli.len() == 1);
    for _ in 0..5 {
        run.tick();
    }
    assert_eq!(run.host.cli.len(), 1);
    fs::rename(&moved, &reviews.1)?;
    run.ask(Command::Resume { id: id.into() })?;
    let handed = run.plan(id);
    assert_eq!(
        (handed.phase, &handed.held),
        (Phase::Review, &None),
        "{handed:?}"
    );
    assert!(run.task(id, Role::Implement).done && !run.task(id, Role::Review).done);
    assert_ne!(handed.implement.session, handed.review.session);
    let second = run.pid(id, Role::Review);
    reviewer.opens(&folder)?;
    run.until("the instruction of the second agent", |_| {
        reviewer.got(second) == ["Review the change."]
    })?;

    // TSK-05: while the plan runs, nobody else says that its task is done.
    let task = run.task(id, Role::Review);
    let done = |done| Action::SaveTask {
        id: Some(task.id),
        version: Some(task.version),
        title: task.title.clone(),
        notes: task.notes.clone(),
        done,
        account: None,
    };
    let refused = run.host.request(0, done(true)).unwrap_err();
    assert_eq!(refused.to_string(), togle_session::plans::KEEPS);
    assert!(run.host.request(0, done(false)).is_ok());

    // A task of the plan that someone opens again holds it.
    let mark = |run: &mut Rehearsal, role: Role, done: bool| {
        let task = run.task(id, role);
        let (title, notes) = (task.title, task.notes);
        run.host
            .workspace
            .save_task(Some(task.id), Some(task.version), title, notes, done)
            .unwrap();
        run.tick();
    };
    mark(&mut run, Role::Implement, false);
    assert_eq!(run.plan(id).held, Some(Held::Changed));
    mark(&mut run, Role::Implement, true);
    assert_eq!(run.plan(id).held, None);
    reviewer.begins("Review the change.")?;
    reviewer.answers("No problems found.")?;
    run.until("the review", |run| run.plan(id).phase == Phase::Ready)?;
    assert_eq!(
        run.plan(id).review.report.as_deref(),
        Some("No problems found.")
    );
    assert!(!run.task(id, Role::Review).done);
    run.ask(Command::Finish { id: id.into() })?;
    assert_eq!(run.plan(id).phase, Phase::Done);
    assert!(run.task(id, Role::Review).done);
    // Tasks shows the same decision, in both directions.
    mark(&mut run, Role::Review, false);
    assert_eq!(run.plan(id).phase, Phase::Ready);
    mark(&mut run, Role::Review, true);
    assert_eq!(run.plan(id).phase, Phase::Done);
    assert!(run.ask(Command::Resume { id: id.into() }).is_err());

    // A stopped plan starts nothing more, and its task stays open.
    let writer = Account::new(&writes.1, THIRD)?;
    let id = "abcdef012345";
    run.ask(Command::Start { plan: draft(id) })?;
    let third = run.pid(id, Role::Implement);
    writer.opens(&folder)?;
    run.until("the instruction of the third agent", |_| {
        !writer.got(third).is_empty()
    })?;
    run.ask(Command::Stop { id: id.into() })?;
    writer.begins("Prepare a change.")?;
    writer.answers("The form checks each field.")?;
    let until = Instant::now() + SETTLED + Duration::from_secs(2);
    while Instant::now() < until {
        run.tick();
        thread::sleep(Duration::from_millis(60));
    }
    assert_eq!(run.plan(id).phase, Phase::Stopped);
    assert!(run.plan(id).review.session.is_none() && !run.task(id, Role::Implement).done);
    assert_eq!(run.host.cli.len(), 3);
    assert!(run.ask(Command::Resume { id: id.into() }).is_err());

    // Another start of the host knows the same plans.
    for session in run.host.cli.keys().copied().collect::<Vec<_>>() {
        run.host.stop_terminal(session)?;
    }
    let before = run.ask(Command::List)?;
    drop(run);
    let mut again = Host::new(Workspace::open(root)?, root.to_owned())?;
    assert_eq!(again.plans(Command::List)?, before);
    fs::write(root.join("completed"), b"")?;
    Ok(())
}
