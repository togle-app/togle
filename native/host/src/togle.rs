//! The `togle` command: starts a task from a terminal, or opens Togle's task
//! box for one, and lists the tasks. The host does the work, so a task
//! started this way shows in Sessions like any other. It needs no window and
//! works the same on a server.
use crate::Client;
use std::fmt::Write as _;
use std::io::{self, IsTerminal, Read, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use togle_session::{Action, AgentGroups, AgentStart, Provider, Reply, Session, WindowRequest};

const USAGE: &str = "\
togle run [claude|codex|hermes|grok|agy] [--folder <folder>] [--title <name>] [<what to do>]
    Starts a task in the running Togle, for you to answer there. The agent is Claude Code when none is
    named. The folder is the current one when left out. Each agent asks before commands and changes as
    its own settings say. Piped text is the task when none is typed. With no task at all, Togle's task
    box opens with that agent and folder, for you to type or say it.
togle tasks
    Lists the tasks Togle can see, the ones waiting for you first.
";
const NOT_RUNNING: &str =
    "Togle is not running, so it cannot do that. Start Togle and try again.\n";
/// The most tasks in the list.
const MOST: usize = 60;
/// More than any task may have. Nothing reads a whole disk image.
const PIPED: u64 = 1024 * 1024;

/// Why there is no answer from Togle.
#[derive(Debug)]
enum Silent {
    NotRunning,
    /// The connection broke. Nobody knows what became of the request.
    Lost,
    Old,
}

trait Io {
    fn here(&self) -> PathBuf;
    /// Everything piped in, or nothing when a person is at the terminal.
    fn piped(&mut self) -> io::Result<Option<String>>;
    fn ask(&mut self, action: Action) -> Result<Reply, Silent>;
    fn out(&mut self, text: &str);
    fn err(&mut self, text: &str);
    /// Gives the open window a moment to look at a request.
    fn pause(&mut self) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
struct Run {
    agent: Provider,
    folder: PathBuf,
    title: Option<String>,
    words: String,
}

/// What follows `togle run`: the agent when the first word names one, then
/// the task.
fn parse(args: &[String], here: &Path) -> Result<Run, String> {
    let mut folder = None;
    let mut title = None;
    let mut words = Vec::new();
    let mut after: &[String] = &[];
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        at += 1;
        if arg == "--" {
            after = &args[at..];
            break;
        }
        let Some(option) = arg.strip_prefix("--") else {
            words.push(arg.as_str());
            continue;
        };
        let (name, value) = option
            .split_once('=')
            .map_or((option, None), |(name, value)| (name, Some(value)));
        let place = match name {
            "folder" => &mut folder,
            "title" => &mut title,
            _ => return Err(format!("Togle does not know {arg}.")),
        };
        let value = value.or_else(|| {
            at += 1;
            args.get(at - 1).map(String::as_str)
        });
        *place = Some(
            value
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("--{name} needs a value."))?,
        );
    }
    // A task that starts with the name of an agent goes behind --.
    let named = words.first().and_then(|word| {
        Provider::ALL
            .into_iter()
            .find(|agent| agent.key().eq_ignore_ascii_case(word))
    });
    if named.is_some() {
        words.remove(0);
    }
    words.extend(after.iter().map(String::as_str));
    let folder = here.join(folder.unwrap_or_default());
    Ok(Run {
        agent: named.unwrap_or(Provider::Claude),
        folder: std::path::absolute(&folder).unwrap_or(folder),
        title: title.map(str::to_owned),
        words: words.join(" ").trim().to_owned(),
    })
}

/// Returns 0 when it worked, 1 when Togle could not do it and 2 when the
/// command was not understood.
fn run(args: &[String], io: &mut impl Io) -> u8 {
    let Some(command) = args.first() else {
        io.out(USAGE);
        return 2;
    };
    let done = match command.as_str() {
        "help" | "--help" | "-h" => {
            io.out(USAGE);
            return 0;
        }
        "run" => {
            let wanted = match parse(&args[1..], &io.here()) {
                Ok(wanted) => wanted,
                Err(problem) => {
                    io.err(&format!("{problem}\n{USAGE}"));
                    return 2;
                }
            };
            let piped = if wanted.words.is_empty() {
                match io.piped() {
                    Ok(piped) => piped,
                    Err(_) => {
                        io.err("Togle could not read the piped text. Send plain text.\n");
                        return 1;
                    }
                }
            } else {
                None
            };
            let words = piped.as_deref().map_or(wanted.words.as_str(), str::trim);
            if words.is_empty() && (piped.is_some() || wanted.title.is_some()) {
                io.err(&format!("Say what the task is.\n{USAGE}"));
                return 2;
            }
            if words.is_empty() {
                open_box(&wanted, io)
            } else {
                // Windows programs end a line with two characters.
                let words = words.replace("\r\n", "\n").replace('\t', "    ");
                start(wanted, words, io)
            }
        }
        "tasks" => list(io),
        _ => {
            io.err(&format!("Togle does not know \"{command}\".\n{USAGE}"));
            return 2;
        }
    };
    match done {
        Ok(()) => 0,
        Err(problem) => {
            io.err(&problem);
            1
        }
    }
}

