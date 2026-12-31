//! Who is at the other end of a connection. Every program of the same login can
//! open Togle's pipe, so also what an agent runs. The host asks the system for
//! that program and lets one that belongs to an agent look and use its own
//! tools, and nothing else.
//!
//! This closes the direct way. It is no wall between two programs of the same
//! login: such a program can leave the job or the Unix session that it started
//! in, let another program start one, or change the files of the person.
use super::{
    Host,
    table::{Doing, Mutex, doing},
    terminals::Terminals,
};
use crate::{
    commands::{self, Above},
    save,
};
use interprocess::local_socket::Stream;
#[cfg(not(target_os = "macos"))]
use interprocess::local_socket::prelude::*;
use std::time::{Duration, Instant};
use togle_session::{
    Action, Reply, Request, Session, TurnControl, UPDATE_REQUIRED, VERSION, collab::Party,
    geni_manage, read_frame, team, write_frame,
};

pub(super) const REFUSED: &str = "An agent opened this window or program, so it can only look. Open Togle yourself to make changes.";

/// What an agent hears when it asks for an account agent, whose conversation
/// holds mail and calendar entries.
const ACCOUNTS: &str =
    "This conversation belongs to an account. Only the person’s own Togle window can read it.";

/// The session whose words or screen `action` reads.
fn reads(action: &Action) -> Option<u64> {
    match action {
        Action::Screen { session, .. }
        | Action::Read { session, .. }
        | Action::CodexChat { session }
        | Action::EarlierChat { session, .. }
        | Action::ChatPicture { session, .. } => Some(*session),
        _ => None,
    }
}

/// Whether this session is the account agent of a check. A running terminal
/// answers without the session table.
fn of_an_account(host: &Mutex<Host>, terminals: &Terminals, session: u64) -> bool {
    terminals
        .of_an_account(session)
        .unwrap_or_else(|| host.lock().unwrap().is_account_agent(session))
}

