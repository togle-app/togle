use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{Action, Reply, Session, UpdateTerminal};

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[track_caller]
fn until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let limit = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            Instant::now() < limit,
            "Timed out waiting for the host or PTY"
        );
        thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(windows)]
fn endpoint(dir: &Path) -> PathBuf {
    use std::time::{SystemTime, UNIX_EPOCH};
    let _ = dir;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("togle-native-test-{}-{time}", std::process::id()).into()
}

#[cfg(unix)]
fn endpoint(dir: &Path) -> PathBuf {
    dir.join("ipc/host.sock")
}

fn list(client: &mut Client) -> Vec<Session> {
    match client.call(Action::List).unwrap() {
        Reply::Sessions(sessions) => sessions,
        reply => panic!("Expected session list, got {reply:?}"),
    }
}

#[test]
#[ignore = "requires Node.js for the disposable ACP fixture"]
fn acp_usage_is_scoped_to_its_session_and_survives_host_restart() -> anyhow::Result<()> {
    use togle_session::{ContextUsage, SessionCost};

    let dir = tempfile::tempdir()?;
    let endpoint = endpoint(dir.path());
    let node = std::env::var_os("TOGLE_NATIVE_TEST_NODE")
        .map(PathBuf::from)
        .expect("Set TOGLE_NATIVE_TEST_NODE to the absolute Node.js executable");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/acp-fixture.cjs");
    let start_host = || {
        Ok::<_, io::Error>(Running(
            Command::new(env!("CARGO_BIN_EXE_togle-native-host"))
                .arg(&endpoint)
                .arg("serve")
                .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("data"))
                .env_remove("TOGLE_NATIVE_UPDATE_GATE")
                .env_remove("TOGLE_ACP_FIXTURE_PROFILE")
                .spawn()?,
        ))
    };
    let mut host = start_host()?;
    let mut client = until(|| Client::connect(&endpoint).ok());
    let start_agent = |client: &mut Client| -> anyhow::Result<u64> {
        let Reply::Started(session) = client.call(Action::StartAcp {
            program: node.clone(),
            args: vec![fixture.display().to_string()],
            folder: dir.path().into(),
        })?
        else {
            anyhow::bail!("Could not start the ACP fixture");
        };
        until(|| {
            match client
                .call(Action::CodexChat {
                    session: session.id,
                })
                .unwrap()
            {
                Reply::Chat(chat) if chat.ready => Some(()),
                _ => None,
            }
        });
        Ok(session.id)
    };
    let first = start_agent(&mut client)?;
    let second = start_agent(&mut client)?;
    #[cfg(all(windows, feature = "voice"))]
    assert!(matches!(
        client.call(Action::StartDictation { session: first })?,
        Reply::Error(error) if error == "Connect an AI model in Settings to use dictation"
    ));
    assert!(matches!(
        client.call(Action::CodexSend {
            session: first,
            text: "Report session usage".into(),
            draft_version: None,
        })?,
        Reply::Queued
    ));
    let first_chat = until(
        || match client.call(Action::CodexChat { session: first }).unwrap() {
            Reply::Chat(chat) if !chat.pending.is_empty() => Some(chat),
            _ => None,
        },
    );
    let expected = Some(ContextUsage {
        used: 1240,
        capacity: 128000,
        cost: Some(SessionCost {
            amount: 0.0025,
            currency: "USD".into(),
        }),
    });
    assert_eq!(first_chat.usage.context, expected);
    assert!(first_chat.usage.primary.is_none() && first_chat.usage.secondary.is_none());
    assert!(matches!(
        client.call(Action::CodexChat { session: second })?,
        Reply::Chat(chat) if chat.usage.context.is_none()
    ));
    for session in [first, second] {
        assert!(matches!(
            client.call(Action::StopAcp { session })?,
            Reply::Ok
        ));
    }
    until(|| matches!(client.call(Action::Shutdown), Ok(Reply::Ok)).then_some(()));
    assert!(host.0.wait()?.success());

    let mut host = start_host()?;
    let mut client = until(|| Client::connect(&endpoint).ok());
    let Reply::Chat(archived) = client.call(Action::CodexChat { session: first })? else {
        anyhow::bail!("Could not reopen the ACP conversation");
    };
    assert_eq!(archived.usage.context, expected);
    assert!(matches!(client.call(Action::Shutdown)?, Reply::Ok));
    assert!(host.0.wait()?.success());
    Ok(())
}

