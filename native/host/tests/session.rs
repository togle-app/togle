use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{Action, Reply, Session, UpdateTerminal};

#[path = "session/agent_programs.rs"]
mod agent_programs;
#[path = "session/codex_terminal.rs"]
mod codex_terminal;
#[path = "session/earlier_data.rs"]
mod earlier_data;
#[cfg(feature = "geni-api")]
#[path = "session/every_action.rs"]
mod every_action;
#[path = "session/found.rs"]
mod found;
#[path = "session/hand_back.rs"]
mod hand_back;
#[path = "session/profile_choices.rs"]
mod profile_choices;
#[cfg(feature = "geni-api")]
#[path = "session/session_tools.rs"]
mod session_tools;
#[path = "session/togle_command.rs"]
mod togle_command;
#[path = "session/worker_access.rs"]
mod worker_access;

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

/// Waits until a terminal wrote these words after this place, and says where
/// its output ends then.
fn until_written(client: &mut Client, session: u64, after: u64, words: &str) -> u64 {
    let limit = Instant::now() + Duration::from_secs(15);
    loop {
        let Reply::Output(output) = client.call(Action::Read { session, after }).unwrap() else {
            panic!("Missing output");
        };
        assert_eq!(output.start, after);
        let text = String::from_utf8_lossy(&output.bytes);
        if text.contains(words) {
            return output.next;
        }
        assert!(Instant::now() < limit, "no “{words}” in {text:?}");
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

/// The host program. It leaves the agents and projects of the person who runs
/// this test alone, also when a terminal of Togle runs it.
fn fixture_host() -> Command {
    let mut host = Command::new(env!("CARGO_BIN_EXE_togle-native-host"));
    host.env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0");
    host
}

/// A program that stands for Claude Code, Codex and Hermes.
fn test_agent(dir: &Path) -> PathBuf {
    let agent = dir.join(format!("test-agent{}", std::env::consts::EXE_SUFFIX));
    let build = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("--edition=2024")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/terminal-agent.rs"))
        .arg("-o")
        .arg(&agent)
        .status()
        .unwrap();
    assert!(build.success());
    agent
}

#[test]
fn copied_one_shot_schedules_with_no_future_occurrence_need_review() -> anyhow::Result<()> {
    use chrono::DateTime;
    use serde_json::{Value, json};
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    let dir = tempfile::tempdir()?;
    let endpoint = endpoint(dir.path());
    let profiles = dir.path().join("profiles.json");
    fs::write(
        &profiles,
        serde_json::to_vec(&json!({
            "profiles": [], "defaultNames": { "codex": "Copied profile" }
        }))?,
    )?;
    let schedules = dir.path().join("schedules.json");
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let schedule = |id: &str, due: i64| {
        let at = DateTime::from_timestamp(due, 0).unwrap();
        json!({
            "id": id, "due": due,
            "schedule": {
                "title": "Review the copied project", "instructions": "Read the fixture.",
                "profile": "codex", "folder": dir.path(), "repeat": "once", "timezone": "UTC",
                "first_day": at.format("%Y-%m-%d").to_string(), "time": at.format("%H:%M").to_string()
            }
        })
    };
    let future = now + 86_400;
    fs::write(
        &schedules,
        serde_json::to_vec(&json!({
            "format": "togle-legacy-schedules-1", "needs_review": 0,
            "schedules": [schedule("111111111111111111111111", now - 86_400), schedule("222222222222222222222222", future)]
        }))?,
    )?;

    let call = |action: &str, path: &Path, arg: Option<&str>| -> anyhow::Result<Value> {
        let output = fixture_host()
            .arg(&endpoint)
            .arg(action)
            .arg(path)
            .args(arg)
            .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("workspace"))
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    };
    call("import-agent-profiles", &profiles, Some("--apply"))?;
    assert_eq!(
        call("import-legacy-schedules", &schedules, Some("--preview"))?,
        json!({
            "new": 1, "existing": 0, "needs_review": 1, "applied": false
        })
    );
    assert_eq!(
        call("import-legacy-schedules", &schedules, Some("--apply"))?,
        json!({
            "new": 1, "existing": 0, "needs_review": 1, "applied": true
        })
    );
    let exported = dir.path().join("workspace.json");
    call("export-workspace", &exported, None)?;
    let copy: Value = serde_json::from_slice(&fs::read(exported)?)?;
    let jobs = copy["workspace"]["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["enabled"], false);
    assert_eq!(jobs[0]["next_at"], future);
    assert!(jobs[0]["latest"].is_null());
    Ok(())
}

#[test]
fn provider_clis_open_in_real_terminals_and_keep_profiles_separate() -> anyhow::Result<()> {
    use togle_session::Provider;
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("CLI project");
    let root = dir.path().join("data");
    std::fs::create_dir(&folder)?;
    let endpoint = endpoint(dir.path());
    let exe = test_agent(dir.path());
    let start = || -> io::Result<Running> {
        let mut host = fixture_host();
        for provider in Provider::WORKERS {
            host.env(
                format!("TOGLE_NATIVE_{}", provider.key().to_ascii_uppercase()),
                &exe,
            );
            host.env(
                provider.home_variable().unwrap(),
                dir.path().join("unrelated"),
            );
        }
        Ok(Running(
            host.arg(&endpoint)
                .arg("serve")
                .env("TOGLE_NATIVE_DEV_DATA", &root)
                .env_remove("TOGLE_NATIVE_UPDATE_GATE")
                .env("OPENAI_API_KEY", "ambient-test-value")
                .env("ANTHROPIC_API_KEY", "ambient-test-value")
                .env("HERMES_YOLO_MODE", "on")
                .spawn()?,
        ))
    };
    let mut host = start()?;
    let mut client = until(|| Client::connect(&endpoint).ok());
    let mut saved = Vec::new();
    for provider in Provider::WORKERS {
        let Reply::Profile(profile) = client.call(Action::SaveProfile {
            provider,
            id: None,
            name: "Work".into(),
        })?
        else {
            panic!("Could not create CLI profile")
        };
        let response = client.call(Action::LaunchProfile {
            provider,
            id: profile.id.clone(),
            folder: folder.clone(),
        })?;
        let Reply::Started(session) = response else {
            panic!("CLI failed to launch: {response:?}")
        };
        assert_eq!(session.cli.as_ref().unwrap().provider, provider);
        assert!(session.opens_terminal());
        assert!(session.agent_item());
        assert!(session.codex_profile.is_none() && !session.legacy_chat && !session.sign_in);
        assert!(session.pid > 0);
        let id = session.id;
        let log = root
            .join(provider.key())
            .join(&profile.id)
            .join(format!("fixture-{}.txt", session.pid));
        until(|| {
            let Reply::Output(output) = client
                .call(Action::Read {
                    session: id,
                    after: 0,
                })
                .unwrap()
            else {
                return None;
            };
            let text = String::from_utf8_lossy(&output.bytes);
            assert!(
                output.exit_code.is_none(),
                "The agent closed unexpectedly: {text}"
            );
            text.contains("Terminal ready").then_some(())
        });
        let info = std::fs::read_to_string(&log)?;
        let mut rows = info.lines();
        assert_eq!(
            Path::new(rows.next().unwrap()).canonicalize()?,
            folder.canonicalize()?
        );
        assert_eq!(rows.next(), Some(provider.home_variable().unwrap()));
        let args = rows.next().unwrap();
        assert!(!args.contains("acp") && !args.contains("app-server") && !args.contains("remote"));
        if provider == Provider::Claude {
            verify_pane_ownership(&mut client, &endpoint, &session)?;
        }
        assert!(matches!(
            client.call(Action::CodexDraft {
                session: id,
                text: "Unsent".into(),
                quote: togle_session::Quote::from_visible_text("Original excerpt"),
                version: 0
            })?,
            Reply::Draft(_)
        ));
        drop(client);
        client = until(|| Client::connect(&endpoint).ok());
        let current = list(&mut client)
            .into_iter()
            .find(|row| row.id == id)
            .unwrap();
        assert_eq!(current.pid, session.pid);
        assert!(current.updated_at > 0);
        let Reply::Acquired { next_input } = client.call(Action::Acquire { session: id })? else {
            panic!("input unavailable")
        };
        assert!(matches!(
            client.call(Action::Resize {
                session: id,
                cols: 96,
                rows: 32,
                force: false,
            })?,
            Reply::Ok
        ));
        let guarded = || Action::Input {
            session: id,
            sequence: next_input,
            bytes: b"/exit --delete\r\n".to_vec(),
        };
        assert!(
            matches!(client.call(guarded())?, Reply::InputNotice(note) if note.contains("/exit"))
        );
        assert!(matches!(client.call(guarded())?, Reply::Error(_)));
        assert!(matches!(
            client.call(Action::FinishAgent {
                session: id,
                pid: session.pid.wrapping_add(1),
                sequence: next_input + 1
            })?,
            Reply::Error(_)
        ));
        assert!(!std::fs::read_to_string(&log)?.contains("--delete"));
        let next_input = next_input + 1;
        let input = || Action::Input {
            session: id,
            sequence: next_input,
            bytes: b"input after reconnect\r".to_vec(),
        };
        assert!(matches!(client.call(input())?, Reply::Queued));
        assert!(matches!(client.call(input())?, Reply::Error(_)));
        until(|| {
            std::fs::read_to_string(&log)
                .unwrap()
                .contains("input after reconnect")
                .then_some(())
        });
        let Reply::Chat(chat) = client.call(Action::CodexChat { session: id })? else {
            panic!("Missing task history")
        };
        assert_eq!(chat.draft.text, "Unsent");
        assert_eq!(
            chat.draft.quote.as_ref().unwrap().as_str(),
            "Original excerpt"
        );
        let draft_version = Some(chat.draft.version);
        for (text, quote) in [
            ("Unsent", None),
            (
                "Unsent",
                togle_session::Quote::from_visible_text("Stale excerpt"),
            ),
            ("Other", chat.draft.quote.clone()),
            ("/exit --delete", chat.draft.quote.clone()),
        ] {
            assert!(matches!(
                client.call(Action::CodexSend {
                    session: id,
                    text: text.into(),
                    quote,
                    draft_version
                })?,
                Reply::Error(_)
            ));
        }
        assert_eq!(
            std::fs::read_to_string(&log)?
                .matches("input after reconnect")
                .count(),
            1
        );
        if provider == Provider::Hermes {
            assert!(args.starts_with("chat --tui -c Togle-"));
            let renderer = matches!(
                client.call(Action::Screen {
                    session: id,
                    revision: None,
                    history_rows: 0,
                    packed: false,
                    drawing: None,
                    grid: None,
                })?,
                Reply::Screen(_)
            );
            if renderer {
                until(
                    || match client.call(Action::CodexChat { session: id }).ok()? {
                        Reply::Chat(chat) if chat.ready => Some(()),
                        _ => None,
                    },
                );
                let finish = || Action::FinishAgent {
                    session: id,
                    pid: session.pid,
                    sequence: next_input + 1,
                };
                assert!(matches!(client.call(finish())?, Reply::Queued));
                assert!(matches!(client.call(finish())?, Reply::Error(_)));
            } else {
                assert!(matches!(
                    client.call(Action::FinishAgent {
                        session: id,
                        pid: session.pid,
                        sequence: next_input + 1
                    })?,
                    Reply::Error(_)
                ));
                // A host without a renderer cannot validate an empty prompt.
                // The fixture can still simulate an independent clean exit.
                assert!(matches!(
                    client.call(Action::Input {
                        session: id,
                        sequence: next_input + 1,
                        bytes: b"exit\r".to_vec()
                    })?,
                    Reply::Queued
                ));
            }
        } else {
            assert!(matches!(
                client.call(Action::Stop { session: id })?,
                Reply::Ok
            ));
        }
        until(|| {
            list(&mut client)
                .iter()
                .any(|row| row.id == id && row.ended)
                .then_some(())
        });
        if provider == Provider::Hermes {
            let Reply::Output(output) = client.call(Action::Read {
                session: id,
                after: 0,
            })?
            else {
                panic!("Missing Hermes terminal output")
            };
            let original = list(&mut client).into_iter().find(|s| s.id == id).unwrap();
            assert!(
                original.can_resume,
                "Missing original exit hint ({:?}): {:?}",
                output.exit_code,
                String::from_utf8_lossy(&output.bytes)
            );
        }
        saved.push((provider, id));
    }
    assert!(matches!(client.call(Action::Shutdown)?, Reply::Ok));
    assert!(host.0.wait()?.success());
    drop(client);
    host = start()?;
    let mut client = until(|| Client::connect(&endpoint).ok());
    let mut hermes = None;
    for (provider, session) in saved {
        let history = list(&mut client)
            .into_iter()
            .find(|row| row.id == session)
            .unwrap();
        assert!(history.ended && !history.opens_terminal());
        assert_eq!(history.cli.as_ref().unwrap().provider, provider);
        if provider == Provider::Hermes {
            assert!(history.can_resume);
            hermes = Some(history);
        }
        assert!(matches!(
            client.call(Action::OpenCodexTerminal { session })?,
            Reply::Error(_)
        ));
        let Reply::Chat(chat) = client.call(Action::CodexChat { session })? else {
            panic!("Missing CLI history")
        };
        assert!(chat.disconnected && !chat.ready);
        assert_eq!(chat.draft.text, "Unsent");
        assert_eq!(
            chat.draft.quote.as_ref().unwrap().as_str(),
            "Original excerpt"
        );
    }
    let Reply::HostUpdateReview { blockers, .. } = client.call(Action::ReviewHostUpdate)? else {
        panic!("Missing update review")
    };
    assert!(
        blockers.is_empty(),
        "Reading saved work must not start a hidden terminal"
    );
    verify_hermes_resume(&mut client, &root, &hermes.unwrap())?;
    assert!(matches!(client.call(Action::Shutdown)?, Reply::Ok));
    assert!(host.0.wait()?.success());
    Ok(())
}

fn verify_hermes_resume(
    client: &mut Client,
    root: &Path,
    original: &Session,
) -> anyhow::Result<()> {
    let session = original.id;
    let Reply::Started(resumed) = client.call(Action::ResumeCli { session })? else {
        panic!("Could not continue the saved Hermes session")
    };
    assert_eq!(resumed.id, session);
    let expected = original.cli.as_ref().unwrap();
    let actual = resumed.cli.as_ref().unwrap();
    assert_eq!(actual.provider, expected.provider);
    assert_eq!(actual.id, expected.id);
    assert_eq!(resumed.folder, original.folder);
    let home = root.join("hermes").join(&original.cli.as_ref().unwrap().id);
    let log = home.join(format!("fixture-{}.txt", resumed.pid));
    until(|| {
        std::fs::read_to_string(&log)
            .ok()
            .filter(|body| body.lines().count() >= 3)
    });
    let args = std::fs::read_to_string(log)?;
    assert_eq!(
        args.lines().nth(2),
        Some("--tui --resume 20261221_205059_389fe2 --no-restore-cwd")
    );
    let Reply::Started(again) = client.call(Action::ResumeCli { session })? else {
        panic!("Could not reattach to the running CLI")
    };
    assert_eq!(again.pid, resumed.pid);
    let Reply::Chat(chat) = client.call(Action::CodexChat { session })? else {
        panic!("Missing resumed conversation")
    };
    assert_eq!(chat.draft.text, "Unsent");
    assert_eq!(
        chat.draft.quote.as_ref().unwrap().as_str(),
        "Original excerpt"
    );
    client.call(Action::Acquire { session })?;
    assert!(matches!(client.call(Action::Stop { session })?, Reply::Ok));
    until(|| {
        list(client)
            .iter()
            .any(|row| row.id == session && row.ended)
            .then_some(())
    });
    std::fs::write(home.join("config.yaml"), "model: changed")?;
    assert!(matches!(
        client.call(Action::ResumeCli { session })?,
        Reply::Error(_)
    ));
    assert_eq!(
        list(client).iter().filter(|row| row.id == session).count(),
        1
    );
    Ok(())
}

/// Identical profile, project and title deliberately rule out name-based
/// matching. Each item owns a distinct CLI and only its own regular shells.
fn verify_pane_ownership(
    client: &mut Client,
    endpoint: &Path,
    master: &Session,
) -> anyhow::Result<()> {
    let profile = master.cli.as_ref().unwrap();
    let Reply::Started(other) = client.call(Action::LaunchProfile {
        provider: profile.provider,
        id: profile.id.clone(),
        folder: master.folder.clone(),
    })?
    else {
        panic!("second agent failed to start")
    };
    assert!(other.agent_item());
    assert_eq!(other.label, master.label);
    assert_ne!(other.id, master.id);
    assert_ne!(other.pid, master.pid);
    let mut shells = Vec::new();
    for number in 2..=togle_session::MAX_TERMINAL_PANES {
        let Reply::Started(child) = client.call(Action::OpenShell { parent: master.id })? else {
            panic!("failed to split")
        };
        assert!(child.shell_of(master));
        assert_eq!(child.label, Some(format!("Terminal {number}")));
        assert!(!child.shell_of(&other) && !child.agent_item() && child.cli.is_none());
        assert!(shells.iter().all(|id| *id != child.id));
        shells.push(child.id);
    }
    for parent in [master.id, shells[0]] {
        assert!(matches!(
            client.call(Action::OpenShell { parent })?,
            Reply::Error(_)
        ));
    }
    for action in [
        Action::OpenCodexTerminal { session: shells[0] },
        Action::ResumeCli { session: shells[0] },
    ] {
        assert!(matches!(client.call(action)?, Reply::Error(_)));
    }
    let Reply::Started(sibling) = client.call(Action::OpenShell { parent: other.id })? else {
        panic!("wrong split limit")
    };
    assert!(sibling.shell_of(&other) && !sibling.shell_of(master));
    hand_back::verify(client, endpoint, &other, &sibling)?;
    for action in [
        Action::OpenCodexTerminal { session: master.id },
        Action::ResumeCli { session: master.id },
    ] {
        let Reply::Started(original) = client.call(action)? else {
            panic!("failed to reopen the master")
        };
        assert_eq!((original.id, original.pid), (master.id, master.pid));
    }
    let rows = list(client);
    assert_eq!(
        rows.iter()
            .filter(|row| row.agent_item() && !row.ended)
            .count(),
        2
    );
    for item in [master, &other] {
        assert_eq!(rows.iter().filter(|row| row.id == item.id).count(), 1);
    }
    let stop = |client: &mut Client, session| -> anyhow::Result<()> {
        assert!(matches!(
            client.call(Action::Acquire { session })?,
            Reply::Acquired { .. }
        ));
        assert!(matches!(client.call(Action::Stop { session })?, Reply::Ok));
        Ok(())
    };
    let first = shells.remove(0);
    stop(client, first)?;
    until(|| {
        list(client)
            .iter()
            .any(|row| row.id == first && row.ended)
            .then_some(())
    });
    let Reply::Started(reused) = client.call(Action::OpenShell { parent: master.id })? else {
        panic!("could not reuse the free slot")
    };
    assert_ne!(first, reused.id);
    assert_eq!(reused.label.as_deref(), Some("Terminal 2"));
    let rows = list(client);
    for (index, id) in shells.iter().enumerate() {
        assert_eq!(
            rows.iter().find(|row| row.id == *id).unwrap().label,
            Some(format!("Terminal {}", index + 3))
        );
    }
    shells.push(reused.id);
    stop(client, other.id)?;
    until(|| {
        list(client)
            .iter()
            .any(|row| row.id == other.id && row.ended)
            .then_some(())
    });
    let rows = list(client);
    assert!(
        rows.iter()
            .any(|row| row.id == other.id && row.ended && row.agent_item())
    );
    assert!(
        rows.iter()
            .any(|row| row.id == sibling.id && row.shell_of(&other) && !row.ended)
    );
    assert!(matches!(
        client.call(Action::OpenShell { parent: other.id })?,
        Reply::Error(_)
    ));
    assert!(matches!(
        client.call(Action::OpenCodexTerminal { session: other.id })?,
        Reply::Error(_)
    ));
    for id in shells.into_iter().chain([sibling.id]) {
        stop(client, id)?;
    }
    until(|| {
        list(client)
            .iter()
            .all(|row| row.parent.is_none() || row.ended)
            .then_some(())
    });
    let rows = list(client);
    let live: Vec<_> = rows.iter().filter(|row| !row.ended).collect();
    assert_eq!(live.len(), 1);
    assert_eq!((live[0].id, live[0].pid), (master.id, master.pid));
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
        fixture_host()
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
    assert!(client.supports_inbox_handling());
    assert!(client.supports_inbox_discussion());
    assert!(client.supports_inbox_notes());
    assert!(matches!(
        client.call(Action::InboxUnread)?,
        Reply::InboxUnread(0)
    ));
    assert!(client.supports_task_suggestions());
    assert!(client.supports_letter_suggestions());
    let Reply::Meeting(meeting) = client.call(Action::SaveMeeting {
        id: None,
        version: None,
        title: "Unrecorded meeting".into(),
        starts_at: None,
        calendar: None,
    })?
    else {
        anyhow::bail!("expected local meeting");
    };
    assert!(matches!(client.call(Action::SaveMeetingRecap {
        id: meeting.id,
        version: meeting.version,
        text: "Reviewed".into(),
        follow_ups: vec!["Send the decision".into()],
    })?, Reply::Error(error) if error.contains("finished recording")));
    assert!(
        matches!(client.call(Action::TaskSuggestions)?, Reply::TaskSuggestions(rows) if rows.is_empty())
    );
    let Reply::Task(task) = client.call(Action::SaveTask {
        id: None,
        version: None,
        title: "Temporary task".into(),
        notes: String::new(),
        done: false,
        account: None,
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
                earlier_data: None,
                damaged: Vec::new(),
                update_review: false,
                task_removal: false,
                inbox_handling: false,
                inbox_discussion: false,
                inbox_notes: false,
                meeting_followups: false,
                letter_suggestions: false,
                paired_project_tasks: false,
                paired_services: false,
                paired_schedules: false,
                service_agents: false,
                agent_usage: false,
                agent_states: false,
                agent_groups: false,
                linked_agent_tasks: false,
                hand_back: false,
                geni_skills: false,
                geni_cancel: false,
                geni_goals: false,
                geni_checks: false,
                automatic_tasks: false,
                task_accounts: false,
                task_changes: false,
                weekly_schedules: false,
                geni_workspace: false,
                geni_work: false,
                geni_sessions: false,
                geni_rooms: false,
                session_tools: false,
                looks_only: false,
                geni_threads: false,
                geni_setup: 0,
                chat_quotes: false,
                agent_directory: false,
                shell_output: false,
                session_safe_updates: false,
                codex_async_questions: false,
                agent_start: false,
                plans: false,
                saved_calls: false,
                meeting_planner: false,
                meeting_reviews: false,
                meeting_requests: false,
                meeting_results: false,
                source_links: false,
                account_agents: false,
                voice: false,
                take_over: true,
                profile_choices: false,
                geni_control: false,
                sign_out: false,
                device_names: false,
                account_plan: false,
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
            account: None,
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
        fixture_host()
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
            bytes: b"still-".to_vec()
        })?,
        Reply::Queued
    ));
    // Even the current owner cannot confirm a close offered before typing.
    assert!(matches!(
        writer.call(Action::StopUpdateTerminal { host: instance, target: other })?,
        Reply::Error(reason) if reason.contains("unfinished input")
    ));
    assert!(matches!(
        writer.call(Action::ReviewHostUpdate)?,
        Reply::HostUpdateReview { blockers, .. }
            if blockers.iter().any(|item| item.folder.as_ref() == Some(&kept.folder) && item.terminal.is_none())
    ));
    assert!(matches!(
        writer.call(Action::Input {
            session: kept.id,
            sequence: 1,
            bytes: b"open\r".to_vec()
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
        json!({"type":"session_meta","payload":{"id":thread,"cwd":dir.path(),"source":"vscode"}})
    );
    fs::write(&rollout, &original)?;
    let binary = env!("CARGO_BIN_EXE_togle-native-host");
    let call = || {
        let mut command = fixture_host();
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
    codex_terminal::check(&endpoint, &data, &home, id, thread)?;
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "geni-api", feature = "reach-setup"))]
#[test]
fn headless_geni_key_stays_sealed_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = endpoint(dir.path());
    let data = dir.path().join("data");
    let connect = || until(|| Client::connect(&endpoint).ok());
    let start = || {
        Running(
            fixture_host()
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
    let sealed = std::fs::read(data.join("geni-connections.sealed")).unwrap();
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
    let parent = fixture_host()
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
    let duplicate = fixture_host()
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
        Reply::Acquired { next_input: 1 }
    ));
    assert!(matches!(
        observer.call(Action::Release { session: id }).unwrap(),
        Reply::Ok
    ));
    assert!(matches!(
        observer.call(Action::Shutdown).unwrap(),
        Reply::Error(_)
    ));
    let before = until_written(&mut observer, id, 0, "delivered:first");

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
                rows: 24,
                force: false,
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
    let after = until_written(&mut restored, id, before, "delivered:second");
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
        // Windows prints these 3,000 lines slowly while the computer is busy.
        let limit = Instant::now() + Duration::from_secs(60);
        loop {
            let Reply::Output(output) = observer
                .call(Action::Read {
                    session: id,
                    after: 0,
                })
                .unwrap()
            else {
                panic!("Missing terminal transcript");
            };
            let text = String::from_utf8_lossy(&output.bytes);
            if output.start > 0 && text.contains("fresh-screen-checkpoint") {
                break;
            }
            let (from, next) = (output.start, output.next);
            let last = text.lines().next_back().unwrap_or_default();
            assert!(Instant::now() < limit, "{from}..{next} ends with {last:?}");
            thread::sleep(Duration::from_millis(25));
        }
        let mut screen_client = until(&mut new_client);
        let screen = until(|| {
            let reply = screen_client
                .call(Action::Screen {
                    session: id,
                    revision: None,
                    history_rows: 0,
                    packed: false,
                    drawing: None,
                    grid: None,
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
            screen_client.call(Action::Screen { session: id, revision: Some(screen.revision), history_rows: 0, packed: false, drawing: None, grid: None }).unwrap(),
            Reply::Screen(screen) if screen.frame.is_none() && screen.exit_code.is_none()
        ));
        let Reply::Screen(history) = screen_client
            .call(Action::Screen {
                session: id,
                revision: None,
                history_rows: 20,
                packed: false,
                drawing: None,
                grid: None,
            })
            .unwrap()
        else {
            panic!("Missing terminal history")
        };
        assert_eq!(history.history_rows, 20);
        assert!(history.frame.unwrap().cursor.is_none());
        let Reply::Screen(mut latest) = restored
            .call(Action::Screen {
                session: id,
                revision: None,
                history_rows: 0,
                packed: true,
                drawing: None,
                grid: None,
            })
            .unwrap()
        else {
            panic!("Missing live viewport")
        };
        assert_eq!(latest.history_rows, 0);
        assert!(latest.frame.is_none() && latest.view.is_some());
        assert!(latest.picture().unwrap().unwrap().cursor.is_some());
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
                account: None,
            })
            .is_err()
    );
    let replacement = fixture_host()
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
