//! A pretend Claude Code for tests. It draws the same input box as the real
//! one, and it keeps what is typed and what Enter sends.
use super::{prompt::Prompt, *};
use crate::process::Stage;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use togle_session::{Cell, CellStyle, Frame};

const WIDTH: usize = 72;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Idle,
    Working,
    /// A question takes the place of the box.
    Asking,
}

#[derive(Default)]
pub(crate) struct Script {
    codex: bool,
    pub mode: Mode,
    /// What stands in the box.
    pub typed: String,
    /// What Enter sent, oldest first.
    pub sent: Vec<String>,
    /// How often Escape was pressed.
    pub stops: usize,
    /// A question comes up as soon as something is typed.
    pub asks_next: bool,
    /// The box never shows what is typed.
    pub blind: bool,
    /// Escape does not end the turn.
    pub stubborn: bool,
    /// Paired devices without access.
    pub lost: Vec<String>,
    /// Devices in the group of another Togle service.
    pub apart: Vec<String>,
    /// Nobody can tell who has access.
    pub unsure: bool,
}

/// The program itself: what it draws, and what someone typed into it.
pub(crate) struct Program {
    script: Arc<Mutex<Script>>,
    stage: Stage,
    pub root: tempfile::TempDir,
}

/// The program with the host's record of it.
pub(crate) struct Cli {
    pub journal: Journal,
    pub program: Program,
    pub(super) requests: Arc<super::requests::Requests>,
}

impl Program {
    pub fn end(&self) {
        self.stage.end();
    }

