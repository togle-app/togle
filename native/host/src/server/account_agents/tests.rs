//! The account agent of a check, with stand-ins for Codex and GitHub CLI. The
//! first keeps the conversations of checks as Codex does. Everything here is
//! made up.
use super::*;
use crate::{
    cli::reading::links::{Account, Links},
    github::tests::pretend,
    local,
    workspace::Workspace,
};
use anyhow::bail;
use std::{
    env, fs,
    path::PathBuf,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use togle_session::{
    Action, AgentProfile, JobRun, JobState, ScheduledJob, Service, Session, launch::ProfileChoice,
};

const CHILD: &str = "TOGLE_TEST_ACCOUNT_CHILD";
/// The person at the window, and someone who types.
const WINDOW: u64 = 1;

/// Runs the test of this name again in a process of its own, with made-up data
/// and the stand-ins.
fn isolated(name: &str, exercise: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if let Some(root) = env::var_os(CHILD) {
        let root = PathBuf::from(root);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        ensure!(root.join("isolated-test").is_file());
        exercise(&root)?;
        fs::write(root.join("completed"), b"")?;
        return Ok(());
    }
    if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        eprintln!("Set TOGLE_GHOSTTY_VT to run the account agent tests");
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir(&root)?;
    fs::write(root.join("isolated-test"), b"")?;
    let program = crate::cli::scripted::terminal_agent(dir.path())?;
    let github = pretend(dir.path(), "pretend-gh");
    // Nothing in the repository needs anyone.
    fs::write(dir.path().join("mood.txt"), "quiet")?;
    let test = format!("server::account_agents::tests::{name}");
    let child = Command::new(env::current_exe()?)
        .args(["--exact", &test, "--nocapture"])
        .env(CHILD, &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CODEX", &program)
        .env("TOGLE_NATIVE_GH", github)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .env_remove("TOGLE_NATIVE_SHARED_FOLDER")
        .status()?;
    ensure!(
        child.success() && root.join("completed").exists(),
        "{name} failed"
    );
    Ok(())
}

fn wait(mut done: impl FnMut() -> bool, what: &str) -> Result<()> {
    let started = Instant::now();
    while !done() {
        ensure!(
            started.elapsed() < Duration::from_secs(20),
            "Timed out waiting for {what}"
        );
        thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

/// What a Codex reports when every limit of an account terminal holds.
fn held_config() -> serde_json::Value {
    let off = [
        "shell_tool",
        "unified_exec",
        "code_mode",
        "js_repl",
        "hooks",
        "plugins",
        "apps",
        "multi_agent",
        "multi_agent_v2",
        "browser_use",
        "in_app_browser",
        "computer_use",
        "image_generation",
        "view_image",
        "memories",
        "goals",
        "tool_suggest",
        "skill_mcp_dependency_install",
        "request_permissions_tool",
        "exec_permission_approvals",
    ];
    let features: serde_json::Map<_, _> = off
        .into_iter()
        .map(|name| (name.to_owned(), false.into()))
        .collect();
    serde_json::json!({"config": {"features": features, "sandbox_mode": "read-only",
        "approval_policy": "never", "web_search": "disabled",
        "mcp_servers": {"mail": {"enabled": false}}, "notify": []}, "layers": []})
}

struct Made {
    host: Host,
    root: PathBuf,
    profile: AgentProfile,
    home: PathBuf,
}

impl Made {
    fn new(root: &Path) -> Result<Self> {
        let host = Host::new(Workspace::open(root)?, root.to_owned())?;
        let profile = local::save(Provider::Codex, None, "Work")?;
        let home = local::home(Provider::Codex, &profile.id)?;
        fs::write(home.join("auth.json"), b"{}")?;
        // A server for mail, so no check asks a Codex app.
        fs::write(
            home.join("config.toml"),
            "[mcp_servers.mail]\ncommand = \"a\"\n",
        )?;
        fs::write(
            home.join("fixture-report.txt"),
            r#"{"jsonrpc":"2.0","id":"@id@","result":{"items":[]}}"#,
        )?;
        fs::write(home.join("fixture-config.json"), held_config().to_string())?;
        Ok(Self {
            host,
            root: root.to_owned(),
            profile,
            home,
        })
    }

    /// A check of this service in a project of its own. One of GitHub reads
    /// through its CLI, so its agent holds no tools.
    fn connect(&mut self, service: Service, project: &str) -> Result<u64> {
        let folder = self.root.join(project);
        fs::create_dir_all(&folder)?;
        let repository = (service == Service::Github).then(|| "acme/app".to_owned());
        let now = crate::workspace::now();
        let job = self.host.workspace.connect_for(
            self.profile.clone(),
            service,
            folder,
            true,
            now,
            None,
            repository,
        )?;
        Ok(job.id)
    }

    fn job(&self, id: u64) -> Result<ScheduledJob> {
        let jobs = self
            .host
            .workspace
            .scheduled_jobs(crate::workspace::now())
            .jobs;
        jobs.into_iter()
            .find(|job| job.id == id)
            .context("The job is gone")
    }

    /// Starts the check as Retry does.
    fn start(&mut self, job: u64) -> Result<JobRun> {
        let version = self.job(job)?.version;
        match self
            .host
            .request(WINDOW, Action::RunScheduledJob { id: job, version })?
        {
            Reply::JobRun(run) => Ok(run),
            _ => bail!("No run"),
        }
    }

    fn over(&mut self, job: u64, run: u64) -> Result<()> {
        wait(
            || {
                self.host.tick_jobs();
                let latest = self.job(job).ok().and_then(|job| job.latest);
                latest.is_some_and(|latest| latest.id == run && !latest.state.active())
            },
            "the check",
        )
    }

    /// Runs the check to its end, which has to be a good one.
    fn check(&mut self, job: u64) -> Result<()> {
        let run = self.start(job)?;
        self.over(job, run.id)?;
        let run = self.job(job)?.latest.context("No run")?;
        ensure!(run.state == JobState::Finished, "{:?}", run.notice);
        Ok(())
    }

    /// A check as one through a Codex app ends: Codex kept its conversation
    /// in the folder where Togle's checks work.
    fn kept(&mut self, job: u64, other: bool) -> Result<String> {
        let (_, run) = self
            .host
            .account_run(job, Provider::Codex)
            .context("No check")?;
        let mut bytes = [0; 6];
        getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("No number"))?;
        let end: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let thread = format!("01a2998d-f4e2-7190-b4eb-{end}");
        let folder = cli::account_folder(&self.job(job)?.schedule.folder)?.canonicalize()?;
        let sessions = self.home.join("sessions/2026/12/21");
        fs::create_dir_all(&sessions)?;
        let meta = serde_json::json!({"type":"session_meta","payload":{"id":thread,
            "timestamp":"2026-12-21T10:00:00Z","source":"exec","originator":"codex_exec",
            "thread_source":"user","cwd":folder}});
        fs::write(
            sessions.join(format!("rollout-2026-12-21T10-00-00-{thread}.jsonl")),
            format!("{meta}\n"),
        )?;
        self.host.check_is_over(Over {
            job,
            run,
            thread: Some(thread.clone()),
            other,
            kept: Some(true),
        });
        Ok(thread)
    }

    fn ask(&mut self, job: u64, again: bool) -> Result<Opened> {
        match self
            .host
            .request(WINDOW, Action::OpenAccountAgent { job, again })?
        {
            Reply::AccountAgent(opened) => Ok(opened),
            _ => bail!("No answer"),
        }
    }

    fn open(&mut self, job: u64) -> Result<Session> {
        match self.ask(job, false)? {
            Opened::Open { row } => Ok(row.session),
            Opened::Gone { words } | Opened::NoConversation { words } => bail!("{words}"),
        }
    }

    fn nothing_to_open(&mut self, job: u64) -> Result<()> {
        let launches = self.launches();
        for _ in 0..3 {
            let Opened::NoConversation { words } = self.ask(job, false)? else {
                bail!("A terminal opened");
            };
            ensure!(words == NO_CONVERSATION);
        }
        ensure!(self.launches() == launches, "Something started");
        Ok(())
    }

    /// How this launch was started, once the program wrote it down.
    fn launched(&self, session: &Session) -> Result<String> {
        let log = self.home.join(format!("fixture-{}.txt", session.pid));
        wait(
            || fs::read_to_string(&log).is_ok_and(|text| text.lines().count() >= 3),
            "the launch",
        )?;
        let text = fs::read_to_string(log)?;
        Ok(text.lines().nth(2).unwrap_or_default().to_owned())
    }

    /// The prompt stands empty.
    fn rests(&mut self, session: u64) -> Result<()> {
        let done = wait(
            || self.host.rests_for_good(session, true),
            "the empty prompt",
        );
        done.with_context(|| {
            let journal = self.host.cli.get(&session);
            format!("{:?}", journal.map(cli::Journal::check_update_idle))
        })
    }

    /// Every program that was started: each writes down how.
    fn launches(&self) -> usize {
        let files = fs::read_dir(&self.home).into_iter().flatten().flatten();
        files
            .filter(|file| file.file_name().to_string_lossy().starts_with("fixture-"))
            .filter(|file| file.path().extension().is_some_and(|end| end == "txt"))
            .filter(|file| file.file_name() != "fixture-report.txt")
            .count()
    }

    /// Every conversation that Codex saved, as the text of its file.
    fn conversations(&self) -> Vec<String> {
        fn files(folder: &Path, out: &mut Vec<String>) {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    files(&path, out);
                } else if let Ok(text) = fs::read_to_string(path) {
                    out.push(text);
                }
            }
        }
        let mut out = Vec::new();
        files(&self.home.join("sessions"), &mut out);
        out
    }

    fn listed(&self, session: u64) -> bool {
        self.host
            .list_sessions()
            .iter()
            .any(|row| row.id == session || row.account_agent)
    }

    /// The person picked this mailbox for the check.
    fn picks(&self, job: u64, link: &str) -> Result<()> {
        let account = Account {
            link: link.into(),
            address: format!("{link}@example.org"),
            name: format!("{link}@example.org"),
            tenant: format!("app-{link}"),
            ..Account::default()
        };
        let owner = format!("{}|email", self.profile.schedule_key());
        Links::new(&self.root).bind(job, &owner, account)
    }
}

fn error(result: Result<impl Sized>) -> String {
    result
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default()
}

#[test]
fn checks_and_the_terminal_share_one_agent_and_conversation() -> Result<()> {
    isolated(
        "checks_and_the_terminal_share_one_agent_and_conversation",
        |root| {
            let mut made = Made::new(root)?;
            let job = made.connect(Service::Github, "Project")?;
            made.check(job)?;
            let rows = made.host.account_agent_rows();
            assert_eq!(rows.len(), 1);
            let session = rows[0].session.clone();
            assert!(session.ended && session.account_agent);
            assert_eq!(made.host.account_threads().len(), 1);
            assert!(!made.listed(session.id));

            let shown = made.open(job)?;
            assert_eq!((shown.id, shown.ended), (session.id, false));
            let line = made.launched(&shown)?;
            let thread = made.host.account_threads()[0].thread.clone();
            assert!(
                line.starts_with(&format!("--no-daemon resume {thread} ")),
                "{line}"
            );
            assert!(line.contains("--sandbox read-only"), "{line}");
            assert!(line.contains("--ask-for-approval never"), "{line}");
            // A second press shows the same process.
            let launches = made.launches();
            assert_eq!(made.open(job)?.pid, shown.pid);
            assert_eq!(made.launches(), launches);
            assert!(!made.listed(shown.id));

            // Retry ends a terminal that rests, and the check goes on in its
            // conversation.
            made.rests(shown.id)?;
            made.check(job)?;
            assert!(!made.host.live_terminal(shown.id));
            let conversations = made.conversations();
            assert_eq!(conversations.len(), 1);
            assert_eq!(conversations[0].matches("user_message").count(), 2);
            let resume = Action::ResumeCli { session: shown.id };
            assert_eq!(
                error(made.host.request(WINDOW, resume)),
                "Open this conversation from its account."
            );
            let again = made.open(job)?;
            assert_eq!(again.id, session.id);
            assert_ne!(again.pid, shown.pid);
            assert!(made.launched(&again)?.contains(&thread));
            Ok(())
        },
    )
}

#[test]
fn a_check_and_the_person_take_turns() -> Result<()> {
    isolated("a_check_and_the_person_take_turns", |root| {
        let mut made = Made::new(root)?;
        let job = made.connect(Service::Github, "Project")?;
        made.check(job)?;
        // Nothing opens while a check runs.
        let run = made.start(job)?;
        assert_eq!(error(made.open(job)), CHECKING);
        made.over(job, run.id)?;

        let shown = made.open(job)?;
        made.rests(shown.id)?;
        let next = match made
            .host
            .request(WINDOW, Action::Acquire { session: shown.id })?
        {
            Reply::Acquired { next_input } => next_input,
            _ => bail!("No input"),
        };
        let typed = |sequence, bytes: Vec<u8>| Action::Input {
            session: shown.id,
            sequence,
            bytes,
        };
        made.host
            .request(WINDOW, typed(next, b"half a thought".to_vec()))?;
        wait(
            || !made.host.rests_for_good(shown.id, true),
            "the typed words",
        )?;
        assert_eq!(error(made.start(job)), BUSY);
        let due = made.job(job)?.next_at.context("No next check")? + 1;
        assert!(made.host.checks_that_wait(due).contains(&job));
        assert!(made.host.live_terminal(shown.id));

        // The words are sent, nobody looks and the prompt is empty again, so
        // the check gets it.
        made.host.request(WINDOW, typed(next + 1, b"\r".to_vec()))?;
        made.host
            .request(WINDOW, Action::Release { session: shown.id })?;
        made.rests(shown.id)?;
        wait(
            || made.host.rests_for_good(shown.id, false),
            "nobody to look",
        )?;
        assert!(made.host.checks_that_wait(due).contains(&job));
        wait(
            || !made.host.live_terminal(shown.id),
            "the end of the terminal",
        )?;
        assert!(made.host.checks_that_wait(due).is_empty());
        Ok(())
    })
}

#[test]
fn a_check_that_holds_tools_opens_nothing() -> Result<()> {
    isolated("a_check_that_holds_tools_opens_nothing", |root| {
        let mut made = Made::new(root)?;
        let job = made.connect(Service::Email, "Project")?;
        made.nothing_to_open(job)?;
        made.check(job)?;
        made.nothing_to_open(job)?;
        assert!(made.conversations().is_empty());
        assert!(made.host.account_agent_rows().is_empty());

        // An agent of Claude Code keeps no conversation of a check either.
        let claude = local::save(Provider::Claude, None, "Home")?;
        let folder = root.join("Claude");
        fs::create_dir_all(&folder)?;
        let now = crate::workspace::now();
        let other =
            made.host
                .workspace
                .connect_service(claude, Service::Email, folder, false, now)?;
        made.nothing_to_open(other.id)?;

        // A conversation from before stays while a check keeps none.
        let thread = made.kept(job, false)?;
        let shown = made.open(job)?;
        assert!(made.launched(&shown)?.contains(&thread));
        made.rests(shown.id)?;
        made.check(job)?;
        made.nothing_to_open(job)?;
        assert_eq!(made.host.account_threads().len(), 1);
        Ok(())
    })
}

#[test]
fn an_account_terminal_stays_closed_while_a_limit_does_not_hold() -> Result<()> {
    isolated(
        "an_account_terminal_stays_closed_while_a_limit_does_not_hold",
        |root| {
            let mut made = Made::new(root)?;
            let job = made.connect(Service::Github, "Project")?;
            made.check(job)?;
            let rules = made.home.join("fixture-requirements.json");
            let config = made.home.join("fixture-config.json");
            let launches = made.launches();
            let closed = |made: &mut Made, why: &str| -> Result<()> {
                let Opened::NoConversation { words } = made.ask(job, false)? else {
                    bail!("A terminal opened: {why}");
                };
                ensure!(words.starts_with(why), "{words}");
                Ok(())
            };
            let organization = "Your organization manages";
            let loose = "Togle couldn’t turn off";

            fs::write(&rules, r#"{"requirements":{}}"#)?;
            closed(&mut made, organization)?;
            fs::remove_file(&rules)?;
            // A managed file outranks the command line.
            let mut said = held_config();
            said["layers"] = serde_json::json!([{
                "name": {"type": "legacyManagedConfigTomlFromFile"},
                "config": {"features": {"apps": true}},
            }]);
            fs::write(&config, said.to_string())?;
            closed(&mut made, organization)?;
            for (name, value) in [
                ("features.apps", serde_json::json!(true)),
                ("features.browser_use", serde_json::json!(true)),
                ("features.shell_tool", serde_json::json!(true)),
                ("sandbox_mode", serde_json::json!("danger-full-access")),
                ("approval_policy", serde_json::json!("on-request")),
                ("web_search", serde_json::json!("live")),
                ("mcp_servers.mail.enabled", serde_json::json!(true)),
                ("notify", serde_json::json!(["send"])),
                ("notify", serde_json::json!("send")),
                ("notify", serde_json::Value::Null),
                ("mcp_servers", serde_json::json!("mail")),
                ("mcp_servers", serde_json::Value::Null),
            ] {
                let mut said = held_config();
                let mut part = &mut said["config"];
                for step in name.split('.') {
                    part = &mut part[step];
                }
                *part = value;
                fs::write(&config, said.to_string())?;
                closed(&mut made, loose).context(name)?;
            }
            // Codex says nothing.
            fs::remove_file(&config)?;
            closed(&mut made, "Togle couldn’t check")?;
            ensure!(made.launches() == launches, "Something started");

            // A check still runs, and goes on with nothing meanwhile.
            fs::write(&config, held_config().to_string())?;
            fs::write(&rules, r#"{"requirements":{}}"#)?;
            let said = |made: &Made| {
                made.conversations()
                    .join("")
                    .matches("user_message")
                    .count()
            };
            made.check(job)?;
            ensure!(said(&made) == 1, "It went on with the conversation");
            closed(&mut made, organization)?;
            // A check that has kept nothing yet keeps nothing either, so no
            // button offers what would be refused.
            let other = made.connect(Service::Github, "Other")?;
            made.check(other)?;
            ensure!(!made.host.account_terminals().contains(&other));
            ensure!(said(&made) == 1, "It kept a conversation");
            // Without the rules the next one does, and the terminal opens.
            fs::remove_file(&rules)?;
            made.check(job)?;
            ensure!(said(&made) == 2, "It didn't go on");
            made.open(job)?;
            Ok(())
        },
    )
}

#[test]
fn each_check_and_each_account_keeps_its_own_history() -> Result<()> {
    isolated(
        "each_check_and_each_account_keeps_its_own_history",
        |root| {
            let mut made = Made::new(root)?;
            // Both checks have the same title.
            let one = made.connect(Service::Email, "One")?;
            let two = made.connect(Service::Email, "Two")?;
            assert_eq!(made.job(one)?.schedule.title, made.job(two)?.schedule.title);
            made.picks(one, "ada")?;
            made.picks(two, "bo")?;
            let first_thread = made.kept(one, false)?;
            let second_thread = made.kept(two, false)?;
            let first = made.open(one)?;
            let second = made.open(two)?;
            assert_ne!(first.id, second.id);
            assert!(made.launched(&first)?.contains(&first_thread));
            assert!(made.launched(&second)?.contains(&second_thread));
            // Another press and another run of the same account keep the agent.
            assert_eq!(made.open(one)?.pid, first.pid);

            // The same title again, for another account, is another agent.
            made.rests(second.id)?;
            made.host.stop_terminal(second.id)?;
            let version = made.job(two)?.version;
            made.host
                .request(WINDOW, Action::RemoveScheduledJob { id: two, version })?;
            let again = made.connect(Service::Email, "Two")?;
            made.picks(again, "cy")?;
            made.nothing_to_open(again)?;
            made.kept(again, false)?;
            let third = made.open(again)?;
            assert_ne!(third.id, second.id);
            // Its program has started, before anything counts them again.
            made.launched(&third)?;
            assert_eq!(
                made.host.account_threads().len(),
                3,
                "the removed check's conversation stays hidden"
            );

            // Another mailbox on the same check has a history of its own, and the
            // earlier one stays with its owner.
            made.rests(first.id)?;
            made.host.stop_terminal(first.id)?;
            made.picks(one, "di")?;
            made.nothing_to_open(one)?;
            let new_thread = made.kept(one, false)?;
            let fresh = made.open(one)?;
            assert_ne!(fresh.id, first.id);
            assert!(made.launched(&fresh)?.contains(&new_thread));
            assert!(!made.listed(first.id) && !made.listed(fresh.id));
            made.rests(fresh.id)?;
            made.picks(one, "ada")?;
            let back = made.open(one)?;
            assert_eq!(back.id, first.id);
            assert!(made.launched(&back)?.contains(&first_thread));
            wait(
                || !made.host.live_terminal(fresh.id),
                "the previous account's terminal to end",
            )?;
            Ok(())
        },
    )
}

#[test]
fn a_check_that_finds_another_account_closes_the_conversation() -> Result<()> {
    isolated(
        "a_check_that_finds_another_account_closes_the_conversation",
        |root| {
            let mut made = Made::new(root)?;
            let job = made.connect(Service::Email, "Project")?;
            made.kept(job, false)?;
            made.kept(job, true)?;
            let launches = made.launches();
            let Opened::Gone { words } = made.ask(job, false)? else {
                bail!("It opened the mixed conversation");
            };
            assert_eq!(words, GONE);
            assert_eq!(made.launches(), launches);
            Ok(())
        },
    )
}

#[test]
fn a_lost_conversation_starts_again_only_when_asked() -> Result<()> {
    isolated("a_lost_conversation_starts_again_only_when_asked", |root| {
        let mut made = Made::new(root)?;
        let job = made.connect(Service::Github, "Project")?;
        made.check(job)?;
        fs::remove_dir_all(made.home.join("sessions"))?;
        let launches = made.launches();
        for _ in 0..2 {
            assert!(matches!(made.ask(job, false)?, Opened::Gone { .. }));
        }
        assert_eq!(made.launches(), launches);
        let Opened::Open { row } = made.ask(job, true)? else {
            bail!("It did not start again");
        };
        assert_eq!(made.open(job)?.pid, row.session.pid);
        let line = made.launched(&row.session)?;
        assert!(
            line.starts_with("--no-daemon --sandbox read-only "),
            "{line}"
        );

        // Nothing was said in it, so it starts again without a question.
        made.rests(row.session.id)?;
        made.host.stop_terminal(row.session.id)?;
        wait(
            || !made.host.live_terminal(row.session.id),
            "the end of the terminal",
        )?;
        assert_ne!(made.open(job)?.pid, row.session.pid);
        Ok(())
    })
}

#[test]
fn a_start_that_fails_keeps_the_conversation() -> Result<()> {
    isolated("a_start_that_fails_keeps_the_conversation", |root| {
        let mut made = Made::new(root)?;
        let job = made.connect(Service::Github, "Project")?;
        made.check(job)?;
        let thread = made.host.account_threads()[0].thread.clone();
        let said = |made: &Made| {
            let all = made.conversations().join("");
            (
                made.conversations().len(),
                all.matches("user_message").count(),
            )
        };

        // Codex ends before it names the conversation, as with a flag or a
        // setting that it rejects.
        let refuses = made.home.join("fixture-refuses-resume");
        fs::write(&refuses, b"")?;
        let run = made.start(job)?;
        made.over(job, run.id)?;
        let run = made.job(job)?.latest.context("No run")?;
        ensure!(run.state == JobState::Failed);
        fs::remove_file(&refuses)?;
        made.check(job)?;
        ensure!(said(&made) == (1, 2), "{:?}", said(&made));

        // A changed setting ends nothing either.
        fs::write(
            made.home.join("config.toml"),
            "model_reasoning_effort = \"low\"\n[mcp_servers.mail]\ncommand = \"a\"\n",
        )?;
        let shown = made.open(job)?;
        ensure!(made.launched(&shown)?.contains(&thread));
        made.rests(shown.id)?;
        made.host.stop_terminal(shown.id)?;
        wait(
            || !made.host.live_terminal(shown.id),
            "the end of the terminal",
        )?;

        // Another sign-in does, and the old record stays with the agent.
        fs::write(made.home.join("auth.json"), br#"{"other":true}"#)?;
        ensure!(matches!(made.ask(job, false)?, Opened::Gone { .. }));
        made.check(job)?;
        ensure!(made.open(job)?.id != shown.id);
        let kept = made
            .host
            .workspace
            .account_agents()
            .any(|(_, agent)| agent.former.iter().any(|one| one.session == shown.id));
        ensure!(kept, "The earlier conversation left the record");
        Ok(())
    })
}

#[test]
fn removing_the_profile_waits_for_its_agent_and_forgets_it() -> Result<()> {
    isolated(
        "removing_the_profile_waits_for_its_agent_and_forgets_it",
        |root| {
            let mut made = Made::new(root)?;
            let job = made.connect(Service::Github, "Project")?;
            made.check(job)?;
            let shown = made.open(job)?;
            made.rests(shown.id)?;
            let profile = made.profile.clone();
            let delete = || Action::DeleteProfile {
                profile: profile.clone(),
            };
            // Its check still uses the profile, so nothing ends.
            assert!(made.host.request(WINDOW, delete()).is_err());
            assert!(made.host.live_terminal(shown.id));
            let version = made.job(job)?.version;
            made.host
                .request(WINDOW, Action::RemoveScheduledJob { id: job, version })?;
            // A profile is deleted after no launcher offers it.
            let hide = Action::ChooseProfile {
                provider: Provider::Codex,
                id: made.profile.id.clone(),
                choice: ProfileChoice::Hide,
            };
            made.host.request(WINDOW, hide)?;
            made.host.request(WINDOW, delete())?;
            wait(
                || !made.host.live_terminal(shown.id),
                "the end of the terminal",
            )?;
            assert_eq!(made.host.workspace.account_agents().count(), 0);
            assert_eq!(error(made.open(job)), NOT_A_CHECK);
            Ok(())
        },
    )
}
