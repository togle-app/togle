mod control_socket;
mod conversation;
#[cfg(feature = "geni-api")]
pub(crate) mod mail;
use control_socket::ControlSocket;
#[cfg(feature = "reach-setup")]
pub(crate) mod device_login;
#[cfg(feature = "geni-api")]
pub(crate) mod geni;
#[cfg(feature = "geni-api")]
pub(crate) use geni::{
    GeniProfile,
    allowance::{Allowance, Reading as AllowanceRead, allowance_key},
};
pub(crate) mod images;
pub(crate) mod legacy;
mod saved;
pub(crate) mod terminal;
pub(crate) use saved::{DeliveredImages, has_imported_checkpoint};

use crate::local;
use anyhow::{Context, Result, anyhow, bail, ensure};
use saved::Checkpoint;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use togle_session::{Chat, Provider, Session};
use tungstenite::{Message, WebSocket};

#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use uds_windows::UnixStream;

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

    /// An account made in Togle stays with the sign-in it started with. The
    /// person's own account follows whatever they sign in to.
    fn verify_profile(&self, account: &local::Account) -> Result<()> {
        if account.found() {
            return Ok(());
        }
        let profile_home = &account.home;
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
    socket: ControlSocket,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}

impl Server {
    fn spawn(command: &mut Command, socket: ControlSocket) -> Result<Self> {
        let child = command.spawn().context("Start Codex app-server")?;
        #[cfg(windows)]
        let job = {
            use std::os::windows::io::AsRawHandle;

            // Windows closes the job if the host exits before Rust can stop the server.
            match crate::process::process_job(child.as_raw_handle(), Some(Provider::Codex)) {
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
            socket,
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

impl Profiles {
    pub fn stop_all(&mut self) {
        for server in std::mem::take(&mut self.servers).into_values() {
            server.lock().unwrap().stop();
        }
    }

    fn server(
        &mut self,
        program: &Path,
        account: &local::Account,
    ) -> Result<(PathBuf, Arc<Mutex<Server>>)> {
        self.server_at(program, account, ControlSocket::for_home)
    }

    fn server_at(
        &mut self,
        program: &Path,
        account: &local::Account,
        create: fn(&Path) -> Result<ControlSocket>,
    ) -> Result<(PathBuf, Arc<Mutex<Server>>)> {
        account.prepare()?;
        let home = account.home.as_path();
        let server = match self.servers.get(home) {
            Some(server) if server.lock().unwrap().child.try_wait()?.is_none() => {
                Arc::clone(server)
            }
            _ => {
                // The usual address in the person's own folder belongs to
                // the Codex that they run themselves.
                let socket = if account.found() {
                    ControlSocket::temporary()?
                } else {
                    create(home)?
                };
                let mut command = Command::new(program);
                command
                    .args(["app-server", "--listen"])
                    .arg(&socket.address)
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
                let server = Arc::new(Mutex::new(Server::spawn(&mut command, socket)?));
                self.servers.insert(home.to_path_buf(), Arc::clone(&server));
                server
            }
        };
        let socket = server.lock().unwrap().socket.path.clone();
        Ok((socket, server))
    }

    pub fn close_server(&mut self, home: &Path) {
        if let Some(server) = self.servers.remove(home) {
            server.lock().unwrap().stop();
        }
    }
}

#[cfg(feature = "reach-setup")]
pub(crate) use saved::last_change;

type Saved = (Session, Option<crate::cli::found::Thread>);

pub(crate) use saved::older as older_sessions;

pub(crate) fn saved_sessions(damage: &mut crate::damaged::Damage) -> Result<(u64, Vec<Saved>)> {
    saved::sessions(damage)
}

pub fn saved_chat(id: u64) -> Result<Chat> {
    let checkpoint = Checkpoint::read(id)?;
    let messages = if checkpoint.session.imported.is_some() {
        crate::cli::copied_messages(&dev_home()?, id)?
    } else {
        Vec::new()
    };
    Ok(conversation::snapshot(checkpoint, messages))
}

#[cfg(feature = "reach-setup")]
pub(crate) fn paired_conversation_material(id: u64) -> Result<Vec<u8>> {
    let checkpoint = Checkpoint::read(id)?;
    let thread = checkpoint
        .thread
        .as_deref()
        .context("The Codex thread is unavailable")?;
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

fn write(wire: &mut WebSocket<UnixStream>, message: Value) -> Result<()> {
    Ok(wire.send(Message::Text(serde_json::to_string(&message)?.into()))?)
}

#[cfg(test)]
mod tests {
    use super::*;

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
                let server = Server::spawn(
                    child.env(fixture, "server"),
                    ControlSocket::for_home(Path::new("fixture"))?,
                )?;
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
    fn profile_rejects_a_different_user_or_workspace() {
        let folder = tempfile::tempdir().unwrap();
        let mut account = local::Account::own(Provider::Codex, folder.path());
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
        read("first", "company").verify_profile(&account).unwrap();
        read("first", "company").verify_profile(&account).unwrap();
        assert!(read("first", "personal").verify_profile(&account).is_err());
        assert!(read("second", "company").verify_profile(&account).is_err());
        // The person can sign in to another account in their own folder.
        account.notes = folder.path().join("notes");
        read("second", "company").verify_profile(&account).unwrap();
    }
}
