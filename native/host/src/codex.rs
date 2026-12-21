mod conversation;
#[cfg(feature = "reach-setup")]
pub(crate) mod device_login;
#[cfg(feature = "geni-api")]
mod geni;
pub(crate) mod images;
pub(crate) mod legacy;
mod saved;
pub(crate) use saved::has_imported_checkpoint;

use crate::local;
use anyhow::{Context, Result, anyhow, bail, ensure};
use conversation::Conversation;
#[cfg(feature = "reach-setup")]
pub(crate) use conversation::RemoteYolo;
use legacy::LegacyResume;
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

fn valid_thread_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

pub(crate) fn profile_label(session: &Session, name: &str) -> String {
    if session.imported.is_some()
        && let Some((title, _)) = session
            .label
            .as_deref()
            .and_then(|label| label.rsplit_once(" · Codex · "))
    {
        return format!("{title} · Codex · {name}");
    }
    format!("Codex · {name}")
}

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

struct Server {
    child: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

struct Resume {
    thread: String,
    account: Option<AccountBinding>,
    rollout: Option<PathBuf>,
    legacy: Option<LegacyResume>,
}

impl Resume {
    fn check(&self, account: &AccountBinding) -> Result<()> {
        let matches = match &self.account {
            Some(original) => original == account,
            None => self
                .legacy
                .as_ref()
                .is_some_and(|legacy| legacy.matches_account(account)),
        };
        ensure!(
            matches,
            "The original Codex account and workspace are required to resume this session"
        );
        Ok(())
    }
}

impl Server {
    fn spawn(command: &mut Command) -> Result<Self> {
        let child = command.spawn().context("Start Codex app-server")?;
        #[cfg(windows)]
        let job = {
            use std::os::windows::io::AsRawHandle;

            // Windows closes the job if the host exits before Rust can stop the server.
            match crate::process::process_job(child.as_raw_handle()) {
                Ok(job) => Some(job),
                Err(error) => {
                    let mut child = child;
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error).context("Supervise Codex app-server");
                }
            }
        };
        Ok(Self {
            child,
            #[cfg(windows)]
            job,
        })
    }

    fn stop(&mut self) {
        #[cfg(windows)]
        drop(self.job.take());
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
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
        let thread = record.thread.clone().context("Missing Codex thread ID")?;
        let resume = Resume {
            rollout: record
                .legacy
                .as_ref()
                .map(|legacy| legacy.rollout(&dev_home()?, &record.session, &thread))
                .transpose()?,
            thread,
            account: record.account.clone(),
            legacy: record.legacy.clone(),
        };
        self.open(record, Some(resume))
    }

