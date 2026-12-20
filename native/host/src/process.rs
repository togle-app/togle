use crate::renderer::Renderer;
use anyhow::{Context, Result};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;
use togle_session::{OUTPUT_BYTES, Output, Provider, Screen, Session};

#[derive(Default)]
struct Transcript {
    bytes: VecDeque<u8>,
    next: u64,
    exit_code: Option<u32>,
}

impl Transcript {
    fn append(&mut self, bytes: &[u8]) {
        self.bytes.extend(bytes);
        self.next += bytes.len() as u64;
        let excess = self.bytes.len().saturating_sub(OUTPUT_BYTES);
        self.bytes.drain(..excess);
    }

    fn since(&self, after: u64) -> Result<Output> {
        anyhow::ensure!(after <= self.next, "Output cursor is ahead of the session");
        let oldest = self.next - self.bytes.len() as u64;
        let start = oldest.max(after);
        Ok(Output {
            start,
            next: self.next,
            bytes: self
                .bytes
                .iter()
                .skip((start - oldest) as usize)
                .copied()
                .collect(),
            exit_code: self.exit_code,
        })
    }
}

pub struct Process {
    pub session: Session,
    pub profile_home: Option<PathBuf>,
    transcript: Arc<Mutex<Transcript>>,
    live: Arc<Mutex<Option<LiveProcess>>>,
    input: Option<mpsc::SyncSender<Vec<u8>>>,
    renderer: Option<Renderer>,
}

struct LiveProcess {
    #[cfg(windows)]
    job: std::os::windows::io::OwnedHandle,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
}

impl Process {
    pub fn spawn(id: u64, program: PathBuf, args: Vec<String>, folder: PathBuf) -> Result<Self> {
        Self::spawn_in(id, program, args, folder, None)
    }

