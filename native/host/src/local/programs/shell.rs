//! The PATH that this person's login shell sets up. The shell runs their
//! start-up files, so it is asked rarely, in a thread, with no input and for
//! a limited time.
use std::{
    io::Read,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

const MARK: &str = "__TOGLE_PATH__";
const EVERY: Duration = Duration::from_secs(10 * 60);
const LIMIT: Duration = Duration::from_secs(5);

struct State {
    folders: Vec<PathBuf>,
    asked: Option<Instant>,
    running: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    folders: Vec::new(),
    asked: None,
    running: false,
});
static ANSWERED: Condvar = Condvar::new();

/// Starts a question to the shell unless one runs or the last is recent.
pub(super) fn ask() {
    let mut state = STATE.lock().unwrap();
    if state.running || state.asked.is_some_and(|at| at.elapsed() < EVERY) {
        return;
    }
    state.asked = Some(Instant::now());
    state.running = std::thread::Builder::new()
        .name("togle-login-shell".into())
        .spawn(|| {
            let folders = read();
            let mut state = STATE.lock().unwrap();
            if !folders.is_empty() {
                state.folders = folders;
            }
            state.running = false;
            ANSWERED.notify_all();
        })
        .is_ok();
}

/// The last answer. Only the first question makes the caller wait.
pub(super) fn folders() -> Vec<PathBuf> {
    ask();
    let state = STATE.lock().unwrap();
    let (state, _) = ANSWERED
        .wait_timeout_while(state, LIMIT, |state| {
            state.running && state.folders.is_empty()
        })
        .unwrap();
    state.folders.clone()
}

fn read() -> Vec<PathBuf> {
    let usual = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/bash"
    };
    let shell = std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| usual.into());
    let print = format!("printf '{MARK}%s{MARK}' \"$PATH\"");
    let Ok(mut child) = Command::new(shell)
        .args(["-ilc", &print])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // The shell leads its own group, so all of it can be stopped.
        .process_group(0)
        .spawn()
    else {
        return Vec::new();
    };
    let group = child.id() as i32;
    let Some(mut output) = child.stdout.take() else {
        return Vec::new();
    };
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let mut part = [0; 4096];
        while let Ok(size) = output.read(&mut part) {
            text.extend_from_slice(&part[..size]);
            let folders = split(&String::from_utf8_lossy(&text));
            if size == 0 || folders.is_some() || text.len() > 1 << 20 {
                let _ = sent.send(folders.unwrap_or_default());
                return;
            }
        }
    });
    let folders = received.recv_timeout(LIMIT).unwrap_or_default();
    unsafe { libc::kill(-group, libc::SIGKILL) };
    let _ = child.wait();
    folders
}

/// What stands between the two marks. The start-up files may print more.
fn split(output: &str) -> Option<Vec<PathBuf>> {
    let (_, rest) = output.split_once(MARK)?;
    let (path, _) = rest.split_once(MARK)?;
    Some(
        path.split(':')
            .filter(|folder| folder.starts_with('/'))
            .map(PathBuf::from)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_path_between_the_marks_only() {
        assert_eq!(split("Welcome back\n__TOGLE_PATH__/usr/bin"), None);
        assert_eq!(
            split("Welcome\n__TOGLE_PATH__/usr/bin::bin:/home/me/bin__TOGLE_PATH__ bye"),
            Some(vec!["/usr/bin".into(), "/home/me/bin".into()])
        );
    }

    #[test]
    fn asks_a_real_shell_within_the_limit() {
        let started = Instant::now();
        let folders = folders();
        assert!(started.elapsed() < LIMIT + Duration::from_secs(1));
        assert!(folders.iter().all(|folder| folder.is_absolute()));
    }
}
