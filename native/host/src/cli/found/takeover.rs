//! Someone has a conversation open in a terminal and wants it here. That
//! Claude Code ends, and Togle opens the same conversation.
use super::{ELSEWHERE, open};
use crate::commands;
use anyhow::{Result, ensure};
use std::{path::Path, time::Duration};
use togle_session::{Outside, Provider};

/// How long the program can take to close.
const CLOSES: Duration = Duration::from_secs(5);
/// What decides how a Claude Code works.
const MODES: [&str; 3] = ["--model", "--permission-mode", "--effort"];
const SKIPS: &str = "--dangerously-skip-permissions";

/// The program in the terminal.
pub(crate) struct Takeover {
    pid: u32,
    began: Option<u64>,
    #[cfg(feature = "reach-setup")]
    pub working: bool,
    /// It asks something, or a command that it started still runs.
    #[cfg(feature = "reach-setup")]
    pub busy: bool,
    pub thread: String,
    /// Togle starts Claude Code the way the person had started it.
    pub flags: Vec<String>,
}

impl Takeover {
    /// `None` when nothing has to end: nobody has the conversation open any
    /// more, or it runs in the background, where Togle opens its screen.
    pub fn find(home: &Path, provider: Provider, thread: &str) -> Result<Option<Self>> {
        let open = open::now(home, provider, thread);
        let Some(open) = open.filter(|open| open.job.is_none()) else {
            return Ok(None);
        };
        let terminal = open.how == Outside::Terminal && provider == Provider::Claude;
        ensure!(terminal, ELSEWHERE);
        let began = open::alive(open.pid);
        let words = commands::words(open.pid).unwrap_or_default();
        ensure!(
            words.iter().any(|word| claude(word)),
            "That program is not Claude Code any more, so it was left alone."
        );
        Ok(Some(Self {
            pid: open.pid,
            began,
            #[cfg(feature = "reach-setup")]
            working: open.working,
            #[cfg(feature = "reach-setup")]
            busy: open.waiting || open.commands,
            thread: thread.to_owned(),
            flags: carried(&words),
        }))
    }

    /// The same words, but Claude Code asks before it acts: a device far away
    /// takes over the conversation, not the freedom somebody gave it here.
    #[cfg(feature = "reach-setup")]
    pub fn flags_for_device(&self) -> Vec<String> {
        let mut flags = Vec::new();
        let mut words = self.flags.iter();
        while let Some(word) = words.next() {
            match word.as_str() {
                "--dangerously-skip-permissions" => {}
                "--permission-mode" => {
                    words.next();
                }
                _ => flags.push(word.clone()),
            }
        }
        flags.extend(["--permission-mode", "default"].map(str::to_owned));
        flags
    }

    /// Which program it is, and what somebody saw it do.
    #[cfg(feature = "reach-setup")]
    pub fn seen(&self) -> (u32, Option<u64>, bool) {
        (self.pid, self.began, self.working)
    }

    /// Ends the program with everything it started.
    pub fn end(&self) -> Result<()> {
        // It can have closed by itself, and its number can be another's now.
        if open::alive(self.pid) != self.began {
            return Ok(());
        }
        ensure!(
            commands::end_tree(self.pid, CLOSES),
            "Claude Code did not close. Close it in its terminal and try again."
        );
        Ok(())
    }
}

fn claude(word: &str) -> bool {
    word.to_ascii_lowercase().contains("claude")
}