fn start(wanted: Run, text: String, io: &mut impl Io) -> Result<(), String> {
    let start = AgentStart {
        provider: wanted.agent,
        profile: None,
        folder: wanted.folder.clone(),
        text,
        title: wanted.title,
        pictures: Vec::new(),
        task: None,
        asks: false,
        account: None,
    };
    let started = match io.ask(Action::StartAgentTask {
        start: Box::new(start),
    }) {
        Ok(Reply::AgentStarted(started)) => started,
        Err(Silent::Lost) => {
            return Err(
                "Togle did not answer. Look in Sessions before you start this task again.\n".into(),
            );
        }
        other => return Err(refused(other)),
    };
    let agent = wanted.agent.label();
    if let Some(problem) = started.problem {
        return Err(format!(
            "{agent} is open in Togle, but it does not have the task. {problem}\n"
        ));
    }
    io.out(&format!(
        "Started in Togle: {} ({agent}, {}). It asks as its own settings say. Answer it in Togle, under Sessions.\n",
        started.title,
        wanted.folder.display()
    ));
    Ok(())
}

/// Everything is checked here, so the terminal says what is wrong and the box
/// never opens with another agent than the one that was named.
fn open_box(wanted: &Run, io: &mut impl Io) -> Result<(), String> {
    let agent = wanted.agent.label();
    let setup = match io.ask(Action::LocalSetup) {
        Ok(Reply::LocalSetup(setup)) => setup,
        other => return Err(refused(other)),
    };
    if !setup
        .agents
        .iter()
        .any(|row| row.provider == wanted.agent && row.executable.is_some())
    {
        return Err(format!("{agent} is not installed on this computer.\n"));
    }
    if !wanted.folder.is_dir() {
        return Err("That folder is not there.\n".into());
    }
    let request = WindowRequest::TaskBox {
        provider: wanted.agent,
        folder: wanted.folder.clone(),
    };
    let mut reply = io.ask(Action::AskWindow {
        request: Some(request),
        program: None,
    });
    if let Ok(Reply::WindowAsked { open: false, .. }) = reply {
        return Err("Togle has no open window here, so its task box can’t open. Say the task in the command, such as: togle run claude Fix the test\n".into());
    }
    if !matches!(reply, Ok(Reply::WindowAsked { .. })) {
        return Err(refused(reply));
    }
    let_window_rise();
    while matches!(reply, Ok(Reply::WindowAsked { waits: true, .. })) && io.pause() {
        reply = io.ask(Action::AskWindow {
            request: None,
            program: None,
        });
    }
    if !matches!(
        reply,
        Ok(Reply::WindowAsked {
            open: true,
            waits: false
        })
    ) {
        return Err("Togle did not open its task box. Look at its window.\n".into());
    }
    io.out(&format!(
        "Togle's task box is open, with {agent} in {}. Type or say the task there, and press Enter.\n",
        wanted.folder.display()
    ));
    Ok(())
}

fn list(io: &mut impl Io) -> Result<(), String> {
    let mut rows = match io.ask(Action::List) {
        Ok(Reply::Sessions(rows)) => rows,
        other => return Err(refused(other)),
    };
    rows.retain(Session::agent_item);
    if rows.is_empty() {
        io.out("No tasks.\n");
        return Ok(());
    }
    // Names are a nicety. The list is still useful without them.
    let groups = match io.ask(Action::AgentGroups { known: None }) {
        Ok(Reply::AgentGroups(groups)) => groups,
        _ => AgentGroups::default(),
    };
    rows.sort_by_key(|row| (row.waiting == 0, std::cmp::Reverse(row.updated_at)));
    let mut text = String::new();
    for row in rows.iter().take(MOST) {
        let state = if row.ended {
            "stopped"
        } else if row.waiting > 0 {
            "waiting"
        } else if row.working {
            "working"
        } else {
            "idle"
        };
        let agent = agent(row);
        let title = groups
            .titles
            .get(&row.id)
            .or(row.label.as_ref())
            .map_or(agent, String::as_str);
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let folder = row.folder.file_name().unwrap_or_default().to_string_lossy();
        let _ = write!(text, "{state:<10} {agent:<12} {title}");
        if !folder.is_empty() {
            let _ = write!(text, "  ({folder})");
        }
        text.push('\n');
    }
    io.out(&text);
    Ok(())
}

fn agent(row: &Session) -> &'static str {
    match &row.cli {
        Some(profile) => profile.provider.label(),
        None if row.codex_profile.is_some() => Provider::Codex.label(),
        None => "Agent",
    }
}

fn refused(reply: Result<Reply, Silent>) -> String {
    match reply {
        Err(Silent::NotRunning) => NOT_RUNNING.into(),
        Err(Silent::Old) => {
            "This Togle is older than the command. Update Togle and try again.\n".into()
        }
        Err(Silent::Lost) => "Togle did not answer. Try again.\n".into(),
        Ok(Reply::Error(problem)) => format!("{problem}\n"),
        Ok(_) => {
            "Togle gave an answer this command does not know. Update Togle and try again.\n".into()
        }
    }
}

