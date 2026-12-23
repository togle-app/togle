//! Local-only identity check and interactive CLI for the copied-session
//! integration test. No provider account, network or model request.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
#[cfg(unix)]
use std::os::unix::net::UnixListener;
use std::{
    env, fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};
#[cfg(windows)]
use uds_windows::UnixListener;

fn main() -> Result<()> {
    let home = PathBuf::from(env::var_os("CODEX_HOME").context("Missing fixture home")?);
    let fixture = home.join("local-owner-test");
    let info: Value = serde_json::from_slice(&fs::read(&fixture)?)?;
    ensure!(info["fixture"] == "disposable-profile" && home.join("togle-profile.json").is_file());
    let args: Vec<_> = env::args().skip(1).collect();
    if let [command, flag, address] = args.as_slice()
        && command == "app-server"
        && flag == "--listen"
    {
        let socket = match address.strip_prefix("unix://") {
            Some("") => home.join("app-server-control/app-server-control.sock"),
            Some(path) if Path::new(path) == home.join(".t/s") => PathBuf::from(path),
            _ => anyhow::bail!("Unexpected identity socket"),
        };
        fs::create_dir_all(socket.parent().unwrap())?;
        let listener = UnixListener::bind(&socket)?;
        let (stream, _) = listener.accept()?;
        drop(listener);
        let mut wire =
            tungstenite::accept(stream).map_err(|_| anyhow::anyhow!("Invalid handshake"))?;
        for method in ["initialize", "initialized", "account/read"] {
            let request: Value = serde_json::from_str(&wire.read()?.into_text()?)?;
            ensure!(request["method"] == method);
            if method == "initialized" {
                continue;
            }
            let result = if method == "account/read" {
                ensure!(request["params"] == json!({"refreshToken":false}));
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(home.join("checks"))?
                    .write_all(b"1")?;
                json!({"requiresOpenaiAuth":true,"account":{"type":"chatgpt"},
                    "userId":info["user"],"workspaceRouting":{"chatgptAccountId":info["workspace"]}})
            } else {
                json!({})
            };
            wire.send(
                json!({"id":request["id"], "result":result})
                    .to_string()
                    .into(),
            )?;
        }
        return Ok(());
    }
    let thread = info["thread"].as_str().context("Missing test thread")?;
    ensure!(
        args == [
            "--no-daemon",
            "resume",
            "--sandbox",
            "read-only",
            "--ask-for-approval",
            "on-request",
            thread
        ]
    );
    ensure!(io::stdin().is_terminal() && io::stdout().is_terminal());
    ensure!(
        env::current_dir()?.canonicalize()?
            == Path::new(info["folder"].as_str().unwrap()).canonicalize()?
    );
    ensure!(thread.len() == 36 && thread.bytes().all(|c| c == b'-' || c.is_ascii_hexdigit()));
    let locks = home.join("thread-writer-locks");
    fs::create_dir_all(&locks)?;
    let guard = fs::File::create(locks.join(format!("{thread}.lock")))?;
    guard.lock()?;
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("input-log"))?;
    writeln!(log, "resume {} {thread}", std::process::id())?;
    loop {
        print!("\r› ");
        io::stdout().flush()?;
        let mut input = String::new();
        if io::stdin().read_line(&mut input)? == 0 {
            return Ok(());
        }
        writeln!(log, "input {}", input.trim_end())?;
        if input.trim() == "exit" {
            return Ok(());
        }
    }
}
