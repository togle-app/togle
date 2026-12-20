mod conversation;
#[cfg(feature = "reach-setup")]
pub(crate) mod device_login;
#[cfg(feature = "geni-api")]
mod geni;
mod images;
mod saved;

use crate::local;
use anyhow::{Context, Result, anyhow, bail, ensure};
use conversation::Conversation;
#[cfg(feature = "reach-setup")]
pub(crate) use conversation::RemoteYolo;
use saved::Checkpoint;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use togle_session::{Chat, Draft, Provider, Session};
use tungstenite::{Error as WireError, Message, WebSocket};

#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use uds_windows::UnixStream;

const INIT: u64 = 1;
const START: u64 = 2;
const ACCOUNT: u64 = 3;
const LIMITS: i64 = -1;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AccountBinding {
    kind: String,
    user: Option<String>,
    workspace: Option<String>,
}

impl AccountBinding {
    fn can_resume(&self) -> bool {
        self.kind == "chatgpt"
            && self.user.as_ref().is_some_and(|value| !value.is_empty())
            && self
                .workspace
                .as_ref()
                .is_some_and(|value| !value.is_empty())
    }

    fn read(account: &Value) -> Result<Option<Self>> {
        let requires = account["requiresOpenaiAuth"]
            .as_bool()
            .context("Could not read the selected Codex account")?;
        if requires && account["account"].is_null() {
            return Ok(None);
        }
        Ok(Some(Self {
            kind: account["account"]["type"]
                .as_str()
                .unwrap_or("external")
                .to_owned(),
            user: account["userId"].as_str().map(str::to_owned),
            workspace: account["workspaceRouting"]["chatgptAccountId"]
                .as_str()
                .map(str::to_owned),
        }))
    }

    fn verify_profile(&self, profile_home: &Path) -> Result<()> {
        let path = profile_home.join("togle-account.json");
        let verify_existing = |file| {
            let expected: Self = serde_json::from_reader(file)
                .context("Could not verify the account saved for this profile")?;
            ensure!(
                self == &expected,
                "The Codex account changed. Sign in to the original account or add a new profile."
            );
            Ok(())
        };
        match std::fs::File::open(&path) {
            Ok(file) => return verify_existing(file),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        if !self.can_resume() {
            return Ok(());
        }
        // Only provider-published identifiers are stored. They stay local to the profile.
        let temp = tempfile::NamedTempFile::new_in(profile_home)?;
        serde_json::to_writer(temp.as_file(), self)?;
        temp.as_file().sync_all()?;
        match temp.persist_noclobber(&path) {
            Ok(_) => Ok(()),
            Err(error) if error.error.kind() == ErrorKind::AlreadyExists => {
                verify_existing(std::fs::File::open(&path)?)
            }
            Err(error) => Err(error.into()),
        }
    }
}

struct Server(Child);

impl Server {
    fn stop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Default)]
pub struct Profiles {
    servers: BTreeMap<PathBuf, Arc<Mutex<Server>>>,
}

pub struct Codex {
    pub session: Session,
    pub program: PathBuf,
    pub home: PathBuf,
    state: Arc<Mutex<Conversation>>,
    outgoing: mpsc::SyncSender<Value>,
    _server: Arc<Mutex<Server>>,
}

impl Profiles {
    pub fn stop_all(&mut self) {
        for server in std::mem::take(&mut self.servers).into_values() {
            server.lock().unwrap().stop();
        }
    }

    pub fn start(
        &mut self,
        id: u64,
        program: PathBuf,
        profile: String,
        folder: PathBuf,
        display_name: Option<String>,
    ) -> Result<Codex> {
        let session = Session {
            id,
            pid: 0,
            folder,
            parent: None,
            ended: false,
            codex_profile: Some(profile),
            label: display_name.map(|name| format!("Codex · {name}")),
            sign_in: false,
            waiting: 0,
            working: false,
            background_job: None,
            can_resume: false,
            acp: false,
            imported: None,
        };
        self.open(Checkpoint::new(session, program), None)
    }

