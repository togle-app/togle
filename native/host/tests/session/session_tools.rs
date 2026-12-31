//! Sessions of two CLIs work together through `togle mcp` as a program of its
//! own beside a real host. The made-up agents start the server from the
//! options that the host gave them, as Claude Code and Codex do.
use super::{Running, endpoint, every_action::every_action, fixture_host, list, test_agent, until};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{
    Action, GroupChange, Provider, Reply, Session,
    collab::{Letter, NO_KEY, Receipt, Request, Response, Right, UNKNOWN},
    team::Key,
};

struct Desk {
    dir: tempfile::TempDir,
    folder: PathBuf,
    agent: PathBuf,
    endpoint: PathBuf,
    host: Option<Running>,
    client: Option<Client>,
    accounts: u32,
}

struct Agent {
    session: Session,
    home: PathBuf,
}

impl Agent {
    fn server_pid(&self) -> Option<std::num::NonZeroU32> {
        let file = format!("tool-server-{}.pid", self.session.pid);
        let value = fs::read_to_string(self.home.join(file)).ok()?;
        value.strip_suffix('\n')?.parse().ok()
    }

    fn reminders(&self) -> usize {
        self.log()
            .lines()
            .filter(|line| *line == "Togle: new agent messages. Read them with check_messages.")
            .count()
    }

    fn log(&self) -> String {
        let file = format!("fixture-{}.txt", self.session.pid);
        // The test reads while the fixture writes. A key or JSON reply
        // is complete only after the fixture has written the newline.
        let mut log = fs::read_to_string(self.home.join(file)).unwrap_or_default();
        log.truncate(log.rfind('\n').map_or(0, |end| end + 1));
        log
    }

    /// What its tools answered, the oldest first.
    fn answers(&self) -> Vec<Value> {
        let log = self.log();
        let answers = log.lines().filter_map(|line| line.strip_prefix("answer "));
        answers
            .map(|answer| serde_json::from_str(answer).unwrap())
            .collect()
    }

    fn key(&self) -> Key {
        Key::here(self.session.id)
    }
}

impl Desk {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Storefront");
        fs::create_dir(&folder).unwrap();
        let agent = test_agent(dir.path());
        let endpoint = endpoint(dir.path());
        let mut desk = Self {
            dir,
            folder,
            agent,
            endpoint,
            host: None,
            client: None,
            accounts: 0,
        };
        desk.starts();
        desk
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    /// How many files with options for a start there are.
    fn options(&self) -> usize {
        let files = fs::read_dir(self.root().join("tools"));
        files.map_or(0, |files| files.count())
    }

    /// The key that an agent has in its environment.
    fn key_of(&mut self, agent: &Agent) -> String {
        self.rests(agent);
        self.types(agent, "key");
        let key = until(|| {
            let log = agent.log();
            let key = log.lines().find_map(|line| line.strip_prefix("key "));
            key.map(str::to_owned)
        });
        assert_eq!(key.len(), 64);
        key
    }

    fn starts(&mut self) {
        self.client = None;
        if let Some(previous) = self.host.take() {
            // Running kills and waits for this fixture's host. A forced exit
            // leaves its Unix socket behind in the temporary directory.
            drop(previous);
            #[cfg(unix)]
            if self.endpoint.exists() {
                fs::remove_file(&self.endpoint).unwrap();
            }
        }
        let mut host = fixture_host();
        host.arg(&self.endpoint)
            .arg("serve")
            .env("TOGLE_NATIVE_DEV_DATA", self.root())
            .env_remove("TOGLE_NATIVE_UPDATE_GATE")
            // An agent that starts a host does not hand its own key on.
            .env("TOGLE_SESSION_KEY", "f".repeat(64))
            .stdin(Stdio::null());
        for provider in Provider::ALL {
            let name = provider.key().to_ascii_uppercase();
            host.env(format!("TOGLE_NATIVE_{name}"), &self.agent);
        }
        self.host = Some(Running(host.spawn().unwrap()));
        let endpoint = self.endpoint.clone();
        let mut client = until(|| Client::connect(&endpoint).ok());
        client.call(Action::HostInfo).unwrap();
        assert!(client.supports_session_tools());
        self.client = Some(client);
    }

    fn call(&mut self, action: Action) -> Reply {
        self.client.as_mut().unwrap().call(action).unwrap()
    }

    fn agent(&mut self, provider: Provider) -> Agent {
        self.accounts += 1;
        let save = Action::SaveProfile {
            provider,
            id: None,
            name: format!("Work {}", self.accounts),
        };
        let profile = match self.call(save) {
            Reply::Profile(profile) => profile,
            other => panic!("Could not add the account: {other:?}"),
        };
        let launch = Action::LaunchProfile {
            provider,
            id: profile.id.clone(),
            folder: self.folder.clone(),
        };
        let session = match self.call(launch) {
            Reply::Started(session) => session,
            other => panic!("Could not start the agent: {other:?}"),
        };
        let home = self.root().join(provider.key()).join(&profile.id);
        let agent = Agent { session, home };
        self.rests(&agent);
        // A ready prompt is independent from MCP registration.
        if matches!(provider, Provider::Claude | Provider::Codex)
            && matches!(
                self.call(Action::SessionPartners {
                    request: Request::Tools { on: None }
                }),
                Reply::SessionPartners(Response::Tools { on: true })
            )
        {
            until(|| agent.server_pid());
        }
        agent
    }

    fn rests(&mut self, agent: &Agent) {
        until(|| {
            let rows = list(self.client.as_mut().unwrap());
            let row = rows.iter().find(|row| row.id == agent.session.id)?;
            use togle_session::AgentStatus::{Idle, Ready};
            matches!(row.agent_status, Some(Ready | Idle)).then_some(())
        });
    }

    /// Every session that the host has open.
    fn running(&mut self) -> Vec<u64> {
        let rows = list(self.client.as_mut().unwrap());
        rows.iter().map(|row| row.id).collect()
    }

