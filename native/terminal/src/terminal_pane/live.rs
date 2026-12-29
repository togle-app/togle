//! The connection of a pane to its program: the screen it reads, the keys it
//! sends and the size it asks for.
mod reconnect;
mod watch;
mod writer;
mod writes;

use crate::launcher::refresh::MOMENT;
use anyhow::{Result, anyhow, bail};
use eframe::egui;
pub(crate) use reconnect::{connection_lost, host_changing};
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{Frame, Terminal, canvas::after};
use togle_session::{Action, Provider, Reply, Screen, ScreenView, Session, Wheel};
pub(crate) use writer::Order;

pub(super) struct InputNotice {
    pub message: String,
    /// The host refused the lease before a single byte could be delivered.
    pub denied: bool,
}

/// The furthest that a pane looks back.
const HISTORY: u32 = 50_000;
/// A phone or another window can type here once nobody did in this one for
/// this long. The next key takes the input back.
const REST: Duration = Duration::from_secs(15);
/// The same while another app is in front.
const REST_BEHIND: Duration = Duration::from_secs(2);

/// A transient full queue must not permanently pin the old grid, or make
/// an active pane issue another resize on every paint.
#[derive(Clone, Copy)]
struct ResizeRetry {
    size: (u16, u16),
    at: Instant,
    delay: Duration,
}

impl ResizeRetry {
    fn next(previous: Option<Self>, size: (u16, u16), now: Instant) -> Self {
        let delay = previous
            .filter(|retry| retry.size == size)
            .map_or(Duration::from_millis(20), |retry| retry.delay * 2)
            .min(Duration::from_millis(500));
        Self {
            size,
            at: now + delay,
            delay,
        }
    }
}

/// What the host did with an order. A handover comes with its program.
pub(crate) type Told = (Order, Result<Option<PathBuf>>);

pub(crate) struct Live {
    pub(crate) client: writer::Connection,
    serial: u64,
    read_epoch: u64,
    fallback: Option<Box<Reply>>,
    endpoint: PathBuf,
    original: reconnect::Program,
    retry: Option<reconnect::Retry>,
    pub(crate) session: u64,
    pub(crate) agent_pid: Option<u32>,
    /// The agent whose own terminal this is.
    agent: Option<Provider>,
    pub(super) output: u64,
    pub(super) revision: Option<u64>,
    watch: Option<watch::Watch>,
    retry_after: Option<Instant>,
    pub(crate) host_screen: bool,
    /// The user's target can advance while a slower page is being read.
    pub(super) history_rows: u32,
    painted_history: u32,
    resize_retry: Option<ResizeRetry>,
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
    /// What someone asked of the program, and whether that went out.
    order: Option<(Order, bool)>,
    told: Option<Told>,
    pub(crate) ended: bool,
    /// Comes with each screen of a host that packs them. Such a host also
    /// takes large sizes.
    pub(super) view: Option<ScreenView>,
}

impl Live {
    pub(super) fn connect(endpoint: &Path, session: &Session) -> Result<Self> {
        Ok(Self {
            client: Client::connect(endpoint)?.into(),
            serial: 0,
            read_epoch: 0,
            fallback: None,
            endpoint: endpoint.to_owned(),
            original: reconnect::Program::of(session),
            retry: None,
            session: session.id,
            agent_pid: ((session.agent_item() || session.account_agent) && session.cli.is_some())
                .then_some(session.pid),
            agent: session.cli.as_ref().map(|cli| cli.provider),
            output: 0,
            revision: None,
            watch: None,
            retry_after: None,
            host_screen: true,
            history_rows: 0,
            painted_history: 0,
            resize_retry: None,
            kept: None,
            grid: None,
            shown: None,
            input: None,
            typed: None,
            handed_back: false,
            outbox: writes::Writes::default(),
            order: None,
            told: None,
            ended: false,
            view: None,
        })
    }

    /// A hidden pane must not keep asking for frames. A different viewport
    /// must never receive the previous one's in-flight answer.
    pub(crate) fn pause_screen(&mut self) {
        self.discard_read();
        self.watch = None;
    }

    fn viewport(&self) -> watch::View {
        watch::View {
            revision: self.revision,
            history_rows: self.history_rows,
            scrolled: self.view.as_ref().map(|view| view.scrolled),
            previous: None,
            typing: self.recent_input(),
        }
    }

    fn discard_read(&mut self) {
        self.read_epoch = self.read_epoch.wrapping_add(1);
        self.fallback = None;
    }