    pub fn resume(&mut self, id: u64) -> Result<Codex> {
        let record = Checkpoint::read(id)?;
        ensure!(
            record.resume_available(),
            "Resume requires the original verified Codex account"
        );
        let resume = record.thread.clone().zip(record.account.clone());
        self.open(record, resume)
    }

    fn open(
        &mut self,
        mut record: Checkpoint,
        resume: Option<(String, AccountBinding)>,
    ) -> Result<Codex> {
        let program = record.program.clone();
        let folder = record.session.folder.clone();
        let profile = record
            .session
            .codex_profile
            .as_deref()
            .context("Missing Codex profile")?;
        ensure!(
            program.is_absolute() && program.is_file(),
            "Choose an absolute Codex executable"
        );
        ensure!(
            folder.is_absolute() && folder.is_dir(),
            "Choose an existing absolute folder"
        );
        let home = profile_home(profile)?;
        let (socket, server) = self.server(&program, &home)?;
        let pid = server.lock().unwrap().0.id();
        record.session.pid = pid;
        let session = record.session.clone();
        let state = Arc::new(Mutex::new(Conversation::from_checkpoint(record)));
        let (outgoing, messages) = mpsc::sync_channel::<Value>(32);
        let worker_state = Arc::clone(&state);
        let worker_server = Arc::clone(&server);
        let worker_folder = folder.clone();
        let worker_home = home.clone();
        thread::spawn(move || {
            let result = connect(&socket, &worker_server).and_then(|wire| {
                run(
                    wire,
                    &messages,
                    &worker_state,
                    &worker_folder,
                    &worker_home,
                    resume.as_ref(),
                )
            });
            if let Err(error) = result {
                worker_state.lock().unwrap().disconnect(error.to_string());
            }
        });

        Ok(Codex {
            session,
            program,
            home,
            state,
            outgoing,
            _server: server,
        })
    }

    fn server(&mut self, program: &Path, home: &Path) -> Result<(PathBuf, Arc<Mutex<Server>>)> {
        let (socket, listen) = control_socket(home)?;
        std::fs::create_dir_all(home)?;
        let server = match self.servers.get(home) {
            Some(server) if server.lock().unwrap().0.try_wait()?.is_none() => Arc::clone(server),
            _ => {
                let mut command = Command::new(program);
                command
                    .args(["app-server", "--listen"])
                    .arg(listen)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                for name in local::ambient_credentials() {
                    command.env_remove(name);
                }
                command.env("CODEX_HOME", home);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
                }
                let server = Arc::new(Mutex::new(Server(
                    command.spawn().context("Start Codex app-server")?,
                )));
                self.servers.insert(home.to_path_buf(), Arc::clone(&server));
                server
            }
        };
        Ok((socket, server))
    }

    pub fn close_server(&mut self, home: &Path) {
        if let Some(server) = self.servers.remove(home) {
            server.lock().unwrap().stop();
        }
    }
}

pub fn control_socket(home: &Path) -> Result<(PathBuf, String)> {
    let socket = home.join("app-server-control/app-server-control.sock");
    #[cfg(windows)]
    if socket.as_os_str().as_encoded_bytes().len() >= 108 {
        // Codex creates the private control directory when it binds this socket.
        let socket = home.join(".t/s");
        ensure!(
            socket.as_os_str().as_encoded_bytes().len() < 108,
            "The Codex socket path is too long. Use a shorter Native Dev data path."
        );
        let path = socket
            .to_str()
            .context("Choose a Unicode path for Native Dev data")?;
        let address = format!("unix://{path}");
        return Ok((socket, address));
    }
    Ok((socket, "unix://".into()))
}

pub fn saved_sessions() -> Result<(u64, Vec<Session>)> {
    saved::sessions()
}