    /// A person types a line into the terminal of an agent.
    fn types(&mut self, agent: &Agent, line: &str) {
        let session = agent.session.id;
        let sequence = match self.call(Action::Acquire { session }) {
            Reply::Acquired { next_input } => next_input,
            other => panic!("Could not acquire session {session}: {other:?}"),
        };
        let bytes = format!("{line}\r").into_bytes();
        // As in the desktop writer, only retry a known pre-admission refusal.
        until(|| {
            let input = Action::Input {
                session,
                sequence,
                bytes: bytes.clone(),
            };
            match self.call(input) {
                Reply::Queued => Some(()),
                Reply::Error(text) if text == "Terminal input queue is full" => None,
                other => panic!("Session {session} input {sequence}: {other:?}"),
            }
        });
    }

    /// Lets an agent call a tool. The answer is the JSON that it reads, or
    /// the words of a refusal.
    fn tool(&mut self, agent: &Agent, name: &str, words: Value) -> Result<Value, String> {
        self.rests(agent);
        let before = agent.answers().len();
        self.types(agent, &format!("tool {name} {words}"));
        let answer = until(|| agent.answers().into_iter().nth(before));
        read(&answer)
    }

    /// A person's chat message. Terminal commands in this fixture only
    /// simulate what the current agent does.
    fn instruct(&mut self, agent: &Agent, instruction: &str) {
        self.rests(agent);
        let reply = self.call(Action::CodexSend {
            session: agent.session.id,
            text: instruction.into(),
            quote: None,
            draft_version: None,
        });
        assert!(!matches!(reply, Reply::Error(_)), "{reply:?}");
        until(|| agent.log().contains(instruction).then_some(()));
        self.rests(agent);
    }

    fn allow(&mut self, from: &Agent, to: &Agent, right: Option<Right>) {
        let request = Request::Allow {
            from: from.key(),
            to: to.key(),
            right,
        };
        let reply = self.call(Action::SessionPartners { request });
        assert!(
            matches!(reply, Reply::SessionPartners(Response::Done)),
            "{reply:?}"
        );
    }

    /// A directory is ordered independently of which other agent we test.
    fn peer(&mut self, from: &Agent, provider: Provider) -> Value {
        let seen = self.tool(from, "list_sessions", json!({})).unwrap();
        seen["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["cli"] == provider.label())
            .unwrap_or_else(|| panic!("Expected {} in {seen}", provider.label()))
            .clone()
    }

    fn archive(&mut self, agent: &Agent, archived: bool) {
        let Reply::AgentGroups(groups) = self.call(Action::AgentGroups { known: None }) else {
            panic!("Expected the session groups");
        };
        let change = GroupChange::Archive {
            session: agent.session.id,
            archived,
        };
        let reply = self.call(Action::ChangeAgentGroups {
            version: groups.version,
            change,
        });
        assert!(matches!(reply, Reply::AgentGroups(_)), "{reply:?}");
    }

    /// A program of the agent sends this to the host without the tools.
    fn asks_host(&mut self, agent: &Agent, action: Action) -> String {
        self.rests(agent);
        let answers = || {
            let log = agent.log();
            let answers = log.lines().filter_map(|line| line.strip_prefix("host "));
            answers.map(str::to_owned).collect::<Vec<_>>()
        };
        let before = answers().len();
        let version = togle_session::VERSION;
        let request = togle_session::Request { version, action };
        let request = serde_json::to_string(&request).unwrap();
        let line = format!("ask {} {request}", self.endpoint.display());
        self.types(agent, &line);
        until(|| answers().into_iter().nth(before))
    }

    fn held(&mut self) -> Vec<Letter> {
        let request = Request::Held;
        match self.call(Action::SessionPartners { request }) {
            Reply::SessionPartners(Response::Held { letters, .. }) => letters,
            other => panic!("Expected what waits, got {other:?}"),
        }
    }

    /// The same from a terminal without an agent of Togle, where a person
    /// works. `through` is a program that the person started there.
    fn asks_from_a_terminal(&mut self, action: Action, through: Option<&Path>) -> String {
        let version = togle_session::VERSION;
        let request = togle_session::Request { version, action };
        let file = self.dir.path().join("terminal-asks");
        let mut args = vec![
            "--ask".into(),
            self.endpoint.display().to_string(),
            serde_json::to_string(&request).unwrap(),
            file.display().to_string(),
        ];
        args.extend(through.map(|program| program.display().to_string()));
        let start = Action::Start {
            program: self.agent.clone(),
            args,
            folder: self.folder.clone(),
        };
        let Reply::Started(session) = self.call(start) else {
            panic!("Could not open the terminal");
        };
        let answer = until(|| {
            fs::read_to_string(&file)
                .ok()
                .filter(|text| !text.is_empty())
        });
        until(|| {
            let rows = list(self.client.as_mut().unwrap());
            let row = rows.iter().find(|row| row.id == session.id);
            row.is_none_or(|row| row.ended).then_some(())
        });
        fs::remove_file(&file).unwrap();
        answer
    }

    fn letters(&mut self, agent: &Agent) -> Vec<Letter> {
        let request = Request::Open {
            session: agent.session.id,
            browse: None,
        };
        match self.call(Action::SessionPartners { request }) {
            Reply::SessionPartners(Response::Open { view }) => view.letters,
            other => panic!("Expected a view, got {other:?}"),
        }
    }

    /// `togle mcp` with a key that the test chose, or without one.
    fn stranger(&self, key: Option<&str>) -> Result<Value, String> {
        let mut server = fixture_host();
        server
            .arg(&self.endpoint)
            .args(["togle", "mcp"])
            .env_remove("TOGLE_SESSION_KEY")
            .env_remove("TOGLE_SESSION_KEY_COPY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if let Some(key) = key {
            server.env("TOGLE_SESSION_KEY", key);
        }
        let mut server = server.spawn().unwrap();
        let mut input = server.stdin.take().unwrap();
        let params = json!({"name": "list_sessions", "arguments": {}});
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params});
        writeln!(input, "{request}").unwrap();
        drop(input);
        let output = server.wait_with_output().unwrap();
        assert!(output.status.success());
        read(&serde_json::from_slice(&output.stdout).unwrap())
    }
}