struct Terminal {
    endpoint: PathBuf,
    client: Option<Client>,
    waiting: Option<Instant>,
}

impl Io for Terminal {
    fn here(&self) -> PathBuf {
        std::env::current_dir().unwrap_or_default()
    }

    fn piped(&mut self) -> io::Result<Option<String>> {
        let input = io::stdin();
        if input.is_terminal() {
            return Ok(None);
        }
        let mut text = String::new();
        input.lock().take(PIPED).read_to_string(&mut text)?;
        Ok(Some(text))
    }

    fn ask(&mut self, action: Action) -> Result<Reply, Silent> {
        let new = matches!(
            action,
            Action::StartAgentTask { .. } | Action::AskWindow { .. }
        );
        if self.client.is_none() {
            let mut client = Client::connect(&self.endpoint).map_err(|_| Silent::NotRunning)?;
            client.call(Action::HostInfo).map_err(why)?;
            self.client = Some(client);
        }
        let client = self.client.as_mut().expect("connected");
        if new && !client.supports_agent_start() {
            return Err(Silent::Old);
        }
        client.call(action).map_err(why)
    }

    fn out(&mut self, text: &str) {
        let _ = io::stdout().lock().write_all(text.as_bytes());
    }

    fn err(&mut self, text: &str) {
        let _ = io::stderr().lock().write_all(text.as_bytes());
    }

    fn pause(&mut self) -> bool {
        let since = *self.waiting.get_or_insert_with(Instant::now);
        std::thread::sleep(Duration::from_millis(50));
        since.elapsed() < Duration::from_secs(3)
    }
}

fn why(error: io::Error) -> Silent {
    if error.kind() == io::ErrorKind::Unsupported {
        Silent::Old
    } else {
        Silent::Lost
    }
}

/// Runs the command against the host at `endpoint` and returns the exit code.
pub fn main(endpoint: PathBuf, args: impl Iterator<Item = std::ffi::OsString>) -> u8 {
    let args: Vec<_> = args.map(|arg| arg.to_string_lossy().into_owned()).collect();
    if args == ["claude-mail"] {
        return mcp::idle(&endpoint);
    }
    if args == ["mcp"] {
        return mcp::main(&endpoint);
    }
    let mut io = Terminal {
        endpoint,
        client: None,
        waiting: None,
    };
    run(&args, &mut io)
}

/// Windows only lets the program in front hand over the front.
pub fn let_window_rise() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn AllowSetForegroundWindow(process: u32) -> i32;
        }
        const ANY: u32 = u32::MAX;
        unsafe { AllowSetForegroundWindow(ANY) };
    }
}

/// Puts the command in the data folder, in `bin`. It names this very host, so
/// it always talks to the Togle that runs.
pub(crate) fn install(root: &Path, endpoint: &Path) -> io::Result<()> {
    let program = std::env::current_exe()?;
    let (Some(program), Some(endpoint)) = (program.to_str(), endpoint.to_str()) else {
        return Ok(());
    };
    let (name, text) = script(program, endpoint, |name| std::env::var(name).ok());
    let Some(text) = text else {
        return Ok(());
    };
    let folder = root.join("bin");
    let path = folder.join(name);
    if std::fs::read_to_string(&path).is_ok_and(|now| now == text) {
        return Ok(());
    }
    std::fs::create_dir_all(&folder)?;
    let mut file = tempfile::NamedTempFile::new_in(&folder)?;
    file.write_all(text.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o700))?;
    }
    file.persist(path)?;
    Ok(())
}

#[cfg(windows)]
fn script(
    program: &str,
    endpoint: &str,
    variable: impl Fn(&str) -> Option<String>,
) -> (&'static str, Option<String>) {
    // The command prompt reads the file in its own old character set. A
    // person's name in the path comes from Windows instead.
    let program = ["LOCALAPPDATA", "USERPROFILE"]
        .into_iter()
        .find_map(|name| {
            let folder = variable(name).filter(|folder| !folder.is_empty())?;
            let rest = program.strip_prefix(&folder)?;
            Some(format!("%{name}%{}", rest.replace('%', "%%")))
        })
        .unwrap_or_else(|| program.replace('%', "%%"));
    let text = format!("@\"{program}\" \"{endpoint}\" togle %*\r\n");
    ("togle.cmd", text.is_ascii().then_some(text))
}

#[cfg(unix)]
fn script(
    program: &str,
    endpoint: &str,
    _variable: impl Fn(&str) -> Option<String>,
) -> (&'static str, Option<String>) {
    let quoted = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let text = format!(
        "#!/bin/sh\nexec {} {} togle \"$@\"\n",
        quoted(program),
        quoted(endpoint)
    );
    ("togle", Some(text))
}

mod mcp;
#[cfg(test)]
mod tests;
