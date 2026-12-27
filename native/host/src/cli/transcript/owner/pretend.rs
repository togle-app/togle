//! Other programs that lock files the way Codex does, for tests.
use super::Program;
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

/// Set for the program that these tests start: the folder of the locks.
const PROGRAM: &str = "TOGLE_TEST_LOCK_FOLDER";

pub(in crate::cli) fn id(number: u32) -> String {
    format!("01234567-89ab-cdef-0123-{number:012}")
}

pub(in crate::cli) fn file(folder: &Path, number: u32) -> PathBuf {
    folder.join(format!("{}.lock", id(number)))
}

/// Another program that locks files the way Codex does.
pub(in crate::cli) struct Agent {
    pub child: Child,
    tell: ChildStdin,
    says: BufReader<ChildStdout>,
}

impl Agent {
    pub fn new(folder: &Path) -> Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "cli::transcript::owner::pretend::a_program_that_locks_what_it_is_told",
                "--nocapture",
            ])
            .env(PROGRAM, folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let tell = child.stdin.take().context("no input")?;
        let says = BufReader::new(child.stdout.take().context("no output")?);
        let mut agent = Self { child, tell, says };
        agent.act("ready", 0)?;
        Ok(agent)
    }

    pub fn act(&mut self, what: &str, number: u32) -> Result<()> {
        writeln!(self.tell, "{what} {number}")?;
        let mut line = String::new();
        while self.says.read_line(&mut line)? > 0 {
            if line.contains(&format!("done {what} {number}")) {
                return Ok(());
            }
            line.clear();
        }
        anyhow::bail!("The program ended")
    }

    pub fn program(&self) -> Program {
        Program::running(self.child.id()).unwrap()
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_program_that_locks_what_it_is_told() -> Result<()> {
    let Some(folder) = std::env::var_os(PROGRAM) else {
        return Ok(());
    };
    let folder = PathBuf::from(folder);
    let mut open: HashMap<u32, File> = HashMap::new();
    for line in std::io::stdin().lines() {
        let line = line?;
        let (what, number) = line.split_once(' ').context("no number")?;
        let number: u32 = number.parse()?;
        match what {
            "lock" | "open" => {
                let mut options = File::options();
                let options = options.read(true).write(true).create(true).truncate(false);
                let file = options.open(file(&folder, number))?;
                if what == "lock" {
                    file.try_lock()?;
                }
                open.insert(number, file);
            }
            "free" => drop(open.remove(&number)),
            _ => {}
        }
        // The harness keeps what `println!` writes.
        writeln!(std::io::stdout(), "done {what} {number}")?;
    }
    Ok(())
}
