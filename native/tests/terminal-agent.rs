//! A standalone terminal program for the host and paired-device rehearsals.
//! Compile with rustc. No provider, credentials, network or protocol adapter.
//!
//! At its prompt it writes down each line. These lines do more:
//! `trust` asks a question, `exit` ends the program, and
//! `__fixture_progress__` starts a turn. In a turn it shows its own box, takes
//! words, and stops at Escape (Ctrl+C for Hermes) or `__fixture_finished__`.
use std::{
    collections::VecDeque,
    env, fs,
    io::{self, BufRead, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

const QUESTION: &str = "Do you trust this folder? Enter to confirm";

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let homes: Vec<_> = ["CODEX_HOME", "CLAUDE_CONFIG_DIR", "HERMES_HOME"]
        .iter()
        .filter_map(|&variable| env::var_os(variable).map(|path| (variable, PathBuf::from(path))))
        .collect();
    assert_eq!(homes.len(), 1, "Exactly one CLI configuration directory");
    let (name, home) = &homes[0];
    assert!(
        home.join("togle-profile.json").is_file(),
        "Expected a disposable Togle profile"
    );
    assert!(env::var_os("ANTHROPIC_API_KEY").is_none());
    assert!(env::var_os("OPENAI_API_KEY").is_none());
    assert!(env::var_os("HERMES_YOLO_MODE").is_none());
    if *name == "CLAUDE_CONFIG_DIR" && args == ["auth", "status", "--json"] {
        assert_eq!(home.canonicalize()?, env::current_dir()?.canonicalize()?);
        print!("{}", fs::read_to_string(home.join("fixture-status.json"))?);
        return Ok(());
    }
    let id = std::process::id();
    let log = home.join(format!("fixture-{id}.txt"));
    let mut record = fs::File::create_new(&log)?;
    writeln!(record, "{}", env::current_dir()?.display())?;
    writeln!(record, "{name}")?;
    writeln!(record, "{}", args.join(" "))?;
    if !io::stdin().is_terminal() {
        return batch(name, home, &args, &log, record);
    }
    assert!(io::stdout().is_terminal());
    let marker = match *name {
        "CODEX_HOME" => {
            assert!(args == ["--no-daemon"] || args.get(1).is_some_and(|arg| arg == "resume"));
            "›"
        }
        "CLAUDE_CONFIG_DIR" => {
            assert_eq!(args.len(), 2);
            assert!(matches!(args[0].as_str(), "--session-id" | "--resume"));
            assert_eq!(args[1].len(), 36);
            "❯"
        }
        "HERMES_HOME" => {
            if args[0] == "chat" {
                assert_eq!(&args[..3], ["chat", "--tui", "-c"]);
                assert!(args[3].starts_with("Togle-"));
                assert_eq!(&args[4..], ["--create-if-missing", "--no-restore-cwd"]);
            } else {
                assert_eq!(&args[..2], ["--tui", "--resume"]);
                assert_eq!(args[2], "20261221_205059_389fe2");
                assert_eq!(&args[3..], ["--no-restore-cwd"]);
            }
            "❯"
        }
        _ => unreachable!(),
    };
    // The transcript rehearsal holds the same per-thread writer file that
    // the host uses to identify a live Codex terminal. Keep it open on the
    // actual child PID for the entire run, even while the prompt is held.
    let marker_file = home.join("fixture-writer");
    let _writer = if *name == "CODEX_HOME" && marker_file.is_file() {
        let thread = fs::read_to_string(marker_file)?;
        assert_eq!(thread.len(), 36);
        assert!(thread.bytes().all(|c| c == b'-' || c.is_ascii_hexdigit()));
        let locks = home.join("thread-writer-locks");
        fs::create_dir_all(&locks)?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let file = options.open(locks.join(format!("{thread}.lock")))?;
        file.lock()?;
        Some(file)
    } else {
        None
    };
    let hermes = *name == "HERMES_HOME";
    // Cooked Windows console input discards embedded LF in a paste.
    // Use the same input mode as the interactive CLI.
    let raw = hermes || cfg!(windows);
    if raw {
        input_mode(Mode::Keys)?;
    }
    let hold = home.join("fixture-hold-prompt");
    for _ in 0..1_200 {
        if !hold.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    println!("Terminal ready {name} PID {id}");
    let mut agent = Agent {
        keys: Keys::listen(),
        record,
        marker,
        hermes,
        raw,
    };
    loop {
        if hermes {
            println!("\r ─ ready │ test model");
        }
        print!("\r{marker} ");
        io::stdout().flush()?;
        let Some(line) = agent.line(marker)? else {
            return Ok(());
        };
        let value = line.trim_end();
        if value == "__fixture_progress__" {
            if !agent.turn()? {
                return Ok(());
            }
            continue;
        }
        writeln!(agent.record, "{value}")?;
        if matches!(value, "exit" | "/exit") {
            if hermes && args[0] == "chat" {
                let title = &args[3];
                let id = "20261221_205059_389fe2";
                println!("\r\nResume this session with:\n  hermes --tui --resume {id}");
                println!("  hermes --tui -c \"{title}\"\n");
                println!("Session:        {id}\nTitle:          {title}\nMessages:       2");
            }
            return Ok(());
        }
        if value == "trust" {
            if !agent.question()? {
                return Ok(());
            }
            // A TUI replaces the choice with its editor after the operator answers.
            print!("\x1b[2J\x1b[H");
        } else {
            println!("\rCLI received {value}");
        }
    }
}

/// A scheduled job starts the program without a terminal.
fn batch(
    name: &str,
    home: &Path,
    args: &[String],
    log: &Path,
    mut record: fs::File,
) -> io::Result<()> {
    assert!(!io::stdout().is_terminal());
    match name {
        "HERMES_HOME" => assert_eq!(
            args,
            ["chat", "--query-file", "-", "--oneshot", "--source", "tool"]
        ),
        "CLAUDE_CONFIG_DIR" => assert_eq!(args, ["--print", "--output-format", "text"]),
        _ => assert_eq!(args.first().unwrap(), "exec"),
    }
    let mut prompt = String::new();
    io::stdin().read_to_string(&mut prompt)?;
    writeln!(record, "{prompt}")?;
    if let (Some(node), Some(script)) = (
        env::var_os("TOGLE_TEST_NODE"),
        env::var_os("TOGLE_TEST_BATCH_RESPONSE"),
    ) {
        let status = std::process::Command::new(node)
            .arg(script)
            .arg(name)
            .arg(log)
            .env_remove("NODE_OPTIONS")
            .status()?;
        assert!(status.success());
    } else if let Ok(reply) = fs::read_to_string(home.join("fixture-report.txt")) {
        print!("{reply}");
    } else {
        println!("Scheduled response");
    }
    Ok(())
}

struct Agent {
    keys: Keys,
    /// What came in, one line each, for the test to read.
    record: fs::File,
    marker: &'static str,
    hermes: bool,
    /// The program draws what is typed. Otherwise the terminal does.
    raw: bool,
}

impl Agent {
    /// The next line, or nothing when the terminal is gone.
    fn line(&mut self, marker: &str) -> io::Result<Option<String>> {
        let mut typed = Vec::new();
        while let Some(key) = self.keys.key() {
            match key {
                Key::Enter => {
                    if self.raw {
                        println!("\r");
                    }
                    return Ok(Some(text(&typed)?));
                }
                Key::Erase => erase(&mut typed),
                Key::Text(bytes) => typed.extend(bytes),
                // The real programs open a menu, or end.
                Key::Escape | Key::Interrupt => writeln!(self.record, "Escape at the prompt")?,
            }
            if self.raw && self.keys.rest() {
                print!("\r\x1b[2K{marker} {}", String::from_utf8_lossy(&typed));
                io::stdout().flush()?;
            }
        }
        Ok(None)
    }

    /// Asks something and waits for the answer. False when the terminal is gone.
    fn question(&mut self) -> io::Result<bool> {
        print!("\r{QUESTION}");
        io::stdout().flush()?;
        let Some(answer) = self.line(QUESTION)? else {
            return Ok(false);
        };
        writeln!(self.record, "confirmation {}", answer.trim_end())?;
        Ok(true)
    }

    /// Lets a review hold a real working screen for as long as it needs. Only
    /// the test ends the turn, or the key that stops the agent.
    fn turn(&mut self) -> io::Result<bool> {
        input_mode(Mode::EveryKey)?;
        let mut said: Vec<String> = Vec::new();
        let mut typed = Vec::new();
        self.draw(&said, &typed)?;
        let ended = loop {
            let Some(key) = self.keys.key() else {
                return Ok(false);
            };
            match key {
                Key::Text(bytes) => typed.extend(bytes),
                Key::Erase => erase(&mut typed),
                Key::Enter if text(&typed)?.trim().is_empty() => typed.clear(),
                Key::Enter => {
                    let line = text(&std::mem::take(&mut typed))?.trim_end().to_owned();
                    if line == "__fixture_finished__" {
                        break "";
                    }
                    writeln!(self.record, "{line}")?;
                    if line == "trust" {
                        // The question takes the place of the box.
                        print!("\x1b[2J\x1b[H");
                        let raw = std::mem::replace(&mut self.raw, true);
                        let answered = self.question()?;
                        self.raw = raw;
                        if !answered {
                            return Ok(false);
                        }
                    } else {
                        said.push(line);
                    }
                }
                Key::Escape if self.hermes => continue,
                Key::Interrupt if !self.hermes => continue,
                Key::Escape | Key::Interrupt => {
                    writeln!(self.record, "interrupted")?;
                    break "Interrupted\r\n";
                }
            }
            if self.keys.rest() {
                self.draw(&said, &typed)?;
            }
        };
        input_mode(if self.raw { Mode::Keys } else { Mode::Lines })?;
        print!("\x1b[2J\x1b[H{ended}");
        Ok(true)
    }

    /// What happened in this turn, and the box between two lines. The host
    /// finds the box by its shape and reads what is typed in it.
    fn draw(&self, said: &[String], typed: &[u8]) -> io::Result<()> {
        let key = if self.hermes { "Ctrl+C" } else { "Esc" };
        let rule = "─".repeat(48);
        let mut screen =
            format!("\x1b[?25l\x1b[2J\x1b[HWorking (fixture) · {key} to interrupt\r\n");
        for line in said {
            screen += &format!("CLI received {}\r\n", line.replace('\n', "\r\n"));
        }
        let above = if self.hermes {
            " ─ running │ test model"
        } else {
            &rule
        };
        let typed = String::from_utf8_lossy(typed).replace('\n', "\r\n  ");
        screen += &format!("\r\n{above}\r\n{} {typed}\x1b7", self.marker);
        if !self.hermes {
            screen += &format!("\r\n{rule}\r\n  esc to interrupt");
        }
        print!("{screen}\x1b8\x1b[?25h");
        io::stdout().flush()
    }
}

fn text(typed: &[u8]) -> io::Result<String> {
    String::from_utf8(typed.to_vec()).map_err(io::Error::other)
}

fn erase(typed: &mut Vec<u8>) {
    while typed.pop().is_some_and(|byte| byte & 0xc0 == 0x80) {}
}

enum Key {
    /// Typed or pasted. A paste comes in one piece.
    Text(Vec<u8>),
    Enter,
    Erase,
    Escape,
    Interrupt,
}

/// Reads the terminal on a thread of its own. A longer key starts with the
/// same byte as Escape, and only the pause after it tells them apart.
struct Keys {
    input: mpsc::Receiver<Vec<u8>>,
    bytes: VecDeque<u8>,
}

impl Keys {
    fn listen() -> Self {
        let (send, input) = mpsc::channel();
        std::thread::spawn(move || {
            let mut input = io::stdin().lock();
            while let Ok(bytes) = input.fill_buf() {
                let count = bytes.len();
                if count == 0 || send.send(bytes.to_vec()).is_err() {
                    break;
                }
                input.consume(count);
            }
        });
        Self {
            input,
            bytes: VecDeque::new(),
        }
    }

    /// Whether everything that came in was read.
    fn rest(&self) -> bool {
        self.bytes.is_empty()
    }

    fn byte(&mut self) -> Option<u8> {
        if self.bytes.is_empty() {
            self.bytes.extend(self.input.recv().ok()?);
        }
        self.bytes.pop_front()
    }

    /// Whether something follows at once.
    fn follows(&mut self) -> bool {
        if self.bytes.is_empty()
            && let Ok(more) = self.input.recv_timeout(Duration::from_millis(60))
        {
            self.bytes.extend(more);
        }
        !self.bytes.is_empty()
    }

    /// The next key, or nothing when the terminal is gone.
    fn key(&mut self) -> Option<Key> {
        loop {
            return Some(match self.byte()? {
                b'\r' | b'\n' => Key::Enter,
                0x03 => Key::Interrupt,
                0x08 | 0x7f => Key::Erase,
                0x1b => {
                    if !self.follows() || self.bytes[0] != b'[' {
                        return Some(Key::Escape);
                    }
                    self.byte();
                    let mut name = Vec::new();
                    while !name.last().is_some_and(|end| (0x40..=0x7e).contains(end)) {
                        name.push(self.byte()?);
                    }
                    if name != b"200~" {
                        // An arrow, or a report of the terminal itself.
                        continue;
                    }
                    // A paste can come in pieces. Its line breaks are words.
                    let mut paste = Vec::new();
                    while !paste.ends_with(b"\x1b[201~") {
                        paste.push(self.byte()?);
                        assert!(paste.len() < 32_768, "A paste that never ends");
                    }
                    paste.truncate(paste.len() - 6);
                    Key::Text(paste)
                }
                byte => Key::Text(vec![byte]),
            });
        }
    }
}

/// What the terminal hands over.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Finished lines. The terminal shows what is typed.
    Lines,
    /// Each key, as for the box of a real CLI. Cooked input would hold the
    /// pasted bytes until Enter.
    Keys,
    /// Also Ctrl+C, which otherwise ends the program.
    EveryKey,
}

#[cfg(unix)]
fn input_mode(mode: Mode) -> io::Result<()> {
    let args: &[&str] = match mode {
        Mode::Lines => &["icanon", "echo", "isig"],
        Mode::Keys => &["-icanon", "-echo", "isig", "min", "1"],
        Mode::EveryKey => &["-icanon", "-echo", "-isig", "min", "1"],
    };
    let result = std::process::Command::new("stty").args(args).status()?;
    if !result.success() {
        return Err(io::Error::other("Could not configure the test PTY"));
    }
    Ok(())
}

#[cfg(windows)]
fn input_mode(wanted: Mode) -> io::Result<()> {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleMode(input: RawHandle, mode: *mut u32) -> i32;
        fn SetConsoleMode(input: RawHandle, mode: u32) -> i32;
    }
    const PROCESSED: u32 = 0x1;
    const LINES_AND_ECHO: u32 = 0x6;
    const VT_INPUT: u32 = 0x200;
    let input = io::stdin().as_raw_handle();
    let mut mode = 0;
    if unsafe { GetConsoleMode(input, &mut mode) } == 0 {
        return Err(io::Error::last_os_error());
    }
    mode |= PROCESSED | LINES_AND_ECHO | VT_INPUT;
    match wanted {
        Mode::Lines => mode &= !VT_INPUT,
        Mode::Keys => mode &= !LINES_AND_ECHO,
        Mode::EveryKey => mode &= !(LINES_AND_ECHO | PROCESSED),
    }
    if unsafe { SetConsoleMode(input, mode) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
