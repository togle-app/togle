use super::*;
#[cfg(unix)]
use std::os::unix::net::UnixListener;
use tungstenite::protocol::Role;
#[cfg(windows)]
use uds_windows::UnixListener;

pub(super) fn isolated() -> Value {
    json!({
        "thread": {"id": "fixture", "ephemeral": true},
        "sandbox": {"type":"readOnly", "networkAccess":false},
        "isolatedDynamicTools": true, "approvalPolicy": "never"
    })
}

#[test]
fn subscription_chat_requires_isolation_and_valid_screen() {
    let open = isolated();
    assert_eq!(isolated_thread(&open).unwrap(), "fixture");
    assert!(isolated_thread(&json!({"thread": {"id": "fixture"}})).is_err());
    assert!(
        parse_answer(
            r#"{"text":"Open the Inbox","screen":"inbox"}"#,
            AskMode::Meeting
        )
        .is_err()
    );
    assert!(
        parse_answer(
            r#"{"text":"Open the Inbox","screen":"inbox"}"#,
            AskMode::Desktop
        )
        .is_ok()
    );
    assert!(
        parse_answer(
            r#"{"text":"Approve a command","screen":"terminal_input"}"#,
            AskMode::Desktop
        )
        .is_err()
    );
}

#[test]
fn private_questions_require_a_fresh_read_only_thread() {
    for (path, value) in [
        ("/isolatedDynamicTools", json!(false)),
        ("/approvalPolicy", json!("on-request")),
        ("/thread/ephemeral", json!(false)),
        ("/sandbox/type", json!("workspaceWrite")),
        ("/sandbox/networkAccess", json!(true)),
    ] {
        let mut result = isolated();
        *result.pointer_mut(path).unwrap() = value;
        assert!(isolated_thread(&result).is_err(), "{path}");
    }
}

pub(super) fn read(wire: &mut WebSocket<UnixStream>) -> Value {
    serde_json::from_str(&wire.read().unwrap().into_text().unwrap()).unwrap()
}

/// Answers like an app server with a signed-in subscription.
pub(super) fn welcome(wire: &mut WebSocket<UnixStream>) {
    assert_eq!(read(wire)["method"], "initialize");
    write(wire, json!({"id":1,"result":{}})).unwrap();
    assert_eq!(read(wire)["method"], "initialized");
    assert_eq!(read(wire)["method"], "account/read");
    write(
        wire,
        json!({"method":"account/updated","params":{"authMode":"chatgpt"}}),
    )
    .unwrap();
    write(
        wire,
        json!({"id":2,"result":{
            "account":{"type":"chatgpt"},"requiresOpenaiAuth":true,
            "userId":"test-user","workspaceRouting":{"chatgptAccountId":"test-workspace"},
        }}),
    )
    .unwrap();
}

pub(super) fn account() -> (tempfile::TempDir, crate::local::Account) {
    let home = tempfile::tempdir().unwrap();
    let account = crate::local::Account::own(Provider::Codex, home.path());
    (home, account)
}

#[test]
fn allow_the_initial_account_announcement_but_abort_changes_after_binding() -> Result<()> {
    let (client, peer) = UnixStream::pair()?;
    client.set_read_timeout(Some(Duration::from_secs(3)))?;
    peer.set_read_timeout(Some(Duration::from_secs(3)))?;
    let server = std::thread::spawn(move || {
        let mut wire = WebSocket::from_raw_socket(peer, Role::Server, None);
        welcome(&mut wire);
        assert_eq!(read(&mut wire)["method"], "account/read");
        write(
            &mut wire,
            json!({"method":"account/updated","params":{"authMode":"chatgpt"}}),
        )
        .unwrap();
    });
    let mut wire = WebSocket::from_raw_socket(client, Role::Client, None);
    let deadline = Instant::now() + Duration::from_secs(6);
    let (binding, _) = identify(&mut wire, deadline)?;
    assert_eq!(binding.user.as_deref(), Some("test-user"));
    let changed = request(
        &mut wire,
        deadline,
        4,
        "account/read",
        json!({"refreshToken":false}),
    );
    assert!(changed.unwrap_err().to_string().contains("account changed"));
    server.join().unwrap();
    Ok(())
}