pub fn saved_chat(id: u64) -> Result<Chat> {
    let checkpoint = Checkpoint::read(id)?;
    let mut conversation = Conversation::from_checkpoint(checkpoint);
    conversation.disconnect(
        "This conversation is saved. Continue with the original verified account.".into(),
    );
    Ok(conversation.snapshot())
}

pub fn dev_home() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("TOGLE_NATIVE_DEV_DATA") {
        let path = PathBuf::from(path);
        ensure!(
            path.is_absolute(),
            "TOGLE_NATIVE_DEV_DATA needs an absolute path"
        );
        return Ok(path);
    }
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(unix)]
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")));
    Ok(base
        .context("Could not locate the Native Dev data directory")?
        .join("togle-native-dev"))
}

pub fn profile_home(profile: &str) -> Result<PathBuf> {
    local::home(Provider::Codex, profile)
}

impl Codex {
    pub fn chat(&self) -> Chat {
        self.state.lock().unwrap().snapshot()
    }

    pub fn earlier(&self, before: &str) -> Result<togle_session::ChatPage> {
        self.state.lock().unwrap().earlier(before)
    }

    pub fn busy(&self) -> bool {
        self.state.lock().unwrap().busy()
    }

    pub fn can_begin_sign_in(&self) -> bool {
        self.state.lock().unwrap().can_begin_sign_in()
    }

    pub fn live_status(&self) -> (bool, u16, bool) {
        self.state.lock().unwrap().live_status()
    }

    pub fn attention(&self) -> Vec<(u64, bool)> {
        self.state.lock().unwrap().attention()
    }

    pub fn job_progress(&self) -> (bool, Option<togle_session::JobState>) {
        self.state.lock().unwrap().job_progress()
    }

    pub fn can_resume(&self) -> bool {
        self.state.lock().unwrap().can_resume()
    }

    pub fn update_session_label(&mut self) -> Result<()> {
        self.state.lock().unwrap().update_session(&self.session)
    }

    pub fn final_text(&self) -> Option<String> {
        self.state.lock().unwrap().final_text()
    }

    pub fn automatic_ready(&self, at: i64) -> bool {
        self.state.lock().unwrap().automatic_ready(at)
    }

    pub fn thread(&self) -> Result<String> {
        self.state.lock().unwrap().thread().map(str::to_owned)
    }

    pub fn set_draft(&self, text: String, version: u64) -> Result<Draft> {
        self.state.lock().unwrap().set_draft(text, version)
    }

    pub fn send(&self, text: &str, draft_version: Option<u64>) -> Result<()> {
        self.state.lock().unwrap().send(text, draft_version)
    }

    pub fn add_image(&self, source: &Path, version: u64) -> Result<Draft> {
        self.state.lock().unwrap().add_image(source, version)
    }

    pub fn remove_image(&self, id: u64, version: u64) -> Result<Draft> {
        self.state.lock().unwrap().remove_image(id, version)
    }

    pub fn remove_queued(&self, message: u64) -> Result<()> {
        self.state.lock().unwrap().remove_queued(message)
    }

    pub fn answer(&self, request: u64, answers: Vec<(String, String)>) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        state.account_ready()?;
        self.queue(state.answer(request, answers)?)?;
        state.sent(request);
        Ok(())
    }

    pub fn decide(&self, request: u64, allow: bool) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        state.account_ready()?;
        self.queue(state.decision(request, allow)?)?;
        state.sent(request);
        Ok(())
    }

    pub fn set_yolo(&self, enabled: bool, version: u64) -> Result<()> {
        self.state.lock().unwrap().set_yolo(enabled, version)
    }

    #[cfg(feature = "reach-setup")]
    pub fn set_remote_yolo(
        &self,
        current: Option<&Arc<RemoteYolo>>,
        enabled: bool,
        version: u64,
    ) -> Result<Option<Arc<RemoteYolo>>> {
        self.state
            .lock()
            .unwrap()
            .set_remote_yolo(current, enabled, version)
    }

    #[cfg(feature = "reach-setup")]
    pub fn remote_yolo_status(
        &self,
        current: Option<&Arc<RemoteYolo>>,
    ) -> (togle_session::Yolo, bool) {
        self.state.lock().unwrap().remote_yolo_status(current)
    }

    pub fn interrupt(&self) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        self.queue(state.interrupt()?)?;
        state.interrupt_sent();
        Ok(())
    }

    fn queue(&self, message: Value) -> Result<()> {
        self.outgoing
            .try_send(message)
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => anyhow!("Codex request queue is full"),
                mpsc::TrySendError::Disconnected(_) => anyhow!("Codex disconnected"),
            })
    }
}