fn local_name(path: &Path) -> io::Result<interprocess::local_socket::Name<'_>> {
    use interprocess::local_socket::prelude::*;
    #[cfg(unix)]
    return path
        .as_os_str()
        .to_fs_name::<interprocess::local_socket::GenericFilePath>();
    #[cfg(windows)]
    path.to_str()
        .unwrap()
        .to_ns_name::<interprocess::local_socket::GenericNamespaced>()
}

#[test]
fn host_versions_are_checked_before_decoding_or_dispatching_actions() -> anyhow::Result<()> {
    use interprocess::local_socket::{Stream, prelude::*};
    use serde_json::json;
    use togle_session::{Request, UPDATE_REQUIRED, VERSION, read_frame, write_frame};

    let dir = tempfile::tempdir()?;
    let endpoint = endpoint(dir.path());
    let mut host = Running(
        Command::new(env!("CARGO_BIN_EXE_togle-native-host"))
            .arg(&endpoint)
            .arg("serve")
            .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("data"))
            .env_remove("TOGLE_NATIVE_UPDATE_GATE")
            .spawn()?,
    );
    let mut raw = until(|| Stream::connect(local_name(&endpoint).unwrap()).ok());
    // Let the listener accept an idle peer before it receives its first request.
    thread::sleep(Duration::from_millis(100));
    for action in [
        json!({"action":"save_task", "title":"Never create this", "notes":"", "done":false}),
        json!({"action":"a_future_action", "format":2}),
        json!({"action":"shutdown"}),
    ] {
        write_frame(
            &mut raw,
            &Request {
                version: VERSION + 1,
                action,
            },
        )?;
        assert!(
            matches!(read_frame::<Reply>(&mut raw)?, Some(Reply::Error(error)) if error == UPDATE_REQUIRED)
        );
    }
    write_frame(
        &mut raw,
        &Request {
            version: VERSION + 1,
            action: Action::HostInfo,
        },
    )?;
    assert!(matches!(
        read_frame::<Reply>(&mut raw)?,
        Some(Reply::HostInfo {
            protocol: VERSION,
            ..
        })
    ));

    let mut client = Client::connect(&endpoint)?;
    assert!(matches!(client.call(Action::Tasks)?, Reply::Tasks(tasks) if tasks.is_empty()));
    assert!(client.supports_task_removal());
    let Reply::Task(task) = client.call(Action::SaveTask {
        id: None,
        version: None,
        title: "Temporary task".into(),
        notes: String::new(),
        done: false,
    })?
    else {
        anyhow::bail!("Could not save the disposable task");
    };
    assert!(matches!(
        client.call(Action::RemoveTask {
            id: task.id,
            version: task.version + 1,
            links_version: None,
        })?,
        Reply::Error(error) if error == "This task changed in another window"
    ));
    assert!(matches!(
        client.call(Action::RemoveTask {
            id: task.id,
            version: task.version,
            links_version: task.links_version,
        })?,
        Reply::Ok
    ));
    assert!(matches!(client.call(Action::Tasks)?, Reply::Tasks(tasks) if tasks.is_empty()));
    assert!(matches!(client.call(Action::Shutdown)?, Reply::Ok));
    assert!(host.0.wait()?.success());
    Ok(())
}

