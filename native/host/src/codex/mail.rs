//! A private server is shared by one native Codex TUI and Togle.
//! No default socket, account-wide daemon, terminal input or thread search.
use super::{AccountBinding, ControlSocket, Server, UnixStream, connect, write};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};
use togle_session::SecretText;
use tungstenite::{Message, WebSocket};

type Wire = WebSocket<UnixStream>;

pub(crate) struct Pickup {
    server: Arc<Mutex<Server>>,
    account: AccountBinding,
    home: PathBuf,
    thread: Option<String>,
    started: u64,
    folder: PathBuf,
    probe: Option<Receiver<Result<Ready>>>,
    retry: Instant,
}

pub(crate) struct Ready {
    wire: Wire,
    thread: String,
    at: Instant,
}

impl Drop for Pickup {
    fn drop(&mut self) {
        // An in-flight probe also holds the server. It must not keep the
        // conversation locked after its owning terminal has stopped.
        self.server.lock().unwrap().stop();
    }
}

fn call(wire: &mut Wire, id: u64, method: &str, params: Value) -> Result<Value> {
    write(wire, json!({"id":id,"method":method,"params":params}))?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        match wire.read() {
            Ok(Message::Text(text)) => {
                let packet: Value = serde_json::from_str(&text)?;
                if packet["id"] == id && packet["method"].is_null() {
                    return packet
                        .get("result")
                        .cloned()
                        .context("Codex refused the request");
                }
                ensure!(
                    packet["id"].is_null() && (id < 3 || packet["method"] != "account/updated"),
                    "Codex changed"
                );
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => (),
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            _ => bail!("Codex disconnected"),
        }
    }
    bail!("Codex did not answer")
}

fn path(value: &Value) -> Result<PathBuf> {
    Ok(Path::new(value.as_str().context("Missing Codex identity")?).canonicalize()?)
}

fn open(server: &Mutex<Server>, home: &Path) -> Result<(Wire, AccountBinding)> {
    let socket = server.lock().unwrap().socket.path.clone();
    let mut wire = connect(&socket, server)?;
    let result = call(
        &mut wire,
        1,
        "initialize",
        json!({
            "clientInfo":{"name":"togle_mail","version":env!("CARGO_PKG_VERSION")},
            "capabilities":{"experimentalApi":true}
        }),
    )?;
    ensure!(
        result["userAgent"]
            .as_str()
            .is_some_and(|agent| agent.starts_with("togle_mail/0.180.0 "))
            && path(&result["codexHome"])? == home,
        "Unverified Codex build or profile"
    );
    write(&mut wire, json!({"method":"initialized"}))?;
    let identity = call(&mut wire, 2, "account/read", json!({"refreshToken":false}))?;
    let account = AccountBinding::read(&identity)?.context("Sign in before automatic pickup")?;
    ensure!(
        account.can_resume() || account.kind == "external",
        "Unsupported account"
    );
    Ok((wire, account))
}

fn only_thread(loaded: &Value, bound: Option<&str>) -> Result<String> {
    let [id] = loaded["data"]
        .as_array()
        .context("Missing active thread")?
        .as_slice()
    else {
        bail!("Expected one active thread");
    };
    let id = id.as_str().context("Missing thread ID")?;
    ensure!(
        super::valid_thread_id(id)
            && loaded["nextCursor"].is_null()
            && bound.is_none_or(|known| known == id),
        "The active thread changed"
    );
    Ok(id.to_owned())
}

// Before Codex saves its first turn there is no rollout to open. Only the
// single new root from this private launch is eligible. No profile search.
fn fresh_root(row: &Value, id: &str, started: u64) -> bool {
    row["id"] == id
        && row["source"] == "vscode"
        && row["originator"] == "togle_mail"
        && row["cliVersion"] == "0.180.0"
        && row["sessionId"] == id
        && row["forkedFromId"].is_null()
        && row["attachedToThreadId"].is_null()
        && row["parentThreadId"].is_null()
        && row["createdAt"].as_u64().is_some_and(|at| at >= started)
        && (row["threadSource"].is_null() || row["threadSource"] == "user")
}

