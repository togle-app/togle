#[cfg(unix)]
pub mod bundle_update;
mod chat_history;
mod codex;
mod geni;
#[cfg(feature = "agent-install")]
mod install;
mod local;
#[cfg(any(feature = "agent-install", feature = "geni-api"))]
mod network;
mod process;
#[cfg(feature = "reach-setup")]
mod reach_setup;
#[cfg(feature = "voice")]
#[path = "voice/realtime.rs"]
mod realtime_captions;
mod release;
mod renderer;
mod server;
mod services;
#[cfg(feature = "voice")]
mod voice;
mod workspace;

#[cfg(unix)]
use interprocess::local_socket::GenericFilePath;
#[cfg(windows)]
use interprocess::local_socket::GenericNamespaced;
use interprocess::local_socket::{Name, Stream, prelude::*};
use std::io;
use std::path::{Path, PathBuf};
use togle_session::{Action, Reply, Request, UPDATE_REQUIRED, VERSION, read_frame, write_frame};

pub use codex::profile_home;
pub use release::verify_update;
pub use server::serve;
pub use workspace::FORMAT as STORE_FORMAT;

pub fn copy_workspace(path: &Path, restore: Option<bool>) -> anyhow::Result<String> {
    let report = if restore == Some(false) {
        workspace::Workspace::preview_copy(path)?
    } else {
        let _owner = local::claim_data()?;
        let workspace = workspace::Workspace::load(&codex::dev_home()?)?;
        if restore.is_some() {
            workspace.restore_copy(path)?
        } else {
            workspace.export_copy(path)?
        }
    };
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn prepare_task_rollback(
    workspace_copy: &Path,
    original: &Path,
    current: &Path,
    candidate: &Path,
) -> anyhow::Result<String> {
    let _owner = local::claim_data()?;
    let workspace = workspace::Workspace::load(&codex::dev_home()?)?;
    let report = workspace.prepare_task_rollback(workspace_copy, original, current, candidate)?;
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn prepare_checklist_copy(source: &Path, output: &Path) -> anyhow::Result<String> {
    let report = workspace::Workspace::prepare_checklist_copy(source, output)?;
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn copy_agent_profiles(path: &Path, apply: bool) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    Ok(serde_json::to_string_pretty(&local::import_profiles(
        path, apply,
    )?)?)
}

pub fn copy_legacy_schedules(path: &Path, apply: bool) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    let mut workspace = workspace::Workspace::load(&codex::dev_home()?)?;
    Ok(serde_json::to_string_pretty(
        &workspace.import_legacy_schedules(path, apply)?,
    )?)
}

pub fn copy_legacy_conversation(path: &Path, apply: bool) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    let root = codex::dev_home()?;
    let report = acp::import_conversation(&root, path, apply)?;
    if apply {
        workspace::Workspace::load(&root)?.link_copied_chats([(report.session, &report.source)])?;
    }
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn stage_legacy_codex(
    session: u64,
    owner: &Path,
    rollout: &Path,
    apply: bool,
) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    let report = codex::legacy::stage(&codex::dev_home()?, session, owner, rollout, apply)?;
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn stage_legacy_claude(
    session: u64,
    owner: &Path,
    transcript: &Path,
    apply: bool,
) -> anyhow::Result<String> {
    let _owner = if apply {
        Some(local::claim_data()?)
    } else {
        None
    };
    let report = acp::stage_legacy_claude(&codex::dev_home()?, session, owner, transcript, apply)?;
    Ok(serde_json::to_string_pretty(&report)?)
}

pub fn run_profile_adapter(
    provider: togle_session::Provider,
    id: &str,
    folder: &Path,
) -> anyhow::Result<()> {
    use anyhow::Context;
    use togle_session::Provider;
    anyhow::ensure!(
        folder.is_absolute() && folder.is_dir(),
        "Choose an existing project folder"
    );
    local::profile(provider, id)?;
    let command = local::acp_profile_program(provider)
        .context("Install an ACP adapter on this host first")?;
    let home = local::home(provider, id)?;
    let mut adapter = std::process::Command::new(command);
    adapter.current_dir(folder);
    for name in local::ambient_credentials() {
        adapter.env_remove(name);
    }
    adapter.env(provider.home_variable(), home);
    match provider {
        Provider::Hermes => {
            adapter.arg("acp");
        }
        Provider::Claude => {
            if let Some(claude) = local::executable(provider) {
                adapter.env("CLAUDE_CODE_EXECUTABLE", claude);
            }
        }
        Provider::Codex => anyhow::bail!("Codex has a native Chat adapter"),
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(adapter.exec()).context("Start the isolated ACP agent")
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let mut child = adapter
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("Start the isolated ACP agent")?;
        let _job = match process::process_job(child.as_raw_handle()) {
            Ok(job) => job,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let status = child.wait()?;
        anyhow::ensure!(status.success(), "The ACP agent exited with {status}");
        Ok(())
    }
}

pub fn codex_login(
    program: &Path,
    profile: &str,
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        program.is_absolute() && program.is_file(),
        "Choose an absolute Codex executable"
    );
    let _owner = local::claim_data()?;
    let home = profile_home(profile)?;
    std::fs::create_dir_all(&home)?;
    let mut command = std::process::Command::new(program);
    command.arg("login").args(args);
    for name in local::ambient_credentials() {
        command.env_remove(name);
    }
    // The isolated home is authoritative even when the parent exported CODEX_HOME.
    command.env("CODEX_HOME", home);
    let status = command.status()?;
    anyhow::ensure!(status.success(), "Codex sign-in ended with {status}");
    Ok(())
}

fn endpoint(path: &Path) -> io::Result<Name<'_>> {
    #[cfg(windows)]
    {
        // Use a pipe component only. The transport cannot be pointed at a remote machine.
        let label = path.to_str().unwrap_or_default();
        if label.is_empty()
            || !label
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err(io::Error::other(
                "Use a pipe name with letters, digits and hyphens",
            ));
        }
        label.to_ns_name::<GenericNamespaced>()
    }
    #[cfg(unix)]
    {
        path.as_os_str().to_fs_name::<GenericFilePath>()
    }
}