/// The model, effort and permission mode. Only plain values count, such as
/// `opus`, `plan` and `sonnet[1m]`.
fn carried(words: &[String]) -> Vec<String> {
    let plain = |value: &&str| {
        let letter = |byte: u8| byte.is_ascii_alphanumeric() || b"_.:[]-".contains(&byte);
        !value.is_empty() && value.bytes().all(letter)
    };
    let mut flags = Vec::new();
    let mut words = words.iter().map(String::as_str);
    while let Some(word) = words.next() {
        let (name, value) = word
            .split_once('=')
            .map_or((word, None), |(name, value)| (name, Some(value)));
        if word == SKIPS {
            flags.push(word.to_owned());
        } else if MODES.contains(&name)
            && let Some(value) = value.or_else(|| words.next()).filter(plain)
        {
            flags.extend([name.to_owned(), value.to_owned()]);
        }
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        process::{Child, Command},
        thread::sleep,
        time::Instant,
    };

    const ONE: &str = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";

    struct Fixture(Child);

    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Ok(None) = self.0.try_wait() {
                commands::end_tree(self.0.id(), CLOSES);
            }
            let _ = self.0.wait();
        }
    }

    /// A program that only waits. It starts another one, as Claude Code does.
    fn waits(folder: &Path, name: &str) -> Fixture {
        #[cfg(windows)]
        let mut program = {
            use std::os::windows::process::CommandExt;
            let copy = folder.join(format!("{name}.exe"));
            let shell = std::env::var_os("ComSpec").unwrap();
            std::fs::copy(shell, &copy).unwrap();
            let mut program = Command::new(copy);
            program.raw_arg("/d /c ping -n 60 127.0.0.1 >nul & rem --model opus --effort=high");
            program
        };
        #[cfg(unix)]
        let mut program = {
            // macOS can kill a relocated system binary before it runs.
            // Give the shell the fixture's name as the script's $0.
            let mut program = Command::new("/bin/sh");
            program.current_dir(folder);
            program.args([
                "-c",
                "sleep 60; true",
                name,
                "--model",
                "opus",
                "--effort=high",
            ]);
            program
        };
        let child = Fixture(program.spawn().unwrap());
        let limit = Instant::now() + Duration::from_secs(20);
        while !commands::has_started(child.0.id()) {
            assert!(Instant::now() < limit, "the pretend program did not start");
            sleep(Duration::from_millis(50));
        }
        child
    }

    fn note(home: &Path, pid: u32, entrypoint: &str) {
        let notes = home.join("sessions");
        std::fs::create_dir_all(&notes).unwrap();
        let row = json!({"pid": pid, "sessionId": ONE, "kind": "interactive",
            "entrypoint": entrypoint, "startedAt": u64::MAX / 2});
        std::fs::write(notes.join(format!("{pid}.json")), row.to_string()).unwrap();
    }

    fn find(home: &Path) -> Result<Option<Takeover>> {
        Takeover::find(home, Provider::Claude, ONE)
    }

    #[test]
    fn a_conversation_moves_here_the_way_it_was_started() -> Result<()> {
        let home = tempfile::tempdir()?;
        assert!(find(home.path())?.is_none(), "nobody has it open");
        let mut program = waits(home.path(), "claude");
        note(home.path(), program.0.id(), "cli");
        let terminal = find(home.path())?.expect("the program in the terminal");
        assert_eq!(terminal.flags, ["--model", "opus", "--effort", "high"]);
        // The other end of the pipe: whoever started it learns that it ended.
        let ended = std::thread::spawn(move || program.0.wait());
        terminal.end()?;
        assert!(!ended.join().unwrap()?.success());
        assert!(find(home.path())?.is_none());
        terminal.end()?;
        Ok(())
    }

    #[test]
    fn a_program_that_is_not_claude_stays_open() -> Result<()> {
        let home = tempfile::tempdir()?;
        let mut program = waits(home.path(), "garden");
        note(home.path(), program.0.id(), "cli");
        let refused = find(home.path()).err().expect("it was left alone");
        assert!(refused.to_string().contains("left alone"), "{refused}");
        // A conversation in the window of an editor is not ended from here.
        note(home.path(), program.0.id(), "claude-vscode");
        assert_eq!(find(home.path()).err().unwrap().to_string(), ELSEWHERE);
        assert!(program.0.try_wait()?.is_none(), "the program still runs");
        assert!(commands::end_tree(program.0.id(), CLOSES) || program.0.wait().is_ok());
        Ok(())
    }

    #[cfg(feature = "reach-setup")]
    #[test]
    fn a_device_takes_over_the_model_but_not_the_permissions() {
        let flags = |words: &str| {
            let terminal = Takeover {
                pid: 7,
                began: None,
                working: false,
                busy: false,
                thread: ONE.to_owned(),
                flags: words.split_whitespace().map(str::to_owned).collect(),
            };
            terminal.flags_for_device().join(" ")
        };
        const ASKS: &str = "--permission-mode default";
        assert_eq!(flags(""), ASKS);
        assert_eq!(flags(SKIPS), ASKS);
        assert_eq!(
            flags("--model opus --permission-mode bypassPermissions --effort high"),
            format!("--model opus --effort high {ASKS}")
        );
    }

    #[test]
    fn only_plain_values_of_known_flags_are_carried_over() {
        let flags = |line: &str| {
            let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
            carried(&words).join(" ")
        };
        assert_eq!(
            flags("claude --resume abc --model sonnet[1m] --permission-mode=plan"),
            "--model sonnet[1m] --permission-mode plan"
        );
        assert_eq!(flags(&format!("claude {SKIPS} -p hello")), SKIPS);
        assert_eq!(flags("claude --model $(rm) --settings /etc/x --model"), "");
    }
}
