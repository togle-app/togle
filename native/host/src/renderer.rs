use anyhow::{Context, Result, anyhow};
use std::path::PathBuf;
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::Duration;
use togle_native_ghostty::Terminal;
use togle_session::{Frame, Screen, ScreenView};

pub fn check_library(path: &std::path::Path) -> Result<()> {
    let mut terminal = unsafe { Terminal::load(path, 40, 8) }?;
    let frame = terminal.frame()?;
    anyhow::ensure!(
        frame.rows.len() == 8,
        "Ghostty did not initialize the staged terminal"
    );
    Ok(())
}

type Inspection = Box<dyn FnOnce(Option<&Frame>) + Send>;

enum Render {
    Data(Vec<u8>),
    Resize(u16, u16),
    Snapshot(Option<u64>, u32, SyncSender<Result<Screen>>),
    Inspect(Inspection),
}

#[derive(Clone)]
pub struct Renderer(SyncSender<Render>);

impl Renderer {
    pub fn start(library: PathBuf, input: SyncSender<Vec<u8>>) -> Result<Self> {
        let (requests, queue) = mpsc::sync_channel(32);
        let (initialized, ready) = mpsc::sync_channel(1);
        thread::spawn(move || {
            // The engine stays on this thread. Only Rust values cross the channel.
            let terminal = unsafe { Terminal::load(&library, 80, 24) }.and_then(|mut terminal| {
                terminal.enable_replies()?;
                Ok(terminal)
            });
            let mut terminal = match terminal {
                Ok(terminal) => {
                    let _ = initialized.send(Ok(()));
                    terminal
                }
                Err(error) => {
                    let _ = initialized.send(Err(error));
                    return;
                }
            };
            let mut revision: u64 = 1;
            let mut live: Option<(Frame, ScreenView)> = None;
            while let Ok(request) = queue.recv() {
                match request {
                    Render::Data(bytes) => {
                        terminal.write(&bytes);
                        let replies = terminal.take_replies();
                        if !replies.is_empty() {
                            // Use the same writer as human input, with a bounded queue.
                            let _ = input.try_send(replies);
                        }
                        revision = revision.wrapping_add(1);
                        live = None;
                    }
                    Render::Resize(cols, rows) => {
                        if terminal.resize(cols, rows).is_ok() {
                            revision = revision.wrapping_add(1);
                            live = None;
                        }
                    }
                    Render::Inspect(inspect) => {
                        if live.is_none() {
                            live = terminal.screen().ok();
                        }
                        inspect(live.as_ref().map(|(frame, _)| frame));
                    }
                    Render::Snapshot(seen, history_rows, reply) => {
                        let updated = if seen == Some(revision) {
                            Ok((None, history_rows))
                        } else if history_rows > 0 {
                            terminal
                                .history(history_rows)
                                .map(|(frame, actual, view)| (Some((frame, view)), actual))
                        } else if live.is_some() {
                            Ok((live.clone(), 0))
                        } else {
                            terminal.screen().map(|next| {
                                live = Some(next.clone());
                                (Some(next), 0)
                            })
                        };
                        let _ = reply.send(updated.map(|(shown, history_rows)| {
                            let (frame, view) = shown.unzip();
                            Screen {
                                revision,
                                frame,
                                exit_code: None,
                                history_rows,
                                kept: terminal.kept().ok(),
                                view,
                            }
                        }));
                    }
                }
            }
        });
        ready
            .recv()
            .context("Ghostty renderer stopped during startup")??;
        Ok(Self(requests))
    }

    /// Shows the frame that a test keeps here.
    #[cfg(test)]
    pub fn drawn(screen: std::sync::Arc<std::sync::Mutex<Frame>>) -> Self {
        let (requests, queue) = mpsc::sync_channel(32);
        thread::spawn(move || {
            for request in queue {
                match request {
                    Render::Snapshot(_, _, reply) => {
                        let _ = reply.send(Ok(Screen {
                            revision: 0,
                            frame: Some(screen.lock().unwrap().clone()),
                            exit_code: None,
                            history_rows: 0,
                            kept: Some(0),
                            view: None,
                        }));
                    }
                    Render::Inspect(inspect) => inspect(Some(&screen.lock().unwrap())),
                    Render::Data(_) | Render::Resize(_, _) => {}
                }
            }
        });
        Self(requests)
    }

    pub fn feed(&self, bytes: &[u8]) {
        let _ = self.0.send(Render::Data(bytes.to_vec()));
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        self.0
            .try_send(Render::Resize(cols, rows))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))
    }

    /// Inspect the cached live frame without cloning it. The callback runs
    /// on the renderer thread and must never wait for the PTY. A full queue
    /// drops it so that the monitor can retry on its next observation.
    pub(crate) fn inspect(&self, inspect: impl FnOnce(Option<&Frame>) + Send + 'static) {
        let _ = self.0.try_send(Render::Inspect(Box::new(inspect)));
    }

    pub fn snapshot(&self, revision: Option<u64>, history_rows: u32) -> Result<Screen> {
        let (reply, read) = mpsc::sync_channel(1);
        self.0
            .try_send(Render::Snapshot(revision, history_rows, reply))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))?;
        read.recv_timeout(Duration::from_millis(400))
            .context("Ghostty renderer did not answer")?
    }
}