#[test]
fn client_probes_a_newer_host_without_sending_the_write() -> anyhow::Result<()> {
    use interprocess::local_socket::{ListenerOptions, prelude::*};
    use togle_session::{Request, UPDATE_REQUIRED, VERSION, read_frame, write_frame};

    let dir = tempfile::tempdir()?;
    let endpoint = endpoint(dir.path());
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(endpoint.parent().unwrap())?;
    }
    let listener = ListenerOptions::new()
        .name(local_name(&endpoint)?)
        .create_sync()?;
    let mock = thread::spawn(move || {
        let mut peer = listener.accept().unwrap();
        let request = read_frame::<Request>(&mut peer).unwrap().unwrap();
        assert!(matches!(request.action, Action::HostInfo));
        write_frame(
            &mut peer,
            &Reply::HostInfo {
                revision: "future-fixture".into(),
                protocol: VERSION + 1,
                store: 1,
                staged: false,
                update_review: false,
                task_removal: false,
            },
        )
        .unwrap();
        assert!(read_frame::<Request>(&mut peer).unwrap().is_none());
    });
    let mut client = Client::connect(&endpoint)?;
    let error = client
        .call(Action::SaveTask {
            id: None,
            version: None,
            title: "Fixture write".into(),
            notes: String::new(),
            done: false,
        })
        .unwrap_err();
    assert_eq!(error.to_string(), UPDATE_REQUIRED);
    assert!(client.update_required());
    drop(client);
    mock.join().unwrap();
    Ok(())
}

#[test]
fn update_review_closes_only_the_confirmed_terminal_and_respects_input_ownership()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let endpoint = endpoint(dir.path());
    let mut host = Running(
        Command::new(env!("CARGO_BIN_EXE_togle-native-host"))
            .arg(&endpoint)
            .arg("serve")
            .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("data"))
            .env("TOGLE_NATIVE_TEST_FIXTURE", "1")
            .env_remove("TOGLE_NATIVE_UPDATE_GATE")
            .spawn()?,
    );
    let mut review = until(|| Client::connect(&endpoint).ok());
    let mut writer = Client::connect(&endpoint)?;
    let mut start = |name| -> anyhow::Result<Session> {
        let folder = dir.path().join(name);
        std::fs::create_dir(&folder)?;
        let Reply::Started(session) = review.call(Action::Start {
            program: std::env::current_exe()?,
            args: vec!["--exact".into(), "pty_fixture".into(), "--nocapture".into()],
            folder,
        })?
        else {
            anyhow::bail!("Could not start the fixture terminal");
        };
        Ok(session)
    };
    let closed = start("Close this terminal")?;
    let kept = start("Keep this terminal")?;
    let target = UpdateTerminal {
        session: closed.id,
        pid: closed.pid,
    };
    let other = UpdateTerminal {
        session: kept.id,
        pid: kept.pid,
    };
    let Reply::HostUpdateReview {
        host: instance,
        blockers,
    } = review.call(Action::ReviewHostUpdate)?
    else {
        anyhow::bail!("Expected an update review");
    };
    assert_eq!(blockers.len(), 2);
    assert_eq!(blockers[0].terminal, Some(target));
    assert_eq!(blockers[0].folder.as_ref(), Some(&closed.folder));
    assert_eq!(blockers[1].terminal, Some(other));
    assert_eq!(blockers[1].folder.as_ref(), Some(&kept.folder));
    assert!(matches!(
        writer.call(Action::Acquire { session: kept.id })?,
        Reply::Acquired { .. }
    ));
    assert!(matches!(
        review.call(Action::ReviewHostUpdate)?,
        Reply::HostUpdateReview { blockers, .. }
            if blockers.iter().any(|item| item.folder.as_ref() == Some(&kept.folder) && item.terminal.is_none())
    ));
    let mut stale = instance;
    stale[0] ^= 1;
    assert!(matches!(
        review.call(Action::StopUpdateTerminal { host: stale, target })?,
        Reply::Error(reason) if reason.contains("host changed")
    ));
    assert!(matches!(
        review.call(Action::StopUpdateTerminal { host: instance, target: UpdateTerminal { pid: 0, ..target } })?,
        Reply::Error(reason) if reason.contains("no longer open")
    ));
    assert!(matches!(
        review.call(Action::StopUpdateTerminal { host: instance, target: other })?,
        Reply::Error(reason) if reason.contains("Another window")
    ));
    assert!(matches!(
        review.call(Action::StopUpdateTerminal {
            host: instance,
            target
        })?,
        Reply::Ok
    ));
    until(|| {
        list(&mut review)
            .iter()
            .any(|item| item.id == closed.id && item.ended)
            .then_some(())
    });
    assert!(matches!(
        review.call(Action::Shutdown)?,
        Reply::Error(reason) if reason == "Host has active sessions"
    ));
    assert!(matches!(
        writer.call(Action::Input {
            session: kept.id,
            sequence: 0,
            bytes: b"still-open\r".to_vec()
        })?,
        Reply::Queued
    ));
    until(|| {
        std::fs::read_to_string(kept.folder.join("deliveries.txt"))
            .ok()
            .filter(|log| log.lines().any(|line| line == "still-open"))
    });
    assert!(matches!(
        writer.call(Action::Stop { session: kept.id })?,
        Reply::Ok
    ));
    until(|| {
        list(&mut review)
            .iter()
            .all(|item| item.ended)
            .then_some(())
    });
    assert!(matches!(review.call(Action::Shutdown)?, Reply::Ok));
    assert!(host.0.wait()?.success());
    Ok(())
}

