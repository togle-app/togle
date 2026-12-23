//! Continue an Electron archive with a real master PTY and a disposable
//! identity-only test service. The service never handles a conversation.
use super::*;
use serde_json::json;
use std::fs;

pub(super) fn check(
    command: Command,
    endpoint: &Path,
    data: &Path,
    home: &Path,
    id: u64,
    thread: &str,
) -> anyhow::Result<()> {
    let Some(executable) = std::env::var_os("TOGLE_NATIVE_TEST_CODEX_OWNER") else {
        return Ok(());
    };
    let staged = data.join("codex-legacy-resumes").join(format!("{id}.json"));
    let before = fs::read(&staged)?;
    let start = || {
        let mut command = Command::new(command.get_program());
        command
            .arg(endpoint)
            .arg("serve")
            .env("TOGLE_NATIVE_CODEX", &executable)
            .env("TOGLE_NATIVE_DEV_DATA", data)
            .env_remove("TOGLE_NATIVE_UPDATE_GATE");
        let child = Running(command.spawn().unwrap());
        let client = until(|| Client::connect(endpoint).ok());
        (child, client)
    };
    let owner = |workspace: &str| {
        fs::write(
            home.join("local-owner-test"),
            json!({
                "fixture":"disposable-profile","folder":data.parent().unwrap(),"thread":thread,
                "user":"fixture-user","workspace":workspace
            })
            .to_string(),
        )
    };
    let (mut child, mut client) = start();
    let Reply::Task(task) = client.call(Action::SaveTask {
        id: None,
        version: None,
        title: "Check agenda".into(),
        notes: String::new(),
        done: false,
    })?
    else {
        panic!("No task")
    };
    assert!(matches!(
        client.call(Action::LinkTaskSession {
            task: task.id,
            version: task.version,
            links_version: task.links_version,
            session: id,
            linked: true
        })?,
        Reply::Task(_)
    ));
    owner("personal")?;
    let reject = client.call(Action::ResumeCodex { session: id })?;
    assert!(
        matches!(&reject, Reply::Error(message) if message.contains("original Codex account")),
        "{reject:?}"
    );
    assert!(!home.join("sessions").exists());
    assert!(!home.join("input-log").exists());
    assert_eq!(fs::read(&staged)?, before);
    // The fixture owns only these two possible socket names in this tempdir.
    for name in [".t/s", "app-server-control/app-server-control.sock"] {
        if home.join(name).try_exists()? {
            fs::remove_file(home.join(name))?;
        }
    }
    owner("fixture-workspace")?;
    let started = client.call(Action::ResumeCodex { session: id })?;
    let Reply::Started(master) = started else {
        panic!("Missing CLI: {started:?}")
    };
    assert_eq!(master.id, id);
    assert!(master.agent_item() && master.cli.is_some() && master.codex_profile.is_none());
    let chat = |client: &mut Client| {
        let Reply::Chat(chat) = client.call(Action::CodexChat { session: id }).unwrap() else {
            panic!("Missing chat");
        };
        chat
    };
    until(|| chat(&mut client).ready.then_some(()));
    let Reply::Started(shell) = client.call(Action::OpenShell { parent: id })? else {
        panic!("Missing shell")
    };
    assert!(shell.shell_of(&master));
    for action in [
        Action::ResumeCodex { session: id },
        Action::ResumeCli { session: id },
        Action::OpenCodexTerminal { session: id },
    ] {
        assert!(
            matches!(client.call(action)?,Reply::Started(row) if row.id == id && row.pid == master.pid)
        );
    }
    assert_eq!(fs::read(home.join("checks"))?, b"11");
    let original = chat(&mut client);
    assert_eq!(original.messages.len(), 1);
    assert_eq!(original.messages[0].text, "Read the agenda");
    assert_eq!(
        original.queued[0].state,
        togle_session::Delivery::Unconfirmed
    );
    assert_eq!(original.draft.text, "A draft to keep");
    assert_eq!(original.draft.images[0].name, "Agenda.png");
    assert!(!original.draft.images[0].copied);
    assert!(matches!(
        client.call(Action::CodexDraft {
            session: id,
            text: "Retained after restart".into(),
            quote: None,
            version: original.draft.version
        })?,
        Reply::Draft(_)
    ));
    assert_eq!(
        fs::read_to_string(home.join("input-log"))?
            .lines()
            .collect::<Vec<_>>(),
        [format!("resume {} {thread}", master.pid)]
    );
    let stop = |client: &mut Client, session| -> anyhow::Result<()> {
        assert!(matches!(
            client.call(Action::Acquire { session })?,
            Reply::Acquired { .. }
        ));
        assert!(matches!(client.call(Action::Stop { session })?, Reply::Ok));
        until(|| {
            list(client)
                .iter()
                .any(|row| row.id == session && row.ended)
                .then_some(())
        });
        Ok(())
    };
    stop(&mut client, id)?;
    assert!(matches!(
        client.call(Action::OpenCodexTerminal { session: id })?,
        Reply::Error(_)
    ));
    assert!(
        list(&mut client)
            .iter()
            .any(|row| row.id == shell.id && row.shell_of(&master) && !row.ended)
    );
    let marker = home.join("togle-cli-generation");
    let generation = fs::read(&marker)?;
    assert!(chat(&mut client).can_resume);
    fs::write(&marker, b"11111111111111111111111111111111")?;
    assert!(!chat(&mut client).can_resume);
    assert!(
        list(&mut client)
            .iter()
            .any(|row| row.id == id && !row.can_resume)
    );
    assert!(matches!(
        client.call(Action::ResumeCli { session: id })?,
        Reply::Error(_)
    ));
    fs::write(&marker, generation)?;
    assert!(chat(&mut client).can_resume);
    stop(&mut client, shell.id)?;
    assert!(matches!(client.call(Action::Shutdown)?, Reply::Ok));
    assert!(child.0.wait()?.success());
    let (mut child, mut client) = start();
    let sessions = list(&mut client);
    assert_eq!(sessions.len(), 1);
    assert!(sessions[0].agent_item() && sessions[0].id == id && sessions[0].can_resume);
    assert!(
        matches!(client.call(Action::Tasks)?, Reply::Tasks(tasks) if tasks.iter().any(|item|item.id==task.id && item.sessions==[id]))
    );
    let restored = chat(&mut client);
    assert_eq!(restored.draft.text, "Retained after restart");
    assert_eq!(
        serde_json::to_value(restored.draft.images)?,
        serde_json::to_value(original.draft.images)?
    );
    assert_eq!(
        restored.queued[0].state,
        togle_session::Delivery::Unconfirmed
    );
    let installed = home.join(format!(
        "sessions/2026/12/20/rollout-2026-12-20T08-05-01-{thread}.jsonl"
    ));
    let journal = data
        .join("codex-terminal-resumes")
        .join(format!("{id}.json"));
    let kept = fs::read(&journal)?;
    let mut mismatched: serde_json::Value = serde_json::from_slice(&kept)?;
    mismatched["resume"]["thread"] = json!("00000000-0000-4000-8000-000000000001");
    fs::write(&journal, serde_json::to_vec(&mismatched)?)?;
    let refused = client.call(Action::ResumeCli { session: id })?;
    assert!(
        matches!(refused, Reply::Error(message) if message.contains("original imported conversation"))
    );
    fs::write(&journal, kept)?;
    let contents = fs::read_to_string(&installed)?;
    fs::write(&installed, contents.replace("vscode", "cli"))?;
    assert!(matches!(
        client.call(Action::ResumeCli { session: id })?,
        Reply::Error(_)
    ));
    fs::write(&installed, &contents)?;
    {
        let held = fs::File::options().read(true).write(true).open(
            home.join("thread-writer-locks")
                .join(format!("{thread}.lock")),
        )?;
        held.lock()?;
        let refused = client.call(Action::ResumeCli { session: id })?;
        assert!(matches!(refused, Reply::Error(message) if message.contains("already open")));
    }
    {
        let mut duplicate = tempfile::Builder::new()
            .prefix("rollout-")
            .suffix(&format!("-{thread}.jsonl"))
            .tempfile_in(installed.parent().unwrap())?;
        duplicate.write_all(contents.as_bytes())?;
        let refused = client.call(Action::ResumeCli { session: id })?;
        assert!(matches!(refused, Reply::Error(message) if message.contains("ambiguous")));
    }
    assert_eq!(
        fs::read_to_string(home.join("input-log"))?.lines().count(),
        1
    );
    assert!(
        matches!(client.call(Action::ResumeCli{session:id})?,Reply::Started(row) if row.id==id && row.cli.is_some())
    );
    until(|| chat(&mut client).ready.then_some(()));
    assert_eq!(fs::read(home.join("checks"))?, b"11");
    assert_eq!(
        fs::read_to_string(home.join("input-log"))?.lines().count(),
        2
    );
    assert_eq!(fs::read(&staged)?, before);
    stop(&mut client, id)?;
    assert!(matches!(client.call(Action::Shutdown)?, Reply::Ok));
    assert!(child.0.wait()?.success());
    Ok(())
}
