use crate::shell::{self, Printed};
use anyhow::{Context, Result, anyhow};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::Duration;
use togle_native_ghostty::Terminal;
use togle_session::{Frame, PackedFrame, Screen, ScreenView};

pub fn check_library(path: &std::path::Path) -> Result<()> {
    let mut terminal = unsafe { Terminal::load(path, 40, 8) }?;
    let frame = terminal.frame()?;
    anyhow::ensure!(
        frame.rows.len() == 8,
        "Ghostty did not initialize the staged terminal"
    );
    Ok(())
}

/// A picture that takes longer than this is as good as none.
#[cfg(not(test))]
pub(crate) fn patience() -> Duration {
    Duration::from_millis(400)
}

#[cfg(test)]
thread_local!(static PATIENCE: std::cell::Cell<Duration> = const {
    std::cell::Cell::new(Duration::from_secs(20))
});

/// A test that holds the renderer has more time, because its computer can be
/// busy. One about this limit sets its own.
#[cfg(test)]
pub(crate) fn patience() -> Duration {
    PATIENCE.get()
}

#[cfg(test)]
pub(crate) fn with_patience<T>(limit: Duration, work: impl FnOnce() -> T) -> T {
    let before = PATIENCE.replace(limit);
    let done = work();
    PATIENCE.set(before);
    done
}

type Inspection = Box<dyn FnOnce(Option<&Frame>) + Send>;

enum Render {
    Data(Vec<u8>),
    Resize(u16, u16),
    Snapshot(Option<u64>, u32, bool, SyncSender<Result<Snapshot>>),
    Inspect(Inspection),
    /// Someone begins to type at the prompt.
    Begin,
    CancelLine,
    Printed(SyncSender<Result<Printed>>),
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
                        inspect(
                            live.current(&mut terminal, revision)
                                .ok()
                                .map(|p| p.frame.as_ref()),
                        );
                    }
                    Render::Begin => {
                        // Without it the next output has a guessed start.
                        if let Ok(picture) = live.current(&mut terminal, revision) {
                            let frame = Arc::clone(&picture.frame);
                            let _ = shell::begin(&mut terminal, &frame);
                        }
                    }
                    Render::CancelLine => {
                        let _ = terminal.cancel_line();
                    }
                    Render::Printed(reply) => {
                        let _ = reply.send(shell::read(&mut terminal));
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
                        let _ = reply.send(Ok(Snapshot::owned(Screen {
                            revision: 0,
                            frame: Some(screen.lock().unwrap().clone()),
                            exit_code: None,
                            history_rows: 0,
                            kept: Some(0),
                            view: None,
                        })));
                    }
                    Render::Inspect(inspect) => inspect(Some(&screen.lock().unwrap())),
                    Render::Printed(reply) => {
                        let _ = reply.send(Ok(Printed::default()));
                    }
                    Render::Data(_) | Render::Resize(_, _) | Render::Begin | Render::CancelLine => {
                    }
                }
            }
        });
        Self(requests)
    }

    /// Its screen is always the one that the asking one has.
    #[cfg(all(test, feature = "reach-setup"))]
    pub fn unchanged() -> Self {
        let (requests, queue) = mpsc::sync_channel(32);
        thread::spawn(move || {
            for request in queue {
                if let Render::Snapshot(revision, _, _, reply) = request {
                    let _ = reply.send(Ok(Snapshot::owned(Screen {
                        revision: revision.unwrap_or_default(),
                        frame: None,
                        exit_code: None,
                        history_rows: 0,
                        kept: Some(0),
                        view: None,
                    })));
                }
            }
        });
        Self(requests)
    }

    /// Says when someone asks for the screen, and answers with the next one
    /// that the test sends.
    #[cfg(test)]
    pub fn held() -> (Self, mpsc::Receiver<()>, mpsc::Sender<Frame>) {
        let (requests, queue) = mpsc::sync_channel(32);
        let (ask, asked) = mpsc::channel();
        let (show, shown) = mpsc::channel();
        thread::spawn(move || {
            for request in queue {
                if let Render::Snapshot(_, _, _, reply) = request {
                    let _ = ask.send(());
                    let Ok(frame) = shown.recv() else { return };
                    let _ = reply.send(Ok(Snapshot::owned(Screen {
                        revision: 0,
                        frame: Some(frame),
                        exit_code: None,
                        history_rows: 0,
                        kept: Some(0),
                        view: None,
                    })));
                }
            }
        });
        (Self(requests), asked, show)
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

    /// Notes the row of the cursor as the start of a command. It never waits,
    /// because the key that follows it must not wait either.
    pub(crate) fn begin(&self) {
        let _ = self.0.try_send(Render::Begin);
    }

    pub(crate) fn cancel_line(&self) {
        let _ = self.0.try_send(Render::CancelLine);
    }

    /// The last command of a shell and what it printed.
    pub(crate) fn printed(&self) -> Result<Printed> {
        let (reply, read) = mpsc::sync_channel(1);
        self.0
            .try_send(Render::Printed(reply))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))?;
        read.recv_timeout(Duration::from_secs(2))
            .context("Ghostty renderer did not answer")?
    }

    pub fn snapshot(&self, revision: Option<u64>, history_rows: u32) -> Result<Screen> {
        Ok(self.read(revision, history_rows, false)?.raw())
    }

    #[cfg(test)]
    fn snapshot_for_viewer(&self, revision: Option<u64>, history_rows: u32) -> Result<Screen> {
        Ok(self.read(revision, history_rows, true)?.raw())
    }

    pub(crate) fn read(
        &self,
        revision: Option<u64>,
        history_rows: u32,
        viewer: bool,
    ) -> Result<Snapshot> {
        self.ask(revision, history_rows, viewer)?
            .recv_timeout(patience())
            .context("Ghostty renderer did not answer")?
    }

    /// The same for someone who waits later, or for many at once.
    pub(crate) fn ask(
        &self,
        revision: Option<u64>,
        history_rows: u32,
        viewer: bool,
    ) -> Result<mpsc::Receiver<Result<Snapshot>>> {
        let (reply, read) = mpsc::sync_channel(1);
        self.0
            .try_send(Render::Snapshot(revision, history_rows, viewer, reply))
            .map_err(|_| anyhow!("Ghostty renderer is busy"))?;
        Ok(read)
    }
}

