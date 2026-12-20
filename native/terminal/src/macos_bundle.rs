use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    fs::{self, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Action, Reply};

pub fn launch_arguments() -> Result<[OsString; 3]> {
    let executable = std::env::current_exe()?;
    let contents = executable
        .parent()
        .and_then(|folder| folder.parent())
        .context("The Native Dev application bundle is incomplete")?;
    ensure!(
        contents.ends_with("Contents"),
        "Launch the Native Dev application bundle"
    );
    let ghostty = contents.join("Frameworks/libghostty-vt.dylib");
    let helper = contents.join("Helpers/togle-native-host");
    ensure!(
        ghostty.is_file() && helper.is_file(),
        "The Native Dev terminal or host is missing"
    );
    let revision = fs::read_to_string(contents.join("Resources/native-revision"))?;
    let revision = revision.trim();
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("Could not locate your home folder")?;
    let runtime =
        std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    // SAFETY: geteuid returns this process's effective OS user ID.
    let uid = unsafe { libc::geteuid() };
    let endpoint = std::env::var_os("TOGLE_NATIVE_DEV_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| runtime.join(format!("togle-native-dev-{uid}/host.sock")));

    let mut existing = Client::connect(&endpoint).ok();
    if let Some(client) = &mut existing
        && matches!(client.call(Action::HostInfo), Ok(Reply::HostInfo { revision: active, .. }) if active != revision)
        && matches!(client.call(Action::Shutdown), Ok(Reply::Ok))
    {
        drop(existing.take());
        let until = Instant::now() + Duration::from_secs(3);
        while Client::connect(&endpoint).is_ok() {
            ensure!(
                Instant::now() < until,
                "The previous Native Dev host is still closing"
            );
            thread::sleep(Duration::from_millis(80));
        }
    }
    if existing.is_none() {
        let logs = home.join("Library/Logs/Togle Native Dev");
        fs::create_dir_all(&logs)?;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(logs.join("host.log"))?;
        let mut child = Command::new(helper)
            .arg(&endpoint)
            .arg("serve")
            .current_dir(&home)
            .env("TOGLE_GHOSTTY_VT", &ghostty)
            .env("TOGLE_NATIVE_HOST_REVISION", revision)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        let until = Instant::now() + Duration::from_secs(6);
        loop {
            if Client::connect(&endpoint).is_ok() {
                // Reap the helper if it exits while the GUI is alive. A GUI
                // exit leaves the helper process with the OS.
                thread::spawn(move || {
                    let _ = child.wait();
                });
                break;
            }
            ensure!(
                child.try_wait()?.is_none() && Instant::now() < until,
                "Could not start Native Dev. See the host log in Library/Logs/Togle Native Dev"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
    if std::env::current_dir()?.parent().is_none() {
        std::env::set_current_dir(home)?;
    }
    Ok([
        ghostty.into_os_string(),
        "workspace".into(),
        endpoint.into_os_string(),
    ])
}
