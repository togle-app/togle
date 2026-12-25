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
    Snapshot(Option<u64>, u32, bool, SyncSender<Result<Screen>>),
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
            let mut live = Picture::default();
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
                    }
                    Render::Resize(cols, rows) => {
                        if terminal.resize(cols, rows).is_ok() {
                            revision = revision.wrapping_add(1);
                            live = Picture::default();
                        }
                    }
                    Render::Inspect(inspect) => {
                        inspect(live.current(&mut terminal, revision).ok().map(|p| &p.frame));
                    }
                    Render::Snapshot(seen, history_rows, viewer, reply) => {
                        let _ = reply.send(live.snapshot(
                            &mut terminal,
                            revision,
                            seen,
                            history_rows,
                            viewer,
                        ));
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
                    Render::Snapshot(_, _, _, reply) => {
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

    /// Keep the allocation when the owner has to wait for space. A dead
    /// renderer no longer consumes bytes, but raw PTY history still does.
    pub(super) fn try_feed(&self, bytes: &[u8]) -> Result<(), Vec<u8>> {
        match self.0.try_send(Render::Data(bytes.to_vec())) {
            Err(mpsc::TrySendError::Full(Render::Data(bytes))) => Err(bytes),
            _ => Ok(()),
        }
    }

    pub(super) fn feed_pending(&self, bytes: Vec<u8>) {
        let _ = self.0.send(Render::Data(bytes));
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
        self.read(revision, history_rows, false)
    }

    pub fn snapshot_for_viewer(&self, revision: Option<u64>, history_rows: u32) -> Result<Screen> {
        self.read(revision, history_rows, true)
    }

    fn read(&self, revision: Option<u64>, history_rows: u32, viewer: bool) -> Result<Screen> {
        let (reply, read) = mpsc::sync_channel(1);
        self.0
            .try_send(Render::Snapshot(revision, history_rows, viewer, reply))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))?;
        read.recv_timeout(Duration::from_millis(400))
            .context("Ghostty renderer did not answer")?
    }
}

// Byte revisions still advance on every write. A viewer can keep its own
// revision while every observed picture since that revision is identical.
// History requests and consumers tracking raw output keep their original semantics.
#[derive(Default)]
struct Picture(Option<Visible>);

struct Visible {
    since: u64,
    revision: u64,
    frame: Frame,
    view: ScreenView,
    kept: Option<u64>,
}

impl Picture {
    fn replace(&mut self, revision: u64, frame: Frame, view: ScreenView, kept: Option<u64>) {
        if let Some(old) = &mut self.0
            && revision > old.revision
            && old.kept == kept
            && old.view == view
            && old.frame == frame
        {
            old.revision = revision;
            return;
        }
        self.0 = Some(Visible {
            since: revision,
            revision,
            frame,
            view,
            kept,
        });
    }

    fn current(&mut self, terminal: &mut Terminal, revision: u64) -> Result<&Visible> {
        if self.0.as_ref().is_none_or(|v| v.revision != revision) {
            let (frame, view) = terminal.screen()?;
            self.replace(revision, frame, view, terminal.kept().ok());
        }
        Ok(self.0.as_ref().unwrap())
    }

    fn snapshot(
        &mut self,
        terminal: &mut Terminal,
        revision: u64,
        seen: Option<u64>,
        rows: u32,
        viewer: bool,
    ) -> Result<Screen> {
        if seen == Some(revision) {
            return Ok(Screen {
                revision,
                history_rows: rows,
                frame: None,
                view: None,
                kept: terminal.kept().ok(),
                exit_code: None,
            });
        }
        if rows > 0 {
            let (frame, history_rows, view) = terminal.history(rows)?;
            return Ok(Screen {
                revision,
                history_rows,
                frame: Some(frame),
                view: Some(view),
                kept: terminal.kept().ok(),
                exit_code: None,
            });
        }
        Ok(self.current(terminal, revision)?.render(seen, viewer))
    }
}