fn answer_on_fixture(mode: AskMode) -> Result<GeniResponse> {
    let (_profile, account) = account();
    let scratch = tempfile::tempdir()?;
    let (client, peer) = UnixStream::pair()?;
    client.set_read_timeout(Some(Duration::from_secs(12)))?;
    peer.set_read_timeout(Some(Duration::from_secs(12)))?;
    let server = std::thread::spawn(move || {
        let mut wire = WebSocket::from_raw_socket(peer, Role::Server, None);
        welcome(&mut wire);
        let start = read(&mut wire);
        assert_eq!(start["method"], "thread/start");
        let params = &start["params"];
        assert_eq!(params["ephemeral"], true);
        assert_eq!(params["sandbox"], "read-only");
        assert_eq!(params["approvalPolicy"], "never");
        assert_eq!(params["isolatedDynamicTools"], true);
        assert_eq!(params["dynamicTools"], json!([]));
        assert_eq!(params["environments"], json!([]));
        let instructions = params["developerInstructions"].as_str().unwrap();
        assert!(instructions.contains("screen field must be null"));
        if !matches!(mode, AskMode::Inbox { .. }) {
            assert!(instructions.contains("\"Nora\""));
        }
        assert!(!instructions.contains("togle_ui"));
        write(&mut wire, json!({"id":3,"result":isolated()})).unwrap();
        let prompt = read(&mut wire);
        assert_eq!(prompt["method"], "turn/start");
        assert_eq!(
            prompt["params"]["outputSchema"]["properties"]["screen"]["type"],
            "null"
        );
        assert_eq!(prompt["params"]["input"].as_array().unwrap().len(), 1);
        let messages: Value =
            serde_json::from_str(prompt["params"]["input"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(messages, json!([{"user":true,"text":"What is next?"}]));
        write(
            &mut wire,
            json!({"id":4,"result":{"turn":{"id":"expected"}}}),
        )
        .unwrap();
        for (id, text) in [
            ("expected", "Here is a private reply."),
            ("other", "Wrong conversation"),
        ] {
            write(&mut wire, json!({"method":"item/completed","params":{
                "threadId":"fixture","turnId":id,"item":{"type":"agentMessage","phase":"final_answer",
                "text":json!({"text":text,"screen":null}).to_string()}
            }})).unwrap();
        }
        write(
            &mut wire,
            json!({"method":"turn/completed","params":{
                "threadId":"fixture","turn":{"id":"expected","status":"completed"}
            }}),
        )
        .unwrap();
    });
    let result = ask_on(
        WebSocket::from_raw_socket(client, Role::Client, None),
        &account,
        scratch.path(),
        || {
            Ok(vec![GeniChatMessage {
                user: true,
                text: "What is next?".into(),
            }])
        },
        mode,
        None,
        "Nora",
    );
    server.join().unwrap();
    assert_eq!(std::fs::read_dir(scratch.path())?.count(), 0);
    result
}

#[test]
fn meeting_codex_uses_an_isolated_thread_without_navigation() -> Result<()> {
    assert_eq!(
        answer_on_fixture(AskMode::Meeting)?.text,
        "Here is a private reply."
    );
    Ok(())
}

#[cfg(feature = "reach-setup")]
#[test]
fn phone_codex_uses_only_the_approved_message_and_cannot_navigate() -> Result<()> {
    assert_eq!(
        answer_on_fixture(AskMode::Phone)?.text,
        "Here is a private reply."
    );
    assert!(parse_answer(r#"{"text":"Open","screen":"agents"}"#, AskMode::Phone).is_err());
    Ok(())
}

/// Where the copy of this test that stands for Codex listens.
const SOCKET: &str = "TOGLE_TEST_GENI_SOCKET";
/// The data of the copy that asks it.
const DATA: &str = "TOGLE_TEST_GENI_DATA";

/// CHT-01. The chosen profile answers through its own program while no key for
/// live meetings is there, and nobody else answers for it.
#[test]
fn a_profile_answers_without_a_key_for_meetings() -> Result<()> {
    if let Some(socket) = std::env::var_os(SOCKET) {
        return stand_for_codex(std::path::Path::new(&socket));
    }
    if let Some(root) = std::env::var_os(DATA) {
        return ask_the_profile(std::path::Path::new(&root));
    }
    let root = tempfile::tempdir()?;
    let status = again()?
        .env(DATA, root.path())
        .env("TOGLE_NATIVE_DEV_DATA", root.path())
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_CODEX", std::env::current_exe()?)
        .status()?;
    ensure!(
        status.success() && root.path().join("answered").is_file(),
        "The profile did not answer"
    );
    Ok(())
}

/// This test in a process of its own.
fn again() -> Result<std::process::Command> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.args([
        "--exact",
        "codex::geni::tests::a_profile_answers_without_a_key_for_meetings",
        "--nocapture",
    ]);
    Ok(command)
}

fn stand_for_codex(socket: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(socket.parent().unwrap())?;
    let listener = UnixListener::bind(socket)?;
    let (stream, _) = listener.accept()?;
    let mut wire = tungstenite::accept(stream).map_err(|_| anyhow::anyhow!("No handshake"))?;
    welcome(&mut wire);
    let start = read(&mut wire);
    ensure!(start["method"] == "thread/start" && start["params"]["sandbox"] == "read-only");
    write(&mut wire, json!({"id":3,"result":isolated()}))?;
    let turn = read(&mut wire);
    let asked = turn["params"]["input"][0]["text"].as_str().unwrap();
    let asked: Value = serde_json::from_str(asked)?;
    ensure!(asked == json!([{"user":true,"text":"What needs my attention?"}]));
    write(&mut wire, json!({"id":4,"result":{"turn":{"id":"turn"}}}))?;
    let answer = json!({"text":"Nothing waits for you.","screen":null}).to_string();
    write(
        &mut wire,
        json!({"method":"item/completed","params":{
            "threadId":"fixture","turnId":"turn","item":{"type":"agentMessage","text":answer}
        }}),
    )?;
    write(
        &mut wire,
        json!({"method":"turn/completed","params":{
            "threadId":"fixture","turn":{"id":"turn","status":"completed"}
        }}),
    )?;
    // The host ends the program of a profile.
    std::thread::sleep(Duration::from_secs(60));
    Ok(())
}

fn ask_the_profile(root: &std::path::Path) -> Result<()> {
    use crate::geni::{ChatOptions, Geni};
    use togle_session::{
        Reply,
        geni_connections::{Command, Source},
    };
    ensure!(crate::codex::dev_home()? == root);
    let work = crate::local::save(Provider::Codex, None, "Work")?;
    let home = crate::local::account(Provider::Codex, &work.id)?.home;
    let socket = super::super::ControlSocket::temporary()?;
    let mut program = again()?;
    program.env(SOCKET, &socket.path);
    let server = Server::spawn(&mut program, socket)?;
    let mut profiles = Profiles::default();
    let server = Arc::new(Mutex::new(server));
    profiles.servers.insert(home.clone(), server);

    let mut geni = Geni::new(root.to_owned());
    let ask = |geni: &mut Geni, profiles: &mut Profiles| {
        let question = GeniChatMessage {
            user: true,
            text: "What needs my attention?".into(),
        };
        let options = ChatOptions::new(None, None);
        geni.ask(1, options, vec![question], AskMode::Desktop, None, profiles)
    };
    // Nobody chose who answers, so nobody does.
    assert!(ask(&mut geni, &mut profiles).is_err());
    geni.use_profile(work.id.clone())?;
    let ticket = ask(&mut geni, &mut profiles)?;
    let limit = Instant::now() + Duration::from_secs(20);
    let answer = loop {
        match geni.answer(1, ticket)? {
            Reply::GeniPending if Instant::now() < limit => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Reply::GeniAnswer(answer) => break answer,
            reply => bail!("Expected an answer, got {reply:?}"),
        }
    };
    assert_eq!(answer.text, "Nothing waits for you.");
    // The settings name the profile, and there is no key beside it.
    let mine = std::slice::from_ref(&work);
    let view = geni.connections(Command::List, false, mine, &mut profiles)?;
    let source = Source::Profile(work.id.clone());
    assert_eq!(view.default_row().map(|row| &row.source), Some(&source));
    assert_eq!(view.rows.len(), 1, "{:?}", view.rows);
    // A profile that is gone gets no question, and no other one answers.
    profiles.close_server(&home);
    std::fs::remove_dir_all(&home)?;
    assert!(ask(&mut geni, &mut profiles).is_err());
    std::fs::write(root.join("answered"), b"")?;
    Ok(())
}
