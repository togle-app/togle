//! What a shell printed last and whether its last command found its port
//! taken. Reading that takes longer than a key, so nothing waits on it.
use super::{Line, Terminals, gate_closed};
use crate::process::ShellRead;
use anyhow::{Context, Result, ensure};
use std::sync::Arc;
use togle_session::{
    Action, Reply,
    shell::{Help, Helped},
};

const GONE: &str = "This terminal is not open any more.";

/// A command for the prompt of a shell, right after its port was checked.
pub(in crate::server) struct Command {
    session: u64,
    line: Arc<Line>,
    revision: u64,
    words: String,
}

/// The slow part of an answer. A command still has to go into its prompt.
pub(in crate::server) enum Found {
    Said(Helped),
    Command(Command),
}

impl Terminals {
    fn shell(&self, session: u64) -> Result<(Arc<Line>, ShellRead)> {
        let rows = self.rows.read().unwrap();
        ensure!(
            !rows.closed && !gate_closed(self.gate.as_deref()),
            "Togle is checking an update. Try again in a moment."
        );
        let row = rows.rows.get(&session).context(GONE)?;
        ensure!(
            row.agent.is_none() && !row.program,
            "An agent runs in this terminal."
        );
        let read = row.line.shell_read(row.pid).context(GONE)?;
        Ok((row.line.clone(), read))
    }

    /// Every terminal of this host, to find the one that runs a program.
    fn lines(&self) -> Vec<(u64, Arc<Line>)> {
        let rows = self.rows.read().unwrap();
        let line = |(id, row): (&u64, &super::Row)| (*id, row.line.clone());
        rows.rows.iter().map(line).collect()
    }

    pub fn look(&self, session: u64, help: Help) -> Result<Found> {
        let lines = self.lines();
        let sessions = |pid| {
            let mut lines = lines.iter();
            lines.find(|(_, line)| line.holds(pid)).map(|(id, _)| *id)
        };
        let (line, shell) = self.shell(session)?;
        Ok(Found::Said(match help {
            Help::Output => Helped::Output(shell.output()?),
            Help::Port => Helped::Port(shell.conflict(&sessions)?),
            Help::Free { number, port } => {
                let (revision, words) = shell.free_port(&sessions, number, port)?;
                return Ok(Found::Command(Command {
                    session,
                    line,
                    revision,
                    words,
                }));
            }
        }))
    }

    /// Puts the command into the prompt. `client` is the window that asks. A
    /// paired device is no window of this computer.
    pub fn type_command(&self, client: Option<u64>, command: Command) -> Result<()> {
        let hold = {
            let rows = self.rows.read().unwrap();
            let row = rows.rows.get(&command.session).context(GONE)?;
            ensure!(!rows.closed && Arc::ptr_eq(&row.line, &command.line), GONE);
            row.hold.clone()
        };
        // Another window can be about to type here.
        let hold = hold.lock().unwrap();
        ensure!(
            hold.owner.is_none_or(|owner| Some(owner) == client),
            "Another window types in this terminal."
        );
        command.line.type_words(command.revision, command.words)
    }

