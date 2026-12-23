//! Only the local Native Dev launcher supplies the trusted executable,
//! script and SSH alias. Chat content and paired devices cannot set them.
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use togle_session::server_setup::{Answer, Request, Status, valid_alias};

#[derive(Clone)]
pub(super) struct Target {
    pub alias: String,
    node: PathBuf,
    script: PathBuf,
}

impl Target {
    pub fn configured() -> Option<Self> {
        if !cfg!(debug_assertions) || std::env::var("TOGLE_RELEASE_CHANNEL").as_deref() != Ok("dev")
        {
            return None;
        }
        let alias = std::env::var("TOGLE_NATIVE_PAIR_ALIAS").ok()?;
        let node = PathBuf::from(std::env::var_os("TOGLE_NATIVE_PAIR_NODE")?);
        let script = PathBuf::from(std::env::var_os("TOGLE_NATIVE_PAIR_SCRIPT")?);
        if !valid_alias(&alias)
            || !node.is_absolute()
            || !node.is_file()
            || !matches!(node.file_name()?.to_str()?, "node" | "node.exe")
            || !script.is_absolute()
            || !script.is_file()
            || script.file_name()? != "dev-native-vps.mjs"
        {
            return None;
        }
        Some(Self {
            alias,
            node,
            script,
        })
    }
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
        let mut cmd = Command::new(&self.node);
        cmd.arg(&self.script)
            .arg("--pair")
            .arg(&self.alias)
            .current_dir(self.script.parent()?)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut process = cmd.spawn().ok()?;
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