pub struct Client {
    endpoint: PathBuf,
    stream: Option<Stream>,
    generation: u64,
    compatible: bool,
    update_required: bool,
    task_removal: bool,
}

impl Client {
    pub fn connect(path: &Path) -> io::Result<Self> {
        Ok(Self {
            endpoint: path.to_path_buf(),
            stream: Some(connect_stream(path)?),
            generation: 0,
            compatible: false,
            update_required: false,
            task_removal: false,
        })
    }

    pub fn call(&mut self, action: Action) -> io::Result<Reply> {
        if matches!(action, Action::HostInfo) {
            return self.host_info();
        }
        if !self.compatible {
            if self.update_required && self.stream.is_some() {
                return Err(io::Error::new(io::ErrorKind::Unsupported, UPDATE_REQUIRED));
            }
            let info = self.host_info()?;
            if self.update_required {
                return Err(io::Error::new(io::ErrorKind::Unsupported, UPDATE_REQUIRED));
            }
            if !self.compatible {
                return Ok(info);
            }
        }
        let reply = self.exchange(action)?;
        self.check_version_error(reply)
    }

    pub fn update_required(&self) -> bool {
        self.update_required
    }

    pub fn supports_task_removal(&self) -> bool {
        self.compatible && self.task_removal
    }

    fn host_info(&mut self) -> io::Result<Reply> {
        self.compatible = false;
        let reply = self.exchange(Action::HostInfo)?;
        let reply = self.check_version_error(reply)?;
        match &reply {
            Reply::HostInfo {
                protocol,
                task_removal,
                ..
            } => {
                self.compatible = *protocol == VERSION;
                self.update_required = !self.compatible;
                self.task_removal = *task_removal;
            }
            Reply::Error(_) => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "The host did not report its session protocol",
                ));
            }
        }
        Ok(reply)
    }

    fn check_version_error(&mut self, reply: Reply) -> io::Result<Reply> {
        if matches!(&reply, Reply::Error(message) if message == UPDATE_REQUIRED
            || message == "Incompatible session protocol. Update Togle Native Dev.")
        {
            self.compatible = false;
            self.update_required = true;
            Err(io::Error::new(io::ErrorKind::Unsupported, UPDATE_REQUIRED))
        } else {
            Ok(reply)
        }
    }

    fn exchange(&mut self, action: Action) -> io::Result<Reply> {
        // A later request can reconnect after an update. Never resend a failed request.
        if self.stream.is_none() {
            self.stream = Some(connect_stream(&self.endpoint)?);
            self.generation = self.generation.saturating_add(1);
        }
        let stream = self.stream.as_mut().expect("connected to the host");
        let request = Request {
            version: VERSION,
            action,
        };
        let reply = write_frame(stream, &request)
            .and_then(|()| read_frame(stream))
            .and_then(|response| response.ok_or_else(|| io::Error::other("Host disconnected")));
        if reply.is_err() {
            self.stream = None;
            self.compatible = false;
        }
        reply
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }
}

fn connect_stream(path: &Path) -> io::Result<Stream> {
    #[cfg(unix)]
    server::check_directory(path, false)?;
    Stream::connect(endpoint(path)?)
}

mod acp;