    /// Its screen does not come until this value goes away.
    pub fn hold(&self) -> std::sync::MutexGuard<'_, Frame> {
        self.stage.hold()
    }

    /// Changes what the program does, and draws it again.
    pub fn act(&self, change: impl FnOnce(&mut Script)) {
        let mut script = self.script.lock().unwrap();
        change(&mut script);
        self.stage.show(script.frame());
    }

    pub fn see<T>(&self, read: impl FnOnce(&Script) -> T) -> T {
        read(&self.script.lock().unwrap())
    }

    pub fn sent(&self) -> Vec<String> {
        self.see(|script| script.sent.clone())
    }

    /// Waits until the program did something with what was typed.
    pub fn until(&self, done: impl Fn(&Script) -> bool) {
        let start = Instant::now();
        while !self.see(&done) {
            let took = start.elapsed().as_secs();
            assert!(
                took < 5,
                "The program did nothing. It got {:?}",
                self.sent()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Journal {
    /// Restore the saved keyboard queue while keeping a test PTY attached.
    #[cfg(feature = "geni-api")]
    pub(crate) fn restore_test_queue(&self) {
        let mut state = self.state.lock().unwrap();
        state.hold = super::queue::Hold::kept(&state.archive);
        assert!(state.hold.paused());
    }

    /// The program goes on like this for some seconds.
    pub(crate) fn stays(&self) {
        self.chat();
        let mut state = self.state.lock().unwrap();
        state.evidence.age(Duration::from_secs(5));
        drop(state);
        self.chat();
    }

    /// The host looks at what waits, now and some seconds later.
    pub(crate) fn later(&self, seconds: u64) {
        if let Some(waiting) = self.due_after(seconds) {
            waiting.release();
        }
    }

    /// What goes in some seconds later, before it does.
    pub(crate) fn due_after(&self, seconds: u64) -> Option<Outgoing> {
        self.pass_on();
        let by = Duration::from_secs(seconds);
        let mut state = self.state.lock().unwrap();
        state.hold.age(by);
        state.idle = state.idle.and_then(|at| at.checked_sub(by));
        drop(state);
        self.advance()
    }

    pub(crate) fn pass_on(&self) {
        if let Some(waiting) = self.advance() {
            waiting.release();
        }
    }
}

impl Cli {
    pub fn new(mode: Mode) -> Self {
        let root = tempfile::tempdir().unwrap();
        let archive: Archive = serde_json::from_value(serde_json::json!({
            "session": {"id": 7, "pid": 21, "folder": root.path(),
                "cli": {"provider": "claude", "name": "Test", "id": "test"}},
            "draft": {"text": "", "version": 0},
            "messages": [], "queue": [], "next": 0
        }))
        .unwrap();
        Self::with(root, archive, mode)
    }

    /// The host starts again with what it saved.
    pub fn restarted(self) -> Self {
        let saved = self.journal.state.lock().unwrap().archive.clone();
        Self::with(self.program.root, saved, Mode::Idle)
    }

    pub fn stays(&self) {
        self.journal.stays();
    }

    /// Use the normal journal checks and checkpoint, replacing just the
    /// spawned process with an in-memory editor.
    #[cfg(feature = "geni-api")]
    pub(crate) fn reopen_codex(root: &Path, id: u64, pid: u32) -> Result<Self> {
        let old = archive(root, id)?;
        let start = old.empty_start.clone().context("No checkpoint")?;
        let profile = old.reopen(root, &start, |_, _| Ok(()))?;
        let mut session = old.session.clone();
        session.pid = pid;
        session.ended = false;
        session.cli = Some(profile);
        session.can_resume = false;
        session.queued_start = false;
        session.label = None;
        let record = Archive::launched(&mut session, Some(old), None, Some(&start))?;
        let path = history::path(root, id);
        persist(&path, &record)?;
        let cli = Self::with(tempfile::tempdir()?, record, Mode::Idle);
        cli.journal
            .keep_tools(Some(tools::Tools::scripted(cli.program.root.path())));
        let mut state = cli.journal.state.lock().unwrap();
        state.empty_start = Some(start);
        state.path = path;
        drop(state);
        Ok(cli)
    }

    /// The terminal that it runs in.
    pub fn terminal(&self) -> crate::process::Process {
        crate::process::Process::of(&self.journal.port, self.journal.session.clone())
    }

    /// Paired devices have the rights that `senders` finds.
    #[cfg(feature = "reach-setup")]
    pub fn for_devices(mode: Mode, senders: super::Senders) -> Self {
        let mut cli = Self::new(mode);
        let bound = Arc::get_mut(&mut cli.journal.bound).unwrap();
        bound.senders = OnceLock::from(senders);
        cli
    }

    fn with(root: tempfile::TempDir, archive: Archive, mode: Mode) -> Self {
        let script = Script {
            codex: archive
                .session
                .cli
                .as_ref()
                .is_some_and(|cli| cli.provider == Provider::Codex),
            mode,
            ..Script::default()
        };
        let (stage, port, typed) = Stage::new(script.frame());
        let script = Arc::new(Mutex::new(script));
        let (own, screen) = (script.clone(), stage.clone());
        std::thread::spawn(move || {
            for keys in typed {
                let mut script = own.lock().unwrap();
                script.take(&keys);
                screen.show(script.frame());
            }
        });
        let session = archive.session.clone();
        let path = root.path().join("7.json");
        let last = archive.next_review;
        let requests = Arc::new(super::requests::Requests::new(last, true));
        let journal = Journal::bound(
            session,
            0,
            port,
            State::new(path, archive, requests.clone()),
            requests.clone(),
            None,
        );
        let known = script.clone();
        journal.asks_first(Box::new(move |rows| {
            let script = known.lock().unwrap();
            ensure!(!script.unsure, "The list of devices is not readable");
            let lost = |row: &&&QueuedMessage| {
                row.asked_by()
                    .any(|(device, _)| script.lost.iter().any(|gone| gone == device))
            };
            let apart = |row: &&&QueuedMessage| {
                row.asked_by()
                    .any(|(device, _)| script.apart.iter().any(|other| other == device))
            };
            Ok(super::queue::Refused {
                ended: rows.iter().filter(lost).map(|row| row.id).collect(),
                apart: rows.iter().filter(apart).map(|row| row.id).collect(),
            })
        }));
        // A turn that Togle never saw is not one that it can stop.
        journal.chat();
        let program = Program {
            script,
            stage,
            root,
        };
        Self {
            journal,
            program,
            requests,
        }
    }

    /// Changes what the program does. The host sees it at once.
    pub fn act(&self, change: impl FnOnce(&mut Script)) {
        self.program.act(change);
        self.stays();
    }

    pub fn see<T>(&self, read: impl FnOnce(&Script) -> T) -> T {
        self.program.see(read)
    }

    pub fn sent(&self) -> Vec<String> {
        self.program.sent()
    }

    pub fn until(&self, done: impl Fn(&Script) -> bool) {
        self.program.until(done);
        self.stays();
    }

    pub fn later(&self, seconds: u64) {
        self.journal.later(seconds);
    }

    pub fn escape_in_terminal(&self) {
        self.program.stage.interrupted();
    }

    pub fn end(&self) {
        self.program.stage.end();
    }

    pub fn fail(&self, code: u32) {
        self.program.stage.fail(code);
    }

    /// The program's own record shows what it was sent.
    pub fn recorded(&self) {
        let mut state = self.journal.state.lock().unwrap();
        for row in &mut state.archive.messages {
            if row.user {
                row.meta.delivery = Some(togle_session::ChatDelivery::Delivered);
            }
        }
    }

    pub fn queued(&self) -> Vec<String> {
        let chat = self.journal.chat();
        chat.queued.into_iter().map(|row| row.text).collect()
    }
}

impl Script {
    fn take(&mut self, keys: &[u8]) {
        let text = String::from_utf8(keys.to_vec()).unwrap();
        if text == "\x1b" {
            self.stops += 1;
            if !self.stubborn {
                self.mode = Mode::Idle;
            }
            return;
        }
        let mut rest = text.as_str();
        while let Some(paste) = rest.strip_prefix("\x1b[200~") {
            let (words, after) = paste.split_once("\x1b[201~").unwrap();
            if self.mode != Mode::Asking && !self.blind {
                self.typed.push_str(words);
            }
            if std::mem::take(&mut self.asks_next) {
                self.mode = Mode::Asking;
            }
            rest = after;
        }
        match rest {
            "\r" if self.mode == Mode::Asking => self.sent.push("an answer".into()),
            "\r" if !self.typed.is_empty() => {
                self.sent.push(std::mem::take(&mut self.typed));
                self.mode = Mode::Working;
            }
            "\r" | "" => {}
            other => self.typed.push_str(other),
        }
    }

    fn frame(&self) -> Frame {
        if self.codex && self.mode == Mode::Idle {
            let mut frame = screen(&format!(
                "{0}\n\u{203a} {1}\n{0}\n  gpt-5.1-codex default \u{b7} Project",
                "\u{2500}".repeat(WIDTH - 2),
                self.typed
            ));
            frame.cursor = Some(((2 + self.typed.len()) as u16, 1));
            return frame;
        }
        let rule = "─".repeat(WIDTH - 2);
        let mut rows = vec![plain("❯ An earlier message"), plain("● An earlier answer")];
        let mut cursor;
        if self.mode == Mode::Asking {
            rows.push(plain(" Do you want to proceed?"));
            rows.push(plain(" ❯ 1. Yes"));
            rows.push(plain("   2. No"));
            rows.push(plain(" Esc to cancel · Enter to confirm"));
            cursor = (3, 3);
        } else {
            rows.push(plain(&rule));
            cursor = (2, rows.len() as u16);
            if self.typed.is_empty() {
                let mut hint = plain("❯ Try \"fix the tests\"");
                for cell in &mut hint[2..] {
                    cell.style.flags = CellStyle::FAINT;
                }
                rows.push(hint);
            } else {
                let mut mark = "❯ ";
                for line in self.typed.lines() {
                    // It stands behind the last word.
                    let end = (2 + line.chars().count()).min(WIDTH - 1);
                    cursor = (end as u16, rows.len() as u16);
                    rows.push(plain(&format!("{mark}{line}")));
                    mark = "  ";
                }
            }
            rows.push(plain(&rule));
            let busy = if self.mode == Mode::Working {
                " · esc to interrupt"
            } else {
                ""
            };
            rows.push(plain(&format!(
                "  ⏵⏵ accept edits on (shift+tab to cycle){busy}"
            )));
        }
        Frame {
            rows,
            background: Default::default(),
            cursor: Some(cursor),
        }
    }
}

/// Builds the terminal program of the live tests into this folder.
pub(crate) fn terminal_agent(folder: &Path) -> Result<PathBuf> {
    let program = folder.join(format!("agent{}", std::env::consts::EXE_SUFFIX));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/terminal-agent.rs");
    let built = std::process::Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into()))
        .arg("--edition=2024")
        .arg(source)
        .arg("-o")
        .arg(&program)
        .status()?;
    ensure!(built.success(), "Could not build the test agent");
    Ok(program)
}

/// A screen with these words and nothing else.
pub(crate) fn screen(words: &str) -> Frame {
    Frame {
        rows: words.lines().map(plain).collect(),
        background: Default::default(),
        cursor: None,
    }
}

fn plain(line: &str) -> Vec<Cell> {
    let mut cells: Vec<_> = line
        .chars()
        .map(|letter| Cell {
            style: CellStyle::default(),
            text: letter.to_string(),
            foreground: Default::default(),
            background: Default::default(),
            selected: false,
        })
        .collect();
    let blank = Cell {
        style: CellStyle::default(),
        text: String::new(),
        foreground: Default::default(),
        background: Default::default(),
        selected: false,
    };
    cells.resize(cells.len().max(WIDTH), blank);
    cells
}

#[test]
fn the_pretend_program_looks_like_the_real_one() {
    for (mode, status) in [
        (Mode::Idle, Prompt::Ready),
        (Mode::Working, Prompt::Working),
        (Mode::Asking, Prompt::Waiting),
    ] {
        let cli = Cli::new(mode);
        let state = cli.journal.state.lock().unwrap();
        assert_eq!(state.status, status);
        assert_eq!(state.open, mode != Mode::Asking);
    }
}