    pub fn spawn_in(
        id: u64,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        profile: Option<(Provider, &std::path::Path)>,
    ) -> Result<Self> {
        anyhow::ensure!(
            program.is_absolute() && program.is_file(),
            "Choose an absolute executable path"
        );
        anyhow::ensure!(
            folder.is_absolute() && folder.is_dir(),
            "Choose an existing absolute folder"
        );
        let (input, queued) = mpsc::sync_channel::<Vec<u8>>(32);
        let renderer = std::env::var_os("TOGLE_GHOSTTY_VT")
            .map(PathBuf::from)
            .map(|path| Renderer::start(path, input.clone()))
            .transpose()?;
        let pair = native_pty_system().openpty(grid(80, 24))?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut command = CommandBuilder::new(program);
        command.args(args);
        command.cwd(&folder);
        if let Some((provider, home)) = profile {
            for name in crate::local::ambient_credentials() {
                command.env_remove(name);
            }
            command.env(provider.home_variable(), home);
        }
        command.env("TERM", "xterm-256color");
        let mut child = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        let Some(pid) = child.process_id() else {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Terminal process has no PID");
        };
        #[cfg(windows)]
        let job = match child
            .as_raw_handle()
            .context("Missing terminal process handle")
            .and_then(process_job)
        {
            Ok(job) => job,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let live = LiveProcess {
            master: pair.master,
            child,
            #[cfg(windows)]
            job,
        };
        let live = Arc::new(Mutex::new(Some(live)));
        let transcript = Arc::new(Mutex::new(Transcript::default()));
        let output = Arc::clone(&transcript);
        let screen = renderer.clone();
        #[cfg(windows)]
        let (cursor_request, starting) = mpsc::channel();
        let read = thread::spawn(move || {
            #[cfg(windows)]
            {
                // portable-pty enables PSEUDOCONSOLE_INHERIT_CURSOR. ConPTY
                // pauses startup until the host reports the initial cursor.
                let mut prefix = Vec::new();
                let _ = reader.by_ref().take(4).read_to_end(&mut prefix);
                let reply = prefix == b"\x1b[6n";
                let _ = cursor_request.send(reply);
                if !reply {
                    output.lock().unwrap().append(&prefix);
                    if let Some(screen) = &screen {
                        screen.feed(&prefix);
                    }
                }
            }
            let mut bytes = [0u8; 4096];
            loop {
                match reader.read(&mut bytes) {
                    Ok(0) => break,
                    Ok(count) => {
                        output.lock().unwrap().append(&bytes[..count]);
                        if let Some(screen) = &screen {
                            screen.feed(&bytes[..count]);
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
        thread::spawn(move || {
            #[cfg(windows)]
            if starting.recv().unwrap_or(false)
                && writer
                    .write_all(b"\x1b[1;1R")
                    .and_then(|()| writer.flush())
                    .is_err()
            {
                return;
            }
            for bytes in queued {
                if writer
                    .write_all(&bytes)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let active = Arc::clone(&live);
        let output = Arc::clone(&transcript);
        thread::spawn(move || {
            let code = loop {
                {
                    let mut active = active.lock().unwrap();
                    let status = active.as_mut().unwrap().child.try_wait();
                    match status {
                        Ok(None) => {}
                        Ok(Some(status)) => {
                            drop(active.take());
                            break status.exit_code();
                        }
                        Err(_) => {
                            drop(active.take());
                            break 1;
                        }
                    }
                }
                thread::sleep(Duration::from_millis(20));
            };
            // Close the PTY before joining its reader so final output precedes exit.
            let _ = read.join();
            output.lock().unwrap().exit_code = Some(code);
        });
        Ok(Self {
            session: Session {
                id,
                pid,
                folder,
                parent: None,
                ended: false,
                codex_profile: None,
                label: None,
                sign_in: false,
                waiting: 0,
                working: false,
                background_job: None,
                can_resume: false,
                acp: false,
                imported: None,
            },
            profile_home: profile.map(|(_, home)| home.to_owned()),
            transcript,
            live,
            input: Some(input),
            renderer,
        })
    }

    pub fn read(&self, after: u64) -> Result<Output> {
        self.transcript.lock().unwrap().since(after)
    }

    pub fn ended(&self) -> bool {
        self.transcript.lock().unwrap().exit_code.is_some()
    }

    pub fn screen(&self, revision: Option<u64>, history_rows: u32) -> Result<Option<Screen>> {
        let Some(renderer) = &self.renderer else {
            return Ok(None);
        };
        let exit_code = self.transcript.lock().unwrap().exit_code;
        let mut screen = renderer.snapshot(revision, history_rows)?;
        screen.exit_code = exit_code;
        Ok(Some(screen))
    }

    pub fn send(&self, bytes: Vec<u8>) -> Result<()> {
        anyhow::ensure!(self.live.lock().unwrap().is_some(), "Session ended");
        self.input
            .as_ref()
            .context("Session is stopping")?
            .try_send(bytes)
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => anyhow::anyhow!("Terminal input queue is full"),
                mpsc::TrySendError::Disconnected(_) => {
                    anyhow::anyhow!("Terminal stopped accepting input")
                }
            })
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        anyhow::ensure!(self.input.is_some(), "Session is stopping");
        let live = self.live.lock().unwrap();
        let live = live.as_ref().context("Session ended")?;
        if let Some(renderer) = &self.renderer {
            anyhow::ensure!(
                u32::from(cols) * u32::from(rows) <= 4_800,
                "Terminal grid is too large"
            );
            renderer.resize(cols, rows)?;
        }
        live.master.resize(grid(cols, rows))
    }

    pub fn stop(&mut self) -> Result<()> {
        if let Some(live) = self.live.lock().unwrap().as_mut() {
            live.stop()?;
        }
        self.input.take();
        Ok(())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn grid(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl LiveProcess {
    #[cfg(unix)]
    fn stop(&mut self) -> Result<()> {
        let leader = self
            .child
            .process_id()
            .context("Missing process group leader")? as libc::pid_t;
        let foreground = self
            .master
            .process_group_leader()
            .filter(|&group| group > 0 && group != leader);
        for group in foreground.into_iter().chain([leader]) {
            // portable-pty creates a new session with the CLI as its leader.
            if unsafe { libc::killpg(group, libc::SIGKILL) } == -1 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(error.into());
                }
            }
        }
        Ok(())
    }

    #[cfg(windows)]
    fn stop(&mut self) -> Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;

        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) fn process_job(
    process: std::os::windows::io::RawHandle,
) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::System::JobObjects::*;

    // The owned handle is the only owner of this unnamed job.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let job = unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let configured = unsafe {
        SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) != 0
            && AssignProcessToJobObject(raw, process) != 0
    };
    if !configured {
        return Err(std::io::Error::last_os_error())
            .context("Could not assign terminal to its Windows job");
    }
    Ok(job)
}