fn read(answer: &Value) -> Result<Value, String> {
    let result = &answer["result"];
    let text = result["content"][0]["text"].as_str().expect("An answer");
    if result["isError"] == true {
        return Err(text.into());
    }
    Ok(serde_json::from_str(text).unwrap())
}

/// Every file below a folder that has these words, without what the made-up
/// agents wrote down.
fn files_with(folder: &Path, words: &str, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_with(&path, words, found);
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let text = fs::read(&path).unwrap_or_default();
        let has = text
            .windows(words.len())
            .any(|part| part == words.as_bytes());
        if has && !name.starts_with("fixture-") {
            found.push(path);
        }
    }
}

/// Runs both paths through the actual host, PTYs and MCP processes. The
/// provider programs are the disposable agents in this test workspace.
#[test]
fn a_saved_team_replies_in_its_room_or_privately_to_the_original_lead_session() {
    if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        return;
    }
    let mut desk = Desk::new();
    let leader = desk.agent(Provider::Codex);
    let worker = desk.agent(Provider::Claude);
    let worker_id = desk.peer(&leader, Provider::Claude)["id"].clone();
    let post = |desk: &mut Desk, value| {
        let request = serde_json::from_value::<Request>(value).unwrap();
        let answer = desk.call(Action::SessionPartners { request });
        assert!(
            matches!(answer, Reply::SessionPartners(Response::Done)),
            "{answer:?}"
        );
    };
    let room = |desk: &mut Desk| {
        let request = Request::TeamRooms {
            selected: Some("review".into()),
            lead: None,
            before: None,
        };
        let Reply::SessionPartners(Response::TeamRooms {
            setup,
            info,
            active,
            ..
        }) = desk.call(Action::SessionPartners { request })
        else {
            panic!("Expected team room")
        };
        assert_eq!(setup.teams.len(), 1);
        (setup, info, active)
    };
    post(
        &mut desk,
        json!({"op":"save_team","team":{"id":"review","revision":0,"name":"Review","members":[
        {"session":leader.session.id,"role":"Lead","prompt":"Coordinate","level":0,"mode":"automatic"},
        {"session":worker.session.id,"role":"Reviewer","prompt":"Check the diff","level":1,"mode":"balanced"}
    ]},"automatic":true}),
    );
    let (setup, _, active) = room(&mut desk);
    assert!(!active && setup.goals.is_empty());
    let teams = desk.tool(&leader, "list_sessions", json!({})).unwrap();
    assert_eq!(teams["leading"][0]["id"], "review");
    let question = json!({"op":"team_message","team":"review","revision":1,"id":"first","text":"Which version was tested?"});
    post(&mut desk, question.clone());
    post(&mut desk, question);
    let first = desk.tool(&leader, "check_messages", json!({})).unwrap();
    assert_eq!(first["goals"][0]["channel"], "room");
    assert_eq!(first["goals"][0]["context"]["goal"], "first");
    desk.tool(
        &leader,
        "goal_status",
        json!({"goal":"first","confirm":true}),
    )
    .unwrap();
    desk.tool(
        &leader,
        "finish_goal",
        json!({"goal":"first","summary":"The local build."}),
    )
    .unwrap();
    let (setup, _, active) = room(&mut desk);
    assert!(!active);
    assert_eq!(setup.goals.len(), 1);
    assert_eq!(setup.goals[0].summary.as_deref(), Some("The local build."));
    // No goal, no per-worker setup. A real chat submission binds the
    // current turn. The regular lead session can delegate directly.
    let private =
        json!({"session":worker_id,"team":"review","text":"Check a private diff","id":"personal"});
    assert!(desk.tool(&leader, "assign_task", private.clone()).is_err());
    desk.instruct(&leader, "Please check a private diff with the reviewer");
    let message = desk.tool(&leader, "assign_task", private.clone()).unwrap()["message"].clone();
    assert!(message.is_string());
    assert_eq!(
        desk.tool(&leader, "assign_task", private).unwrap()["message"],
        message
    );
    let (setup, info, active) = room(&mut desk);
    assert!(active);
    assert_eq!(info.direct.len(), 1);
    assert_eq!(info.direct[0].roles, ["Reviewer"]);
    assert!(
        !serde_json::to_string(&(setup, info))
            .unwrap()
            .contains("private diff")
    );
    let mail = desk.tool(&worker, "check_messages", json!({})).unwrap();
    assert_eq!(mail["received"].as_array().unwrap().len(), 1);
    assert_eq!(mail["received"][0]["message"], message);
    assert_eq!(mail["received"][0]["assignment"]["active"], true);
    desk.tool(&worker, "check_messages", json!({"confirm":message}))
        .unwrap();
    desk.tool(
        &worker,
        "complete_task",
        json!({"message":message,"text":"Private answer."}),
    )
    .unwrap();
    let (setup, info, active) = room(&mut desk);
    assert!(!active && info.direct.is_empty());
    assert_eq!(setup.goals.len(), 1);
    post(
        &mut desk,
        json!({"op":"team_message","team":"review","revision":1,"id":"again","text":"And staging?"}),
    );
    let next = desk.tool(&leader, "check_messages", json!({})).unwrap();
    let body = &next["goals"][0];
    assert_eq!(body["context"]["goal"], "again");
    assert_eq!(body["recent"][0]["reply"], "The local build.");
    assert!(!body.to_string().to_lowercase().contains("private"));
    assert_eq!(leader.reminders() + worker.reminders(), 0);
}

