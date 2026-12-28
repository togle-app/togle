//! The `togle` command against a real host: a task started from a terminal
//! becomes an agent with a linked task, and its words wait for the prompt.
use super::{Running, endpoint, fixture_host, list, test_agent, until};
use std::process::{Command, Output, Stdio};
use togle_native_host::Client;
use togle_session::{Action, Provider, Reply, WindowRequest};

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

#[test]
fn a_task_from_a_terminal_opens_an_agent_that_gets_its_words() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Weekly work");
    std::fs::create_dir(&folder).unwrap();
    let root = dir.path().join("data");
    let agent = test_agent(dir.path());

    let endpoint = endpoint(dir.path());
    let togle = |words: &[&str]| -> Output {
        fixture_host()
            .arg(&endpoint)
            .arg("togle")
            .args(words)
            .current_dir(&folder)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let alone = togle(&["run", "Fix it"]);
    assert_eq!(alone.status.code(), Some(1));
    assert!(text(&alone.stderr).starts_with("Togle is not running"));

    let mut serve = fixture_host();
    serve
        .arg(&endpoint)
        .arg("serve")
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CLAUDE", &agent)
        .env_remove("TOGLE_NATIVE_UPDATE_GATE");
    let _host = Running(serve.spawn().unwrap());
    let mut client = until(|| Client::connect(&endpoint).ok());
    client.call(Action::HostInfo).unwrap();
    assert!(client.supports_agent_start());
    let Reply::Profile(profile) = client
        .call(Action::SaveProfile {
            provider: Provider::Claude,
            id: None,
            name: "Work".into(),
        })
        .unwrap()
    else {
        panic!("Could not add the account")
    };
    let home = root.join("claude").join(&profile.id);
    let hold = home.join("fixture-hold-prompt");
    std::fs::write(&hold, "").unwrap();

    // The agent has no prompt yet. The command does not wait for it.
    let run = togle(&["run", "--title", "Weekly report", "Sum up the week"]);
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    assert!(text(&run.stdout).starts_with("Started in Togle: Weekly report (Claude Code, "));
    let rows: Vec<_> = list(&mut client);
    let row = rows.iter().find(|row| row.agent_item()).unwrap();
    let Reply::Tasks(tasks) = client.call(Action::Tasks).unwrap() else {
        panic!("Expected the tasks")
    };
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "Weekly report");
    assert_eq!(tasks[0].sessions, [row.id]);
    let listed = togle(&["tasks"]);
    assert!(text(&listed.stdout).contains("Claude Code  Weekly report  (Weekly work)\n"));

    if std::env::var_os("TOGLE_GHOSTTY_VT").is_some() {
        let log = home.join(format!("fixture-{}.txt", row.pid));
        // The command returns before the child has necessarily opened its log.
        let started = until(|| {
            let text = std::fs::read_to_string(&log).ok()?;
            (text.lines().count() >= 3).then_some(text)
        });
        assert!(!started.contains("Sum up"));
        std::fs::remove_file(&hold).unwrap();
        until(|| {
            let log = std::fs::read_to_string(&log).unwrap();
            log.contains("Sum up the week").then_some(())
        });
    }

    // A second task never starts in a folder that is not there.
    let lost = togle(&["run", "--folder", "Nowhere", "Fix it"]);
    assert_eq!(lost.status.code(), Some(1));
    assert_eq!(text(&lost.stderr), "That folder is not there.\n");
    assert_eq!(togle(&["run", "--title", "Report"]).status.code(), Some(2));
    assert_eq!(list(&mut client).len(), rows.len());

    // A second Togle brings the open window to the front.
    let take = |client: &mut Client| match client
        .call(Action::TakeWindowRequest {
            program: "window".into(),
        })
        .unwrap()
    {
        Reply::WindowRequest(request) => request,
        reply => panic!("Expected a request, got {reply:?}"),
    };
    let command = root
        .join("bin")
        .join(if cfg!(windows) { "togle.cmd" } else { "togle" });
    assert!(command.is_file());
    assert_eq!(take(&mut client), None);
    let Reply::WindowAsked { open, waits } = client
        .call(Action::AskWindow {
            request: Some(WindowRequest::Show),
            program: Some("window".into()),
        })
        .unwrap()
    else {
        panic!("Expected an answer")
    };
    assert!(open && waits);
    assert_eq!(take(&mut client), Some(WindowRequest::Show));

    // The written command finds this host by itself.
    let mut through = if cfg!(windows) {
        let mut shell = Command::new("cmd.exe");
        shell.arg("/c").arg(&command);
        shell
    } else {
        Command::new(&command)
    };
    let listed = through.arg("tasks").output().unwrap();
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    assert!(text(&listed.stdout).contains("Weekly report"));
}