/// Live pixels stay shared until the reader has inspected and encoded them.
/// This keeps packing and any required raw copies off the PTY renderer thread.
pub(crate) struct Snapshot {
    screen: Screen,
    live: Option<Arc<Frame>>,
}

impl Snapshot {
    pub(crate) fn owned(screen: Screen) -> Self {
        Self { screen, live: None }
    }

    /// All of it but the pixels.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn screen(&self) -> &Screen {
        &self.screen
    }

    pub(crate) fn frame(&self) -> Option<&Frame> {
        self.live.as_deref().or(self.screen.frame.as_ref())
    }

    pub(crate) fn raw(mut self) -> Screen {
        if let Some(frame) = self.live {
            self.screen.frame = Some(Arc::unwrap_or_clone(frame));
        }
        self.screen
    }

    pub(crate) fn sent(mut self, packed: bool) -> Screen {
        if packed
            && let Some(frame) = &self.live
            && let Some(view) = &mut self.screen.view
        {
            view.packed = Some(PackedFrame::pack(frame));
            return self.screen;
        }
        self.raw().sent(packed)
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
    frame: Arc<Frame>,
    view: ScreenView,
    kept: Option<u64>,
}

impl Picture {
    fn replace(&mut self, revision: u64, frame: Frame, view: ScreenView, kept: Option<u64>) {
        if let Some(old) = &mut self.0
            && revision > old.revision
            && old.kept == kept
            && old.view == view
            && *old.frame == frame
        {
            old.revision = revision;
            return;
        }
        self.0 = Some(Visible {
            since: revision,
            revision,
            frame: Arc::new(frame),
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
    ) -> Result<Snapshot> {
        if seen == Some(revision) {
            return Ok(Snapshot::owned(Screen {
                revision,
                history_rows: rows,
                frame: None,
                view: None,
                kept: terminal.kept().ok(),
                exit_code: None,
            }));
        }
        if rows > 0 {
            let (frame, history_rows, view) = terminal.history(rows)?;
            return Ok(Snapshot::owned(Screen {
                revision,
                history_rows,
                frame: Some(frame),
                view: Some(view),
                kept: terminal.kept().ok(),
                exit_code: None,
            }));
        }
        Ok(self.current(terminal, revision)?.render(seen, viewer))
    }
}

impl Visible {
    fn render(&self, seen: Option<u64>, viewer: bool) -> Snapshot {
        let same = seen.filter(|rev| viewer && (self.since..=self.revision).contains(rev));
        Snapshot {
            live: same.is_none().then(|| Arc::clone(&self.frame)),
            screen: Screen {
                revision: same.unwrap_or(self.revision),
                frame: None,
                view: same.is_none().then(|| self.view.clone()),
                kept: self.kept,
                history_rows: 0,
                exit_code: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Cell, Rgb};

    fn filled(cols: usize, rows: usize) -> Visible {
        let cell = Cell {
            text: "x".into(),
            foreground: Rgb(1, 2, 3),
            background: Rgb::default(),
            style: Default::default(),
            selected: false,
        };
        Visible {
            since: 5,
            revision: 7,
            kept: Some(54),
            frame: Arc::new(Frame {
                rows: vec![vec![cell; cols]; rows],
                cursor: Some((2, 1)),
                background: Rgb::default(),
            }),
            view: ScreenView {
                pastes: true,
                ..ScreenView::default()
            },
        }
    }

    #[test]
    fn packed_viewers_share_live_cells_and_match_owned_screens() -> Result<()> {
        let visible = filled(80, 24);
        for packed in [true, false] {
            let snapshot = visible.render(None, true);
            assert!(snapshot.screen.frame.is_none());
            assert!(std::ptr::eq(
                snapshot.frame().unwrap(),
                visible.frame.as_ref()
            ));
            let sent = snapshot.sent(packed);
            assert_eq!(Arc::strong_count(&visible.frame), 1);
            let expected = visible.render(None, true).raw().sent(packed);
            assert_eq!(serde_json::to_vec(&sent)?, serde_json::to_vec(&expected)?);
            assert_eq!(sent.frame.is_none(), packed);
            let mut history = visible.render(None, false).raw();
            history.history_rows = 10;
            let history = Snapshot::owned(history).sent(packed);
            assert_eq!(history.history_rows, 10);
            assert_eq!(history.frame.is_none(), packed);
        }
        Ok(())
    }

    #[test]
    #[ignore = "Run optimized with --ignored --nocapture to compare viewer encoding costs"]
    fn benchmark_live_viewer_packing() {
        use std::{hint::black_box, time::Instant};
        for (cols, rows) in [(80, 24), (200, 60)] {
            let visible = filled(cols, rows);
            for shared in [false, true] {
                let start = Instant::now();
                for _ in 0..200 {
                    let snapshot = black_box(&visible).render(None, true);
                    black_box(if shared {
                        snapshot.sent(true)
                    } else {
                        snapshot.raw().sent(true)
                    });
                }
                eprintln!(
                    "{cols}x{rows} shared={shared} averaging {:?} per frame",
                    start.elapsed() / 200
                );
            }
        }
    }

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
            let same = v.render(Some(seen), true).raw();
            assert_eq!(same.revision, seen);
            assert!(same.frame.is_none() && same.view.is_none());
        }
        for (seen, viewer) in [
            (None, true),
            (Some(6), true),
            (Some(7), false),
            (Some(11), true),
        ] {
            let full = v.render(seen, viewer).raw();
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
                    .frame()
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