#[test]
fn the_bridge_only_accepts_host_issued_assignment_context() {
    if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        return;
    }
    let mut desk = Desk::new();
    let leader = desk.agent(Provider::Codex);
    let worker = desk.agent(Provider::Claude);
    let worker_id = desk.peer(&leader, Provider::Claude)["id"].clone();
    let leader_id = desk.peer(&worker, Provider::Codex)["id"].clone();
    let args =
        json!({"session":worker_id,"text":"Review a synthetic diff","id":"request","goal":"goal1"});
    assert!(desk.tool(&leader, "assign_task", args.clone()).is_err());
    let mut user = |value| {
        let request = serde_json::from_value::<Request>(value).unwrap();
        assert!(matches!(
            desk.call(Action::SessionPartners { request }),
            Reply::SessionPartners(Response::Done)
        ));
    };
    user(
        json!({"op":"save_team","team":{"id":"alpha","revision":0,"name":"Example","members":[
        {"session":leader.session.id,"role":"Lead","prompt":"Coordinate","level":0,"mode":"automatic"},
        {"session":worker.session.id,"role":"Reviewer","prompt":"Check the diff","level":1,"mode":"balanced"}
    ]},"automatic":false}),
    );
    let goal = json!({"op":"start_goal","team":"alpha","revision":1,"id":"goal1","text":"Review"});
    user(goal.clone());
    user(goal);
    let check = desk.tool(&leader, "check_messages", json!({})).unwrap();
    assert_eq!(check["goals"][0]["context"]["goal"], "goal1");
    assert_eq!(
        desk.tool(&leader, "check_messages", json!({})).unwrap()["goals"],
        json!([])
    );
    desk.tool(
        &leader,
        "goal_status",
        json!({"goal":"goal1","confirm":true}),
    )
    .unwrap();
    for key in [
        "leader",
        "leader_automatic",
        "effective_automatic",
        "active",
        "permission",
    ] {
        let mut forged = args.clone();
        forged[key] = json!(true);
        assert!(desk.tool(&leader, "assign_task", forged).is_err());
    }
    let first = desk.tool(&leader, "assign_task", args.clone()).unwrap();
    let message = first["message"].clone();
    assert!(message.is_string());
    let again = desk.tool(&leader, "assign_task", args).unwrap();
    assert_eq!(again["message"], message);
    assert_eq!(again["about"], first["about"]);
    let mail = desk.tool(&worker, "check_messages", json!({})).unwrap();
    assert_eq!(mail["received"].as_array().unwrap().len(), 1);
    let row = &mail["received"][0];
    assert_eq!(
        row["assignment"]["context"]["member"]["prompt"],
        "Check the diff"
    );
    assert_eq!(row["assignment"]["leader"], leader_id);
    assert_eq!(row["assignment"]["active"], true);
    assert_eq!(row["assignment"]["effective_automatic"], false);
    assert_eq!(row["text"], "Review a synthetic diff");
    assert_eq!(desk.peer(&leader, Provider::Claude)["mailbox"], "checked");
    assert!(
        desk.tool(&worker, "finish_goal", json!({"goal":"goal1"}))
            .is_err()
    );
    let result = json!({"message":message,"text":"Review passed."});
    assert!(desk.tool(&worker, "complete_task", result.clone()).is_err());
    desk.tool(&worker, "check_messages", json!({"confirm":message}))
        .unwrap();
    assert!(desk.tool(&leader, "complete_task", result.clone()).is_err());
    for _ in 0..2 {
        assert_eq!(
            desk.tool(&worker, "complete_task", result.clone()).unwrap()["confirmed"],
            message
        );
    }
    assert!(
        desk.tool(
            &worker,
            "complete_task",
            json!({"message":message,"text":"Other"})
        )
        .is_err()
    );
    let status = desk
        .tool(&leader, "goal_status", json!({"goal":"goal1"}))
        .unwrap();
    assert_eq!(status["activity"].as_array().unwrap().len(), 1);
    assert_eq!(status["activity"][0]["result"], "Review passed.");
    let retry = desk.tool(&leader,"assign_task",json!({"session":worker_id,"text":"Review a synthetic diff again","id":"second","goal":"goal1"})).unwrap();
    let pending = &retry["message"];
    desk.tool(&worker, "check_messages", json!({})).unwrap();
    assert!(
        desk.tool(
            &leader,
            "finish_goal",
            json!({"goal":"goal1","summary":"Too early"})
        )
        .is_err()
    );
    let cancel = json!({"message":pending,"revoke":true});
    assert!(desk.tool(&worker, "task_status", cancel.clone()).is_err());
    assert_eq!(
        desk.tool(&leader, "task_status", cancel).unwrap()["active"],
        false
    );
    assert!(
        desk.tool(&leader, "finish_goal", json!({"goal":"goal1"}))
            .is_err()
    );
    for _ in 0..2 {
        assert_eq!(
            desk.tool(
                &leader,
                "finish_goal",
                json!({"goal":"goal1","summary":"One review passed."})
            )
            .unwrap()["confirmed"],
            "goal1"
        );
    }
    assert!(
        desk.tool(
            &leader,
            "assign_task",
            json!({"session":worker_id,"text":"Try again","goal":"goal1","id":"late"})
        )
        .is_err()
    );
    let final_state = desk
        .tool(&leader, "goal_status", json!({"goal":"goal1"}))
        .unwrap();
    assert_eq!(final_state["summary"], "One review passed.");
    let recovered = desk
        .tool(&worker, "check_messages", json!({"recover":pending}))
        .unwrap();
    assert_eq!(recovered["recovered"]["assignment"]["active"], false);
    assert!(!recovered.to_string().contains("Review a synthetic diff"));
    assert!(
        desk.tool(
            &leader,
            "finish_goal",
            json!({"goal":"goal1","summary":"Different"})
        )
        .is_err()
    );
    assert!(
        desk.tool(&worker, "check_messages", json!({"recover":message}))
            .is_err()
    );
    assert_eq!(leader.reminders() + worker.reminders(), 0);
}