/// What everyone may ask, also a program that an agent started. The rest is for
/// a person, so a new action belongs to the person until it stands here.
pub fn an_agent_may(action: &Action) -> bool {
    match action {
        // The tools of a session. Their key says which one asks.
        Action::SessionTool { .. }
        // What a window shows of this computer. The person's files have it too.
        | Action::HostInfo
        | Action::ReviewHostUpdate
        | Action::DeviceSetup
        | Action::List
        | Action::Read { .. }
        | Action::Screen { .. }
        | Action::CodexChat { .. }
        | Action::EarlierChat { .. }
        | Action::ChatPicture { .. }
        | Action::AgentGroups { .. }
        | Action::AgentUsage
        | Action::AgentDirectory
        | Action::LocalSetup
        | Action::Attention
        | Action::Tasks
        | Action::TaskChanges { .. }
        | Action::TaskSuggestions
        | Action::EarlierRuns { .. }
        | Action::ScheduledJobs
        | Action::ServiceReports { .. }
        | Action::InboxUnread
        | Action::Meetings
        | Action::GeniConnection
        // These are about the connection itself.
        | Action::Release { .. }
        | Action::ClearGrid { .. }
        | Action::ReleaseMicrophone
        // `togle run` and `togle tasks`. The new session names its sender.
        | Action::StartAgentTask { .. }
        | Action::AskWindow { .. }
        // An update. The host refuses it while something still runs.
        | Action::Shutdown => true,
        Action::Plans { .. } | Action::AccountPlan { .. } => action.only_looks(),
        Action::SessionPartners { request } => !request.decides() && !matches!(request,togle_session::collab::Request::Open{..} | togle_session::collab::Request::TeamRooms{..}),
        Action::GeniRoom { request } => request.looks(),
        Action::GeniSessions { request } => matches!(
            request,
            team::Request::List
                | team::Request::Open { .. }
                | team::Request::Workers { read_only: None }
        ),
        Action::GeniManage { command } => matches!(
            command,
            geni_manage::Command::Status | geni_manage::Command::Open
        ),
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Caller {
    Person,
    /// With its session, when it runs in one.
    Agent(Option<u64>),
}

/// What counts as seen when a person looks at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// A request of a helper then waits in this terminal, and the terminal
    /// stays open.
    Terminal(u64),
    /// The model then sorts the sessions by subject.
    Sessions,
}

impl Look {
    fn of(action: &Action) -> Option<Self> {
        match action {
            Action::Screen { session, .. } => Some(Self::Terminal(*session)),
            Action::AgentGroups { .. } => Some(Self::Sessions),
            _ => None,
        }
    }

    fn got(self, reply: &Reply) -> bool {
        match self {
            Self::Terminal(_) => matches!(reply, Reply::Screen(_)),
            Self::Sessions => matches!(reply, Reply::AgentGroups(_) | Reply::Ok),
        }
    }
}

/// The other end of one connection. Its program stays the same.
#[derive(Default)]
pub(super) struct Line {
    caller: Option<Caller>,
    /// What the request that has its answer now looks at.
    look: Option<Look>,
    /// When the system did not say who looks.
    unknown: Option<Instant>,
}

/// A window asks for pictures all the time. The system does not hear the same
/// question with each of them.
const AGAIN: Duration = Duration::from_secs(5);

/// A request that this program may make. Only [`Line::next`] gives one out, and
/// no answer starts without one. So a new answer, however early it comes,
/// cannot leave out the question who asks.
pub(super) struct Checked(Action);

impl Checked {
    pub fn action(&self) -> &Action {
        &self.0
    }

    pub fn into_action(self) -> Action {
        self.0
    }
}

impl Line {
    /// The next request that may have an answer. It answers the refused ones
    /// itself. Nothing when the connection is over.
    pub fn next(
        &mut self,
        host: &Mutex<Host>,
        terminals: &Terminals,
        stream: &mut Stream,
    ) -> Option<(Checked, Doing)> {
        while let Ok(Some(request)) = read_frame::<Request<serde_json::Value>>(stream) {
            let name = request.action["action"].as_str().unwrap_or("unnamed");
            // HostInfo is a read-only probe with the same envelope across protocol versions.
            if request.version != VERSION && name != "host_info" {
                write_frame(stream, &Reply::Error(UPDATE_REQUIRED.into())).ok()?;
                continue;
            }
            let doing = doing(name);
            let action = serde_json::from_value(request.action).ok()?;
            match self.check(host, terminals, stream, action) {
                Ok(checked) => return Some((checked, doing)),
                Err(reply) => write_frame(stream, &*reply).ok()?,
            }
        }
        None
    }

    fn ask(&mut self, host: &Mutex<Host>, stream: &Stream) {
        self.caller = self.caller.or_else(|| who(host, program(stream)?));
    }

    /// Marks what a person saw. A program of an agent can look, and nothing
    /// changes for the person. The answer went out before, so no picture waits
    /// for the question who asks.
    pub fn looked(
        &mut self,
        host: &Mutex<Host>,
        terminals: &Terminals,
        stream: &Stream,
        reply: &Reply,
    ) {
        let Some(look) = self.look.take().filter(|look| look.got(reply)) else {
            return;
        };
        if self.caller.is_none() {
            // While the table is busy, the next picture can ask.
            if self.unknown.is_some_and(|at| at.elapsed() < AGAIN) || host.try_lock().is_err() {
                return;
            }
            self.ask(host, stream);
            self.unknown = self.caller.is_none().then(Instant::now);
        }
        self.count(look, host, terminals);
    }

    fn count(&self, look: Look, host: &Mutex<Host>, terminals: &Terminals) {
        if self.caller != Some(Caller::Person) {
            return;
        }
        match look {
            Look::Terminal(session) => terminals.viewed(session),
            #[cfg(feature = "geni-api")]
            Look::Sessions => host.lock().unwrap().sorting.viewed(),
            #[cfg(not(feature = "geni-api"))]
            Look::Sessions => {
                let _ = host;
            }
        }
    }

    /// Lets a window say at once that it can only look.
    pub fn tell(&mut self, host: &Mutex<Host>, stream: &Stream, reply: &mut Reply) {
        if let Reply::HostInfo { looks_only, .. } = reply {
            self.ask(host, stream);
            *looks_only = self.caller != Some(Caller::Person);
        }
        // The names of a person's accounts are for the person, and only their
        // own window opens the terminal of one.
        if let Reply::ScheduledJobs(jobs) = reply
            && !(jobs.source_links.is_empty() && jobs.account_terminals.is_empty())
        {
            self.ask(host, stream);
            if self.caller != Some(Caller::Person) {
                jobs.source_links.clear();
                jobs.account_terminals.clear();
            }
        }
    }

    /// Gives the action back, or the answer for a program that may not ask it.
    /// When nobody can say who asks, only a look goes through.
    fn check(
        &mut self,
        host: &Mutex<Host>,
        terminals: &Terminals,
        stream: &Stream,
        action: Action,
    ) -> Result<Checked, Box<Reply>> {
        self.look = Look::of(&action);
        // A key in a child environment alone is insufficient. Only the
        // bridge launched directly by this session's CLI may present it.
        #[cfg(feature = "geni-api")]
        if let Action::SessionTool { ask } = &action {
            let chain = program(stream).map(commands::above).unwrap_or_default();
            let allowed = host.lock().unwrap().cli.values().any(|journal| {
                journal.holds(&ask.key.0)
                    && journal.bridge_pid().is_some_and(|root| {
                        bridge_of(
                            &chain,
                            root,
                            journal.session.cli.as_ref().map(|p| p.provider),
                        )
                    })
            });
            if !allowed {
                return Err(Box::new(Reply::Error(togle_session::collab::NO_KEY.into())));
            }
        }
        let starts = matches!(action, Action::StartAgentTask { .. });
        if an_agent_may(&action) && !starts {
            // Only a person reads what an account agent holds, and someone
            // that nobody can name is not known to be one.
            if self.caller != Some(Caller::Person)
                && let Some(session) = reads(&action)
                && of_an_account(host, terminals, session)
            {
                self.ask(host, stream);
                if self.caller != Some(Caller::Person) {
                    return Err(Box::new(Reply::Error(ACCOUNTS.into())));
                }
            }
            return Ok(Checked(action));
        }
        self.ask(host, stream);
        match (self.caller, action) {
            (Some(Caller::Person), action) => {
                if let Some(session) = writes_to(&action)
                    && let Some(agent) = host.lock().unwrap().cli.get(&session)
                {
                    agent.person_acts();
                }
                Ok(Checked(action))
            }
            (Some(Caller::Agent(Some(session))), Action::StartAgentTask { start }) => {
                let saves = save::Scope::open();
                let started = {
                    let mut host = host.lock().unwrap();
                    let Some(sender) = sender(&mut host, session) else {
                        return Err(refused());
                    };
                    host.start_agent_task(*start, Some(sender))
                };
                let saved = saves.wait();
                let started = started.and_then(|reply| saved.map(|()| reply));
                let started = started.unwrap_or_else(|error| Reply::Error(error.to_string()));
                Err(Box::new(started))
            }
            _ => Err(refused()),
        }
    }
}

fn refused() -> Box<Reply> {
    Box::new(Reply::Error(REFUSED.into()))
}

/// The session as the sender of the words that its agent gives a new one.
/// Without a record nothing could say who wrote them.
fn sender(host: &mut Host, session: u64) -> Option<Party> {
    #[cfg(feature = "geni-api")]
    return host.own_party(session).ok();
    #[cfg(not(feature = "geni-api"))]
    {
        let _ = (host, session);
        None
    }
}

/// The session in which a person says something with this action. Keys in its
/// terminal count where they arrive.
fn writes_to(action: &Action) -> Option<u64> {
    match action {
        Action::CodexSend { session, .. }
        | Action::InterruptAndSend { session, .. }
        | Action::SendChatImage { session, .. }
        | Action::CodexAnswer { session, .. }
        | Action::ControlTurn {
            session,
            control: TurnControl::Send | TurnControl::StopAndSend,
        } => Some(*session),
        _ => None,
    }
}

#[cfg(windows)]
fn program(stream: &Stream) -> Option<u32> {
    stream.peer_creds().ok()?.pid().filter(|pid| *pid != 0)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn program(stream: &Stream) -> Option<u32> {
    let pid = stream.peer_creds().ok()?.pid()?;
    u32::try_from(pid).ok().filter(|pid| *pid != 0)
}

#[cfg(target_os = "macos")]
fn program(stream: &Stream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let Stream::UdSocket(stream) = stream;
    let mut pid: libc::pid_t = 0;
    let mut size = size_of::<libc::pid_t>() as libc::socklen_t;
    // The socket is open, and both values belong to this call.
    let read = unsafe {
        libc::getsockopt(
            stream.inner().as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &raw mut size,
        )
    };
    u32::try_from(pid).ok().filter(|pid| read == 0 && *pid != 0)
}

fn runs_agent(session: &Session) -> bool {
    session.cli.is_some() || session.program.is_some() || session.codex_profile.is_some()
}

/// `None` when the system does not say enough.
fn who(host: &Mutex<Host>, pid: u32) -> Option<Caller> {
    if pid == std::process::id() {
        return Some(Caller::Person);
    }
    // Asking for one job is quick. A look at every program is not.
    #[cfg(windows)]
    let (agent, above) = (crate::process::agents::has(pid)?, Vec::<Above>::new());
    #[cfg(unix)]
    let (agent, above) = {
        let above = commands::above(pid);
        // This host started it, in a terminal or behind one.
        let own = std::process::id();
        (above.iter().any(|program| program.pid == own), above)
    };
    #[cfg(unix)]
    if above.is_empty() {
        return None;
    }
    let found = {
        let host = host.lock().unwrap();
        let mut open = host.sessions.values().map(|session| &session.process);
        let mut inside = open.by_ref().filter(|process| {
            let first = process.session.pid;
            process.started(pid) || above.iter().any(|program| program.pid == first)
        });
        inside.next().map(|process| {
            (
                process.session.id,
                process.session.pid,
                runs_agent(&process.session),
            )
        })
    };
    Some(match found {
        Some((session, _, true)) => Caller::Agent(Some(session)),
        // A person works in a shell, unless an agent does that was started in
        // it by hand.
        Some((session, shell, false)) => {
            let above = if above.is_empty() {
                commands::above(pid)
            } else {
                above
            };
            if above.is_empty() {
                return None;
            }
            let mut inside = above.iter().take_while(|program| program.pid != shell);
            if inside.any(is_agent) {
                Caller::Agent(Some(session))
            } else {
                Caller::Person
            }
        }
        None if agent => Caller::Agent(None),
        None => Caller::Person,
    })
}

/// Match the OS process chain, including the common npm shim. A shell
/// launched *by* the CLI, another provider, or a second nested CLI is not
/// that shim. Unknown process ancestry is never enough.
#[cfg(any(test, feature = "geni-api"))]
fn bridge_of(chain: &[Above], root: u32, provider: Option<togle_session::Provider>) -> bool {
    let Some((_, parents)) = chain.split_first() else {
        return false;
    };
    let Some(index) = parents.iter().position(|p| p.pid == root) else {
        return false;
    };
    if index == 0 {
        return true;
    }
    let Some(provider) = provider else {
        return false;
    };
    let cli = provider.key();
    let parent = stem(&parents[0].name);
    let launch = stem(&parents[index].name);
    let shim = matches!(launch.as_str(), "cmd" | "sh" | "bash");
    let runtime = |name: &str| matches!(name, "node" | "bun" | "deno");
    match index {
        1 if shim => parent == cli || runtime(&parent),
        1 if runtime(&launch) => parent == cli,
        2 if shim => parent == cli && runtime(&stem(&parents[1].name)),
        _ => false,
    }
}

/// The last part of a path without its ending.
fn stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = name.split('.').next().unwrap_or(name);
    name.trim_start_matches('-').to_ascii_lowercase()
}

fn is_agent(program: &Above) -> bool {
    let name = stem(&program.name);
    if crate::local::directory::is_agent(&name) {
        return true;
    }
    // Some of them are a script that one of these runs.
    let runs_scripts =
        matches!(name.as_str(), "node" | "bun" | "deno") || name.starts_with("python");
    runs_scripts
        && commands::words(program.pid).is_some_and(|words| {
            let script = words.iter().skip(1).find(|word| !word.starts_with('-'));
            script.is_some_and(|script| names_agent(script))
        })
}

/// `…/@anthropic-ai/claude-code/cli.js` or `…/bin/codex.js`
fn names_agent(script: &str) -> bool {
    crate::local::directory::is_agent(&stem(script))
        || script
            .split(['/', '\\'])
            .any(|part| matches!(part, "claude-code" | "gemini-cli" | "qwen-code"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{
        collab::{Request, Right},
        team::Key,
    };

    #[test]
    fn a_nested_cli_cannot_use_an_inherited_mailbox_key() {
        let row = |pid, name: &str| Above {
            pid,
            name: name.into(),
        };
        let cli = Some(togle_session::Provider::Codex);
        let mcp = row(3, "togle.exe");
        let root = row(1, "codex.exe");
        assert!(bridge_of(&[mcp.clone(), root.clone()], 1, cli));
        assert!(bridge_of(
            &[mcp.clone(), row(2, "codex.exe"), row(1, "node.exe")],
            1,
            cli
        ));
        for child in ["agy.exe", "codex.exe", "cmd.exe", "claude.exe"] {
            assert!(!bridge_of(
                &[mcp.clone(), row(2, child), root.clone()],
                1,
                cli
            ));
        }
        assert!(!bridge_of(&[mcp, root], 4, cli));
    }

    #[test]
    fn an_agent_looks_and_a_person_decides() {
        let partners = |request| Action::SessionPartners { request };
        let right = Some(Right::Read);
        let (from, to) = (Key::here(1), Key::here(2));
        let workers = |read_only| Action::GeniSessions {
            request: team::Request::Workers { read_only },
        };
        let manage = |command| Action::GeniManage { command };
        for choice in [
            // Rights, reviews and the limits of agents.
            partners(Request::Allow { from, to, right }),
            partners(Request::Decide {
                message: "m-1".into(),
                send: true,
            }),
            partners(Request::Tools { on: Some(true) }),
            partners(Request::TeamRooms {
                selected: None,
                lead: None,
                before: None,
            }),
            partners(Request::TeamMessage {
                team: "crew".into(),
                revision: 1,
                id: "mine".into(),
                text: "Do this".into(),
            }),
            workers(Some(false)),
            manage(geni_manage::Command::Pause { paused: false }),
            manage(geni_manage::Command::Workers {
                access: geni_manage::WorkerAccess::AskFirst,
            }),
            // What an agent asked the person.
            Action::CodexDecide {
                session: 1,
                request: 1,
                allow: true,
                always: false,
                mark: None,
            },
            Action::CodexAnswer {
                session: 1,
                request: 1,
                answers: Vec::new(),
            },
            Action::SetCodexYolo {
                session: 1,
                enabled: true,
                version: 1,
                seen: None,
            },
            // Words and keys for any session.
            Action::CodexSend {
                session: 2,
                text: "Go on".into(),
                quote: None,
                draft_version: None,
            },
            Action::Acquire { session: 2 },
            Action::AttachAgent { session: 2, pid: 1 },
            Action::Input {
                session: 2,
                sequence: 0,
                bytes: b"\r".to_vec(),
            },
            // Sessions, accounts and devices.
            Action::Stop { session: 2 },
            Action::ResumeCli { session: 2 },
            Action::TakeOver { session: 2 },
            Action::Start {
                program: "sh".into(),
                args: Vec::new(),
                folder: "/".into(),
            },
            Action::OpenShell { parent: 2 },
            Action::DeviceRecoveryKey,
            // The window of the person shows what someone asked for.
            Action::TakeWindowRequest {
                program: "togle".into(),
            },
            Action::SignOutDevices,
            Action::DeleteProfile {
                profile: togle_session::AgentProfile {
                    provider: togle_session::Provider::Codex,
                    id: "profile-1".into(),
                    name: "Old".into(),
                },
            },
            Action::SetProjectSharing {
                sharing: Default::default(),
            },
            Action::SetDeviceSharing {
                device: "phone".into(),
                sharing: Default::default(),
            },
            Action::SetDeviceTerminal {
                device: "phone".into(),
                enabled: true,
            },
            Action::StartDeviceRead {
                device: "phone".into(),
                task: None,
                include_setup: false,
                rich_chat: false,
            },
        ] {
            assert!(!an_agent_may(&choice), "{choice:?}");
        }
        // The window and the command need these.
        for other in [
            Action::HostInfo,
            Action::List,
            Action::AgentGroups { known: None },
            Action::LocalSetup,
            Action::CodexChat { session: 1 },
            Action::Shutdown,
            partners(Request::Held),
            partners(Request::Tools { on: None }),
            workers(None),
            manage(geni_manage::Command::Status),
        ] {
            assert!(an_agent_may(&other), "{other:?}");
        }
    }

    /// The conversation of an account agent holds mail, so no agent reads it
    /// by its number.
    #[test]
    fn only_a_person_reads_an_account_agent() {
        use crate::cli::scripted::{Cli, Mode};
        use interprocess::local_socket::traits::Stream as _;

        let root = tempfile::tempdir().unwrap();
        let workspace = crate::workspace::Workspace::open(root.path()).unwrap();
        let mut host = Host::new(workspace, root.path().to_owned()).unwrap();
        // Number 7 runs and is an account agent, 8 is one that ended, and 9
        // is an ended session of the person.
        let cli = Cli::new(Mode::Idle);
        let mut process = cli.terminal();
        process.session.account_agent = true;
        let row = process.session.clone();
        host.cli.insert(7, cli.journal);
        host.insert(process).unwrap();
        for (id, account) in [(8, true), (9, false)] {
            host.saved.push(Session {
                id,
                ended: true,
                account_agent: account,
                queued_start: false,
                ..row.clone()
            });
        }
        let terminals = host.terminals.clone();
        let host = Mutex::new(host);

        #[cfg(windows)]
        let pipe = format!("togle-asked-by-{}", std::process::id());
        // Let the listener create its private directory regardless of the test runner's umask.
        #[cfg(unix)]
        let pipe = root.path().join("socket/host");
        let listener = crate::server::listen(pipe.as_ref()).unwrap();
        let _client = Stream::connect(crate::endpoint(pipe.as_ref()).unwrap()).unwrap();
        let stream = loop {
            use interprocess::local_socket::traits::Listener as _;
            match listener.accept() {
                Ok(stream) => break stream,
                Err(_) => std::thread::yield_now(),
            }
        };

        let reads = |session| {
            [
                Action::Screen {
                    session,
                    revision: None,
                    history_rows: 0,
                    packed: false,
                    drawing: None,
                    grid: None,
                },
                Action::Read { session, after: 0 },
                Action::CodexChat { session },
                Action::EarlierChat {
                    session,
                    before: String::new(),
                },
                Action::ChatPicture {
                    session,
                    message: String::new(),
                    image: 0,
                    large: false,
                },
            ]
        };
        for (caller, may) in [
            (Caller::Person, [true, true, true]),
            (Caller::Agent(None), [false, false, true]),
            (Caller::Agent(Some(1)), [false, false, true]),
        ] {
            let mut line = Line {
                caller: Some(caller),
                ..Line::default()
            };
            for (session, may) in [7, 8, 9].into_iter().zip(may) {
                for action in reads(session) {
                    let asked = format!("{action:?}");
                    let checked = line.check(&host, &terminals, &stream, action);
                    assert_eq!(checked.is_ok(), may, "{caller:?} {asked}");
                }
            }
        }
    }

    /// Sorting spends the allowance of the person.
    #[cfg(feature = "geni-api")]
    #[test]
    fn only_a_person_has_the_sessions_in_view() {
        let root = tempfile::tempdir().unwrap();
        let workspace = crate::workspace::Workspace::open(root.path()).unwrap();
        let host = Host::new(workspace, root.path().to_owned()).unwrap();
        let terminals = host.terminals.clone();
        let host = Mutex::new(host);
        let look = Look::of(&Action::AgentGroups { known: None }).unwrap();
        assert!(look.got(&Reply::Ok) && !look.got(&Reply::Error("No".into())));
        for (caller, counts) in [
            (None, false),
            (Some(Caller::Agent(None)), false),
            (Some(Caller::Agent(Some(1))), false),
            (Some(Caller::Person), true),
        ] {
            let line = Line {
                caller,
                ..Line::default()
            };
            line.count(look, &host, &terminals);
            let seen = host.lock().unwrap().sorting.in_view();
            assert_eq!(seen, counts, "{caller:?}");
        }
        // Reading words shows nothing to a person.
        assert_eq!(Look::of(&Action::CodexChat { session: 1 }), None);
    }

    #[test]
    fn an_agent_is_known_by_its_program_or_by_its_script() {
        for name in ["claude.exe", "codex", "/usr/local/bin/gemini", "-aider"] {
            assert!(crate::local::directory::is_agent(&stem(name)), "{name}");
        }
        for script in [
            r"C:\Users\me\npm\node_modules\@anthropic-ai\claude-code\cli.js",
            "/usr/lib/node_modules/@openai/codex/bin/codex.js",
        ] {
            assert!(names_agent(script), "{script}");
        }
        for other in ["/work/claude/build.js", "server.js", "togle.exe"] {
            assert!(!names_agent(other), "{other}");
        }
    }
}