#[test]
fn copied_codex_resume_keeps_the_same_session_and_unconfirmed_messages() -> anyhow::Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde_json::{Value, json};
    use std::fs;

    let dir = tempfile::tempdir()?;
    let endpoint = endpoint(dir.path());
    let data = dir.path().join("data");
    let profile = "codex-p-1234567890abcdef1234";
    let thread = "a6eb7b3d-445a-4e2b-9b3e-4a6b3816925f";
    let home = data.join("codex").join(profile);
    fs::create_dir_all(&home)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&data, fs::Permissions::from_mode(0o700))?;
    }
    fs::write(
        home.join("togle-profile.json"),
        serde_json::to_vec(&json!({
            "id":profile, "provider":"codex", "name":"Company",
        }))?,
    )?;
    let copy = dir.path().join("chat.json");
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    fs::write(
        &copy,
        serde_json::to_vec(&json!({
            "format":"togle-legacy-conversation-1", "title":"Company discussion", "folder":dir.path(),
            "source":{"provider":"codex","profile":profile,"thread":thread},
            "messages":[{"id":"one","user":true,"text":"Read the agenda"}],
            "window_copy":true, "draft":"A draft to keep", "draft_images":[{"name":"Agenda.png","data":png}],
            "unsent":[{"id":7,"text":"Unknown delivery","state":"sending"}],
        }))?,
    )?;
    let owner = dir.path().join("owner.json");
    fs::write(
        &owner,
        serde_json::to_vec(&json!({
            "format":"togle-legacy-codex-owner-1","tag":"9284280ea0ccae98885dec3b5523def5",
            "profile":profile,"thread":thread,
        }))?,
    )?;
    let rollout = dir
        .path()
        .join(format!("rollout-2026-12-20T08-05-01-{thread}.jsonl"));
    let original = format!(
        "{}\n",
        json!({"type":"session_meta","payload":{"id":thread,"cwd":dir.path()}})
    );
    fs::write(&rollout, &original)?;
    let binary = env!("CARGO_BIN_EXE_togle-native-host");
    let call = || {
        let mut command = Command::new(binary);
        command
            .arg(&endpoint)
            .env("TOGLE_NATIVE_DEV_DATA", &data)
            .env("TOGLE_NATIVE_CODEX", binary)
            .env_remove("TOGLE_NATIVE_UPDATE_GATE");
        command
    };
    let json_output = |output: std::process::Output| -> anyhow::Result<Value> {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    let imported = json_output(
        call()
            .arg("import-legacy-conversation")
            .arg(&copy)
            .arg("--apply")
            .output()?,
    )?;
    let id = imported["session"].as_u64().unwrap();
    let stage = |flag: &str| {
        call()
            .arg("stage-legacy-codex")
            .arg(id.to_string())
            .arg(&owner)
            .arg(&rollout)
            .arg(flag)
            .output()
    };
    assert_eq!(json_output(stage("--preview")?)?["applied"], false);
    assert!(!home.join("togle-imports").exists());
    assert_eq!(json_output(stage("--apply")?)?["applied"], true);
    assert_eq!(json_output(stage("--apply")?)?["already_staged"], true);
    assert_eq!(fs::read_to_string(&rollout)?, original);
    assert!(!data.join("codex-sessions").exists());
    let mut host = Running(call().arg("serve").spawn()?);
    let mut client = until(|| Client::connect(&endpoint).ok());
    assert!(!stage("--apply")?.status.success());
    let sessions = list(&mut client);
    assert_eq!(sessions.len(), 1);
    let session = &sessions[0];
    assert_eq!(session.id, id);
    assert_eq!(session.codex_profile.as_deref(), Some(profile));
    assert_eq!(
        session.label.as_deref(),
        Some("Company discussion · Codex · Company")
    );
    assert!(session.ended && session.can_resume);
    let Reply::Chat(chat) = client.call(Action::CodexChat { session: id })? else {
        anyhow::bail!("The copied conversation could not be read");
    };
    assert_eq!(chat.messages[0].id, "one");
    assert_eq!(chat.draft.text, "A draft to keep");
    assert_eq!(chat.draft.images[0].name, "Agenda.png");
    let checkpoint = data.join("codex-legacy-resumes").join(format!("{id}.json"));
    let record: Value = serde_json::from_slice(&fs::read(&checkpoint)?)?;
    let active_asset = Path::new(record["assets"]["1"].as_str().unwrap());
    assert_eq!(
        active_asset.parent(),
        Some(data.join("attachments").as_path())
    );
    assert_eq!(fs::read(active_asset)?, STANDARD.decode(png)?);
    let archive_image = dir.path().join("recovered.png");
    assert!(matches!(
        client.call(Action::SaveCopiedImage {
            session: id,
            image: 1,
            destination: archive_image.clone(),
        })?,
        Reply::Ok
    ));
    assert_eq!(fs::read(archive_image)?, STANDARD.decode(png)?);
    assert_eq!(chat.queued[0].state, togle_session::Delivery::Unconfirmed);
    assert!(!chat.ready);
    assert!(matches!(client.call(Action::Shutdown)?, Reply::Ok));
    assert!(host.0.wait()?.success());

    if let Some(previous) = std::env::var_os("TOGLE_NATIVE_TEST_ROLLBACK_HOST") {
        let staged = fs::read(&checkpoint)?;
        let mut old_host = Running(
            Command::new(previous)
                .arg(&endpoint)
                .arg("serve")
                .env("TOGLE_NATIVE_DEV_DATA", &data)
                .env_remove("TOGLE_NATIVE_UPDATE_GATE")
                .spawn()?,
        );
        let mut old = until(|| Client::connect(&endpoint).ok());
        let sessions = list(&mut old);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, id);
        assert!(!sessions[0].can_resume);
        let Reply::Chat(archive) = old.call(Action::CodexChat { session: id })? else {
            anyhow::bail!("The earlier host could not reopen the conversation archive");
        };
        assert_eq!(archive.messages[0].id, "one");
        assert_eq!(archive.draft.text, "A draft to keep");
        assert_eq!(
            archive.queued[0].state,
            togle_session::Delivery::Unconfirmed
        );
        assert!(matches!(old.call(Action::Shutdown)?, Reply::Ok));
        assert!(old_host.0.wait()?.success());
        assert_eq!(fs::read(checkpoint)?, staged);
    }
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "geni-api", feature = "reach-setup"))]
#[test]
fn headless_geni_key_stays_sealed_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = endpoint(dir.path());
    let data = dir.path().join("data");
    let binary = env!("CARGO_BIN_EXE_togle-native-host");
    let connect = || until(|| Client::connect(&endpoint).ok());
    let start = || {
        Running(
            Command::new(binary)
                .arg(&endpoint)
                .arg("serve")
                .env("TOGLE_NATIVE_DEV_DATA", &data)
                .env("TOGLE_NATIVE_HEADLESS", "1")
                .env("XDG_CONFIG_HOME", dir.path().join("config"))
                .env_remove("TOGLE_NATIVE_UPDATE_GATE")
                .spawn()
                .unwrap(),
        )
    };
    let mut host = start();
    let mut client = connect();
    let sentinel = "sk-native-fixture-no-provider";
    let reply = client
        .call(Action::SaveGeniConnection {
            model: "gpt-test".into(),
            key: togle_session::SecretText(sentinel.into()),
        })
        .unwrap();
    assert!(matches!(reply, Reply::GeniConnection(data) if data.connected()));
    let sealed = std::fs::read(data.join("reach-geni-connection.sealed")).unwrap();
    assert!(
        !sealed
            .windows(sentinel.len())
            .any(|window| window == sentinel.as_bytes())
    );
    assert!(matches!(client.call(Action::Shutdown).unwrap(), Reply::Ok));
    assert!(host.0.wait().unwrap().success());

    let mut restarted = start();
    let mut client = connect();
    let reply = client.call(Action::GeniConnection).unwrap();
    assert!(matches!(reply, Reply::GeniConnection(data) if data.connected()));
    assert!(matches!(client.call(Action::Shutdown).unwrap(), Reply::Ok));
    assert!(restarted.0.wait().unwrap().success());
}