#[test]
fn claude_code_and_codex_can_exchange_assignments_without_sharing_progress() {
    if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        eprintln!("Set TOGLE_GHOSTTY_VT to run the session tools");
        return;
    }
    let mut desk = Desk::new();
    let codex = desk.agent(Provider::Codex);
    desk.folder = desk.dir.path().join("Review");
    fs::create_dir(&desk.folder).unwrap();
    let claude = desk.agent(Provider::Claude);
    // Hermes takes no tools for one start. The made-up agent checks that it
    // gets no key either.
    let hermes = desk.agent(Provider::Hermes);
    assert!(!hermes.log().contains("mcp"));

    // Different projects need no pairing. A session's own chat stays private.
    let row = desk.peer(&codex, Provider::Claude);
    assert_eq!(row["may"], "send");
    assert_eq!(row["can_read_progress"], false);
    assert_eq!(row["can_reply"], true);
    assert_eq!(row["mailbox"], "connected");
    let target = json!({"session": row["id"]});
    assert_eq!(
        desk.tool(&codex, "read_progress", target).unwrap_err(),
        UNKNOWN
    );
    let hermes_row = desk.peer(&codex, Provider::Hermes);
    assert_eq!(hermes_row["can_reply"], false);
    assert!(hermes_row["may"].is_null());
    let unsupported =
        json!({"session": hermes_row["id"], "text": "Never type this", "id": "unsupported"});
    assert!(desk.tool(&codex, "send_message", unsupported).is_err());
    assert_eq!(hermes.reminders(), 0);
    assert!(!hermes.log().contains("Never type this"));

    a_program_of_an_agent_decides_nothing(&mut desk, &codex, &claude);
    no_request_passes_the_check(&mut desk, &codex, &claude);
    a_look_of_an_agent_does_not_count(&mut desk, &codex, &claude);

    // Claude Code writes to Codex without a progress grant. Codex answers.
    let row = desk.peer(&claude, Provider::Codex);
    assert_eq!(row["may"], "send");
    assert_eq!(row["can_read_progress"], false);
    assert_eq!(row["mailbox_only"], true);
    // This fixture connects to MCP but has no private idle signal.
    assert_eq!(row["automatic_pickup"], false);
    let codex_name = row["id"].clone();
    let words = |text: &str, id: &str| json!({"session": codex_name, "text": text, "id": id});
    let asked = desk.tool(
        &claude,
        "send_message",
        words("Is the export ready?", "one"),
    );
    let asked = asked.unwrap();
    assert_eq!(asked["receipt"], "waiting");
    assert!(asked["about"].as_str().unwrap().contains("idle"));
    assert!(asked["about"].as_str().unwrap().contains("next turn"));
    let asked = asked["message"].as_str().unwrap().to_owned();
    assert_eq!(codex.reminders(), 0);
    let hint = desk.tool(&codex, "list_sessions", json!({})).unwrap();
    assert!(hint["unread_agent_mail"].is_string());
    assert!(!hint.to_string().contains("Is the export ready?"));
    let again = desk.tool(&codex, "list_sessions", json!({})).unwrap();
    assert!(again.get("unread_agent_mail").is_none());
    assert!(!codex.log().contains("Is the export ready?"));
    assert!(!codex.log().contains(&asked));
    assert!(
        desk.letters(&claude)
            .iter()
            .any(|letter| { letter.id == asked && letter.receipt == Receipt::Waiting })
    );
    // The answer to the call got lost, so the agent calls again.
    let again = desk.tool(
        &claude,
        "send_message",
        words("Is the export ready?", "one"),
    );
    assert_eq!(again.unwrap()["message"], asked.as_str());
    let first = desk.tool(&codex, "check_messages", json!({})).unwrap();
    let got = &first["received"][0];
    assert_eq!(got["message"], asked.as_str());
    assert_eq!(got["new"], true);
    assert_eq!(got["text"], "Is the export ready?");
    assert_eq!(codex.reminders(), 0);
    let more = desk
        .tool(&codex, "check_messages", json!({"cursor": first["cursor"]}))
        .unwrap();
    // Lose the first result. Even a later cursor must expose the unsettled
    // ID without suggesting that this is new work.
    let pending = &more["received"][0];
    assert_eq!(pending["message"], asked);
    assert_eq!(pending["new"], false);
    assert_eq!(pending["needs_confirmation"], true);
    assert_eq!(pending["text"], "");
    let recover = json!({"recover": asked});
    assert!(
        desk.tool(&claude, "check_messages", recover.clone())
            .is_err()
    );
    let found = desk.tool(&codex, "check_messages", recover).unwrap();
    assert_eq!(found["recovered"]["text"], "Is the export ready?");
    assert_eq!(found["recovered"]["new"], false);
    assert!(
        desk.letters(&claude)
            .iter()
            .any(|letter| { letter.id == asked && letter.receipt == Receipt::Waiting })
    );
    let answer = json!({"message": asked, "text": "Yes, on the main branch.", "id": "r1"});
    desk.tool(&codex, "reply", answer).unwrap();
    assert_eq!(claude.reminders(), 0);
    assert!(!claude.log().contains("Yes, on the main branch."));
    let mail = desk.tool(&claude, "check_messages", json!({})).unwrap();
    assert_eq!(mail["sent"][0]["receipt"], "received");
    assert_eq!(mail["received"][0]["answers"], "one");
    assert_eq!(mail["received"][0]["text"], "Yes, on the main branch.");
    assert_eq!(mail["received"][0]["new"], true);
    assert!(
        desk.tool(&codex, "check_messages", json!({"recover": asked}))
            .is_err()
    );
    let id = &mail["received"][0]["message"];
    for _ in 0..2 {
        let ack = desk
            .tool(&claude, "check_messages", json!({"confirm": id}))
            .unwrap();
        assert_eq!(ack["confirmed"], *id);
    }
    let from = mail["received"][0]["from"].as_str().unwrap();
    assert!(from.contains("Codex on "), "{from}");
    let progress = json!({"session": codex_name});
    assert_eq!(
        desk.tool(&claude, "read_progress", progress.clone())
            .unwrap_err(),
        UNKNOWN
    );
    desk.allow(&claude, &codex, Some(Right::Read));
    let row = desk.peer(&claude, Provider::Codex);
    assert_eq!(row["can_read_progress"], true);
    assert_eq!(row["may"], "send");
    let result = desk.tool(&claude, "read_progress", progress).unwrap();
    assert!(result["state"].is_string());

    // A progress grant is directional. Messaging already works both ways.
    let row = desk.peer(&codex, Provider::Claude);
    assert_eq!(row["can_read_progress"], false);
    let claude_name = row["id"].clone();
    let hello = json!({"session": claude_name, "text": "I start the release.", "id": "two"});
    let sent = desk.tool(&codex, "send_message", hello).unwrap();
    assert_eq!(claude.reminders(), 0);
    assert!(!claude.log().contains("I start the release."));
    let next = desk
        .tool(&claude, "check_messages", json!({"cursor": mail["cursor"]}))
        .unwrap();
    assert_eq!(next["received"][0]["message"], sent["message"]);
    assert_eq!(next["received"][0]["text"], "I start the release.");
    assert_eq!(next["received"][0]["new"], true);
    desk.tool(
        &claude,
        "check_messages",
        json!({"confirm": sent["message"]}),
    )
    .unwrap();

    archiving_cancels_a_message_but_ending_progress_does_not(&mut desk, &claude, &codex);
    agents_can_continue_beyond_the_old_turn_limit(&mut desk, &codex, &claude);
    new_agents_start_without_the_tools(&mut desk, &codex, &claude);
    the_tools_leave_nothing_behind(&mut desk);
    keys_open_nothing_else(&mut desk, &codex, &claude);
}

