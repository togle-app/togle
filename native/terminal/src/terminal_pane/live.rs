//! The connection of a pane to its program: the screen it reads, the keys it
//! sends and the size it asks for.
mod watch;
mod writes;

use anyhow::{Context, Result, bail};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{Frame, Terminal};
use togle_session::{Action, Provider, Reply, Screen, ScreenView, Session, Wheel};

/// The furthest that a pane looks back.
const HISTORY: u32 = 50_000;
/// A phone or another window can type here once nobody did in this one for
/// this long. The next key takes the input back.
const REST: Duration = Duration::from_secs(15);
/// The same while another app is in front.
const REST_BEHIND: Duration = Duration::from_secs(2);

pub(crate) struct Live {
    pub(crate) client: Client,
    endpoint: PathBuf,
    pub(crate) session: u64,
    pub(crate) agent_pid: Option<u32>,
    /// The agent whose own terminal this is.
    agent: Option<Provider>,
    pub(super) output: u64,
    pub(super) revision: Option<u64>,
    watch: Option<watch::Watch>,
    retry_after: Option<Instant>,
    pub(crate) host_screen: bool,
    pub(super) history_rows: u32,
    /// How many rows above the live screen the host still has. An earlier
    /// host does not say it.
    kept: Option<u64>,
    /// The size that this pane asked for.
    pub(crate) grid: Option<(u16, u16)>,
    /// The size of the last screen.
    shown: Option<(u16, u16)>,
    pub(crate) input: Option<u64>,
    /// When someone last typed here.
    typed: Option<Instant>,
    /// Someone goes on with the agent in a terminal of their own.
    pub(crate) handed_back: bool,
    /// Typed words that the program did not take yet.
    outbox: writes::Writes,
    pub(crate) ended: bool,
    /// Comes with each screen of a host that packs them. Such a host also
    /// takes large sizes.
    pub(super) view: Option<ScreenView>,
}

impl Live {
    pub(super) fn connect(endpoint: &Path, session: &Session) -> Result<Self> {
        Ok(Self {
            client: Client::connect(endpoint)?,
            endpoint: endpoint.to_owned(),
            session: session.id,
            agent_pid: (session.agent_item() && session.cli.is_some()).then_some(session.pid),
            agent: session.cli.as_ref().map(|cli| cli.provider),
            output: 0,
            revision: None,
            watch: None,
            retry_after: None,
            host_screen: true,
            history_rows: 0,
            kept: None,
            grid: None,
            shown: None,
            input: None,
            typed: None,
            handed_back: false,
            outbox: writes::Writes::default(),
            ended: false,
            view: None,
        })
    }

    /// Starts over with the same program after the connection ended.
    pub(super) fn reconnect(&mut self) -> Result<()> {
        self.pause_screen();
        self.client = Client::connect(&self.endpoint)?;
        self.output = 0;
        self.revision = None;
        self.retry_after = None;
        self.host_screen = true;
        self.grid = None;
        self.shown = None;
        self.kept = None;
        self.input = None;
        self.typed = None;
        self.outbox.clear();
        self.view = None;
        Ok(())
    }

    /// A hidden pane must not keep asking for frames. A different viewport
    /// must never receive the previous one's in-flight answer.
    pub(crate) fn pause_screen(&mut self) {
        self.watch = None;
    }

    fn viewport(&self) -> watch::View {
        watch::View {
            revision: self.revision,
            history_rows: self.history_rows,
            scrolled: self.view.as_ref().map(|view| view.scrolled),
            previous: None,
        }
    }

    fn change_view(&mut self) {
        self.revision = None;
        if let Some(previous) = self.watch.take() {
            self.watch = previous.replace(self.session, self.viewport());
        }
    }

    fn watch_screen(
        &mut self,
        ctx: &egui::Context,
        active: bool,
        previous: Option<Box<watch::Picture>>,
    ) -> bool {
        if self.retry_after.is_some_and(|after| Instant::now() < after) {
            return false;
        }
        self.watch = watch::Watch::start(
            ctx,
            self.client.endpoint(),
            self.session,
            watch::View {
                previous,
                ..self.viewport()
            },
            active,
        );
        if self.watch.is_none() {
            self.retry_after = Some(Instant::now() + watch::BACKOFF);
        }
        self.watch.is_some()
    }