impl Visible {
    fn render(&self, seen: Option<u64>, viewer: bool) -> Screen {
        let same = seen.filter(|rev| viewer && (self.since..=self.revision).contains(rev));
        Screen {
            revision: same.unwrap_or(self.revision),
            frame: same.is_none().then(|| self.frame.clone()),
            view: same.is_none().then(|| self.view.clone()),
            kept: self.kept,
            history_rows: 0,
            exit_code: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Cell, Rgb};

    #[test]
    fn duplicates_skip_only_matching_viewers_and_preserve_raw_output() {
        let mut cache = Picture::default();
        let mut frame = Frame {
            rows: vec![vec![Cell {
                style: Default::default(),
                text: "a".into(),
                foreground: Rgb(1, 2, 3),
                background: Rgb::default(),
                selected: false,
            }]],
            cursor: None,
            background: Rgb::default(),
        };
        let mut view = ScreenView::default();
        for rev in [7, 8, 10] {
            cache.replace(rev, frame.clone(), view.clone(), Some(0));
        }
        let v = cache.0.as_ref().unwrap();
        for seen in [7, 8] {
            let same = v.render(Some(seen), true);
            assert_eq!(same.revision, seen);
            assert!(same.frame.is_none() && same.view.is_none());
        }
        for (seen, viewer) in [
            (None, true),
            (Some(6), true),
            (Some(7), false),
            (Some(11), true),
        ] {
            let full = v.render(seen, viewer);
            assert_eq!(full.revision, 10);
            assert_eq!(full.frame.as_ref(), Some(&frame));
        }
        for rev in 11..=15 {
            match rev {
                11 => frame.cursor = Some((0, 0)),
                12 => frame.rows[0][0].foreground = Rgb(3, 2, 1),
                13 => view.pastes = true,
                14 => view.scrolled += 1,
                _ => {}
            }
            cache.replace(rev, frame.clone(), view.clone(), Some(u64::from(rev == 15)));
            assert!(
                cache
                    .0
                    .as_ref()
                    .unwrap()
                    .render(Some(rev - 1), true)
                    .frame
                    .is_some()
            );
        }
    }

    #[test]
    fn repeated_terminal_redraws_do_not_cross_the_viewer_connection() -> Result<()> {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let (input, _) = mpsc::sync_channel(1);
        let renderer = Renderer::start(library.into(), input)?;
        let redraw = b"\x1b[HWorking...\x1b[K";
        renderer.feed_pending(redraw.to_vec());
        let seen = renderer.snapshot_for_viewer(None, 0)?.revision;
        let mut unchanged = 0;
        let mut bytes = 0;
        for _ in 0..128 {
            renderer.feed_pending(redraw.to_vec());
            let reply = renderer.snapshot_for_viewer(Some(seen), 0)?.sent(true);
            assert_eq!(reply.revision, seen);
            assert!(reply.frame.is_none() && reply.view.is_none());
            unchanged += 1;
            bytes += serde_json::to_vec(&reply)?.len();
        }
        let raw = renderer.snapshot(Some(seen), 0)?;
        assert_eq!(raw.revision, seen + 128);
        assert!(raw.frame.is_some());
        let full = serde_json::to_vec(&raw.sent(true))?.len();
        eprintln!(
            "{unchanged} identical redraws: {bytes} bytes in viewer screen bodies, {full} bytes for one packed picture"
        );
        assert!(bytes < unchanged * full);
        renderer.feed_pending(b"\x1b[2;4H".to_vec());
        let moved = renderer.snapshot_for_viewer(Some(seen), 0)?;
        assert!(moved.frame.is_some());
        renderer.feed_pending(b"\x1b[?2004h".to_vec());
        let mode = renderer.snapshot_for_viewer(Some(moved.revision), 0)?;
        assert!(mode.view.unwrap().pastes);
        assert!(renderer.snapshot_for_viewer(None, 0)?.frame.is_some());
        Ok(())
    }
}