/// Whether a program with this number still runs.
fn runs(pid: &str) -> bool {
    let mut look = if cfg!(windows) {
        let mut look = Command::new("tasklist");
        look.args(["/NH", "/FI", &format!("PID eq {pid}")]);
        look
    } else {
        let mut look = Command::new("ps");
        look.args(["-o", "pid=", "-p", pid]);
        look
    };
    let found = look.output().unwrap().stdout;
    let found = String::from_utf8_lossy(&found);
    found.split_whitespace().any(|word| word == pid)
}

/// The server of the tools ends with its agent, however that ends, and the
/// folder of the account says nothing about it.
fn the_tools_leave_nothing_behind(desk: &mut Desk) {
    for (provider, stops) in [(Provider::Claude, true), (Provider::Codex, false)] {
        let agent = desk.agent(provider);
        desk.tool(&agent, "list_sessions", json!({})).unwrap();
        let server = agent.server_pid().unwrap().to_string();
        assert!(runs(&server));
        let key = desk.key_of(&agent);
        assert_eq!(desk.stranger(Some(&key)).unwrap_err(), NO_KEY);
        if stops {
            let session = agent.session.id;
            desk.call(Action::Stop { session });
        } else {
            desk.types(&agent, "exit");
        }
        until(|| (!runs(&server)).then_some(()));
        // The tool subprocess can exit while its parent is still shutting
        // down. Check cleanup once the host observes the agent's exit.
        until(|| {
            let rows = list(desk.client.as_mut().unwrap());
            let row = rows.iter().find(|row| row.id == agent.session.id);
            row.is_none_or(|row| row.ended).then_some(())
        });
        // A program that got away with the key has no use for it.
        assert_eq!(desk.stranger(Some(&key)).unwrap_err(), NO_KEY);
        // Only the first Claude Code still runs, and Codex needs no file.
        until(|| (desk.options() == 1).then_some(()));
        let mut found = Vec::new();
        files_with(&agent.home, "mcp", &mut found);
        files_with(&agent.home, "TOGLE_SESSION_KEY", &mut found);
        assert!(found.is_empty(), "{found:?}");
    }
}

const LOOKS_ONLY: &str = "An agent opened this window or program";

/// Every program of the same login can open the pipe. One that an agent
/// started does nothing there that belongs to the person.
fn a_program_of_an_agent_decides_nothing(desk: &mut Desk, codex: &Agent, claude: &Agent) {
    let other = claude.session.id;
    let partners = |request| Action::SessionPartners { request };
    let allow = || Action::SessionPartners {
        request: Request::Allow {
            from: codex.key(),
            to: claude.key(),
            right: Some(Right::Send),
        },
    };
    let words = |text: &str| Action::CodexSend {
        session: other,
        text: text.into(),
        quote: None,
        draft_version: None,
    };
    let open = Action::Start {
        program: desk.agent.clone(),
        args: Vec::new(),
        folder: desk.folder.clone(),
    };
    for choice in [
        allow(),
        partners(Request::Tools { on: Some(true) }),
        Action::GeniManage {
            command: togle_session::geni_manage::Command::Pause { paused: false },
        },
        words("Written by a program"),
        Action::Acquire { session: other },
        Action::Input {
            session: other,
            sequence: 0,
            bytes: b"Typed by a program\r".to_vec(),
        },
        Action::SetCodexYolo {
            session: codex.session.id,
            enabled: true,
            version: 0,
            seen: None,
        },
        Action::Stop { session: other },
        open,
        Action::SignOutDevices,
    ] {
        let what = format!("{choice:?}");
        let answer = desk.asks_host(codex, choice);
        assert!(answer.contains(LOOKS_ONLY), "{what}: {answer}");
    }
    assert_eq!(
        desk.peer(codex, Provider::Claude)["can_read_progress"],
        false
    );
    desk.instruct(claude, "Is anything new here?");
    assert!(!claude.log().contains("by a program"));
    // What the `togle` command and a look need still works there.
    for look in [
        Action::HostInfo,
        Action::List,
        partners(Request::Held),
        partners(Request::Tools { on: None }),
    ] {
        let answer = desk.asks_host(codex, look);
        assert!(!answer.contains(LOOKS_ONLY), "{answer}");
    }

    // A person works in a terminal without an agent, and may do all of it.
    let answer = desk.asks_from_a_terminal(allow(), None);
    assert!(!answer.contains(LOOKS_ONLY), "{answer}");
    assert_eq!(
        desk.peer(codex, Provider::Claude)["can_read_progress"],
        true
    );
    desk.allow(codex, claude, None);
    // An agent that the person starts there by hand may not.
    let by_hand = desk
        .dir
        .path()
        .join(format!("codex{}", std::env::consts::EXE_SUFFIX));
    fs::copy(&desk.agent, &by_hand).unwrap();
    let answer = desk.asks_from_a_terminal(allow(), Some(&by_hand));
    assert!(answer.contains(LOOKS_ONLY), "{answer}");
    assert_eq!(
        desk.peer(codex, Provider::Claude)["can_read_progress"],
        false
    );
}

