//! What the person runs without Togle can go on in it. Claude Code in a
//! terminal ends there first. Claude Code in the background keeps running, and
//! Togle opens its screen.
use super::*;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc::channel},
    thread,
};

/// A program in a terminal of the person.
struct Terminal {
    program: Box<dyn portable_pty::Child + Send + Sync>,
    keys: Box<dyn Write + Send>,
    screen: Arc<Mutex<Vec<u8>>>,
    _window: Box<dyn MasterPty + Send>,
}

impl Terminal {
    fn open(computer: &Computer) -> anyhow::Result<Self> {
        let made = &computer.made["programs"]["terminal"];
        let mut command = CommandBuilder::new(path(&made["program"]));
        command.args(strings(&made["args"]));
        command.cwd(path(&made["folder"]));
        for name in strings(&computer.made["unset"]) {
            command.env_remove(name);
        }
        for (name, value) in computer.variables(made) {
            command.env(name, value);
        }
        let window = native_pty_system().openpty(PtySize {
            rows: 25,
            cols: 96,
            ..Default::default()
        })?;
        let program = window.slave.spawn_command(command)?;
        drop(window.slave);
        let mut reader = window.master.try_clone_reader()?;
        let mut keys = window.master.take_writer()?;
        let screen = Arc::<Mutex<Vec<u8>>>::default();
        let (asks, asked) = channel();
        let shown = Arc::clone(&screen);
        thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(count) = reader.read(&mut bytes)
                && count > 0
            {
                let mut shown = shown.lock().unwrap();
                shown.extend(&bytes[..count]);
                if shown.starts_with(b"\x1b[6n") {
                    let _ = asks.send(());
                }
            }
        });
        // ConPTY starts nothing before it knows where the cursor is.
        if cfg!(windows) {
            asked.recv_timeout(Duration::from_secs(15))?;
            keys.write_all(b"\x1b[1;1R")?;
            keys.flush()?;
        }
        let mut terminal = Self {
            program,
            keys,
            screen,
            _window: window.master,
        };
        until(|| {
            if let Some(status) = terminal.program.try_wait().unwrap() {
                panic!(
                    "Terminal fixture exited ({status}): {}",
                    String::from_utf8_lossy(&terminal.screen.lock().unwrap())
                );
            }
            terminal.shows("Terminal ready").then_some(())
        });
        Ok(terminal)
    }

    fn shows(&self, words: &str) -> bool {
        String::from_utf8_lossy(&self.screen.lock().unwrap()).contains(words)
    }

    fn types(&mut self, keys: &str) -> anyhow::Result<()> {
        self.keys.write_all(keys.as_bytes())?;
        Ok(self.keys.flush()?)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

struct Background(Child);

impl Drop for Background {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Computer {
    fn variables(&self, program: &Value) -> Vec<(String, String)> {
        [&self.made["env"], &program["env"]]
            .into_iter()
            .flat_map(|values| values.as_object().unwrap())
            .map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()))
            .collect()
    }

    fn background(&self) -> anyhow::Result<Background> {
        let made = &self.made["programs"]["background"];
        let mut command = Command::new(path(&made["program"]));
        for name in strings(&self.made["unset"]) {
            command.env_remove(name);
        }
        let child = command
            .args(strings(&made["args"]))
            .current_dir(path(&made["folder"]))
            .envs(self.variables(made))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        self.told(child.id());
        Ok(Background(child))
    }
}

#[track_caller]
fn open(client: &mut Client, made: &Value, how: Outside) -> Session {
    until(|| {
        let row = row(client, made);
        (row.outside == Some(how)).then_some(row)
    })
}

#[test]
fn a_conversation_moves_here_from_a_terminal_or_opens_from_the_background() -> anyhow::Result<()> {
    let computer = Computer::new()?;
    let mut terminal = Terminal::open(&computer)?;
    let mut worker = computer.background()?;
    let (_running, mut client) = computer.start();
    client.call(Action::HostInfo)?;
    assert!(client.supports_take_over());
    until(|| (!list(&mut client).is_empty()).then_some(()));

    // Only the terminal that has it open takes words for it.
    let made = computer.session("studio");
    let there = open(&mut client, made, Outside::Terminal);
    assert!(there.can_move_here() && !there.can_resume && !there.working);
    refuses(&mut client, there.id, "open in another window");
    terminal.types("Add the date\r")?;
    let mut said = strings(&made["texts"]);
    said.extend(["Add the date".into(), "CLI received Add the date".into()]);
    reads(&mut client, there.id, &said);
    terminal.types("__fixture_progress__\r")?;
    until(|| row(&mut client, made).working.then_some(()));
    terminal.types("\x1b")?;
    until(|| (!row(&mut client, made).working).then_some(()));
    assert!(terminal.program.try_wait()?.is_none());

    // It moves here with its words, its account and its model.
    let agent = started(client.call(Action::TakeOver { session: there.id })?);
    assert_eq!(agent.id, there.id);
    assert!(!until(|| terminal.program.try_wait().unwrap()).success());
    let args = format!("--resume {} --model opus", made["thread"].as_str().unwrap());
    computer.goes_on(&mut client, made, &agent, &args);
    say(&mut client, agent.id);
    said.extend([WORDS.into(), format!("CLI received {WORDS}")]);
    reads(&mut client, agent.id, &said);
    stop(&mut client, agent.id);
    until(|| {
        let row = row(&mut client, made);
        (row.ended && row.can_resume && row.outside.is_none()).then_some(())
    });
    let again = started(client.call(Action::ResumeCli { session: agent.id })?);
    computer.goes_on(&mut client, made, &again, &args);
    stop(&mut client, agent.id);

    // A window of another program stays as it is.
    let editor = open(&mut client, computer.session("editor"), Outside::Window);
    let refused = client.call(Action::TakeOver { session: editor.id })?;
    assert!(matches!(&refused, Reply::Error(text) if text.contains("open in another window")));

    // Work in the background has a screen, which opens and closes here.
    let made = computer.session("old");
    let behind = open(&mut client, made, Outside::Background);
    assert!(behind.can_resume && !behind.elsewhere() && !behind.can_move_here());
    let screen = started(client.call(Action::ResumeCli { session: behind.id })?);
    assert_eq!(screen.id, behind.id);
    let args = format!("attach {}", computer.made["job"].as_str().unwrap());
    computer.goes_on(&mut client, made, &screen, &args);
    say(&mut client, screen.id);
    let mut said = strings(&made["texts"]);
    said.extend([WORDS.into(), format!("CLI received {WORDS}")]);
    reads(&mut client, screen.id, &said);
    stop(&mut client, screen.id);
    until(|| {
        let row = row(&mut client, made);
        let runs = row.outside == Some(Outside::Background);
        (runs && row.ended && row.can_resume).then_some(())
    });
    assert!(worker.0.try_wait()?.is_none(), "the work goes on");
    drop(worker.0.stdin.take());
    assert!(worker.0.wait()?.success());
    until(|| row(&mut client, made).outside.is_none().then_some(()));
    Ok(())
}
