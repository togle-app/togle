//! Local, optional Togle Studio control for meeting capture. The connection
//! is a lease on automatic cleanup. Dropping it never sends a global stop.
//! No audio, meeting title, account data or recording commands go over it.
use anyhow::{Context, Result, bail, ensure};
use interprocess::{
    ConnectWaitMode,
    local_socket::{ConnectOptions, GenericFilePath, Stream, prelude::*},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

const LIMIT: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(20);
const UNAVAILABLE: &str = "Open Togle Studio or turn off “Use Togle Studio for meetings” under Settings → Voice & meetings.";
const CLOSED: &str = "Togle Studio stopped. Check the microphone in Studio before recording again.";
const TIMEOUT: &str = "Togle Studio did not answer. Reopen Studio and try again.";

fn data_dir() -> Result<PathBuf> {
    #[cfg(windows)]
    let base = env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support"));
    #[cfg(not(any(windows, target_os = "macos")))]
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")));
    Ok(base
        .filter(|p| p.is_absolute())
        .context(UNAVAILABLE)?
        .join("Togle Studio"))
}

fn socket_name(dir: &Path) -> String {
    if cfg!(windows) {
        let user = env::var("USERNAME").unwrap_or_default();
        let hash = format!("{:x}", Sha256::digest(format!("{}{user}", dir.display())));
        return format!(r"\\.\pipe\togle-studio-{}", &hash[..16]);
    }
    let file = dir.join("link.sock").to_string_lossy().into_owned();
    if file.len() > 100
        && let Some(base) = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    {
        let hash = format!("{:x}", Sha256::digest(dir.as_os_str().as_encoded_bytes()));
        return base
            .join(format!("togle-studio-{}.sock", &hash[..16]))
            .to_string_lossy()
            .into_owned();
    }
    file
}

// Use the installer location. In particular, never execute the launch
// command or arguments from a link file writable by another program.
fn installed() -> Option<PathBuf> {
    #[cfg(windows)]
    let file = ["ProgramW6432", "ProgramFiles"]
        .into_iter()
        .filter_map(env::var_os)
        .map(|dir| {
            PathBuf::from(dir)
                .join("Togle Studio")
                .join("Togle Studio.exe")
        })
        .find(|path| path.is_absolute() && path.is_file())?;
    #[cfg(target_os = "macos")]
    let file = PathBuf::from("/Applications/Togle Studio.app/Contents/MacOS/togle-studio");
    #[cfg(not(any(windows, target_os = "macos")))]
    let file = PathBuf::from("/opt/Togle Studio/togle-studio");
    file.is_file().then_some(file)
}

fn launch() -> Result<()> {
    let mut child = Command::new(installed().context(UNAVAILABLE)?)
        .arg("--hidden")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context(UNAVAILABLE)?;
    // Studio outlives the meeting, and may already be running. Reap the
    // process without keeping the capture thread alive when Togle quits.
    thread::Builder::new()
        .name("togle-studio-exit".into())
        .spawn(move || {
            let _ = child.wait();
        })?;
    Ok(())
}

pub(super) struct Call {
    socket: Stream,
    pending: Vec<u8>,
    next: u32,
    device_id: String,
}

fn descriptor(dir: &Path) -> Result<Option<String>> {
    let path = dir.join("link.json");
    let info = match fs::symlink_metadata(&path) {
        Ok(info) => info,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context(UNAVAILABLE),
    };
    ensure!(info.is_file() && info.len() <= LIMIT as u64, UNAVAILABLE);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid takes no pointers and cannot fail.
        ensure!(
            info.uid() == unsafe { libc::geteuid() } && info.mode() & 0o077 == 0,
            UNAVAILABLE
        );
    }
    let mut data = Vec::new();
    fs::File::open(path)?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= LIMIT, UNAVAILABLE);
    let file: Value = serde_json::from_slice(&data).context(UNAVAILABLE)?;
    ensure!(
        file["api"] == 1 && file["product"] == "Togle Studio" && file["socket"] == socket_name(dir),
        UNAVAILABLE
    );
    let token = file["token"]
        .as_str()
        .filter(|token| token.len() == 64 && token.bytes().all(|c| c.is_ascii_hexdigit()))
        .context(UNAVAILABLE)?;
    Ok(Some(token.to_owned()))
}

impl Call {
    pub(super) fn begin(cancelled: impl Fn() -> bool) -> Result<Self> {
        Self::open(&data_dir()?, cancelled, launch)
    }

