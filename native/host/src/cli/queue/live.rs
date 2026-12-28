//! The same rules on a real terminal: a program that draws its own box, takes
//! words while it works, and stops at its own key. No provider is contacted.
use super::super::{scripted::terminal_agent, *};
use crate::{local, process::Process};
use std::{
    env,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use togle_session::{TerminalNeed, TurnControl};

const CHILD: &str = "TOGLE_TEST_TURNS_CHILD";
/// A busy computer can stand still for some seconds.
const PATIENCE: Duration = Duration::from_secs(40);

#[test]
fn a_real_terminal_takes_words_stops_once_and_keeps_what_waits() -> Result<()> {
    if let Some(root) = env::var_os(CHILD) {
        return every_agent(Path::new(&root));
    }
    if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        eprintln!("Set TOGLE_GHOSTTY_VT to read a real terminal");
        return Ok(());
    }
    let folder = tempfile::tempdir()?;
    let root = folder.path().join("data");
    fs::create_dir(&root)?;
    fs::write(root.join("isolated-test"), b"")?;
    let program = terminal_agent(folder.path())?;
    let mut child = Command::new(env::current_exe()?);
    child
        .args([
            "--exact",
            "cli::queue::live::a_real_terminal_takes_words_stops_once_and_keeps_what_waits",
            "--nocapture",
        ])
        .env(CHILD, &root)
        .env(
            if cfg!(windows) { "USERPROFILE" } else { "HOME" },
            folder.path(),
        )
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env_remove("TOGLE_NATIVE_UPDATE_GATE");
    for provider in Provider::ALL {
        if let Some(home) = provider.home_variable() {
            child.env_remove(home);
        }
        let name = provider.key().to_ascii_uppercase();
        child.env(format!("TOGLE_NATIVE_{name}"), &program);
    }
    let result = child.status()?;
    ensure!(
        result.success() && root.join("completed").exists(),
        "An agent did not follow the rules"
    );
    Ok(())
}

fn every_agent(root: &Path) -> Result<()> {
    ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
    ensure!(root.join("isolated-test").is_file());
    let agents = Provider::ALL.into_iter().zip(1..);
    let agents = agents.map(|(provider, id)| Real::start(root, provider, id));
    let mut agents = agents.collect::<Result<Vec<_>>>()?;
    for agent in agents.iter_mut().filter(|a| a.provider.interactive_only()) {
        agent.continue_before_first_turn(root)?;
    }
    thread::scope(|scope| {
        for agent in &agents {
            scope.spawn(|| agent.follows_the_rules());
        }
    });
    fs::write(root.join("completed"), b"")?;
    Ok(())
}

struct Real {
    provider: Provider,
    process: Process,
    journal: Journal,
    /// What the program wrote down.
    trace: PathBuf,
}

impl Real {
    fn start(root: &Path, provider: Provider, id: u64) -> Result<Self> {
        let profile = if provider == Provider::Antigravity {
            // AGY only uses the signed-in computer's ordinary profile.
            let home = root.parent().unwrap().join(".gemini/antigravity-cli");
            fs::create_dir_all(&home)?;
            local::Account::note_for_test(root, provider, "agy", &home)
        } else {
            local::save(provider, None, "Stop test")?
        };
        let home = local::home(provider, &profile.id)?;
        let program = local::executable(provider).context("No test agent")?;
        let folder = root.join(provider.key().to_owned() + " project");
        fs::create_dir(&folder)?;
        let (process, journal) = Journal::launch(root, id, profile, program, folder, false)?;
        let trace = home.join(format!("fixture-{}.txt", process.session.pid));
        Ok(Self {
            provider,
            process,
            journal,
            trace,
        })
    }

    fn continue_before_first_turn(&mut self, root: &Path) -> Result<()> {
        let original = self.journal.live();
        let id = original.id;
        let binding = archive(root, id)?.binding;
        for finish in [true, false] {
            self.until("the welcome screen", |chat| chat.ready);
            if finish {
                self.journal.finish_terminal()?;
            } else {
                self.process.stop()?;
            }
            let ended = self.until("the empty session to end", |chat| chat.disconnected);
            assert!(ended.can_resume && self.journal.live().can_resume);
            assert!(saved_chat(root, id)?.can_resume);
            let mut changed = archive(root, id)?;
            changed.session.folder = root.into();
            assert!(!changed.can_resume(Some(root)));
            let (process, journal) = Journal::resume(root, id, vec![], |_, profile, thread| {
                assert_eq!(Some(profile), original.cli.as_ref());
                assert!(thread.is_none());
                Ok(())
            })?;
            assert_eq!(process.session.id, id);
            assert_eq!(process.session.folder, original.folder);
            assert_eq!(archive(root, id)?.binding, binding);
            self.trace
                .set_file_name(format!("fixture-{}.txt", process.session.pid));
            self.process = process;
            self.journal = journal;
        }
        Ok(())
    }

