//! Keeps one server connected while the window is open. The Dev script does
//! the work: it installs the background host over SSH, keeps it current and
//! lets the server reach this computer's Dev services.
use super::transport::Launcher;
use std::{
    io::{BufRead, BufReader, Read},
    process::{Child, ChildStdin, ChildStdout, Stdio},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use togle_session::server_setup::{Problem, Progress};

/// Longer lines come from the server or a build, never from the script.
const LINE: u64 = 512;

/// What the script said last.
#[derive(Clone, Copy, Debug)]
struct Seen {
    progress: Progress,
    /// Why the last attempt failed. A new attempt keeps showing it.
    problem: Option<Problem>,
    /// The script itself ended, so nothing tries again.
    ended: bool,
}

impl Seen {
    const NEW: Self = Self {
        progress: Progress::Connecting,
        problem: None,
        ended: false,
    };

    fn next(&mut self, progress: Progress) {
        match progress {
            Progress::Failed { reason } => self.problem = Some(reason),
            Progress::Connecting => self.progress = progress,
            Progress::Installing | Progress::Ready | Progress::Busy => {
                self.progress = progress;
                self.problem = None;
            }
        }
    }

    fn end(&mut self) {
        self.ended = true;
        self.problem.get_or_insert(Problem::Stopped);
    }
}

pub(super) struct Watcher {
    alias: String,
    process: Option<Child>,
    /// The script ends its SSH connections when this closes. That happens
    /// also when the window is gone without a goodbye.
    input: Option<ChildStdin>,
    seen: Arc<Mutex<Seen>>,
}

impl Watcher {
    pub fn start(launcher: &Launcher, alias: &str, ctx: egui::Context) -> Self {
        let seen = Arc::new(Mutex::new(Seen::NEW));
        // A developer finds the output of a failed build in the terminal
        // that started the window. The page only gets the state.
        let started = launcher
            .command("--watch", alias)
            .arg("--progress")
            .stderr(Stdio::inherit())
            .spawn();
        let (mut process, mut input, mut output) = (None, None, None);
        if let Ok(mut child) = started {
            input = child.stdin.take();
            output = child.stdout.take();
            process = Some(child);
        }
        let shared = seen.clone();
        let reader = std::thread::Builder::new()
            .name("togle-vps-watch".into())
            .spawn(move || {
                if let Some(output) = output {
                    read(output, |progress| {
                        lock(&shared).next(progress);
                        ctx.request_repaint();
                    });
                }
                lock(&shared).end();
                ctx.request_repaint();
            });
        if reader.is_err() {
            lock(&seen).end();
        }
        Self {
            alias: alias.to_owned(),
            process,
            input,
            seen,
        }
    }

    pub fn alias(&self) -> &str {
        &self.alias
    }

    /// The state, and whether the script still tries by itself.
    pub fn state(&self) -> (Progress, bool) {
        let seen = *lock(&self.seen);
        let progress = match seen.problem {
            Some(reason) => Progress::Failed { reason },
            None => seen.progress,
        };
        (progress, !seen.ended)
    }
}

fn lock(seen: &Mutex<Seen>) -> std::sync::MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Closing the input lets the script close its SSH connections. A
        // killed script would leave them behind.
        self.input = None;
        let Some(mut process) = self.process.take() else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("togle-vps-stop".into())
            .spawn(move || {
                let asked = Instant::now();
                while asked.elapsed() < Duration::from_secs(5) {
                    if !matches!(process.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                let _ = process.kill();
                let _ = process.wait();
            });
    }
}

fn read(output: ChildStdout, mut each: impl FnMut(Progress)) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    loop {
        line.clear();
        match output.by_ref().take(LINE).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if let Ok(progress) = serde_json::from_slice(&line) {
            each(progress);
        }
    }
}