impl Pickup {
    pub(crate) fn launch(
        program: &Path,
        home: &Path,
        folder: &Path,
        saved: Option<(&str, &Path)>,
        options: &[String],
        key: &SecretText,
    ) -> Result<Self> {
        let original_home = home;
        let home = home.canonicalize()?;
        let folder = folder.canonicalize()?;
        if let Some((thread, rollout)) = saved {
            ensure!(
                rollout.canonicalize()?.starts_with(&home) && super::valid_thread_id(thread),
                "Unexpected Codex conversation"
            );
        }
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let socket = ControlSocket::temporary()?;
        let mut command = Command::new(program);
        command
            .current_dir(&folder)
            .args(["app-server", "--listen"])
            .arg(&socket.address)
            .args(options)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for name in crate::local::ambient_credentials() {
            command.env_remove(name);
        }
        command
            .env_remove(crate::cli::tools::COPY)
            .env("CODEX_HOME", original_home)
            .env(crate::cli::tools::KEY, &key.0);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let server = Arc::new(Mutex::new(Server::spawn(&mut command, socket)?));
        let (_, account) = open(&server, &home)?;
        Ok(Self {
            server,
            account,
            home,
            thread: saved.map(|(id, _)| id.to_owned()),
            started,
            folder,
            probe: None,
            retry: Instant::now(),
        })
    }
    pub(crate) fn verify_profile(&self, profile: &crate::local::Account) -> Result<()> {
        self.account.verify_profile(profile)
    }
    pub(crate) fn address(&self) -> String {
        self.server.lock().unwrap().socket.address.clone()
    }
    pub(crate) fn pid(&self) -> Option<u32> {
        let mut server = self.server.lock().unwrap();
        server
            .child
            .try_wait()
            .ok()?
            .is_none()
            .then(|| server.child.id())
    }
    // Probe off the host lock. A result is usable only briefly and the
    // caller rechecks the queue and the actual terminal before committing.
    pub(crate) fn poll(
        &mut self,
        verify: impl FnOnce() -> Result<Option<(String, PathBuf)>> + Send + 'static,
    ) -> Option<Ready> {
        if let Some(rx) = &self.probe {
            let answer = rx.try_recv();
            if matches!(answer, Err(TryRecvError::Empty)) {
                return None;
            }
            self.probe = None;
            self.retry = Instant::now() + Duration::from_secs(4);
            let ready = answer.ok()?.ok()?;
            if ready.at.elapsed() >= Duration::from_secs(2) {
                return None;
            }
            // Pin the TUI's first thread before delivery, even before a rollout exists.
            self.thread.get_or_insert_with(|| ready.thread.clone());
            return Some(ready);
        }
        if Instant::now() < self.retry {
            return None;
        }
        let server = self.server.clone();
        let (home, account, bound, folder, started) = (
            self.home.clone(),
            self.account.clone(),
            self.thread.clone(),
            self.folder.clone(),
            self.started,
        );
        let (tx, rx) = sync_channel(1);
        thread::Builder::new()
            .name("togle-mail-probe".into())
            .spawn(move || {
                let probe = || -> Result<Ready> {
                    let saved = verify()?;
                    let (mut wire, identity) = open(&server, &home)?;
                    ensure!(identity == account, "Codex sign-in changed");
                    let loaded = call(&mut wire, 3, "thread/loaded/list", json!({"limit":2}))?;
                    let thread = only_thread(&loaded, bound.as_deref())?;
                    let read = call(
                        &mut wire,
                        4,
                        "thread/read",
                        json!({"threadId":thread,"includeTurns":false}),
                    )?;
                    let row = &read["thread"];
                    ensure!(
                        row["id"] == thread
                            && row["status"]["type"] == "idle"
                            && path(&row["cwd"])? == folder,
                        "The original thread is not idle"
                    );
                    if let Some((id, rollout)) = saved {
                        let rollout = rollout.canonicalize()?;
                        ensure!(
                            id == thread
                                && rollout.starts_with(&home)
                                && path(&row["path"])? == rollout,
                            "Conversation changed"
                        );
                    } else {
                        ensure!(
                            fresh_root(row, &thread, started),
                            "Not the newly started CLI"
                        );
                    }
                    wire.get_ref()
                        .set_write_timeout(Some(Duration::from_millis(75)))?;
                    Ok(Ready {
                        wire,
                        thread,
                        at: Instant::now(),
                    })
                };
                let _ = tx.send(probe());
            })
            .ok()?;
        self.probe = Some(rx);
        None
    }
}