    /// Returns the screen when it changed.
    pub(super) fn refresh(
        &mut self,
        terminal: &mut Terminal,
        ctx: &egui::Context,
    ) -> Result<Option<Frame>> {
        if self.ended && (!self.host_screen || self.revision.is_some()) {
            return Ok(None);
        }
        if self.host_screen {
            // The first read negotiates support on the pane's own connection.
            // Once a screen is visible, fetch a changed viewport off-thread
            // even when scrolling an exited shell at an unchanged revision.
            if self.watch.is_none()
                && self.revision.is_none()
                && self.shown.is_some()
                && self.watch_screen(ctx, true, None)
            {
                return Ok(None);
            }
            let (ready, previous) = match self.watch.as_ref().map(watch::Watch::update) {
                Some(Err(TryRecvError::Empty)) => return Ok(None),
                Some(Err(TryRecvError::Disconnected)) => {
                    self.retry_after = Some(Instant::now() + watch::BACKOFF);
                    (None, None)
                }
                Some(Ok((screen, previous))) => (Some(screen), previous),
                None => (None, None),
            };
            self.pause_screen();
            // The worker already corrected its own scroll position.
            if let Some(changed) = self.screen(ready.is_none(), ready)? {
                if !self.ended && self.revision.is_some() {
                    self.watch_screen(ctx, changed.is_some() || self.recent_input(), previous);
                }
                return Ok(changed);
            }
            self.host_screen = false;
        }
        let Reply::Output(output) = self.client.call(Action::Read {
            session: self.session,
            after: self.output,
        })?
        else {
            bail!("Could not read terminal output")
        };
        if output.start != self.output {
            bail!("This session exceeded its retained output. A fresh screen is required.");
        }
        self.output = output.next;
        self.end(output.exit_code.is_some());
        terminal.write(&output.bytes);
        if output.bytes.is_empty() {
            return Ok(None);
        }
        terminal.frame().map(Some)
    }

    /// None when the host has no screen of its own.
    fn screen(&mut self, follow: bool, ready: Option<Screen>) -> Result<Option<Option<Frame>>> {
        let mut screen = if let Some(screen) = ready {
            screen
        } else {
            match self.client.call(Action::Screen {
                session: self.session,
                revision: self.revision,
                history_rows: self.history_rows,
                packed: true,
            })? {
                Reply::Screen(screen) => screen,
                Reply::ScreenUnavailable => return Ok(None),
                Reply::Error(error) if error == "Ghostty renderer is busy" => {
                    return Ok(Some(None));
                }
                Reply::Error(error) => bail!("{error}"),
                _ => bail!("Could not read the host terminal screen"),
            }
        };
        self.revision = Some(screen.revision);
        self.history_rows = screen.history_rows;
        self.kept = screen.kept;
        self.end(screen.exit_code.is_some());
        let frame = screen.picture()?;
        if let Some(frame) = &frame {
            let columns = frame.rows.first().map_or(0, Vec::len);
            self.shown = Some((columns as u16, frame.rows.len() as u16));
        }
        let anchored = if follow {
            watch::anchored_rows(self.view.as_ref().map(|view| view.scrolled), &screen)
        } else {
            None
        };
        if let Some(mut view) = screen.view {
            if let Some(agent) = self.agent {
                // A host that counts these lines also knows the wheel.
                let said = self.kept.map(|_| view.wheel);
                view.wheel = Wheel::of_agent(agent, said, view.scrolled);
            }
            self.view = Some(view);
            if let Some(rows) = anchored {
                self.history(rows);
                return self.screen(false, None);
            }
        }
        Ok(Some(frame))
    }

    fn end(&mut self, ended: bool) {
        self.ended = ended;
        if ended {
            self.input = None;
            self.outbox.clear();
        }
    }

    /// Whether the host takes sizes above 150 by 32.
    pub(super) fn large(&self) -> bool {
        self.view.is_some()
    }

    /// Older hosts imply a wheel for some agents, but never imply clicks.
    pub(super) fn reports_mouse(&self) -> bool {
        self.kept.is_some()
            && self.view.as_ref().is_some_and(|view| {
                matches!(
                    view.wheel,
                    Wheel::Mouse | Wheel::MouseBytes | Wheel::Claude | Wheel::Codex
                )
            })
    }

    fn recent_input(&self) -> bool {
        self.typed.is_some_and(|at| at.elapsed() < watch::BURST)
    }

    /// With a watcher there is no frame timer. New output, user input and
    /// the cursor blink wake the window independently.
    pub(super) fn schedule(&self, ctx: &egui::Context) {
        if self.sending() {
            ctx.request_repaint();
        } else if self.watch.is_none() && !self.ended {
            // Earlier hosts and a failed or unavailable read-only client.
            let ms = if self.recent_input() { 10 } else { 40 };
            after(ctx, Duration::from_millis(ms));
        }
    }

    pub(crate) fn release(&mut self) -> Result<()> {
        // An explicit release can be required even before the acquisition
        // sequence is installed, e.g. a legacy agent identity check failed.
        self.input = None;
        self.outbox.clear();
        self.grid = None;
        writes::released(self.client.call(Action::Release {
            session: self.session,
        })?)
    }

    pub(super) fn suspend(&mut self, ctx: Option<&egui::Context>) -> Result<Option<String>> {
        let held = self.input.is_some();
        let report = self
            .outbox
            .hide(&mut self.input, self.session, ctx.is_some(), |action| {
                self.client.call(action)
            });
        if held && self.input.is_none() {
            // Another viewer can give the program its own size from now on.
            self.grid = None;
        }
        if self.sending()
            && let Some(ctx) = ctx
        {
            ctx.request_repaint();
        }
        report
    }

    pub(crate) fn sending(&self) -> bool {
        !self.outbox.is_empty()
    }