#[test]
fn terminal_survives_a_killed_client_and_rejects_repeated_input() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = endpoint(dir.path());
    let binary = Path::new(env!("CARGO_BIN_EXE_togle-native-host"));
    let parent = Command::new(binary)
        .arg(&endpoint)
        .arg("serve")
        .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("native-data"))
        .env("TOGLE_NATIVE_TEST_FIXTURE", "1")
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let mut host = Running(parent);
    let mut new_client = || Client::connect(&endpoint).ok();
    let mut observer = until(&mut new_client);
    let duplicate = Command::new(binary)
        .arg(endpoint.with_extension("duplicate"))
        .arg("serve")
        .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("native-data"))
        .output()
        .unwrap();
    assert!(!duplicate.status.success());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("already in use"));
    let session = match observer
        .call(Action::Start {
            program: std::env::current_exe().unwrap(),
            args: ["--exact", "pty_fixture", "--nocapture"]
                .map(String::from)
                .to_vec(),
            folder: dir.path().to_path_buf(),
        })
        .unwrap()
    {
        Reply::Started(session) => session,
        reply => panic!("Expected the fixture to start, got {reply:?}"),
    };
    let id = session.id;
    // The fixture opens its delivery log before reading from the terminal.
    let delivery_log = dir.path().join("deliveries.txt");
    until(|| delivery_log.is_file().then_some(()));
    let ready = dir.path().join("client.ready");
    let process = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "input_client_fixture", "--nocapture"])
        .env("TOGLE_NATIVE_TEST_ENDPOINT", &endpoint)
        .env("TOGLE_NATIVE_TEST_CLIENT_READY", &ready)
        .env("TOGLE_NATIVE_TEST_ID", id.to_string())
        .spawn()
        .unwrap();
    let mut writer = Running(process);
    until(|| {
        assert!(
            writer.0.try_wait().unwrap().is_none(),
            "The input client exited before reporting that it queued the first input"
        );
        ready.is_file().then_some(())
    });
    assert!(matches!(
        observer.call(Action::Acquire { session: id }).unwrap(),
        Reply::Error(_)
    ));
    assert!(matches!(
        observer.call(Action::Shutdown).unwrap(),
        Reply::Error(_)
    ));
    let before = until(|| {
        let Reply::Output(output) = observer
            .call(Action::Read {
                session: id,
                after: 0,
            })
            .unwrap()
        else {
            panic!("Missing output");
        };
        let text = String::from_utf8_lossy(&output.bytes);
        text.contains("delivered:first").then_some(output.next)
    });

    writer.0.kill().unwrap();
    writer.0.wait().unwrap();
    let mut restored = until(&mut new_client);
    let sessions = list(&mut restored);
    assert_eq!(sessions[0].pid, session.pid);
    assert_eq!(sessions[0].folder, session.folder);
    until(
        || match restored.call(Action::Acquire { session: id }).unwrap() {
            Reply::Acquired { next_input: 1 } => Some(()),
            Reply::Error(_) => None,
            reply => panic!("Unexpected lease result {reply:?}"),
        },
    );
    assert!(matches!(
        restored
            .call(Action::Input {
                session: id,
                sequence: 0,
                bytes: b"first\r".to_vec(),
            })
            .unwrap(),
        Reply::Error(_)
    ));
    assert!(matches!(
        restored
            .call(Action::Resize {
                session: id,
                cols: 90,
                rows: 24
            })
            .unwrap(),
        Reply::Ok
    ));
    assert!(matches!(
        restored
            .call(Action::Input {
                session: id,
                sequence: 1,
                bytes: b"second\r".to_vec(),
            })
            .unwrap(),
        Reply::Queued
    ));
    let after = until(|| {
        let Reply::Output(output) = restored
            .call(Action::Read {
                session: id,
                after: before,
            })
            .unwrap()
        else {
            panic!("Missing output after reconnect");
        };
        assert_eq!(output.start, before);
        let text = String::from_utf8_lossy(&output.bytes);
        text.contains("delivered:second").then_some(output.next)
    });
    // A resize can redraw old terminal rows. Read the fixture's own record
    // to distinguish a repaint from another delivery.
    let deliveries = std::fs::read_to_string(delivery_log).unwrap();
    assert_eq!(deliveries.lines().collect::<Vec<_>>(), ["first", "second"]);
    if std::env::var_os("TOGLE_GHOSTTY_VT").is_some() {
        assert!(matches!(
            restored
                .call(Action::Input {
                    session: id,
                    sequence: 2,
                    bytes: b"flood\r".to_vec()
                })
                .unwrap(),
            Reply::Queued
        ));
        until(|| {
            let Reply::Output(output) = observer
                .call(Action::Read {
                    session: id,
                    after: 0,
                })
                .unwrap()
            else {
                panic!("Missing terminal transcript");
            };
            (output.start > 0
                && String::from_utf8_lossy(&output.bytes).contains("fresh-screen-checkpoint"))
            .then_some(())
        });
        let mut screen_client = until(&mut new_client);
        let screen = until(|| {
            let reply = screen_client
                .call(Action::Screen {
                    session: id,
                    revision: None,
                    history_rows: 0,
                })
                .unwrap();
            let Reply::Screen(screen) = reply else {
                return None;
            };
            let frame = screen.frame.as_ref().unwrap();
            assert_eq!(frame.rows[0].len(), 90);
            frame
                .rows
                .iter()
                .any(|row| {
                    let text: String = row.iter().map(|cell| cell.text.as_str()).collect();
                    text.contains("fresh-screen-checkpoint")
                })
                .then_some(screen)
        });
        assert!(matches!(
            screen_client.call(Action::Screen { session: id, revision: Some(screen.revision), history_rows: 0 }).unwrap(),
            Reply::Screen(screen) if screen.frame.is_none() && screen.exit_code.is_none()
        ));
        let Reply::Screen(history) = screen_client
            .call(Action::Screen {
                session: id,
                revision: None,
                history_rows: 20,
            })
            .unwrap()
        else {
            panic!("Missing terminal history")
        };
        assert_eq!(history.history_rows, 20);
        assert!(history.frame.unwrap().cursor.is_none());
        let Reply::Screen(latest) = restored
            .call(Action::Screen {
                session: id,
                revision: None,
                history_rows: 0,
            })
            .unwrap()
        else {
            panic!("Missing live viewport")
        };
        assert_eq!(latest.history_rows, 0);
        assert!(latest.frame.unwrap().cursor.is_some());
    }
    let split = match restored.call(Action::OpenShell { parent: id }).unwrap() {
        Reply::Started(split) => split,
        reply => panic!("Expected the project shell, got {reply:?}"),
    };
    assert_eq!(split.parent, Some(id));
    assert_eq!(split.folder, session.folder);
    assert_ne!(split.pid, session.pid);
    let mut split_client = until(&mut new_client);
    assert!(
        list(&mut split_client)
            .iter()
            .any(|row| row.id == split.id && !row.ended)
    );
    #[cfg(windows)]
    until(|| {
        let Reply::Output(output) = split_client
            .call(Action::Read {
                session: split.id,
                after: 0,
            })
            .unwrap()
        else {
            panic!("Missing PowerShell output");
        };
        assert!(
            output.exit_code.is_none(),
            "PowerShell exited before showing its prompt"
        );
        // PowerShell initializes its interactive input as it draws the first prompt.
        let text = String::from_utf8_lossy(&output.bytes);
        let (_, prompt) = text.rsplit_once("PS ")?;
        prompt.contains('>').then_some(())
    });
    assert!(matches!(
        split_client
            .call(Action::Acquire { session: split.id })
            .unwrap(),
        Reply::Acquired { next_input: 0 }
    ));
    assert!(matches!(
        split_client
            .call(Action::Input {
                session: split.id,
                sequence: 0,
                bytes: b"exit\r".to_vec(),
            })
            .unwrap(),
        Reply::Queued
    ));
    until(|| {
        let rows = list(&mut restored);
        assert!(
            rows.iter()
                .any(|row| row.id == id && row.pid == session.pid && !row.ended)
        );
        rows.iter()
            .any(|row| row.id == split.id && row.ended)
            .then_some(())
    });
    assert!(matches!(
        restored.call(Action::Stop { session: id }).unwrap(),
        Reply::Ok
    ));
    until(
        || match restored.call(Action::Read { session: id, after }).unwrap() {
            Reply::Output(output) => output.exit_code,
            reply => panic!("Missing exit state {reply:?}"),
        },
    );
    assert!(matches!(
        restored.call(Action::Shutdown).unwrap(),
        Reply::Ok
    ));
    let exit: ExitStatus = until(|| host.0.try_wait().unwrap());
    assert!(exit.success());
    assert!(
        observer
            .call(Action::SaveTask {
                id: None,
                version: None,
                title: "This write lost its host".into(),
                notes: String::new(),
                done: false,
            })
            .is_err()
    );
    let replacement = Command::new(binary)
        .arg(&endpoint)
        .arg("serve")
        .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("native-data"))
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let mut replacement = Running(replacement);
    let tasks = until(|| match observer.call(Action::Tasks).ok()? {
        Reply::Tasks(tasks) => Some(tasks),
        reply => panic!("Expected the task list after restart, got {reply:?}"),
    });
    assert!(
        tasks.is_empty(),
        "A disconnected write must not be replayed"
    );
    assert!(matches!(
        observer.call(Action::Shutdown).unwrap(),
        Reply::Ok
    ));
    assert!(until(|| replacement.0.try_wait().unwrap()).success());
}

