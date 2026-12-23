//! Only the local Native Dev launcher supplies the trusted executable and
//! its script. The SSH name comes from that launcher or from the private
//! form on this desktop. Chat and paired devices cannot set any of them.
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use togle_session::server_setup::{Answer, Request, Status, valid_alias};

const SCRIPT: &str = "dev-native-vps.mjs";

/// The programs that connect this computer to a server.
#[derive(Clone)]
pub(super) struct Launcher {
    node: PathBuf,
    script: PathBuf,
    /// The server that the launcher already keeps connected.
    watched: Option<String>,
}

fn trusted(path: &Path, names: &[&str]) -> bool {
    path.is_absolute()
        && path.is_file()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| names.contains(&name))
}

impl Launcher {
    pub fn configured() -> Option<Self> {
        if !cfg!(debug_assertions) || std::env::var("TOGLE_RELEASE_CHANNEL").as_deref() != Ok("dev")
        {
            return None;
        }
        let node = PathBuf::from(std::env::var_os("TOGLE_NATIVE_PAIR_NODE")?);
        let script = PathBuf::from(std::env::var_os("TOGLE_NATIVE_PAIR_SCRIPT")?);
        if !trusted(&node, &["node", "node.exe"]) || !trusted(&script, &[SCRIPT]) {
            return None;
        }
        let watched = std::env::var("TOGLE_NATIVE_PAIR_ALIAS")
            .ok()
            .filter(|alias| valid_alias(alias));
        Some(Self {
            node,
            script,
            watched,
        })
    }

    pub fn watched(&self) -> Option<&str> {
        self.watched.as_deref()
    }

    pub fn target(&self, alias: &str) -> Option<Target> {
        valid_alias(alias).then(|| Target {
            alias: alias.to_owned(),
            launcher: self.clone(),
        })
    }

    /// One run of the script for one server. The script refuses `--pair` for
    /// any other name than the one in its environment.
    pub(super) fn command(&self, mode: &str, alias: &str) -> Command {
        let mut command = Command::new(&self.node);
        command
            .arg(&self.script)
            .arg(mode)
            .arg(alias)
            .env("TOGLE_NATIVE_PAIR_ALIAS", alias)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if let Some(folder) = self.script.parent() {
            command.current_dir(folder);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        command
    }

    #[cfg(test)]
    pub fn pretend(program: PathBuf, watched: Option<&str>) -> Self {
        Self {
            script: program.with_file_name(SCRIPT),
            node: program,
            watched: watched.map(str::to_owned),
        }
    }
}

/// One server that this desktop may set up.
#[derive(Clone)]
pub(super) struct Target {
    pub alias: String,
    launcher: Launcher,
}

impl Target {
    pub fn start(&self, request: Request, ctx: egui::Context) -> Receiver<Answer> {
        let target = self.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("togle-vps-enroll".into())
            .spawn(move || {
                let answer = target
                    .invoke(request)
                    .unwrap_or(Answer::Status(Status::Unavailable));
                let _ = tx.send(answer);
                ctx.request_repaint();
            });
        rx
    }

    fn invoke(self, request: Request) -> Option<Answer> {
        let mut process = self
            .launcher
            .command("--pair", &self.alias)
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let sent = process
            .stdin
            .take()
            .is_some_and(|input| serde_json::to_writer(input, &request).is_ok());
        drop(request);
        let started = Instant::now();
        let status = loop {
            match process.try_wait() {
                Ok(Some(exit)) => break exit,
                Ok(None) if sent && started.elapsed() < Duration::from_secs(70) => {
                    std::thread::sleep(Duration::from_millis(80))
                }
                _ => {
                    let _ = process.kill();
                    let _ = process.wait();
                    return None;
                }
            }
        };
        if !sent || !status.success() {
            return None;
        }
        // Nothing from an SSH login banner or a remote error enters the UI.
        use std::io::Read;
        let mut bytes = Vec::new();
        process
            .stdout
            .take()?
            .take(1024)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() >= 1024 {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    }
}