    /// Someone types here now. Another window or a terminal can be first.
    pub(super) fn take_keyboard(&mut self) -> Result<()> {
        if self.input.is_none() {
            self.take_input()?;
        }
        self.typed = Some(Instant::now());
        Ok(())
    }

    /// Adds words for the program. Returns a note of the host about them.
    pub(super) fn send(&mut self, words: &str) -> Result<Option<String>> {
        self.outbox.append(words)?;
        self.flush()
    }

    /// Release the lease even if no output or cursor blink wakes this window.
    pub(super) fn rest(&mut self, ctx: &egui::Context) {
        if self.input.is_none() || !self.outbox.is_empty() {
            return;
        }
        let front = ctx.input(|input| input.focused);
        let quiet = if front { REST } else { REST_BEHIND };
        if let Some(at) = self.typed
            && let Some(left) = quiet.checked_sub(at.elapsed())
        {
            after(ctx, left);
            return;
        }
        // The program keeps the size that it has from here.
        let grid = self.grid;
        let _ = self.release();
        self.grid = grid;
    }

    /// Give a paste part of this frame, leaving time for the user to scroll,
    /// resize a split or type in another terminal.
    pub(super) fn flush(&mut self) -> Result<Option<String>> {
        let before = self.input;
        let result = self.outbox.flush(&mut self.input, |sequence, bytes| {
            self.client.call(Action::Input {
                session: self.session,
                sequence,
                bytes: bytes.to_vec(),
            })
        });
        if before != self.input
            && let Some(watch) = &mut self.watch
        {
            watch.input(Instant::now());
        }
        result
    }

    pub(crate) fn finish_agent(&mut self, pid: u32) -> Result<()> {
        if self.sending() {
            bail!("Wait for the paste to finish before ending the agent.");
        }
        let temporary_input = self.input.is_none();
        if temporary_input {
            self.take_input()?;
        }
        let sequence = self
            .input
            .context("Take input on the agent terminal first")?;
        let result = self.client.call(Action::FinishAgent {
            session: self.session,
            pid,
            sequence,
        });
        if matches!(result, Ok(Reply::Queued)) {
            self.input = Some(sequence + 1);
        }
        if temporary_input {
            let _ = self.release();
        }
        match result? {
            Reply::Queued => Ok(()),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not confirm the agent exit"),
        }
    }

    /// Asks once for each size. Another window can choose its own afterwards,
    /// until someone types here again.
    pub(super) fn resize(&mut self, cols: u16, rows: u16) -> Result<bool> {
        if self.handed_back || self.grid == Some((cols, rows)) {
            return Ok(false);
        }
        let first = self.input.is_none();
        self.grid = Some((cols, rows));
        if self.shown == self.grid {
            return Ok(false);
        }
        // Someone else types there now, and keeps their size.
        if first && self.take_input().is_err() {
            self.grid = Some((cols, rows));
            return Ok(false);
        }
        self.grid = Some((cols, rows));
        match self.client.call(Action::Resize {
            session: self.session,
            cols,
            rows,
        })? {
            Reply::Ok => {
                self.change_view();
                Ok(true)
            }
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not resize the terminal"),
        }
    }

    /// How many rows above the live screen can be read. For an earlier host
    /// these are all that scrolled out.
    pub(super) fn above(&self) -> Option<u64> {
        let scrolled = self.view.as_ref()?.scrolled;
        Some(self.kept.unwrap_or(scrolled))
    }

    pub(super) fn history(&mut self, rows: u32) {
        let rows = rows.min(HISTORY);
        if self.history_rows != rows {
            self.history_rows = rows;
            self.change_view();
        }
    }

    /// The line at the top of a pane that looks back, counted from the first.
    pub(super) fn top_line(&self) -> Option<u64> {
        let view = self.view.as_ref()?;
        let back = u64::from(self.history_rows);
        (back > 0).then(|| view.scrolled.saturating_sub(back))
    }

    /// Looks back to a line again, as far as the program printed it.
    pub(super) fn look_back_to(&mut self, line: u64) {
        if let Some(view) = &self.view {
            let back = view.scrolled.saturating_sub(line).min(u64::from(HISTORY));
            self.history(back as u32);
        }
    }

    pub(crate) fn stop(&mut self) -> Result<()> {
        let temporary_input = self.input.is_none();
        if temporary_input {
            self.take_input()?;
        }
        let result = match self.client.call(Action::Stop {
            session: self.session,
        }) {
            Ok(Reply::Ok) => Ok(()),
            Ok(Reply::Error(error)) => Err(anyhow::anyhow!("{error}")),
            Ok(_) => Err(anyhow::anyhow!("Could not close the shell pane")),
            Err(error) => Err(error.into()),
        };
        if temporary_input && result.is_err() {
            let _ = self.release();
        }
        result
    }
}

/// egui subtracts the predicted frame duration. Keep a short poll or the
/// last few milliseconds of the lease from becoming a busy redraw loop.
pub(crate) fn after(ctx: &egui::Context, wait: Duration) {
    let frame =
        ctx.input(|input| Duration::try_from_secs_f32(input.predicted_dt).unwrap_or_default());
    ctx.request_repaint_after(wait.saturating_add(frame));
}