#[test]
fn pty_fixture() {
    if std::env::var_os("TOGLE_NATIVE_TEST_FIXTURE").is_none() {
        return;
    }
    let mut deliveries = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("deliveries.txt")
        .unwrap();
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        writeln!(deliveries, "{line}").unwrap();
        if line == "flood" {
            for i in 0..3_000 {
                println!("{i:04} {}", "retained terminal output ".repeat(3));
            }
            println!("fresh-screen-checkpoint");
        } else {
            println!("delivered:{line}");
        }
        io::stdout().flush().unwrap();
    }
}

#[test]
fn input_client_fixture() {
    let Some(endpoint) = std::env::var_os("TOGLE_NATIVE_TEST_ENDPOINT") else {
        return;
    };
    let ready = std::env::var_os("TOGLE_NATIVE_TEST_CLIENT_READY").unwrap();
    let session = std::env::var("TOGLE_NATIVE_TEST_ID")
        .unwrap()
        .parse()
        .unwrap();
    let mut client = Client::connect(Path::new(&endpoint)).unwrap();
    assert!(matches!(
        client.call(Action::Acquire { session }).unwrap(),
        Reply::Acquired { next_input: 0 }
    ));
    assert!(matches!(
        client
            .call(Action::Input {
                session,
                sequence: 0,
                bytes: b"first\r".to_vec(),
            })
            .unwrap(),
        Reply::Queued
    ));
    std::fs::write(ready, b"ready").unwrap();
    // Keep the input lease until the parent kills this client.
    loop {
        thread::park();
    }
}