    fn types(&self, line: &str) {
        let bytes = format!("{line}\r").into_bytes();
        assert_eq!(self.process.send(bytes).unwrap(), None);
    }

    fn says(&self, text: &str, interrupt: bool) {
        let sent = self
            .journal
            .send_or_wait(text.into(), None, None, interrupt);
        sent.unwrap_or_else(|error| self.fail(&format!("{text}: {error}")));
    }

    fn until(&self, what: &str, done: impl Fn(&Chat) -> bool) -> Chat {
        let started = Instant::now();
        loop {
            let chat = self.journal.chat();
            if done(&chat) {
                return chat;
            }
            if started.elapsed() > PATIENCE {
                self.fail(what);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn fail(&self, what: &str) -> ! {
        let screen = self.process.screen(None, 0).ok().flatten();
        let rows = screen.and_then(|screen| screen.frame);
        let rows = rows.map(|frame| prompt::rows(&frame).join("\n"));
        panic!(
            "{:?}: {what}\n{}\n{:?}",
            self.provider,
            rows.unwrap_or_default().trim_end(),
            self.trace()
        );
    }

    fn trace(&self) -> Vec<String> {
        let text = fs::read_to_string(&self.trace).unwrap_or_default();
        // A formatted write can still be appending the reply after its prefix.
        let complete = text.rsplit_once('\n').map_or("", |(lines, _)| lines);
        complete.lines().skip(3).map(str::to_owned).collect()
    }

    fn wrote(&self, expected: &[&str]) {
        self.until("its trace", |_| self.trace().len() >= expected.len());
        assert_eq!(self.trace(), expected, "{:?}", self.provider);
    }

    /// What waits goes in as soon as the program takes it.
    fn passes_on(&self, expected: &[&str]) {
        let started = Instant::now();
        while self.trace().len() < expected.len() {
            self.journal.pass_on();
            if started.elapsed() > PATIENCE {
                self.fail("what waits");
            }
            thread::sleep(Duration::from_millis(40));
        }
        assert_eq!(self.trace(), expected, "{:?}", self.provider);
    }

    fn queued(&self) -> Vec<String> {
        let rows = self.journal.chat().queued;
        rows.into_iter().map(|row| row.text).collect()
    }

    fn follows_the_rules(&self) {
        self.until("its prompt", |chat| chat.ready);
        self.types("__fixture_progress__");
        let works = |chat: &Chat| chat.working && chat.can_interrupt && !chat.queue.holds;
        self.until("a turn with an open box", works);
        self.says("Use the new names\nand keep the old ones", false);
        let mut trace = vec!["Use the new names", "and keep the old ones"];
        self.wrote(&trace);
        assert!(self.queued().is_empty());

        // One or two letters wait for the prompt, and a stop keeps them back.
        self.says("ok", false);
        self.journal.later(2);
        assert_eq!(self.queued(), ["ok"]);
        for _ in 0..2 {
            self.journal.control(TurnControl::Stop).unwrap();
        }
        trace.push("interrupted");
        self.wrote(&trace);
        let stopped = self.until("the prompt after the stop", |chat| chat.ready);
        assert!(stopped.queue.paused && !stopped.can_interrupt);
        self.journal.later(2);
        assert_eq!(self.queued(), ["ok"]);
        self.journal.control(TurnControl::Send).unwrap();
        trace.push("ok");
        self.wrote(&trace);

        // A question takes the place of the box.
        self.until("the prompt after a message", |chat| chat.ready);
        self.types("__fixture_progress__");
        self.until("another turn", works);
        self.types("trust");
        let asks = |chat: &Chat| chat.asks == Some(TerminalNeed::Approval) && chat.queue.holds;
        self.until("the question", asks);
        self.says("Wait for the answer", false);
        self.journal.later(2);
        trace.push("trust");
        self.wrote(&trace);
        assert_eq!(self.queued(), ["Wait for the answer"]);
        self.types("yes");
        trace.push("confirmation yes");
        self.wrote(&trace);
        trace.push("Wait for the answer");
        self.passes_on(&trace);

        // This one ends the turn and goes in first.
        self.says("no", false);
        self.says("Do this instead", true);
        trace.extend(["interrupted", "Do this instead"]);
        self.passes_on(&trace);
        trace.push("no");
        self.passes_on(&trace);
        assert!(self.queued().is_empty());
        self.until("the last prompt", |chat| chat.ready);
        self.types("exit");
        let ended = self.until("its end", |chat| chat.disconnected);
        if self.provider.interactive_only() {
            // The fixture accepted real input but did not save a transcript.
            assert!(!ended.can_resume);
        }
    }
}