fn connect(path: &Path, server: &Mutex<Server>) -> Result<WebSocket<UnixStream>> {
    let limit = Instant::now() + Duration::from_secs(10);
    let stream = loop {
        if server.lock().unwrap().0.try_wait()?.is_some() {
            bail!("Codex app-server stopped before it accepted a connection");
        }
        match UnixStream::connect(path) {
            Ok(stream) => break stream,
            Err(_) if Instant::now() < limit => thread::sleep(Duration::from_millis(50)),
            Err(error) => return Err(error).context("Connect to the Native Dev Codex socket"),
        }
    };
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let (wire, _) =
        tungstenite::client("ws://localhost/", stream).map_err(|error| anyhow!("{error}"))?;
    wire.get_ref()
        .set_read_timeout(Some(Duration::from_millis(40)))?;
    Ok(wire)
}

fn run(
    mut wire: WebSocket<UnixStream>,
    outgoing: &mpsc::Receiver<Value>,
    state: &Mutex<Conversation>,
    folder: &Path,
    home: &Path,
    resume: Option<&(String, AccountBinding)>,
) -> Result<()> {
    write(
        &mut wire,
        json!({
            "id":INIT, "method":"initialize",
            "params":{
                "clientInfo":{"name":"togle_native_dev","title":"Togle Native Dev","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true}
            }
        }),
    )?;
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut bound_account = None;
    let mut checking_until = None;
    loop {
        if checking_until.is_none() {
            match outgoing.try_recv() {
                Ok(message) => write(&mut wire, message)?,
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        }
        let next = state.lock().unwrap().next_send();
        if let Some(message) = next {
            write(&mut wire, message)?;
        }
        state
            .lock()
            .unwrap()
            .dispatch_auto_approval(folder, |response| write(&mut wire, response))?;
        let packet = match wire.read() {
            Ok(Message::Text(data)) => serde_json::from_str::<Value>(&data)?,
            Ok(Message::Close(_)) => bail!("Codex closed the connection"),
            Ok(_) => continue,
            Err(WireError::Io(error))
                if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
            {
                ensure!(
                    state.lock().unwrap().is_ready() || Instant::now() < deadline,
                    "Codex did not finish startup"
                );
                ensure!(
                    checking_until.is_none_or(|limit| Instant::now() < limit),
                    "Could not verify the selected Codex account"
                );
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        // Server requests also carry an id. They never acknowledge a client request.
        if packet.get("method").is_none() {
            if packet["id"].as_i64() == Some(LIMITS) {
                if let Some(result) = packet.get("result") {
                    state.lock().unwrap().update_limits(result, true);
                }
                continue;
            }
            match packet["id"].as_u64() {
                Some(INIT) if packet.get("result").is_some() => {
                    write(&mut wire, json!({"method":"initialized"}))?;
                    write(
                        &mut wire,
                        json!({"id":ACCOUNT,"method":"account/read","params":{"refreshToken":false}}),
                    )?;
                    continue;
                }
                Some(INIT | START | ACCOUNT) if packet.get("error").is_some() => {
                    bail!("Codex refused to initialize this profile")
                }
                Some(START) => {
                    let id = packet["result"]["thread"]["id"]
                        .as_str()
                        .context("Missing Codex thread ID")?;
                    let mut state = state.lock().unwrap();
                    state.set_thread(id)?;
                    if resume.is_some() {
                        state.restore_history(&packet["result"]["thread"]["turns"]);
                    }
                    continue;
                }
                Some(ACCOUNT) => {
                    checking_until = None;
                    let account = AccountBinding::read(&packet["result"])?;
                    if let Some((_, expected)) = resume
                        && let Some(ref account) = account
                    {
                        ensure!(
                            account == expected,
                            "The original Codex account is required to resume this session"
                        );
                    }
                    let plan = packet["result"]["account"]["planType"].as_str();
                    let verified = account.as_ref().is_some_and(|binding| {
                        binding.kind == "chatgpt"
                            && binding.user.is_some()
                            && binding.workspace.is_some()
                            && matches!(
                                plan,
                                Some("plus" | "pro" | "prolite" | "promax" | "team" | "business")
                            )
                    });
                    if let Some(account) = &account {
                        account.verify_profile(home)?;
                    }
                    if bound_account.is_some() {
                        ensure!(
                            account == bound_account,
                            "The Codex account changed. Review the profile and start a new session."
                        );
                    } else if account.is_some() {
                        let read_limits = account
                            .as_ref()
                            .is_some_and(|account| account.kind == "chatgpt");
                        if let Some(ref account) = account {
                            state.lock().unwrap().bind_account(account.clone());
                        }
                        bound_account = account;
                        let start = if let Some((thread, _)) = resume {
                            json!({"id":START,"method":"thread/resume","params":{
                                "threadId":thread, "cwd":folder, "approvalPolicy":"on-request", "sandbox":"read-only"
                            }})
                        } else {
                            json!({"id":START,"method":"thread/start","params":{
                                "cwd":folder, "approvalPolicy":"on-request", "sandbox":"read-only"
                            }})
                        };
                        write(&mut wire, start)?;
                        if read_limits {
                            write(
                                &mut wire,
                                json!({"id":LIMITS,"method":"account/rateLimits/read"}),
                            )?;
                        }
                    } else {
                        state.lock().unwrap().set_sign_in_needed(true);
                    }
                    let mut state = state.lock().unwrap();
                    state.set_sign_in_needed(bound_account.is_none());
                    state.verified_subscription(verified);
                    state.check_account(false);
                    continue;
                }
                _ => {}
            }
        }
        if packet["method"] == "account/rateLimits/updated" && checking_until.is_none() {
            state
                .lock()
                .unwrap()
                .update_limits(&packet["params"], false);
            continue;
        }
        if packet["method"] == "account/updated" && checking_until.is_none() {
            state.lock().unwrap().check_account(true);
            checking_until = Some(Instant::now() + Duration::from_secs(10));
            write(
                &mut wire,
                json!({"id":ACCOUNT,"method":"account/read","params":{"refreshToken":false}}),
            )?;
            continue;
        }
        state.lock().unwrap().update(&packet);
    }
}

fn write(wire: &mut WebSocket<UnixStream>, message: Value) -> Result<()> {
    Ok(wire.send(Message::Text(serde_json::to_string(&message)?.into()))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_rejects_a_different_user_or_workspace() {
        let folder = tempfile::tempdir().unwrap();
        let read = |user, workspace| {
            AccountBinding::read(&json!({
                "requiresOpenaiAuth": true,
                "account": {"type": "chatgpt"},
                "userId": user,
                "workspaceRouting": {"chatgptAccountId": workspace}
            }))
            .unwrap()
            .unwrap()
        };
        read("first", "company")
            .verify_profile(folder.path())
            .unwrap();
        read("first", "company")
            .verify_profile(folder.path())
            .unwrap();
        assert!(
            read("first", "personal")
                .verify_profile(folder.path())
                .is_err()
        );
        assert!(
            read("second", "company")
                .verify_profile(folder.path())
                .is_err()
        );
    }
}