impl Ready {
    /// The durable attempt has already been recorded. Loss of this result
    /// is ambiguous. Never retry it, even if this write returns an error.
    pub(crate) fn signal(mut self, attempted: &mut bool) -> Result<()> {
        ensure!(self.at.elapsed() < Duration::from_secs(2), "Probe expired");
        *attempted = true;
        write(
            &mut self.wire,
            json!({"id":5,"method":"turn/start","params":{
                "threadId":self.thread,"input":[],
                "toolOutput":{"name":"togle_mail","kind":"toolResult","retain":false,
                    "output":"Agent mail is waiting. Call Togle check_messages once. Confirm new assignments, then complete_task with results. For a team goal check goal_status and finish_goal with one summary. Never repeat earlier work."}
            }}),
        )?;
        // Keep the requesting connection open until Codex accepts the turn.
        let _ = thread::Builder::new()
            .name("togle-mail-result".into())
            .spawn(move || {
                let until = Instant::now() + Duration::from_secs(4);
                while Instant::now() < until {
                    match self.wire.read() {
                        Ok(Message::Text(text))
                            if serde_json::from_str::<Value>(&text).is_ok_and(|v| v["id"] == 5) =>
                        {
                            break;
                        }
                        Err(tungstenite::Error::Io(e))
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => break,
                        _ => (),
                    }
                }
            });
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn only_one_new_root_and_never_a_different_conversation() {
    let id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
    let other = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae299";
    let one = json!({"data":[id]});
    assert_eq!(only_thread(&one, None).unwrap(), id);
    assert_eq!(only_thread(&one, Some(id)).unwrap(), id);
    assert!(only_thread(&one, Some(other)).is_err());
    for list in [
        json!({"data":[]}),
        json!({"data":[id,other]}),
        json!({"data":[id],"nextCursor":"more"}),
    ] {
        assert!(only_thread(&list, None).is_err());
    }
    let row = json!({
        "id":id,"sessionId":id,"originator":"togle_mail","source":"vscode",
        "cliVersion":"0.180.0","createdAt":100
    });
    assert!(fresh_root(&row, id, 100));
    assert!(!fresh_root(&row, id, 101));
    for key in [
        "id",
        "sessionId",
        "originator",
        "source",
        "cliVersion",
        "forkedFromId",
        "parentThreadId",
        "attachedToThreadId",
        "threadSource",
    ] {
        let mut changed = row.clone();
        changed[key] = other.into();
        assert!(!fresh_root(&changed, id, 100), "{key}");
    }
}

#[cfg(test)]
#[test]
#[ignore = "run only via tests/codex-pickup.py in a disposable offline profile"]
fn offline_codex_pickup() -> Result<()> {
    let root = PathBuf::from(std::env::var("TOGLE_PICKUP_FIXTURE")?);
    let home = root.join("account");
    let folder = root.join("work");
    ensure!(std::env::var_os("CODEX_HOME").as_deref() == Some(home.as_os_str()));
    ensure!(std::fs::read_to_string(home.join("config.toml"))?.contains("http://127.0.0.1:"));
    let thread = std::env::var("TOGLE_TEST_THREAD")?;
    let rollout = PathBuf::from(std::env::var("TOGLE_TEST_ROLLOUT")?);
    let fresh = std::env::var_os("TOGLE_TEST_FRESH").is_some();
    let mut owner = Pickup::launch(
        Path::new(&std::env::var("TOGLE_TEST_CODEX")?),
        &home,
        &folder,
        (!fresh).then_some((thread.as_str(), rollout.as_path())),
        &[],
        &SecretText("fixture".into()),
    )?;
    let (mut ui, _) = open(&owner.server, &owner.home)?;
    let expected = if fresh {
        let started = call(&mut ui, 10, "thread/start", json!({"cwd":folder}))?;
        let id = started["thread"]["id"]
            .as_str()
            .context("No new TUI thread")?;
        assert_ne!(id, thread);
        id.to_owned()
    } else {
        let resumed = call(&mut ui, 10, "thread/resume", json!({"threadId":thread}))?;
        assert_eq!(resumed["thread"]["id"], thread);
        thread.clone()
    };
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        ensure!(Instant::now() < until, "No verified idle thread");
        let saved = (!fresh).then(|| (thread.clone(), rollout.clone()));
        if let Some(ready) = owner.poll(move || Ok(saved)) {
            assert_eq!(ready.thread, expected);
            let mut attempted = false;
            ready.signal(&mut attempted)?;
            assert!(attempted);
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    loop {
        ensure!(Instant::now() < until, "No automatic pickup");
        match ui.read() {
            Ok(Message::Text(text)) => {
                let packet: Value = serde_json::from_str(&text)?;
                if packet["method"] == "turn/completed" {
                    assert_eq!(packet["params"]["turn"]["status"], "completed");
                    break;
                }
            }
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(e.into()),
            _ => (),
        }
    }
    assert_eq!(
        std::fs::read_to_string(folder.join("collect.log"))?,
        if fresh { "check\ncheck\n" } else { "check\n" }
    );
    // A pending probe must not delay a direct Continue by retaining the writer.
    let probe = owner.server.clone();
    drop(owner);
    assert!(probe.lock().unwrap().child.try_wait()?.is_some());
    Ok(())
}