    fn open(&mut self, mut record: Checkpoint, resume: Option<Resume>) -> Result<Codex> {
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
        let pid = server.lock().unwrap().child.id();
        record.session.pid = pid;
        let session = record.session.clone();
        let mut conversation = Conversation::from_checkpoint(record);
        if session.imported.is_some() {
            conversation.use_archive(crate::acp::copied_messages(&dev_home()?, session.id)?);
        }
        let state = Arc::new(Mutex::new(conversation));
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
            Some(server) if server.lock().unwrap().child.try_wait()?.is_none() => {
                Arc::clone(server)
            }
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
                let server = Arc::new(Mutex::new(Server::spawn(&mut command)?));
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
    let imported = checkpoint.session.imported.is_some();
    let mut conversation = Conversation::from_checkpoint(checkpoint);
    if imported {
        conversation.use_archive(crate::acp::copied_messages(&dev_home()?, id)?);
    }
    conversation.disconnect(
        "This conversation is saved. Continue with the original verified account.".into(),
    );
    Ok(conversation.snapshot())
}

#[cfg(feature = "reach-setup")]
pub(crate) fn paired_conversation_material(id: u64, active: Option<&Codex>) -> Result<Vec<u8>> {
    let checkpoint = Checkpoint::read(id)?;
    let thread = checkpoint
        .thread
        .as_deref()
        .context("The Codex thread is unavailable")?;
    if let Some(active) = active {
        ensure!(
            active.thread()? == thread,
            "The active Codex thread changed"
        );
    }
    Ok(serde_json::to_vec(&(
        "codex",
        &checkpoint.session.codex_profile,
        &checkpoint.account,
        thread,
    ))?)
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

    #[cfg(feature = "reach-setup")]
    pub(crate) fn shared_picture_asset(&self, message: &str, image: u64) -> Option<PathBuf> {
        self.state
            .lock()
            .unwrap()
            .shared_picture_asset(message, image)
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

    #[cfg(feature = "reach-setup")]
    pub fn send_paired(&self, text: &str, reply: togle_session::PairedReply) -> Result<()> {
        self.state
            .lock()
            .unwrap()
            .send_from(text, None, Some(reply))
    }

    #[cfg(feature = "reach-setup")]
    pub(crate) fn send_paired_image(
        &self,
        text: &str,
        reply: togle_session::PairedReply,
        name: String,
        bytes: &[u8],
    ) -> Result<()> {
        self.state
            .lock()
            .unwrap()
            .send_paired_image(text, reply, name, bytes)
    }

    #[cfg(feature = "reach-setup")]
    pub(crate) fn accepts_paired_image(&self) -> bool {
        self.state.lock().unwrap().ready()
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
        if server.lock().unwrap().child.try_wait()?.is_some() {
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
    resume: Option<&Resume>,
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
    let mut installed_rollout = None;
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
                    ensure!(
                        resume.is_none_or(|expected| expected.thread == id),
                        "Codex returned a different conversation"
                    );
                    if let Some(expected) = &installed_rollout {
                        let actual = packet["result"]["thread"]["path"]
                            .as_str()
                            .and_then(|path| std::fs::canonicalize(path).ok());
                        ensure!(
                            actual.as_ref() == Some(expected),
                            "Codex opened a different rollout for this conversation"
                        );
                    }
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
                    if let Some(expected) = resume
                        && let Some(ref account) = account
                    {
                        expected.check(account)?;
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
                            if let Some(resume) = resume
                                && let Some(copied) = &resume.rollout
                            {
                                installed_rollout = Some(legacy::install_rollout(
                                    home,
                                    copied,
                                    &resume.thread,
                                    folder,
                                    resume.account.is_some(),
                                )?);
                            }
                            let mut state = state.lock().unwrap();
                            state.bind_account(
                                account.clone(),
                                resume.is_some_and(|resume| resume.legacy.is_some()),
                            )?;
                        }
                        bound_account = account;
                        let start = if let Some(resume) = resume {
                            json!({"id":START,"method":"thread/resume","params":{
                                "threadId":resume.thread, "cwd":folder,
                                "approvalPolicy":"on-request", "sandbox":"read-only"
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
    use tungstenite::protocol::Role;

    #[cfg(windows)]
    #[test]
    fn app_server_stops_after_a_forced_host_exit() -> Result<()> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::{
            Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
            System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        };

        let fixture = "TOGLE_TEST_CODEX_JOB_FIXTURE";
        let executable = std::env::current_exe()?;
        let mut child = Command::new(executable);
        child.args([
            "--exact",
            "codex::tests::app_server_stops_after_a_forced_host_exit",
        ]);
        if let Some(ready) = std::env::var_os(fixture) {
            if ready == "server" {
                // Bound the lifetime of the fixture if the host fails to contain it.
                thread::sleep(Duration::from_secs(20));
            } else {
                let server = Server::spawn(child.env(fixture, "server"))?;
                std::fs::write(ready, server.child.id().to_string())?;
                thread::sleep(Duration::from_secs(20));
            }
            return Ok(());
        }

        let directory = tempfile::tempdir()?;
        let ready = directory.path().join("server.pid");
        let mut host = child
            .env(fixture, &ready)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?;
        let observe = || -> Result<OwnedHandle> {
            let until = Instant::now() + Duration::from_secs(5);
            let pid = loop {
                if let Ok(value) = std::fs::read_to_string(&ready)
                    && let Ok(pid) = value.parse::<u32>()
                {
                    break pid;
                }
                ensure!(
                    Instant::now() < until,
                    "The fixture app-server did not start"
                );
                thread::sleep(Duration::from_millis(20));
            };
            let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
            ensure!(
                !handle.is_null(),
                "Could not observe the fixture app-server"
            );
            let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
            ensure!(
                unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } == WAIT_TIMEOUT,
                "The app-server exited before its host"
            );
            Ok(handle)
        };
        let server = observe();
        let stopped = host.kill();
        host.wait()?;
        stopped?;
        ensure!(
            unsafe { WaitForSingleObject(server?.as_raw_handle(), 5000) } == WAIT_OBJECT_0,
            "The app-server survived a forced host exit"
        );
        Ok(())
    }

    #[test]
    fn legacy_resume_waits_for_the_original_user_and_workspace() {
        let thread_id = "a6eb7b3d-445a-4e2b-9b3e-4a6b3816925f";
        for (user, workspace, tag, releases_resume) in [
            (
                "fixture-user",
                "fixture-workspace",
                "9284280ea0ccae98885dec3b5523def5",
                true,
            ),
            (
                "fixture-user",
                "fixture-workspace",
                "07e4c54a8bcb2f9d05bf90c2e71c56b5",
                true,
            ),
            (
                "fixture-user",
                "personal",
                "9284280ea0ccae98885dec3b5523def5",
                false,
            ),
            (
                "other-user",
                "fixture-workspace",
                "9284280ea0ccae98885dec3b5523def5",
                false,
            ),
            (
                "fixture-user",
                "fixture-workspace",
                "61f88192c4a1b5d1ed0980c15d51702e",
                false,
            ),
        ] {
            let home = tempfile::tempdir().unwrap();
            let filename = format!("rollout-2026-12-20T11-10-17-{thread_id}.jsonl");
            let rollout = home.path().join(&filename);
            std::fs::write(
                &rollout,
                format!(
                    "{}\n",
                    json!({
                        "type":"session_meta", "payload":{"id":thread_id,"cwd":home.path()}
                    })
                ),
            )
            .unwrap();
            let published = home.path().join("sessions/2026/12/20").join(&filename);
            let resume = Resume {
                thread: thread_id.into(),
                account: None,
                rollout: Some(rollout.clone()),
                legacy: Some(
                    serde_json::from_value(json!({"filename":filename, "tag":tag})).unwrap(),
                ),
            };
            let (client, server) = UnixStream::pair().unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            server
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let connection = WebSocket::from_raw_socket(client, Role::Client, None);
            let state = Mutex::new(Conversation::default());
            let (_tx, rx) = mpsc::sync_channel(1);
            thread::scope(|scope| {
                let expected = published.clone();
                let peer = scope.spawn(move || {
                    let mut server = WebSocket::from_raw_socket(server, Role::Server, None);
                    fn read(server: &mut WebSocket<UnixStream>) -> Value {
                        let message = server.read().unwrap().into_text().unwrap();
                        serde_json::from_str(&message).unwrap()
                    }
                    assert_eq!(read(&mut server)["method"], "initialize");
                    write(&mut server, json!({"id":INIT,"result":{}})).unwrap();
                    assert_eq!(read(&mut server)["method"], "initialized");
                    assert_eq!(read(&mut server)["method"], "account/read");
                    write(&mut server, json!({"id":ACCOUNT,"result":{
                        "account":{"type":"chatgpt","planType":"business"},
                        "requiresOpenaiAuth":true,"userId":user,"workspaceRouting":{"chatgptAccountId":workspace},
                    }})).unwrap();
                    if !releases_resume {
                        assert!(server.read().is_err(), "The wrong account received a resume request");
                        return;
                    }
                    let request = read(&mut server);
                    assert_eq!(request["method"], "thread/resume");
                    assert!(request["params"].get("path").is_none());
                    assert!(expected.is_file());
                    assert_eq!(request["params"]["threadId"], thread_id);
                    assert_eq!(request["params"]["sandbox"], "read-only");
                    assert_eq!(read(&mut server)["method"], "account/rateLimits/read");
                    write(&mut server, json!({"id":START,"result":{"thread":{
                        "id":thread_id,"path":expected,"turns":[{"items":[{"id":"earlier-answer","type":"agentMessage","text":"Original reply"}]}],
                    }}})).unwrap();
                    server.close(None).unwrap();
                });
                let result = run(
                    connection,
                    &rx,
                    &state,
                    home.path(),
                    home.path(),
                    Some(&resume),
                );
                peer.join().unwrap();
                let chat = state.lock().unwrap().snapshot();
                if releases_resume {
                    assert!(chat.ready);
                    assert_eq!(chat.messages[0].text, "Original reply");
                } else {
                    assert!(
                        result
                            .unwrap_err()
                            .to_string()
                            .contains("original Codex account")
                    );
                    assert!(!chat.ready);
                    assert!(!published.exists());
                }
            });
        }
    }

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