    pub fn shell_request(&self, client: u64, action: Action) -> Result<Reply> {
        let (session, help) = match action {
            Action::ShellOutput { session } => (session, Help::Output),
            Action::PortConflict { session } => (session, Help::Port),
            Action::TypeFreePort {
                session,
                number,
                port,
            } => (session, Help::Free { number, port }),
            _ => anyhow::bail!(GONE),
        };
        Ok(match self.look(session, help)? {
            Found::Said(Helped::Output(output)) => Reply::ShellOutput(output),
            Found::Said(Helped::Port(conflict)) => Reply::PortConflict(conflict),
            Found::Said(Helped::Typed) => Reply::Ok,
            Found::Command(command) => {
                self.type_command(Some(client), command)?;
                Reply::Ok
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{commands, process::Process};
    use anyhow::bail;
    use std::{
        net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
        path::Path,
        time::{Duration, Instant},
    };
    use togle_session::shell::{Conflict, Holder, Offer, Output};

    const PORT: &str = "TOGLE_TEST_LISTENER_PORT";
    const HELPER: &str = "server::terminals::shell::tests::a_small_server";

    /// The program that the shells of the test below start. It says what a
    /// server on Node says when its port is taken.
    #[test]
    #[ignore = "Only the test below starts it"]
    fn a_small_server() {
        let Ok(port) = std::env::var(PORT) else {
            return;
        };
        let port: u16 = port.trim().parse().unwrap();
        let Ok(server) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)) else {
            println!("Error: listen EADDRINUSE: address already in use 127.0.0.1:{port}");
            std::process::exit(1);
        };
        println!("\nPreview server on port {port}");
        let started = Instant::now();
        server.set_nonblocking(true).unwrap();
        while started.elapsed() < Duration::from_secs(300) {
            let _ = server.accept();
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// `dev --port 4000` starts that server.
    fn server_script(folder: &Path) -> Result<&'static str> {
        let program = std::env::current_exe()?;
        let program = program.to_str().context("Test program")?;
        #[cfg(windows)]
        {
            let text = format!(
                "@set {PORT}=%2\r\n@\"{program}\" --exact {HELPER} --ignored --nocapture\r\n"
            );
            std::fs::write(folder.join("dev.cmd"), text)?;
            Ok(".\\dev")
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let text = format!(
                "#!/bin/sh\n{PORT}=$2 exec '{program}' --exact {HELPER} --ignored --nocapture\n"
            );
            let file = folder.join("dev");
            std::fs::write(&file, text)?;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))?;
            Ok("./dev")
        }
    }

    fn wait<T>(what: &str, mut look: impl FnMut() -> Result<Option<T>>) -> Result<T> {
        let started = Instant::now();
        loop {
            if let Some(found) = look()? {
                return Ok(found);
            }
            ensure!(
                started.elapsed() < Duration::from_secs(60),
                "Waited for {what}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn free_port() -> Result<u16> {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        Ok(server.local_addr()?.port())
    }

    fn answers(port: u16) -> bool {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
    }

    /// Ends a server of this test by its number, whatever the test finds.
    struct Server(u32);

    impl Drop for Server {
        fn drop(&mut self) {
            commands::end_tree(self.0, Duration::from_secs(5));
        }
    }

    fn shown(process: &Process) -> Result<String> {
        let screen = process.screen(None, 0)?.context("A renderer")?;
        let frame = screen.frame.context("A picture")?;
        Ok(crate::shell::words(&frame.rows.concat()))
    }

    struct Shell {
        id: u64,
        process: Process,
        _entry: super::super::Entry,
    }

    fn shell(terminals: &Terminals, id: u64, folder: &Path) -> Result<Shell> {
        let (program, args) = crate::server::project_shell();
        let process = Process::spawn(id, program, args, folder.to_owned())?;
        let entry = terminals.enter(&process, None);
        let shell = Shell {
            id,
            process,
            _entry: entry,
        };
        wait("the prompt", || {
            let words = shown(&shell.process)?;
            Ok(words.trim_end().ends_with(['>', '$', '#']).then_some(()))
        })?;
        Ok(shell)
    }

    impl Shell {
        /// One key after the other, as a person types.
        fn keys(&self, words: &str) -> Result<()> {
            for key in words.chars() {
                self.process.send(key.to_string().into_bytes())?;
                std::thread::sleep(Duration::from_millis(4));
            }
            Ok(())
        }

        fn output(&self, terminals: &Terminals) -> Result<Output> {
            let session = self.id;
            match terminals.shell_request(1, Action::ShellOutput { session })? {
                Reply::ShellOutput(output) => Ok(output),
                reply => bail!("{reply:?}"),
            }
        }

        fn conflict(&self, terminals: &Terminals) -> Result<Option<Conflict>> {
            let session = self.id;
            match terminals.shell_request(1, Action::PortConflict { session })? {
                Reply::PortConflict(conflict) => Ok(conflict),
                reply => bail!("{reply:?}"),
            }
        }

        fn take(&self, terminals: &Terminals, number: u64, port: u16) -> Result<()> {
            let session = self.id;
            let action = Action::TypeFreePort {
                session,
                number,
                port,
            };
            terminals.shell_request(1, action).map(|_| ())
        }

        /// What stands behind the last prompt on the screen.
        fn line(&self) -> Result<String> {
            let words = shown(&self.process)?;
            let line = words.rsplit(['>', '$', '#']).next();
            Ok(line.unwrap_or_default().trim().to_owned())
        }
    }

    #[test]
    fn a_real_shell_with_a_taken_port_gets_a_free_one_and_the_first_server_stays() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let folder = tempfile::tempdir()?;
        let dev = server_script(folder.path())?;
        std::fs::write(
            folder.path().join("server.log"),
            "Error: listen EADDRINUSE: address already in use 127.0.0.1:PORT\n",
        )?;
        let terminals = Terminals::default();
        let first = shell(&terminals, 21, folder.path())?;
        let second = shell(&terminals, 22, folder.path())?;
        let busy = free_port()?;
        let run = format!("{dev} --port {busy}");
        first.keys(&format!("{run}\r"))?;
        let server = wait("the first server", || {
            Ok(crate::shell::listener(busy).filter(|_| answers(busy)))
        })?;
        let server = Server(server);
        assert_eq!(first.conflict(&terminals)?, None);

        second.keys(&format!("{run}\r"))?;
        let conflict = wait("the conflict", || second.conflict(&terminals))?;
        assert_eq!(
            (conflict.port, &conflict.holder),
            (busy, &Holder::Session(21))
        );
        let Offer::Command { port, command } = conflict.offer.clone() else {
            bail!("{conflict:?}");
        };
        assert!(port > busy && !answers(port));
        assert_eq!(command, format!("{dev} --port {port}"));
        // The same output as words for an agent.
        let output = second.output(&terminals)?;
        assert_eq!(output.command.as_deref(), Some(run.as_str()));
        assert!(output.lines.iter().any(|line| line.contains("EADDRINUSE")));
        assert!(!output.cut);

        // Words that only look like that error change nothing.
        let show = if cfg!(windows) { "Get-Content" } else { "cat" };
        let log = folder.path().join("server.log");
        let text = std::fs::read_to_string(&log)?.replace("PORT", &busy.to_string());
        std::fs::write(&log, text)?;
        second.keys(&format!("{show} server.log\r"))?;
        wait("the log", || {
            let output = second.output(&terminals)?;
            let shown = output.command.is_some_and(|words| words.starts_with(show));
            // Togle notes a command only when its prompt is there.
            let prompt = second.line()?.is_empty();
            Ok((shown && prompt && !output.lines.is_empty()).then_some(()))
        })?;
        assert_eq!(second.conflict(&terminals)?, None);

        // Nothing goes into a prompt with words of the person.
        second.keys(&format!("{run}\r"))?;
        let conflict = wait("the conflict again", || second.conflict(&terminals))?;
        let Offer::Command { port, command } = conflict.offer.clone() else {
            bail!("{conflict:?}");
        };
        second.keys("abc")?;
        let refused = second.take(&terminals, conflict.number, port).unwrap_err();
        assert!(refused.to_string().contains("You have typed"), "{refused}");
        second.keys("\u{3}")?;
        let after = wait("the prompt after Ctrl+C", || {
            Ok(second
                .line()?
                .is_empty()
                .then_some(second.conflict(&terminals)?))
        })?;
        assert_eq!(after.map(|found| found.number), Some(conflict.number));
        let refused = second.take(&terminals, conflict.number + 1, port);
        assert!(refused.is_err());
        // A window here has the keyboard, so a paired device types nothing.
        second._entry.hold().take(7)?;
        let number = conflict.number;
        let checked = wait("a checked command", || {
            Ok(match terminals.look(22, Help::Free { number, port }) {
                Ok(Found::Command(command)) => Some(command),
                _ => None,
            })
        })?;
        let refused = terminals.type_command(None, checked).unwrap_err();
        assert!(refused.to_string().contains("Another window"), "{refused}");
        assert_eq!(second.line()?, "");
        *second._entry.hold() = Default::default();
        wait("a quiet terminal", || {
            Ok(second.take(&terminals, conflict.number, port).ok())
        })?;
        wait("the command in the prompt", || {
            Ok((second.line()? == command).then_some(()))
        })?;
        std::thread::sleep(Duration::from_millis(500));
        assert!(!answers(port), "It starts only with Enter");
        second.keys("\r")?;
        let other = wait("the second server", || {
            Ok(crate::shell::listener(port).filter(|_| answers(port)))
        })?;
        let other = Server(other);
        assert!(answers(busy), "The first server still runs");
        assert_ne!(server.0, other.0);
        assert_eq!(crate::shell::listener(busy), Some(server.0));

        // Once the first server is gone there is no conflict to solve.
        drop(other);
        wait("the end of the second server", || {
            Ok((!answers(port)).then_some(()))
        })?;
        drop(server);
        wait("the end of the first server", || {
            Ok((!answers(busy)).then_some(()))
        })?;
        assert_eq!(second.conflict(&terminals)?, None);
        Ok(())
    }
}