/// Every kind of request goes through the pipe from inside the agent's job.
/// Some have an answer long before the session table, and none before the
/// question who asks. `an_agent_may` is the list that counts.
fn no_request_passes_the_check(desk: &mut Desk, codex: &Agent, claude: &Agent) {
    let mut all = every_action(claude.session.id);
    // The host refuses this one while something runs. It is the last one.
    all.sort_by_key(|(name, _)| name == "shutdown");
    let file = desk.dir.path().join("every-request");
    let version = togle_session::VERSION;
    let words: String = all
        .iter()
        .map(|(_, action)| {
            let request = togle_session::Request { version, action };
            serde_json::to_string(&request).unwrap() + "\n"
        })
        .collect();
    fs::write(&file, words).unwrap();
    let before = (claude.log(), desk.running());

    desk.rests(codex);
    let line = format!("asks {} {}", desk.endpoint.display(), file.display());
    desk.types(codex, &line);
    let done = format!("asked all of {}", file.display());
    let limit = Instant::now() + Duration::from_secs(90);
    while !codex.log().contains(&done) {
        assert!(Instant::now() < limit, "The host did not answer them all");
        thread::sleep(Duration::from_millis(50));
    }
    let answers = fs::read_to_string(file.with_added_extension("answers")).unwrap();
    let answers: Vec<_> = answers.lines().collect();
    assert_eq!(answers.len(), all.len());
    let mut wrong = Vec::new();
    let mut allowed = 0;
    for ((name, action), answer) in all.iter().zip(answers) {
        let may = togle_native_host::an_agent_may(action);
        allowed += usize::from(may);
        if answer.starts_with("no answer") || answer.contains(LOOKS_ONLY) == may {
            wrong.push(format!("{name}, allowed {may}: {answer}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(allowed > 20 && allowed < all.len() / 2, "{allowed}");
    // Nothing of it did anything.
    assert_eq!((claude.log(), desk.running()), before);
}

/// A helper of Claude Code waits in a card until a person opens the terminal.
fn a_look_of_an_agent_does_not_count(desk: &mut Desk, codex: &Agent, claude: &Agent) {
    let session = claude.session.id;
    let screen = || Action::Screen {
        session,
        revision: None,
        history_rows: 0,
        packed: true,
        drawing: None,
        grid: None,
    };
    desk.rests(claude);
    let hooks = fs::read_dir(desk.root().join("hooks")).unwrap();
    let hooks: Vec<_> = hooks.map(|file| file.unwrap().path()).collect();
    let [settings] = hooks.as_slice() else {
        panic!("Only one Claude Code runs: {hooks:?}");
    };
    let settings: Value = serde_json::from_slice(&fs::read(settings).unwrap()).unwrap();
    let hook = &settings["hooks"]["PermissionRequest"][0]["hooks"][0];
    let address = hook["url"].as_str().unwrap();
    let (host, path) = address
        .strip_prefix("http://")
        .and_then(|rest| rest.split_once('/'))
        .unwrap();
    let event = json!({
        "tool_name": "Bash", "tool_input": {"command": "cargo test"}, "agent_id": "a1b2",
    })
    .to_string();
    let mut helper = TcpStream::connect(host).unwrap();
    write!(
        helper,
        "POST /{path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {}\r\n\r\n{event}",
        event.len()
    )
    .unwrap();
    let waits = |desk: &mut Desk| match desk.call(Action::CodexChat { session }) {
        Reply::Chat(chat) => chat.pending.len(),
        other => panic!("Expected the chat, got {other:?}"),
    };
    until(|| (waits(desk) == 1).then_some(()));

    let shown = desk.asks_host(codex, screen());
    assert!(shown.contains(r#""result":"screen""#), "{shown}");
    let since = Instant::now();
    while since.elapsed() < Duration::from_millis(700) {
        assert_eq!(waits(desk), 1, "The look of an agent took the card away");
        thread::sleep(Duration::from_millis(50));
    }
    until(|| {
        assert!(matches!(desk.call(screen()), Reply::Screen(_)));
        (waits(desk) == 0).then_some(())
    });
    // Without a decision, Claude Code asks in its own terminal.
    let mut answer = String::new();
    helper.read_to_string(&mut answer).unwrap();
    assert!(answer.contains("Content-Length: 0"), "{answer}");
}

/// The switch is for new agents. One that runs keeps its tools.
fn new_agents_start_without_the_tools(desk: &mut Desk, codex: &Agent, claude: &Agent) {
    desk.allow(codex, claude, None);
    let turn = |desk: &mut Desk, on| {
        let request = Request::Tools { on: Some(on) };
        let reply = desk.call(Action::SessionPartners { request });
        let Reply::SessionPartners(Response::Tools { on: now }) = reply else {
            panic!("Expected the switch, got {reply:?}");
        };
        assert_eq!(now, on);
    };
    turn(desk, false);
    assert_eq!(desk.peer(codex, Provider::Claude)["may"], "send");
    let before = desk.options();
    // A new agent starts as it would without Togle's tools. The made-up one
    // checks that it has no key when it gets no option.
    for provider in [Provider::Codex, Provider::Claude] {
        let plain = desk.agent(provider);
        desk.types(&plain, "key");
        let key = until(|| {
            let log = plain.log();
            let key = log.lines().find_map(|line| line.strip_prefix("key "));
            key.map(str::to_owned)
        });
        assert_eq!(key, "");
        let session = plain.session.id;
        desk.call(Action::Stop { session });
    }
    assert_eq!(desk.options(), before);
    turn(desk, true);
}

fn archiving_cancels_a_message_but_ending_progress_does_not(
    desk: &mut Desk,
    claude: &Agent,
    codex: &Agent,
) {
    let name = desk.peer(claude, Provider::Codex)["id"].clone();
    desk.rests(codex);
    desk.types(codex, "trust");
    until(|| {
        let rows = list(desk.client.as_mut().unwrap());
        let row = rows.iter().find(|row| row.id == codex.session.id)?;
        (row.waiting > 0).then_some(())
    });
    let words = json!({"session": name, "text": "Delete the branch", "id": "late"});
    let sent = desk.tool(claude, "send_message", words.clone()).unwrap();
    assert_eq!(sent["receipt"], "waiting");
    desk.allow(claude, codex, None);
    let mail = desk.tool(claude, "check_messages", json!({})).unwrap();
    assert_eq!(
        mail["sent"].as_array().unwrap().last().unwrap()["receipt"],
        "waiting"
    );
    desk.archive(codex, true);
    let mail = desk.tool(claude, "check_messages", json!({})).unwrap();
    let sent = mail["sent"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(sent["receipt"], "withdrawn");
    let mut late = words;
    late["id"] = "later".into();
    let refused = desk.tool(claude, "send_message", late);
    assert_eq!(refused.unwrap_err(), UNKNOWN);
    desk.archive(codex, false);
    desk.types(codex, "yes");
    // Its queue keeps the order, so what still waited would come first.
    desk.instruct(codex, "Go on with the release");
    let mail = desk.tool(codex, "check_messages", json!({})).unwrap();
    assert!(
        mail["received"]
            .as_array()
            .unwrap()
            .iter()
            .all(|got| got["message"] != sent["message"])
    );
    assert!(!codex.log().contains("Delete the branch"));
}

/// Both agents use the same tools as a real CLI, including one tool pickup
/// per turn. A string typed into the prompt cannot count as a receipt.
fn agents_can_continue_beyond_the_old_turn_limit(desk: &mut Desk, codex: &Agent, claude: &Agent) {
    desk.instruct(codex, "Ask the other agent for feedback");
    let name = desk.peer(codex, Provider::Claude)["id"].clone();
    let mut previous = None;
    let mut cursors = [json!(0), json!(0)];
    for step in 0..=20 {
        let (sender, reader) = if step % 2 == 0 {
            (codex, claude)
        } else {
            (claude, codex)
        };
        let text = format!("Review request {step}. Please check the result.");
        let id = format!("loop-{step}");
        let sent = if let Some(parent) = &previous {
            desk.tool(
                sender,
                "reply",
                json!({"message":parent,"text":text,"id":id}),
            )
            .unwrap()
        } else {
            desk.tool(
                sender,
                "send_message",
                json!({"session":name,"text":text,"id":id}),
            )
            .unwrap()
        };
        assert_eq!(sent["receipt"], "waiting", "step {step}: {sent}");
        assert!(desk.held().is_empty(), "An ordinary exchange was held");
        let cursor = &mut cursors[step % 2];
        let mail = desk
            .tool(reader, "check_messages", json!({"cursor": *cursor}))
            .unwrap();
        let mut fresh = mail["received"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|got| got["new"] == true);
        let got = fresh
            .next()
            .unwrap_or_else(|| panic!("Missing turn {step}: {mail}"));
        assert_eq!(got["message"], sent["message"]);
        assert_eq!(got["text"], text);
        assert_ne!(got["unconfirmed"], true);
        assert!(fresh.next().is_none());
        desk.tool(reader, "check_messages", json!({"confirm": got["message"]}))
            .unwrap();
        *cursor = mail["cursor"].clone();
        previous = Some(sent["message"].clone());
    }
    assert!(
        desk.letters(codex)
            .iter()
            .all(|letter| !letter.receipt.open())
    );
    assert!(desk.held().is_empty());
}

fn keys_open_nothing_else(desk: &mut Desk, codex: &Agent, claude: &Agent) {
    // An agent that a person started by hand hears what the person can do.
    let by_hand = desk.stranger(None).unwrap_err();
    assert!(
        ["by hand", "New session"]
            .iter()
            .all(|words| by_hand.contains(words)),
        "{by_hand}"
    );
    assert_eq!(by_hand, NO_KEY);
    assert_eq!(desk.stranger(Some(&"0".repeat(64))).unwrap_err(), NO_KEY);
    let key = desk.key_of(codex);
    // A copied key outside the CLI's process tree is useless.
    assert_eq!(desk.stranger(Some(&key)).unwrap_err(), NO_KEY);
    let mut found = Vec::new();
    files_with(&desk.root(), &key, &mut found);
    assert!(found.is_empty(), "The key is in {found:?}");
    assert_eq!(desk.options(), 1);

    // A message waits while the host ends. The new host knows the message
    // and no key of before.
    desk.instruct(codex, "Send a reminder before signing off");
    let name = desk.peer(codex, Provider::Claude)["id"].clone();
    desk.rests(claude);
    desk.types(claude, "trust");
    until(|| {
        let rows = list(desk.client.as_mut().unwrap());
        let row = rows.iter().find(|row| row.id == claude.session.id)?;
        (row.waiting > 0).then_some(())
    });
    let words = json!({"session": name, "text": "Before the restart", "id": "old"});
    let sent = desk.tool(codex, "send_message", words).unwrap();
    assert_eq!(sent["receipt"], "waiting");
    desk.starts();
    assert_eq!(desk.stranger(Some(&key)).unwrap_err(), NO_KEY);
    let letters = desk.letters(codex);
    let kept = letters.iter().find(|letter| sent["message"] == *letter.id);
    assert_eq!(kept.unwrap().receipt, Receipt::Waiting);
    assert_eq!(desk.options(), 0);
}