    fn open(
        dir: &Path,
        cancelled: impl Fn() -> bool,
        launch: impl FnOnce() -> Result<()>,
    ) -> Result<Self> {
        let mut launch = Some(launch);
        let until = Instant::now() + Duration::from_secs(8);
        let wait = || -> Result<()> {
            ensure!(!cancelled(), "Recording cancelled.");
            ensure!(Instant::now() < until, TIMEOUT);
            Ok(())
        };
        let (mut connection, token) = loop {
            wait()?;
            if let Some(token) = descriptor(dir)? {
                let path = socket_name(dir);
                match ConnectOptions::new()
                    .name(path.as_str().to_fs_name::<GenericFilePath>()?)
                    .wait_mode(ConnectWaitMode::Timeout(Duration::from_millis(200)))
                    .nonblocking_stream(true)
                    .connect_sync()
                {
                    Ok(socket) => {
                        break (
                            Self {
                                socket,
                                pending: vec![],
                                next: 0,
                                device_id: String::new(),
                            },
                            token,
                        );
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                        ) => {}
                    Err(e) => return Err(e).context(UNAVAILABLE),
                }
            }
            if let Some(start) = launch.take() {
                wait()?;
                start()?;
            }
            thread::sleep(Duration::from_millis(80));
        };
        let hello = connection.ask(
            "hello",
            json!({"client":"Togle","version":env!("CARGO_PKG_VERSION"),"token":token}),
            &wait,
        )?;
        ensure!(
            hello["product"] == "Togle Studio" && hello["api"] == 1 && hello["callSession"] == true,
            "Update Togle Studio to use it with meetings."
        );
        loop {
            let status = connection.ask("state", Value::Null, &wait)?;
            if status.is_null() || status["accountPending"] == true {
                thread::sleep(Duration::from_millis(80));
                continue;
            }
            ensure!(
                status["account"] == "signed-in",
                "Open Togle Studio and sign in before recording."
            );
            ensure!(
                status["setup"] != "missing" && status["setup"] != "restart",
                "Finish installing Togle Microphone before recording."
            );
            break;
        }
        let mut state = connection.ask("call.begin", Value::Null, &wait)?;
        while state["phase"] == "starting" {
            thread::sleep(Duration::from_millis(60));
            state = connection.ask("state", Value::Null, &wait)?;
        }
        connection.device_id = require_active(&state)?.to_owned();
        ensure!(connection.ask("watch", Value::Null, &wait)? == true, CLOSED);
        // A watch starts with a fresh snapshot. Studio could have stopped
        // or changed inputs between call.begin and the subscription.
        let snapshot = connection.next_message(&wait)?;
        connection.validate_update(&snapshot)?;
        connection.check(Duration::ZERO)?;
        Ok(connection)
    }

    pub(super) fn device_id(&self) -> &str {
        &self.device_id
    }

    fn ask(
        &mut self,
        method: &str,
        params: Value,
        wait: &impl Fn() -> Result<()>,
    ) -> Result<Value> {
        wait()?;
        self.next += 1;
        let mut line =
            serde_json::to_vec(&json!({"id":self.next,"method":method,"params":params}))?;
        line.push(b'\n');
        // Every request fits into one local pipe buffer and is acknowledged
        // before we send another. No blocking operations on the audio callback.
        self.socket.write_all(&line).context(CLOSED)?;
        let reply = self.next_message(wait)?;
        ensure!(reply["id"] == self.next, CLOSED);
        ensure!(
            reply.get("error").is_none(),
            "Togle Studio could not start. Check your microphone in Studio."
        );
        reply.get("result").cloned().context(CLOSED)
    }

    fn next_message(&mut self, wait: &impl Fn() -> Result<()>) -> Result<Value> {
        loop {
            wait()?;
            if let Some(message) = self.read()? {
                return Ok(message);
            }
            thread::sleep(POLL);
        }
    }

    /// The recording worker checks the watch stream between audio buffers.
    /// Never fall back to a different microphone during a recording.
    pub(super) fn check(&mut self, since_frame: Duration) -> Result<()> {
        // A muted input still supplies silent frames. A missing callback or
        // a stalled Pulse stream should never leave a blank recording running.
        ensure!(
            since_frame < Duration::from_secs(3),
            "No audio arrived from Togle Microphone. Check the input in Studio."
        );
        // A watch can queue multiple changes during one audio callback.
        // Validate all of them before handing that block to the recorder.
        // A bounded drain also keeps the recorder responsive to Stop.
        for _ in 0..32 {
            let Some(message) = self.read()? else {
                return Ok(());
            };
            self.validate_update(&message)?;
        }
        bail!(CLOSED)
    }

    fn validate_update(&self, message: &Value) -> Result<()> {
        ensure!(message["event"] == "state", CLOSED);
        ensure!(
            require_active(&message["data"])? == self.device_id(),
            CLOSED
        );
        Ok(())
    }

    fn read(&mut self) -> Result<Option<Value>> {
        let mut buffer = [0; 4096];
        loop {
            if let Some(end) = self.pending.iter().position(|b| *b == b'\n') {
                ensure!(end < LIMIT, CLOSED);
                let message = serde_json::from_slice(&self.pending[..end]).context(CLOSED)?;
                self.pending.drain(..=end);
                return Ok(Some(message));
            }
            ensure!(self.pending.len() < LIMIT, CLOSED);
            #[cfg(windows)]
            if !ready(&self.socket)? {
                return Ok(None);
            }
            match self.socket.read(&mut buffer) {
                Ok(0) => bail!(CLOSED),
                Ok(n) => self.pending.extend_from_slice(&buffer[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) => return Err(e).context(CLOSED),
            }
        }
    }
}

fn require_active(state: &Value) -> Result<&str> {
    ensure!(
        state["account"] == "signed-in"
            && state["phase"] == "on"
            && state["setup"] == "ready"
            && state["device"] == "Togle Microphone",
        CLOSED
    );
    state["deviceId"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() < 1024)
        .context(CLOSED)
}

#[cfg(windows)]
fn ready(socket: &Stream) -> Result<bool> {
    use std::{
        os::windows::io::{AsHandle, AsRawHandle},
        ptr::null_mut,
    };
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    // A nonblocking Windows pipe may return zero for an idle connection.
    #[allow(irrefutable_let_patterns)]
    if let Stream::NamedPipe(pipe) = socket {
        let mut bytes = 0;
        // SAFETY: the handle is borrowed for the duration of the synchronous
        // call. Only the count is requested, with no output byte buffer.
        let ok = unsafe {
            PeekNamedPipe(
                pipe.as_handle().as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut bytes,
                null_mut(),
            )
        };
        ensure!(ok != 0, CLOSED);
        return Ok(bytes != 0);
    }
    Ok(true)
}
