//! A standalone terminal program for the host and paired-device rehearsals.
//! Compile with rustc. No provider, credentials, network or protocol adapter.
//!
//! At its prompt it writes down each line. These lines do more:
//! `trust` asks a question, `exit` ends the program, and
//! `__fixture_progress__` starts a turn. In a turn it shows its own box, takes
//! words, and stops at Escape (Ctrl+C for Hermes and Grok) or `__fixture_finished__`.
//! `__fixture_writes__ <conversation>` makes Codex the writer of one more
//! conversation, and `__fixture_leaves__ <conversation>` ends that.
//! `tool <name> <arguments>` calls a tool that Togle gave this start, and
//! writes the answer down. `key` records the test session key. `ask <host>
//! <request>` starts a program that opens the pipe of the host itself, as any
//! program that an agent runs could, and writes down what came back. `asks
//! <host> <file>` does the same with each line of a file, over one connection,
//! and writes the start of each answer into `<file>.answers`. With a file
//! `fixture-answers` it answers each message of another agent by itself.
//!
//! That program is this one with `--ask <host> <request> <file>`. The answer
//! goes into the file. With a fourth word it lets that program ask instead.
//!
//! It runs with an account that Togle made, or with one of a made-up person
//! (`host/examples/made-up-home.rs`). There it goes on with a conversation as
//! the real programs do: it looks for the record and adds each turn to it. As
//! Claude Code it also keeps a note while it runs, works in the background
//! (`--bg-job <job> --resume <conversation>`) and shows that work (`attach`).
use std::{
    collections::{HashMap, VecDeque},
    env, fs,
    io::{self, BufRead, BufReader, IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::mpsc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const QUESTION: &str = "Do you trust this folder? Enter to confirm";

fn main() -> io::Result<()> {
    let mut args: Vec<_> = env::args().skip(1).collect();
    if let [ask, host, request, file, through @ ..] = args.as_slice()
        && ask == "--ask"
    {
        let Some(program) = through.first() else {
            return fs::write(file, ask_host(host, request)?);
        };
        let status = Command::new(program).args(&args[..4]).status()?;
        assert!(status.success());
        return Ok(());
    }
    if let [asks, host, file] = args.as_slice()
        && asks == "--asks"
    {
        return ask_all(host, Path::new(file));
    }
    let account = Account::find()?;
    let Account {
        name, home, notes, ..
    } = &account;
    assert!(env::var_os("ANTHROPIC_API_KEY").is_none());
    assert!(env::var_os("OPENAI_API_KEY").is_none());
    assert!(env::var_os("HERMES_YOLO_MODE").is_none());
    if *name == "CODEX_HOME" && args.first().is_some_and(|arg| arg == "app-server") {
        return app_server(home);
    }
    if *name == "CLAUDE_CONFIG_DIR" && args == ["auth", "status", "--json"] {
        assert_eq!(home.canonicalize()?, env::current_dir()?.canonicalize()?);
        print!("{}", fs::read_to_string(notes.join("fixture-status.json"))?);
        return Ok(());
    }
    // The last two say where Togle hears what this agent asks.
    // A resumed session can also carry its original model and permission flags.
    if *name == "CLAUDE_CONFIG_DIR"
        && matches!(
            args.first().map(String::as_str),
            Some("--session-id" | "--resume")
        )
        && args.len() >= 4
        && args[args.len() - 2] == "--settings"
    {
        let settings = fs::read_to_string(&args[args.len() - 1])?;
        assert!(settings.contains("PermissionRequest"));
        assert!(settings.contains("http://127.0.0.1:"));
        args.truncate(args.len() - 2);
    }
    let mut tools = Tools::taken(&mut args)?;
    let id = std::process::id();
    let log = notes.join(format!("fixture-{id}.txt"));
    let mut record = fs::File::create_new(&log)?;
    writeln!(record, "{}", env::current_dir()?.display())?;
    writeln!(record, "{}", account.given)?;
    writeln!(record, "{}", args.join(" "))?;
    if args.first().is_some_and(|arg| arg == "--bg-job") {
        return background(&account, &args);
    }
    if !io::stdin().is_terminal() {
        return batch(&account, &args, &log, record);
    }
    assert!(io::stdout().is_terminal());
    // In-process unit rehearsals have no IPC server. Their test desk
    // simulates discovery. Integration tests run the actual bridge.
    if env::var_os("TOGLE_TEST_TEAM_CHILD").is_none()
        && let Some(tools) = &mut tools {
        tools.connect()?;
        if let Some((server, _)) = &tools.running {
            // After the three launch fields every line in the trace is input
            // or a fixture reply. MCP startup is neither, even on Continue.
            let pid = notes.join(format!("tool-server-{id}.pid"));
            fs::write(pid, format!("{}\n", server.id()))?;
        }
    }
    let marker = match *name {
        "CODEX_HOME" => {
            // An account terminal states its limits.
            assert!(
                args == ["--no-daemon"]
                    || args
                        .get(1)
                        .is_some_and(|arg| arg == "resume" || arg == "--sandbox")
            );
            "›"
        }
        "CLAUDE_CONFIG_DIR" => {
            let [first, name, modes @ ..] = args.as_slice() else {
                panic!("Expected a conversation")
            };
            if first == "attach" {
                assert!(job(name) && modes.is_empty());
            } else {
                assert!(matches!(first.as_str(), "--session-id" | "--resume"));
                assert_eq!(name.len(), 36);
                // How the person had started it.
                let known = ["--model", "--permission-mode", "--effort"];
                assert!(
                    modes
                        .chunks(2)
                        .all(|mode| known.contains(&mode[0].as_str()))
                );
            }
            "❯"
        }
        "GROK_HOME" => {
            assert!(
                args[2..] == ["--fullscreen"]
                    || args[2..] == ["--fullscreen", "--permission-mode", "default"],
                "unexpected Grok args: {args:?}"
            );
            assert!(matches!(args[0].as_str(), "--session-id" | "--resume"));
            assert_eq!(args[1].len(), 36);
            "❯"
        }
        "AGY" => {
            let rest = if args.first().is_some_and(|a| a == "--conversation") {
                assert!(args.len() >= 2);
                &args[2..]
            } else {
                &args[..]
            };
            assert!(
                rest.is_empty() || rest == ["--mode", "plan"],
                "unexpected AGY args: {args:?}"
            );
            ">"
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
    let talk = Talk::found(&account, &args)?;
    // The screen of a session in the background has no note of its own.
    let note = match &talk {
        Some(talk) if !talk.codex && args[0] != "attach" => {
            Some(Note::new(&account, &talk.thread, "interactive", "")?)
        }
        _ => None,
    };
    // The transcript rehearsal holds the same per-thread writer file that
    // the host uses to identify a live Codex terminal. Keep it open on the
    // actual child PID for the entire run, even while the prompt is held.
    let writes = match &talk {
        Some(talk) => Some(talk.thread.clone()),
        None => fs::read_to_string(notes.join("fixture-writer")).ok(),
    };
    let mut writer = HashMap::new();
    if let Some(thread) = writes.filter(|_| *name == "CODEX_HOME") {
        let file = write_to(home, &thread)?;
        writer.insert(thread, file);
    }
    let hermes = *name == "HERMES_HOME";
    // Cooked Windows console input discards embedded LF in a paste.
    // Use the same input mode as the interactive CLI.
    let framed = matches!(*name, "GROK_HOME" | "AGY");
    let raw = hermes || framed || cfg!(windows);
    if raw {
        input_mode(Mode::Keys)?;
    }
    let hold = notes.join("fixture-hold-prompt");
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
        note,
        marker,
        hermes,
        framed,
        raw,
    };
    // An account terminal shows the box of the real program, so that the host
    // sees a prompt with nothing typed.
    let held = *name == "CODEX_HOME" && args.iter().any(|arg| arg == "never");
    loop {
        if hermes {
            println!("\r ─ ready │ test model");
        }
        if framed {
            agent.editor(&[], false)?;
        } else if held {
            let rule = "─".repeat(48);
            print!("\r\n{rule}\r\n{marker} \x1b7\r\n{rule}\r\n  fixture\x1b8");
        } else {
            print!("\r{marker} ");
        }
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
        if let Some(thread) = value.strip_prefix("__fixture_writes__ ") {
            writer.insert(thread.to_owned(), write_to(home, thread)?);
        }
        if let Some(thread) = value.strip_prefix("__fixture_leaves__ ") {
            writer.remove(thread).expect("A conversation of its own");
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
        if value == "key" {
            writeln!(
                agent.record,
                "key {}",
                env::var(Tools::KEY).unwrap_or_default()
            )?;
            continue;
        }
        if let Some((host, request)) = value
            .strip_prefix("ask ")
            .and_then(|rest| rest.split_once(' '))
        {
            let program = env::current_exe()?;
            let file = program.with_file_name(format!("fixture-ask-{id}"));
            let status = Command::new(&program)
                .args(["--ask", host, request])
                .arg(&file)
                .status()?;
            assert!(status.success());
            writeln!(agent.record, "host {}", fs::read_to_string(&file)?)?;
            continue;
        }
        if let Some((host, file)) = value
            .strip_prefix("asks ")
            .and_then(|rest| rest.split_once(' '))
        {
            let status = Command::new(env::current_exe()?)
                .args(["--asks", host, file])
                .status()?;
            assert!(status.success());
            writeln!(agent.record, "asked all of {file}")?;
            continue;
        }
        if let Some(call) = value.strip_prefix("tool ") {
            let tools = tools.as_mut().expect("The tools");
            let answer = tools.line(call)?;
            writeln!(agent.record, "answer {answer}")?;
            println!("\rTool answered");
            continue;
        }
        if let Some(message) = message(value)
            && let Ok(words) = fs::read_to_string(notes.join("fixture-answers"))
        {
            let tools = tools.as_mut().expect("The tools");
            let own = tools.calls + 1;
            let answer = tools.line(&format!(
                r#"reply {{"message":"{message}","text":{},"id":"auto-{own}"}}"#,
                quoted(words.trim())
            ))?;
            writeln!(agent.record, "answer {answer}")?;
        }
        if value == "trust" {
            if !agent.question("idle")? {
                return Ok(());
            }
            // A TUI replaces the choice with its editor after the operator answers.
            print!("\x1b[2J\x1b[H");
        } else {
            if let Some(talk) = &talk {
                talk.add(value, &format!("CLI received {value}"))?;
            }
            println!("\rCLI received {value}");
        }
    }
}

/// Holds the file that makes this program the writer of a conversation.
fn write_to(home: &Path, thread: &str) -> io::Result<fs::File> {
    assert_eq!(thread.len(), 36);
    assert!(thread.bytes().all(|c| c == b'-' || c.is_ascii_hexdigit()));
    let locks = home.join("thread-writer-locks");
    fs::create_dir_all(&locks)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let file = options.open(locks.join(format!("{thread}.lock")))?;
    file.lock()?;
    Ok(file)
}

#[cfg(windows)]
type Pipe = fs::File;
#[cfg(unix)]
type Pipe = std::os::unix::net::UnixStream;

/// The host without the tools.
fn open_host(host: &str) -> io::Result<Pipe> {
    #[cfg(windows)]
    return fs::File::options()
        .read(true)
        .write(true)
        .open(format!(r"\\.\pipe\{host}"));
    #[cfg(unix)]
    return std::os::unix::net::UnixStream::connect(host);
}

fn ask_host(host: &str, request: &str) -> io::Result<String> {
    ask(&mut open_host(host)?, request)
}

fn ask_all(host: &str, file: &Path) -> io::Result<()> {
    let mut pipe = open_host(host)?;
    let mut answers = fs::File::create(file.with_added_extension("answers"))?;
    for request in fs::read_to_string(file)?.lines() {
        let answer = ask(&mut pipe, request).or_else(|error| {
            // The host closed it. The next request still gets its answer.
            pipe = open_host(host)?;
            io::Result::Ok(format!("no answer: {error}"))
        })?;
        let start: String = answer.chars().take(300).collect();
        writeln!(answers, "{start}")?;
    }
    Ok(())
}

/// One request and its answer, in the frames of the pipe.
fn ask(pipe: &mut Pipe, request: &str) -> io::Result<String> {
    pipe.write_all(&(request.len() as u32).to_le_bytes())?;
    pipe.write_all(request.as_bytes())?;
    let mut size = [0; 4];
    pipe.read_exact(&mut size)?;
    let mut answer = vec![0; u32::from_le_bytes(size) as usize];
    pipe.read_exact(&mut answer)?;
    Ok(String::from_utf8_lossy(&answer).into_owned())
}

/// The id of a message that another agent wrote.
fn message(value: &str) -> Option<&str> {
    let rest = value.split_once("Togle · Message ")?.1;
    let id = rest.split(' ').next()?;
    id.starts_with("m-").then_some(id)
}

/// The tool server that Togle named in the options of this start. It runs from
/// the first call on, as a child of this program, like with the real ones.
struct Tools {
    server: Command,
    running: Option<(Child, BufReader<ChildStdout>)>,
    calls: u32,
}

impl Tools {
    const KEY: &str = "TOGLE_SESSION_KEY";

    /// Takes the options out, so the rest reads like a start without them.
    fn taken(args: &mut Vec<String>) -> io::Result<Option<Self>> {
        let mut named = Vec::new();
        let (command, words, variable) =
            if let Some(at) = args.iter().position(|arg| arg.starts_with("--mcp-config=")) {
                let file = args.remove(at);
                assert_eq!(args.remove(at), "--allowedTools=mcp__togle");
                let file = file.split_once('=').expect("A file").1;
                let text = fs::read_to_string(file)?;
                assert!(text.starts_with(r#"{"mcpServers":{"togle":{"#));
                let after = |name: &str| {
                    let rest = text.split_once(&format!("\"{name}\":")).expect(name).1;
                    rest.to_owned()
                };
                let variable = "TOGLE_SESSION_KEY_COPY";
                assert_eq!(strings(&after(variable), 1), ["${TOGLE_SESSION_KEY}"]);
                (
                    strings(&after("command"), 1),
                    strings(&after("args"), 3),
                    variable,
                )
            } else {
                let own = |arg: &String| arg.starts_with("mcp_servers.togle.");
                while let Some(at) = args.iter().position(own) {
                    named.push(args.remove(at));
                    assert_eq!(args.remove(at - 1), "-c");
                }
                if named.is_empty() {
                    assert!(env::var_os(Self::KEY).is_none());
                    return Ok(None);
                }
                let after = |name: &str| {
                    let start = format!("mcp_servers.togle.{name}=");
                    let row = named.iter().find_map(|row| row.strip_prefix(&start));
                    row.expect(name).to_owned()
                };
                assert_eq!(strings(&after("env_vars"), 1), [Self::KEY]);
                assert_eq!(
                    strings(&after("default_tools_approval_mode"), 1),
                    ["approve"]
                );
                (
                    strings(&after("command"), 1),
                    strings(&after("args"), 3),
                    Self::KEY,
                )
            };
        let key = env::var(Self::KEY).expect("The key of this session");
        let mut server = Command::new(&command[0]);
        // The server gets just what the options name.
        server
            .args(words)
            .env_remove(Self::KEY)
            .env(variable, key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Ok(Some(Self {
            server,
            running: None,
            calls: 0,
        }))
    }

    fn connect(&mut self) -> io::Result<()> {
        if self.running.is_none() {
            let mut child = self.server.spawn()?;
            let output = BufReader::new(child.stdout.take().expect("Its answers"));
            self.running = Some((child, output));
            let hello = r#"{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}"#;
            let answer = self.ask("initialize", hello)?;
            assert!(answer.contains("serverInfo"), "{answer}");
            self.write(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)?;
            let listed = self.ask("tools/list", "{}")?;
            assert!(listed.contains("inputSchema"), "{listed}");
        }
        Ok(())
    }

    /// `<tool> <arguments>`
    fn line(&mut self, line: &str) -> io::Result<String> {
        let (name, words) = line.split_once(' ').unwrap_or((line, "{}"));
        self.ask(
            "tools/call",
            &format!(r#"{{"name":"{name}","arguments":{words}}}"#),
        )
    }

    fn write(&mut self, line: &str) -> io::Result<()> {
        let (child, _) = self.running.as_mut().expect("The server");
        let input = child.stdin.as_mut().expect("Its requests");
        writeln!(input, "{line}")?;
        input.flush()
    }

    fn ask(&mut self, method: &str, params: &str) -> io::Result<String> {
        self.calls += 1;
        let id = self.calls;
        self.write(&format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#
        ))?;
        let (_, output) = self.running.as_mut().expect("The server");
        let mut answer = String::new();
        assert!(output.read_line(&mut answer)? > 0, "The tools ended");
        Ok(answer.trim_end().to_owned())
    }
}

impl Drop for Tools {
    fn drop(&mut self) {
        if let Some((mut child, _)) = self.running.take() {
            // Its input ends, so it ends too.
            drop(child.stdin.take());
            let _ = child.wait();
        }
    }
}

/// The first strings of a piece of JSON.
fn strings(text: &str, count: usize) -> Vec<String> {
    let mut found = Vec::new();
    let mut letters = text.chars();
    while found.len() < count && letters.any(|letter| letter == '"') {
        let mut word = String::new();
        loop {
            match letters.next().expect("The end of a string") {
                '"' => break,
                '\\' => word.push(letters.next().expect("A letter")),
                letter => word.push(letter),
            }
        }
        found.push(word);
    }
    found
}

/// The account that this run uses, and where the test reads about the run.
struct Account {
    /// The variable that names the folder of an account.
    name: &'static str,
    home: PathBuf,
    /// The folder of the account itself when Togle made it. Nothing but the
    /// conversations of the person belongs in another one.
    notes: PathBuf,
    /// What the run was told about the account.
    given: String,
}

impl Account {
    /// Where Claude Code keeps a session in the background.
    fn job(&self, name: &str) -> PathBuf {
        self.home.join("jobs").join(name)
    }

    fn find() -> io::Result<Self> {
        if env::var_os("AGY_CLI_OSC7501").is_some() {
            let person = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
            let person = PathBuf::from(env::var_os(person).expect("A home folder"));
            if person.join("data/isolated-test").is_file() {
                let home = person.join(".gemini/antigravity-cli");
                return Ok(Self {
                    name: "AGY",
                    notes: home.clone(),
                    home,
                    given: "AGY".into(),
                });
            }
        }
        let mut homes = [
            "CODEX_HOME",
            "CLAUDE_CONFIG_DIR",
            "HERMES_HOME",
            "GROK_HOME",
        ]
        .into_iter()
        .filter_map(|name| Some((name, PathBuf::from(env::var_os(name)?))));
        let given = homes.next();
        assert!(
            homes.next().is_none(),
            "Only one CLI configuration directory"
        );
        if let Some((name, home)) = &given
            && home.join("togle-profile.json").is_file()
        {
            return Ok(Self {
                name,
                home: home.clone(),
                notes: home.clone(),
                given: (*name).into(),
            });
        }
        let notes = env::var_os("TOGLE_TEST_AGENT_NOTES").map(PathBuf::from);
        let notes = notes.expect("Expected a disposable Togle profile");
        let (name, home, given) = match given {
            Some((name, home)) => {
                let given = format!("{name}={}", home.display());
                (name, home, given)
            }
            // The programs know their ordinary folder themselves.
            None => {
                let person = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
                let person = PathBuf::from(env::var_os(person).expect("A home folder"));
                let program = env::current_exe()?;
                let (name, folder) = match program.file_stem().and_then(|name| name.to_str()) {
                    Some("claude") => ("CLAUDE_CONFIG_DIR", ".claude"),
                    Some("codex") => ("CODEX_HOME", ".codex"),
                    _ => panic!("Expected a CLI configuration directory"),
                };
                (name, person.join(folder), format!("{name} is not set"))
            }
        };
        let made_up = fs::read_to_string(notes.join("made-up-home"))?;
        assert!(
            home.canonicalize()?
                .starts_with(Path::new(&made_up).canonicalize()?),
            "Expected the account of a made-up person"
        );
        Ok(Self {
            name,
            home,
            notes,
            given,
        })
    }
}

/// What Claude Code keeps about a program of its own while that runs. It stays
/// behind when someone else ends the program.
struct Note {
    file: PathBuf,
    about: String,
}

impl Note {
    fn new(account: &Account, thread: &str, kind: &str, more: &str) -> io::Result<Self> {
        let folder = account.home.join("sessions");
        fs::create_dir_all(&folder)?;
        let id = std::process::id();
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let since = since.expect("The time").as_millis();
        let note = Self {
            file: folder.join(format!("{id}.json")),
            about: format!(
                r#""pid":{id},"sessionId":"{thread}","cwd":{},"startedAt":{since},"kind":"{kind}","entrypoint":"cli"{more}"#,
                here()?
            ),
        };
        note.says("idle")?;
        Ok(note)
    }

    /// The host can read it at any moment, so it changes at once.
    fn says(&self, status: &str) -> io::Result<()> {
        let next = self.file.with_extension("next");
        fs::write(&next, format!(r#"{{{},"status":"{status}"}}"#, self.about))?;
        fs::rename(next, &self.file)
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
    }
}

/// The folder of this run, as JSON writes it.
fn here() -> io::Result<String> {
    Ok(quoted(env::current_dir()?.to_str().expect("A folder")))
}

/// Claude Code's name for a session in the background.
fn job(name: &str) -> bool {
    name.len() == 8 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A session without a screen. It goes on until someone ends it, or until the
/// test that started it is gone.
fn background(account: &Account, args: &[String]) -> io::Result<()> {
    let Some(talk) = Talk::found(account, args)?.filter(|talk| !talk.codex) else {
        panic!("Only a conversation of Claude Code works in the background")
    };
    let name = &args[1];
    assert!(job(name));
    let folder = account.job(name);
    fs::create_dir_all(&folder)?;
    let state = format!(
        r#"{{"sessionId":"{}","cwd":{},"tempo":"idle","fan":[]}}"#,
        talk.thread,
        here()?
    );
    fs::write(folder.join("state.json"), state)?;
    let _note = Note::new(
        account,
        &talk.thread,
        "bg",
        &format!(r#","jobId":"{name}""#),
    )?;
    io::copy(&mut io::stdin(), &mut io::sink())?;
    Ok(())
}

/// A conversation of the made-up person that goes on here.
struct Talk {
    file: PathBuf,
    thread: String,
    codex: bool,
}

impl Talk {
    /// Nothing for a new conversation, for an account of Togle and for Hermes,
    /// whose database a plain program cannot write.
    fn found(account: &Account, args: &[String]) -> io::Result<Option<Self>> {
        if account.notes == account.home || account.name == "HERMES_HOME" {
            return Ok(None);
        }
        let named = |names: &[&str]| {
            let mut args = args.iter();
            args.find(|arg| names.contains(&arg.as_str()))?;
            args.next().cloned()
        };
        let thread = match named(&["attach"]) {
            Some(job) => {
                let state = fs::read_to_string(account.job(&job).join("state.json"))?;
                let thread = state.split(r#""sessionId":""#).nth(1);
                Some(thread.expect("Its conversation")[..36].to_owned())
            }
            None => named(&["resume", "--resume"]),
        };
        let Some(thread) = thread else {
            return Ok(None);
        };
        let codex = account.name == "CODEX_HOME";
        let file = if codex {
            record(&account.home.join("sessions"), &format!("-{thread}.jsonl"))
        } else {
            // Claude Code finds a conversation only from its own folder.
            let here = env::current_dir()?;
            let letters = here.to_str().expect("A folder").chars();
            let here: String = letters
                .map(|letter| match letter {
                    letter if letter.is_ascii_alphanumeric() => letter,
                    _ => '-',
                })
                .collect();
            let folder = account.home.join("projects").join(here);
            record(&folder, &format!("{thread}.jsonl"))
        };
        Ok(Some(Self {
            file: file.expect("No conversation found with this ID"),
            thread,
            codex,
        }))
    }

    fn add(&self, asked: &str, answered: &str) -> io::Result<()> {
        let (asked, answered) = (quoted(asked), quoted(answered));
        let rows = if self.codex {
            let event = |kind: &str, words: &str| {
                format!(r#"{{"type":"event_msg","payload":{{"type":"{kind}"{words}}}}}"#)
            };
            [
                event("task_started", ""),
                event("user_message", &format!(r#","message":{asked}"#)),
                event("agent_message", &format!(r#","message":{answered}"#)),
                event("task_complete", ""),
            ]
            .join("\n")
        } else {
            let about = format!(
                r#""sessionId":"{}","cwd":{},"entrypoint":"cli""#,
                self.thread,
                here()?
            );
            [
                format!(
                    r#"{{"type":"user",{about},"message":{{"role":"user","content":{asked}}}}}"#
                ),
                format!(
                    r#"{{"type":"assistant",{about},"message":{{"role":"assistant","stop_reason":"end_turn","content":[{{"type":"text","text":{answered}}}]}}}}"#
                ),
            ]
            .join("\n")
        };
        let mut file = fs::OpenOptions::new().append(true).open(&self.file)?;
        writeln!(file, "{rows}")
    }
}

/// The file with this end in its name, in a folder or in one below it.
fn record(folder: &Path, end: &str) -> Option<PathBuf> {
    fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return record(&path, end);
        }
        path.to_str()?.ends_with(end).then_some(path)
    })
}

/// Words as JSON writes them.
fn quoted(words: &str) -> String {
    let mut text = String::from("\"");
    for letter in words.chars() {
        match letter {
            '"' | '\\' => text.extend(['\\', letter]),
            letter if letter < ' ' => text += &format!("\\u{:04x}", u32::from(letter)),
            letter => text.push(letter),
        }
    }
    text + "\""
}

/// A scheduled job starts the program without a terminal.
/// The little of `codex app-server` that an account terminal asks about. It
/// answers from files in the home: the rules of an organization, and the
/// settings that count.
fn app_server(home: &Path) -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let line = line?;
        let Some((_, rest)) = line.split_once("\"id\":") else {
            continue;
        };
        let id = rest.split([',', '}']).next().unwrap_or_default();
        let result = if line.contains("\"configRequirements/read\"") {
            fs::read_to_string(home.join("fixture-requirements.json"))
                .unwrap_or_else(|_| "{\"requirements\":null}".into())
        } else if line.contains("\"config/read\"") {
            fs::read_to_string(home.join("fixture-config.json"))?
        } else {
            "{}".into()
        };
        println!("{{\"id\":{id},\"result\":{}}}", result.trim());
        io::stdout().flush()?;
    }
    Ok(())
}

fn batch(
    account: &Account,
    args: &[String],
    log: &Path,
    mut record: fs::File,
) -> io::Result<()> {
    assert!(!io::stdout().is_terminal());
    let Account {
        name, home, notes, ..
    } = account;
    let name = *name;
    match name {
        "HERMES_HOME" => assert_eq!(
            args,
            ["chat", "--query-file", "-", "--oneshot", "--source", "tool"]
        ),
        "CLAUDE_CONFIG_DIR" => assert_eq!(args, ["--print", "--output-format", "text"]),
        _ => assert_eq!(args.first().unwrap(), "exec"),
    }
    // A Codex that rejects how it was started says nothing of a conversation.
    if name == "CODEX_HOME"
        && args.iter().any(|arg| arg == "resume")
        && home.join("fixture-refuses-resume").exists()
    {
        std::process::exit(1);
    }
    let mut prompt = String::new();
    io::stdin().read_to_string(&mut prompt)?;
    writeln!(record, "{prompt}")?;
    let reply = if let (Some(node), Some(script)) = (
        env::var_os("TOGLE_TEST_NODE"),
        env::var_os("TOGLE_TEST_BATCH_RESPONSE"),
    ) {
        let output = std::process::Command::new(node)
            .arg(script)
            .arg(name)
            .arg(log)
            .env_remove("NODE_OPTIONS")
            .stderr(Stdio::inherit())
            .output()?;
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).into_owned()
    } else {
        let reply = fs::read_to_string(notes.join("fixture-report.txt"));
        reply.unwrap_or_else(|_| "Scheduled response\n".into())
    };
    // A report names the request that it answers.
    let asked = prompt.split(r#""id":""#).skip(1).find_map(|rest| {
        let id = rest.get(..32)?;
        let hex = id.bytes().all(|byte| byte.is_ascii_hexdigit());
        (hex && rest[32..].starts_with('"')).then_some(id)
    });
    let reply = reply.replace("@id@", asked.unwrap_or_default());
    // Codex keeps the conversation of a check of an account and names it.
    if name == "CODEX_HOME" && args.iter().any(|arg| arg == "--json") {
        return keep(home, args, &prompt, &reply);
    }
    print!("{reply}");
    Ok(())
}

/// As `codex exec --json`: events name the conversation, which is saved unless
/// the run is ephemeral.
fn keep(home: &Path, args: &[String], prompt: &str, reply: &str) -> io::Result<()> {
    if args.iter().any(|arg| arg == "--ephemeral") {
        let thread = format!("{:08x}-0000-4000-8000-000000000000", std::process::id());
        return told(&thread, reply);
    }
    let resumed = args.iter().position(|arg| arg == "resume");
    let (thread, file) = match resumed {
        Some(at) => {
            let thread = args[at + 1].clone();
            let file = record(&home.join("sessions"), &format!("-{thread}.jsonl"));
            (thread, file.expect("No conversation found with this ID"))
        }
        None => {
            let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            let millis = since.as_millis() as u64 & 0xffff_ffff_ffff;
            let thread = format!("{:08x}-0000-4000-8000-{millis:012x}", std::process::id());
            let folder = home.join("sessions/2026/12/21");
            fs::create_dir_all(&folder)?;
            let file = folder.join(format!("rollout-2026-12-21T10-00-00-{thread}.jsonl"));
            let meta = format!(
                r#"{{"type":"session_meta","payload":{{"id":"{thread}","timestamp":"2026-12-21T10:00:00Z","source":"exec","originator":"codex_exec","thread_source":"user","cwd":{}}}}}"#,
                here()?
            );
            fs::write(&file, meta + "\n")?;
            (thread, file)
        }
    };
    let mut file = fs::OpenOptions::new().append(true).open(file)?;
    let asked = quoted(prompt);
    writeln!(
        file,
        r#"{{"type":"event_msg","payload":{{"type":"user_message","message":{asked}}}}}"#
    )?;
    told(&thread, reply)
}

fn told(thread: &str, reply: &str) -> io::Result<()> {
    let said = quoted(reply);
    println!(r#"{{"type":"thread.started","thread_id":"{thread}"}}"#);
    println!(r#"{{"type":"item.completed","item":{{"type":"agent_message","text":{said}}}}}"#);
    Ok(())
}

struct Agent {
    keys: Keys,
    /// What came in, one line each, for the test to read.
    record: fs::File,
    note: Option<Note>,
    marker: &'static str,
    hermes: bool,
    framed: bool,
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
                if self.framed && marker == self.marker {
                    self.editor(&typed, false)?;
                    continue;
                }
                print!("\r\x1b[2K{marker} {}", String::from_utf8_lossy(&typed));
                io::stdout().flush()?;
            }
        }
        Ok(None)
    }

    fn says(&self, status: &str) -> io::Result<()> {
        self.note.as_ref().map_or(Ok(()), |note| note.says(status))
    }

    /// Asks something and waits for the answer. False when the terminal is gone.
    fn question(&mut self, then: &str) -> io::Result<bool> {
        self.says("waiting")?;
        print!("\r{QUESTION}");
        io::stdout().flush()?;
        let Some(answer) = self.line(QUESTION)? else {
            return Ok(false);
        };
        writeln!(self.record, "confirmation {}", answer.trim_end())?;
        self.says(then)?;
        Ok(true)
    }

    /// Lets a review hold a real working screen for as long as it needs. Only
    /// the test ends the turn, or the key that stops the agent.
    fn turn(&mut self) -> io::Result<bool> {
        input_mode(Mode::EveryKey)?;
        self.says("busy")?;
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
                        let answered = self.question("busy")?;
                        self.raw = raw;
                        if !answered {
                            return Ok(false);
                        }
                    } else {
                        said.push(line);
                    }
                }
                Key::Escape if self.ctrl_c() => continue,
                Key::Interrupt if !self.ctrl_c() => continue,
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
        self.says("idle")?;
        print!("\x1b[2J\x1b[H{ended}");
        Ok(true)
    }

    fn ctrl_c(&self) -> bool {
        self.hermes || self.framed && self.marker == "❯"
    }

    /// Grok and AGY keep a framed editor even when idle.
    fn editor(&self, typed: &[u8], busy: bool) -> io::Result<()> {
        let rule = "─".repeat(48);
        let words = text(typed)?;
        print!("\x1b[?25l\x1b[2J\x1b[H");
        if self.marker == "❯" {
            print!("  ╭{rule}╮\r\n");
            let mut lines = words.split('\n').peekable();
            let mut prefix = "❯ ";
            while let Some(line) = lines.next() {
                print!("  │ {prefix}{line}");
                if lines.peek().is_none() {
                    print!("\x1b7");
                }
                print!("\x1b[52G│\r\n");
                prefix = "  ";
            }
            print!("  ╰{rule}╯\r\n");
            if busy {
                print!("  Ctrl+c:cancel");
            }
        } else {
            let words = words.replace('\n', "\r\n  ");
            print!("{rule}\r\n> {words}\x1b7\r\n{rule}\r\n");
            if busy {
                print!("esc to cancel");
            }
        }
        print!("\x1b8\x1b[?25h");
        io::stdout().flush()
    }

    /// What happened in this turn, and the box between two lines. The host
    /// finds the box by its shape and reads what is typed in it.
    fn draw(&self, said: &[String], typed: &[u8]) -> io::Result<()> {
        if self.framed {
            return self.editor(typed, true);
        }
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
    let stty = if Path::new("/bin/stty").is_file() {
        "/bin/stty"
    } else {
        "stty"
    };
    let result = std::process::Command::new(stty)
        .args(args)
        .status()
        .map_err(|e| io::Error::new(e.kind(), format!("{stty}: {e}")))?;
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
