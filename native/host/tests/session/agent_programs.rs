//! An agent without a Chat runs in one terminal of its own, from its command
//! to its end.
use super::{Running, endpoint, list, until};
use std::process::{Command, Stdio};
use togle_native_host::Client;
use togle_session::{
    Action, AgentDirectory, AgentStatus, ListedAgent, ProgramExit, Reply, Session,
};

fn directory(client: &mut Client, action: Action) -> AgentDirectory {
    match client.call(action).unwrap() {
        Reply::AgentDirectory(directory) => directory,
        reply => panic!("Expected the agents, got {reply:?}"),
    }
}

fn row(client: &mut Client, id: u64) -> Session {
    list(client).into_iter().find(|row| row.id == id).unwrap()
}

#[test]
fn an_added_agent_runs_in_a_terminal_until_someone_ends_it() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = endpoint(dir.path());
    let host = Command::new(env!("CARGO_BIN_EXE_togle-native-host"))
        .arg(&endpoint)
        .arg("serve")
        .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("native-data"))
        .env("TOGLE_NATIVE_TEST_FIXTURE", "1")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let _host = Running(host);
    let mut client = until(|| Client::connect(&endpoint).ok());
    client.call(Action::HostInfo).unwrap();
    assert!(client.supports_agent_directory());

    let program = std::env::current_exe().unwrap();
    let line = |rest: &str| format!("\"{}\" {rest}", program.display());
    let save = |id: Option<&str>, rest: &str| Action::SaveAgentProgram {
        id: id.map(Into::into),
        name: "Pretend agent".into(),
        command: line(rest),
    };
    let saved = directory(&mut client, save(None, "--exact pty_fixture --nocapture"));
    let id = "term-pretend-agent";
    assert!(saved.program(id).unwrap().installed && saved.program(id).unwrap().added);

    let start = |client: &mut Client, folder: &std::path::Path, task: &str| {
        let action = Action::StartAgentProgram {
            id: id.into(),
            folder: folder.into(),
            task: task.into(),
        };
        match client.call(action).unwrap() {
            Reply::Started(session) => session,
            reply => panic!("Expected the agent to start, got {reply:?}"),
        }
    };
    let first = start(&mut client, dir.path(), "First line\nand second");
    assert!(first.agent_item() && !first.has_chat());
    assert_eq!(first.label.as_deref(), Some("First line and second"));
    let log = dir.path().join("deliveries.txt");
    until(|| log.is_file().then_some(()));
    let waiting = row(&mut client, first.id);
    assert_eq!(waiting.agent_status, Some(AgentStatus::Idle));
    assert!(!waiting.working);
    assert_eq!(
        waiting.program.unwrap().words.as_deref(),
        Some("First line\nand second")
    );

    // The words arrive as one line, and Enter stays with the person.
    let session = first.id;
    assert!(matches!(
        client.call(Action::TypeAgentTask { session }).unwrap(),
        Reply::Ok
    ));
    let draft = row(&mut client, session);
    assert_eq!(draft.agent_status(), AgentStatus::Idle);
    assert!(draft.program.unwrap().words.is_none());
    client.call(Action::Acquire { session }).unwrap();
    let enter = Action::Input {
        session,
        sequence: 0,
        bytes: b"\r".to_vec(),
    };
    assert!(matches!(client.call(enter).unwrap(), Reply::Queued));
    until(|| {
        let text = std::fs::read_to_string(&log).unwrap();
        (text.trim() == "First line and second").then_some(())
    });

    // Saving another command must not interrupt a task in progress.
    assert_eq!(
        row(&mut client, session).agent_status(),
        AgentStatus::Working
    );
    let command = "--exact {task} --nocapture";
    let updated = directory(&mut client, save(Some(id), command));
    assert_eq!(updated.program(id).unwrap().command, line(command));
    let running = row(&mut client, session);
    assert!(!running.ended);
    assert_eq!(running.pid, first.pid);
    assert_eq!(running.agent_status(), AgentStatus::Working);
    assert_eq!(running.program.unwrap().exit, None);

    // The next launch uses the new task placeholder. Use a separate
    // project so each process has its own delivery log.
    let project = dir.path().join("next");
    std::fs::create_dir(&project).unwrap();
    let second = start(&mut client, &project, "pty_fixture");
    assert_ne!(second.id, first.id);
    assert_ne!(second.pid, first.pid);
    assert_eq!(second.agent_status(), AgentStatus::Working);
    assert!(second.program.unwrap().words.is_none());
    let second_log = project.join("deliveries.txt");
    until(|| second_log.is_file().then_some(()));

    // The old owner can still type without acquiring the terminal again
    // or restarting its input sequence. No input goes to the new process.
    let more = Action::Input {
        session,
        sequence: 1,
        bytes: b"still running\r".to_vec(),
    };
    assert!(matches!(client.call(more).unwrap(), Reply::Queued));
    until(|| {
        let text = std::fs::read_to_string(&log).unwrap();
        text.lines()
            .eq(["First line and second", "still running"])
            .then_some(())
    });
    assert!(std::fs::read_to_string(second_log).unwrap().is_empty());

    // Removing the agent explicitly still stops both generations.
    let gone = directory(
        &mut client,
        Action::ListAgent {
            agent: ListedAgent::Program(id.into()),
            listed: false,
        },
    );
    assert!(gone.program(id).is_none());
    for session in [first.id, second.id] {
        let ended = until(|| {
            let row = row(&mut client, session);
            row.ended.then_some(row)
        });
        assert!(!ended.working);
        assert_eq!(ended.agent_status(), AgentStatus::Stopped);
        assert_eq!(ended.program.unwrap().exit, Some(ProgramExit::Stopped));
    }

    // A program that ends by itself keeps its exit code.
    directory(&mut client, save(None, "--no-such-flag"));
    let third = start(&mut client, dir.path(), "");
    let failed = until(|| {
        let row = row(&mut client, third.id);
        row.ended.then_some(row)
    });
    assert_eq!(failed.agent_status(), AgentStatus::Failed);
    let exit = failed.program.unwrap().exit;
    assert!(matches!(exit, Some(ProgramExit::Failed(code)) if code != 0));
}