    fn change_view(&mut self) {
        self.discard_read();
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
            &self.endpoint,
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
                && self.fallback.is_none()
                && !self.client.reading()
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
            let remaining = ready
                .as_ref()
                .and_then(|screen| self.watch.as_ref()?.remaining(self.history_rows, screen));
            self.watch = None;
            // A failed shared reader can mean a full client table. Until
            // it recovers, alternate reads with any queued input batches.
            let follow = ready.is_none();
            let screen = if let Some(screen) = ready {
                Some(screen)
            } else {
                let action = Action::Screen {
                    session: self.session,
                    revision: self.revision,
                    history_rows: self.history_rows,
                    packed: true,
                };
                match self.read(ctx, action)? {
                    Some(Reply::Screen(screen)) => Some(screen),
                    Some(Reply::ScreenUnavailable) => None,
                    Some(Reply::Error(error)) if watch::late(&error) => {
                        return Ok(None);
                    }
                    Some(Reply::Error(error)) => bail!("{error}"),
                    Some(_) => {
                        bail!("Could not read this terminal’s screen. Open the session again.")
                    }
                    None => return Ok(None),
                }
            };
            if let Some(screen) = screen {
                let changed = self.screen(follow, screen)?;
                if let Some(target) = remaining {
                    self.history_rows = target;
                    self.revision = None;
                    if !self.watch_screen(ctx, true, None) {
                        ctx.request_repaint();
                    }
                } else if !self.ended && self.revision.is_some() {
                    self.watch_screen(ctx, changed.is_some() || self.recent_input(), previous);
                }
                return Ok(changed);
            }
            self.host_screen = false;
        }
        let output = match self.read(
            ctx,
            Action::Read {
                session: self.session,
                after: self.output,
            },
        )? {
            None => return Ok(None),
            Some(Reply::Output(output)) => output,
            Some(Reply::Error(error)) => bail!("{error}"),
            _ => bail!("Could not read terminal output"),
        };
        if output.start != self.output {
            bail!("This terminal printed more than Togle keeps. Open the session again.");
        }
        self.output = output.next;
        self.end(output.exit_code.is_some());
        terminal.write(&output.bytes);
        if output.bytes.is_empty() {
            return Ok(None);
        }
        terminal.frame().map(Some)
    }

    // First frame, compatibility and fallback reads all use the original
    // verified connection. Only one read may be in flight for this viewport.
    fn read(&mut self, ctx: &egui::Context, action: Action) -> Result<Option<Reply>> {
        if let Some(reply) = self.fallback.take() {
            return Ok(Some(*reply));
        }
        if !self.writer_busy() {
            let epoch = self.read_epoch;
            self.client.start(ctx, 0, move |client| {
                writer::Done::Read(epoch, client.call(action).map(Box::new))
            })?;
        }
        Ok(None)
    }

    fn screen(&mut self, follow: bool, mut screen: Screen) -> Result<Option<Frame>> {
        self.revision = Some(screen.revision);
        self.history_rows = screen.history_rows;
        self.kept = screen.kept;
        self.end(screen.exit_code.is_some());
        let frame = screen.picture()?;
        if let Some(frame) = &frame {
            self.painted_history = screen.history_rows;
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
                // Queue the correction on the next asynchronous read.
                return Ok(None);
            }
        }
        Ok(frame)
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
        if self.writer_busy() {
            // The worker wakes us on completion.
            return;
        }
        if self.sending() {
            ctx.request_repaint();
        } else if self.watch.is_none() && (!self.ended || self.revision.is_none()) {
            // Earlier hosts and a failed or unavailable read-only client.
            let ms = if self.recent_input() { 10 } else { 40 };
            after(ctx, Duration::from_millis(ms));
        }
    }

    pub(crate) fn release(&mut self) -> Result<()> {
        self.input = None;
        self.outbox.clear();
        self.grid = None;
        if self.writer_busy() {
            // A failed screen invalidates the connection. Drop the returning
            // client so the server releases its lease even on a late receipt.
            self.client.abandon();
            self.lose_order();
            return Ok(());
        }
        writes::released(self.client.call(Action::Release {
            session: self.session,
        })?)
    }

    pub(super) fn suspend(&mut self, ctx: Option<&egui::Context>) -> Result<Option<InputNotice>> {
        let note = if let Some(ctx) = ctx {
            let note = self.collect(ctx)?;
            self.dispatch(ctx)?;
            note
        } else {
            None
        };
        if !self.sending() && self.input.is_some() {
            self.grid = None;
            self.outbox
                .hide(&mut self.input, self.session, false, |action| {
                    self.client.call(action)
                })?;
        }
        Ok(note)
    }

    fn writer_busy(&self) -> bool {
        self.client.busy()
    }

    pub(crate) fn pending_input(&self) -> bool {
        self.client.sending > 0 || !self.outbox.is_empty()
    }

    pub(crate) fn sending(&self) -> bool {
        self.writer_busy() || self.pending_input()
    }

    pub(super) fn preview_serial(&self) -> Option<u64> {
        (self.input.is_some() || self.pending_input()).then_some(self.serial)
    }

    pub(super) fn queue_serial(&self) -> u64 {
        self.serial
    }

    pub(super) fn send(&mut self, ctx: &egui::Context, words: &str) -> Result<()> {
        self.outbox.enqueue(words, self.client.sending)?;
        self.serial = self.serial.wrapping_add(1);
        self.typed = Some(Instant::now());
        self.dispatch(ctx)
    }

    pub(super) fn dispatch(&mut self, ctx: &egui::Context) -> Result<()> {
        if self.writer_busy() || self.outbox.is_empty() || self.ended {
            return Ok(());
        }
        let (session, pid, input) = (self.session, self.agent_pid, self.input);
        let batch = std::mem::take(&mut self.outbox);
        self.client.start(ctx, batch.len(), move |client| {
            writer::write(client, session, pid, input, batch)
        })?;
        if let Some(watch) = &mut self.watch {
            watch.input(Instant::now());
        }
        Ok(())
    }

    /// Release the lease even if no output or cursor blink wakes this window.
    pub(super) fn rest(&mut self, ctx: &egui::Context) {
        if self.input.is_none() || self.sending() {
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
        self.lend();
    }

    /// Gives the input away. The program keeps the size that it has from
    /// here. Returns false while the connection is busy.
    pub(super) fn lend(&mut self) -> bool {
        if self.input.is_none() {
            return !self.pending_input();
        }
        if self.sending() {
            return false;
        }
        let grid = self.grid;
        let _ = self.release();
        self.grid = grid;
        true
    }

    /// Restore the connection before dispatching anything accepted while it
    /// was on the worker. A failed batch invalidates every dependent suffix.
    pub(super) fn collect(&mut self, ctx: &egui::Context) -> Result<Option<InputNotice>> {
        self.collect_within(Duration::ZERO, ctx)
    }

    fn collect_within(
        &mut self,
        left: Duration,
        ctx: &egui::Context,
    ) -> Result<Option<InputNotice>> {
        let note = self.take_done(left);
        if note.is_err() {
            self.lose_order();
        }
        // An order waits while a read has the connection.
        self.start_order(ctx);
        note
    }

    /// Asks something of the program. A quick host has done it in this frame.
    /// A second press changes nothing while the first one is on its way.
    pub(crate) fn order(&mut self, ctx: &egui::Context, order: Order) -> Result<()> {
        if self.order.is_some() {
            return Ok(());
        }
        if self.pending_input() {
            bail!("{}", order.waits_for_keys());
        }
        self.order = Some((order, false));
        self.start_order(ctx);
        let until = Instant::now() + MOMENT;
        while self.order.is_some() {
            let left = until.saturating_duration_since(Instant::now());
            // A connection that broke says so on the pane as well.
            if self.collect_within(left, ctx).is_err() || left.is_zero() {
                break;
            }
        }
        Ok(())
    }

    /// The order that has no answer yet.
    pub(crate) fn ordered(&self) -> Option<Order> {
        self.order.map(|(order, _)| order)
    }

    /// What came of the last order, once.
    pub(crate) fn told(&mut self) -> Option<Told> {
        self.told.take()
    }

    fn start_order(&mut self, ctx: &egui::Context) {
        let Some((order, false)) = self.order else {
            return;
        };
        if self.writer_busy() {
            return;
        }
        self.order = Some((order, true));
        let (session, pid, input) = (self.session, self.agent_pid, self.input);
        let started = self.client.start(ctx, 0, move |client| {
            writer::carry_out(client, session, pid, input, order)
        });
        if started.is_err() {
            self.lose_order();
        }
    }

    /// The connection is gone, and with it the answer.
    fn lose_order(&mut self) {
        if let Some((order, _)) = self.order.take() {
            self.told = Some((order, Err(anyhow!("{}", order.unconfirmed()))));
        }
    }

    fn take_done(&mut self, left: Duration) -> Result<Option<InputNotice>> {
        let mut note = None;
        let done = self.client.poll(left)?;
        let denied = matches!(done, Some(writer::Done::Denied(_)));
        match done {
            Some(writer::Done::Input(Ok((sequence, notice)))) if !self.ended => {
                // A temporary input lease can have followed a remote writer.
                // Retry our own size only after keys were actually accepted.
                if self.input.is_none() || (notice.is_none() && self.grid != self.shown) {
                    self.grid = None;
                }
                self.input = Some(sequence);
                self.handed_back = false;
                note = notice;
                if let Some(watch) = &mut self.watch {
                    watch.input(Instant::now());
                }
            }
            Some(writer::Done::Denied(error) | writer::Done::Input(Err(error))) => {
                self.input = None;
                self.outbox.clear();
                self.grid = None;
                if error.is::<std::io::Error>() {
                    return Err(error);
                }
                note = Some(error.to_string());
            }
            Some(writer::Done::Ordered(result, input)) => {
                let Some((order, _)) = self.order.take() else {
                    return Ok(None);
                };
                let keeps = self.input.is_some() && input.is_some();
                if !keeps && order != Order::Type {
                    self.grid = None;
                }
                self.input = input.filter(|_| !self.ended);
                if result.is_ok() {
                    self.handed_back = match order {
                        Order::HandBack(_) => true,
                        Order::Type => self.handed_back,
                        Order::Finish(_) | Order::Stop => false,
                    };
                }
                self.told = Some((order, result));
            }
            Some(writer::Done::Read(epoch, result)) => {
                let reply = result?;
                if epoch == self.read_epoch {
                    self.fallback = Some(reply);
                }
            }
            _ => {}
        }
        Ok(note.map(|message| InputNotice { message, denied }))
    }

    /// Explicitly fits the shared PTY to this local pane, clearing any paired
    /// desktop grid preference.
    pub(super) fn fit(&mut self, cols: u16, rows: u16, ctx: &egui::Context) -> Result<bool> {
        self.resize_inner(cols, rows, true, ctx)
    }

    /// Asks once for each size. Another window can choose its own afterwards,
    /// until someone types here again.
    pub(super) fn resize(&mut self, cols: u16, rows: u16, ctx: &egui::Context) -> Result<bool> {
        self.resize_inner(cols, rows, false, ctx)
    }

    fn resize_inner(
        &mut self,
        cols: u16,
        rows: u16,
        force: bool,
        ctx: &egui::Context,
    ) -> Result<bool> {
        if self.writer_busy() || (force && self.ended) {
            return Ok(false);
        }
        let size = (cols, rows);
        if self.resize_retry.is_some_and(|retry| retry.size != size) {
            self.resize_retry = None;
        }
        if self.handed_back || (!force && self.grid == Some(size)) {
            return Ok(false);
        }
        if !force
            && let Some(wait) = self
                .resize_retry
                .and_then(|retry| retry.at.checked_duration_since(Instant::now()))
        {
            after(ctx, wait);
            return Ok(false);
        }
        let first = self.input.is_none();
        if self.shown == Some(size) {
            self.resize_retry = None;
            self.grid = Some(size);
            return Ok(false);
        }
        // Someone else types there now, and keeps their size.
        if first && self.take_input().is_err() {
            self.resize_retry = None;
            self.grid = Some(size);
            return Ok(false);
        }
        // An ambiguous transport failure must not be retried. Only a full
        // renderer queue says for certain that the size wasn't applied.
        let previous = self.resize_retry.take();
        self.grid = Some(size);
        match self.client.call(Action::Resize {
            session: self.session,
            cols,
            rows,
            force,
        })? {
            Reply::Ok => {
                self.change_view();
                Ok(true)
            }
            Reply::Error(error) if error == "Ghostty renderer is busy" => {
                let now = Instant::now();
                let retry = ResizeRetry::next(previous, size, now);
                self.grid = None;
                self.resize_retry = Some(retry);
                after(ctx, retry.at - now);
                Ok(false)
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

    /// How many rows back the last screen from the host is.
    pub(super) fn shown(&self) -> u32 {
        self.painted_history
    }

    pub(super) fn history(&mut self, rows: u32) {
        let rows = rows.min(HISTORY);
        if self.history_rows != rows {
            self.history_rows = rows;
            if self.revision.is_none()
                && self
                    .watch
                    .as_ref()
                    .is_some_and(|watch| watch.progresses(self.painted_history, rows))
            {
                return;
            }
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
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[test]
fn transient_resize_pressure_backs_off_and_a_new_target_starts_fresh() {
    let now = Instant::now();
    let mut previous = None;
    for ms in [20, 40, 80, 160, 320, 500, 500] {
        let retry = ResizeRetry::next(previous, (91, 23), now);
        assert_eq!(retry.at - now, Duration::from_millis(ms));
        previous = Some(retry);
    }
    let changed = ResizeRetry::next(previous, (92, 23), now);
    assert_eq!(changed.at - now, Duration::from_millis(20));
}
