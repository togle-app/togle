use crate::shell_help::ShellHelp;
use crate::terminal_layout::PaneId;
use crate::terminal_pane::{Files, Look, Screen, connection_lost, latest_above, piece};
use eframe::egui;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    Frame,
    ahead::Ahead,
    canvas,
    pages::{session::Waits, terminal::Connection},
    ui::SessionStatus,
};
use togle_session::{
    Action, AgentStatus, PairedTerminalRequest, PairedTerminalScreen, PairedTerminalView, Provider,
    Reply, ScreenView, Wheel, stands_still,
};

mod decode;
mod help;
mod history;
mod line;
mod live;
mod panes;
mod restore;
mod typed;
pub(super) use line::Line;
pub(super) use restore::PaneLayout;

const REFRESH: Duration = Duration::from_millis(550);
const HIDDEN_REFRESH: Duration = Duration::from_secs(4);
/// An older host answers keys before the program shows them. The window
/// looks again after these times and then goes on as before.
const ECHOES: [Duration; 4] = [
    Duration::from_millis(30),
    Duration::from_millis(60),
    Duration::from_millis(120),
    Duration::from_millis(250),
];
/// How often to look for an answer, at first and later.
const SOON: Duration = Duration::from_millis(16);
const LATER: Duration = Duration::from_millis(100);
/// An answer that takes longer than this is slow.
const SLOW: Duration = Duration::from_secs(1);
/// The most lines that one can read back.
const BACK: u64 = 50_000;
/// The most words that wait for the way to another device.
const PASTE: usize = 65_536;
const ATTACH: &str = "Couldn’t attach files.";

/// A departing pane may never be displayed again. Keep only a flag in the
/// window so the next visible paired terminal can warn about unconfirmed input.
fn interrupted_input() -> egui::Id {
    egui::Id::new("paired-terminal-interrupted-input")
}

/// Last known paired desktop pane dimensions so switching sessions opens at
/// the final grid size immediately without a tiny-box flash or resize blink.
fn paired_pane_size_id() -> egui::Id {
    egui::Id::new("paired-desktop-pane-size")
}

pub(super) trait TerminalClient {
    fn generation(&self) -> u64;
    fn call(&mut self, action: Action) -> std::io::Result<Reply>;
    /// The window to draw again when something comes.
    fn wakes(&mut self, _ctx: &egui::Context) {}
    /// Something came that no pane has taken yet.
    fn arrived(&self, _handle: u64) -> bool {
        false
    }
    /// Keys of this terminal are still on their way to the host.
    fn sending(&self, _handle: u64) -> bool {
        false
    }
    /// After a loss, the keys that the host never took, or why nobody may
    /// send them again.
    fn unsent(&mut self, _handle: u64) -> Result<String, String> {
        Ok(String::new())
    }
}

struct Session<'a> {
    ghostty: &'a Path,
    device: &'a str,
    task: &'a str,
    visible: bool,
}

#[derive(Default)]
pub(super) struct Terminals {
    /// The agent whose terminals these are.
    pub(super) agent: Option<Provider>,
    /// The computer they run on, and what it calls their agent.
    pub(super) computer: String,
    pub(super) program: String,
    /// What stands beside the shells.
    pub(super) help: ShellHelp,
    /// Someone wants the output of the shell with this number for the agent.
    pub(super) asked: Option<u64>,
    /// What the agent waits for, above all of them.
    pub(super) waits: Option<Waits>,
    /// Someone pressed the button there.
    pub(super) answers: bool,
    layout: panes::Layout,
    restore: Option<PaneLayout>,
    panes: BTreeMap<Option<String>, Pane>,
}

#[derive(Default)]
struct Pane {
    decoder: decode::Decoder,
    usage: Option<togle_session::Usage>,
    /// The agent whose own terminal this is.
    agent: Option<Provider>,
    /// A new report about the agent leading this group, even in a split.
    status: Option<AgentStatus>,
    number: Option<u64>,
    token: Option<String>,
    read_only: bool,
    edit: Option<PairedTerminalRequest>,
    added: Option<String>,
    focus: bool,
    title: String,
    handle: Option<u64>,
    live: live::Live,
    ticket: Option<u64>,
    /// When the window asked for what the ticket brings.
    asked: Option<Instant>,
    /// How often it looked for the echo of the last keys.
    echo: Option<usize>,
    screen: Screen,
    /// The picture came over an earlier connection. It only stands there
    /// until the next one is ready.
    earlier: bool,
    /// The columns and rows that fill the pane.
    size: Option<(u16, u16)>,
    /// The initial size sent with `OpenPairedTerminal`, if any.
    opening_size: Option<(u16, u16)>,
    /// The last pane size reported to the host via `Fit`.
    reported_size: Option<(u16, u16)>,
    /// Whether the currently in-flight ticket is a `Fit` report.
    editing_fit: bool,
    next_poll: Option<Instant>,
    history: u32,
    /// How many lines the program had printed when these rows were counted.
    printed: u64,
    /// The rows of the last request, counted at that time.
    asked_rows: u32,
    /// How many rows above the live screen can be read, where the host says so.
    above: Option<u64>,
    /// The position requested by the outstanding history ticket, relative
    /// to the screen the user is still reading.
    seeking: Option<u32>,
    /// The newest position chosen since that request.
    scroll: Option<u32>,
    input: String,
    /// What the screen shows of the typed words before the other device does.
    ahead: Ahead,
    /// How many bytes of `input` are in there.
    told: usize,
    writing: bool,
    /// The other device takes files for its programs.
    takes_files: bool,
    /// The other device accepts click-to-fit resize requests.
    can_fit: bool,
    /// This is a shell, and the other device answers questions about it.
    helps: bool,
    /// The questions that it has not answered yet.
    asks: Vec<help::Asking>,
    /// How many pictures of the terminal came.
    drawn: u64,
    /// Files that wait for the way there.
    files: Option<Files>,
    /// Files on their way. If input is revoked we still collect the
    /// response to release the ticket, but never paste the result.
    upload: Option<(u64, Option<String>)>,
    fault: Option<String>,
    /// A failed open is retried only while this terminal is visible.
    reopen: Option<(Instant, Duration)>,
}

impl Terminals {
    /// Only the primary lease orders status reports for the group. A sibling
    /// shell can carry the same report on a slower, independent connection.
    pub(super) fn take_status(&mut self) -> Option<AgentStatus> {
        self.panes.get_mut(&None)?.status.take()
    }

    pub fn input_pending(&self) -> bool {
        self.panes.values().any(|pane| {
            pane.writing
                || pane.live.sending
                || pane.edit.is_some()
                || pane.screen.busy()
                || !pane.input.is_empty()
                || pane.files.is_some()
                || pane.upload.is_some()
        })
    }

    #[cfg(test)]
    pub(super) fn pending_input(&mut self, handle: u64, text: &str) {
        self.panes.insert(
            Some("sibling".into()),
            Pane {
                handle: Some(handle),
                input: text.to_owned(),
                ..Default::default()
            },
        );
    }

    /// A delayed open also needs to finish so its new lease can be released.
    pub(super) fn needs_drain(&self) -> bool {
        self.panes.values().any(Pane::needs_drain)
    }

    /// Only finish previously submitted operations and already committed keys.
    /// Do not open a pane, adopt a sibling or request a new screen on departure.
    pub(super) fn drain(
        &mut self,
        ctx: &egui::Context,
        client: &mut impl TerminalClient,
        ghostty: &Path,
        device: &str,
        task: &str,
    ) {
        let session = Session {
            ghostty,
            device,
            task,
            visible: false,
        };
        for (key, pane) in &mut self.panes {
            let sending = pane.writing || pane.live.sending || !pane.input.is_empty();
            if pane.needs_drain() && (pane.handle.is_some() || pane.ticket.is_some()) {
                pane.scroll = None;
                if !pane.input.is_empty() {
                    // The program only takes words at its newest line.
                    if pane.live.on && pane.live.newest.is_some() {
                        pane.seek(0);
                    } else {
                        pane.history = 0;
                    }
                }
                pane.update(ctx, client, &session, key.as_deref());
            }
            let disconnected = pane.handle.is_none() && pane.ticket.is_none();
            if sending && disconnected {
                // A lost lease, partial paste or missing receipt is terminal
                // here. Never open a new lease or replay a suffix on departure.
                ctx.data_mut(|data| data.insert_temp(interrupted_input(), true));
                ctx.request_repaint();
            }
            if !pane.needs_drain() || disconnected {
                pane.rest(client);
            }
        }
    }

    /// Keys that someone just typed do not wait for the next frame.
    pub(super) fn send_keys(&mut self, client: &mut impl TerminalClient) {
        for pane in self.panes.values_mut() {
            pane.send_keys(client);
        }
    }

    /// Someone still chooses files for one of them.
    pub(super) fn chooses(&self) -> bool {
        self.panes.values().any(|pane| pane.screen.chooses())
    }

    /// This window still has a way to the programs.
    pub(super) fn connected(&self) -> bool {
        self.panes.values().any(|pane| pane.handle.is_some())
    }

    /// Another agent is in front. A phone can type here now.
    pub(super) fn rest(&mut self, client: &mut impl TerminalClient) {
        for pane in self.panes.values_mut() {
            pane.rest(client);
        }
    }

    pub fn close(&mut self, client: &mut impl TerminalClient) {
        self.restore = None;
        self.help = ShellHelp::default();
        self.asked = None;
        self.layout = panes::Layout::default();
        for (_, mut pane) in std::mem::take(&mut self.panes) {
            pane.close(client);
        }
    }

    pub fn update(
        &mut self,
        ctx: &egui::Context,
        client: &mut impl TerminalClient,
        ghostty: &Path,
        device: &str,
        task: &str,
        visible: bool,
    ) {
        if !visible && self.panes.is_empty() {
            return;
        }
        let mut session = Session {
            ghostty,
            device,
            task,
            visible,
        };
        let primary = self.panes.entry(None).or_insert_with(|| Pane {
            title: "Terminal".into(),
            ..Pane::default()
        });
        primary.agent = self.agent;
        // The primary discovers the siblings, including a restored zoomed
        // shell. After opening, hidden splits shouldn't dictate the PTY size.
        session.visible = visible
            && (primary.handle.is_none()
                || self.layout.zoom.is_none_or(|id| id == PaneId::Primary));
        let discovered = primary.update(ctx, client, &session, None);
        let added = primary.added.take();
        if primary.fault.is_some() && primary.handle.is_none() {
            self.panes.retain(|id, pane| {
                if id.is_some() {
                    pane.close(client);
                }
                id.is_none()
            });
            self.arrange(None);
            return;
        }
        if let Some(view) = discovered {
            self.panes.retain(|id, pane| {
                let keep = id
                    .as_ref()
                    .is_none_or(|id| view.iter().any(|remote| remote.id == *id));
                if !keep {
                    pane.close(client);
                }
                keep
            });
            for (index, remote) in view.into_iter().enumerate() {
                let label = match remote.label.as_str() {
                    "" | "Project shell" => format!("Terminal {}", index + 2),
                    _ => remote.label,
                };
                self.panes.entry(Some(remote.id)).or_default().title = label;
            }
            self.arrange(added);
        }
        // The terminal of the agent opens before the ones beside it.
        let open = self.panes[&None].handle.is_some();
        for (id, pane) in &mut self.panes {
            if id.is_some() && (open || pane.handle.is_some() || pane.ticket.is_some()) {
                session.visible = visible
                    && self.layout.zoom.is_none_or(
                        |zoom| matches!(zoom, PaneId::Shell(number) if Some(number) == pane.number),
                    );
                pane.update(ctx, client, &session, id.as_deref());
            }
        }
    }
}

impl Pane {
    fn keys(&self, text: String) -> PairedTerminalRequest {
        let size = self.size.filter(|_| !Wheel::navigation_only(&text));
        PairedTerminalRequest::Input { text, size }
    }

    fn needs_drain(&self) -> bool {
        self.writing
            || self.live.sending
            || self.edit.is_some()
            || !self.input.is_empty()
            || self.files.is_some()
            || self.upload.is_some()
            || (self.handle.is_none() && self.ticket.is_some())
    }

    fn close(&mut self, client: &mut impl TerminalClient) {
        if let Some(handle) = self.handle.take() {
            let _ = client.call(Action::PairedTerminal {
                handle,
                request: PairedTerminalRequest::Close,
            });
        }
        self.ticket = None;
        self.seeking = None;
        self.decoder = decode::Decoder::default();
        self.live.close();
        self.reopen = None;
        self.status = None;
        self.echo = None;
        self.screen.progress_over();
        self.screen.frame = None;
        self.screen.pointer = false;
        self.screen.view.wheel = Wheel::History;
        self.edit = None;
        self.token = None;
        self.read_only = false;
        self.added = None;
        self.focus = false;
        self.writing = false;
        self.screen.stop_typing();
        self.input.clear();
        self.ahead = Ahead::default();
        self.told = 0;
        self.files = None;
        self.can_fit = false;
        self.opening_size = None;
        self.reported_size = None;
        self.editing_fit = false;
        self.helps = false;
        self.asks.clear();
        if self.upload.take().is_some() {
            self.screen.note(
                ATTACH,
                "The terminal disconnected before the paths could be pasted.",
            );
        }
    }

    /// Lets go of the program. What it showed last stays, with the place
    /// that someone read.
    fn rest(&mut self, client: &mut impl TerminalClient) {
        let frame = self.screen.frame.take();
        self.close(client);
        self.screen.frame = frame;
        self.fault = None;
        self.next_poll = None;
        if self.history > 0 {
            self.scroll.get_or_insert(self.history);
        }
    }

    fn fail(&mut self, client: &mut impl TerminalClient, error: String) {
        self.close(client);
        self.fault = Some(error);
    }

    fn update(
        &mut self,
        ctx: &egui::Context,
        client: &mut impl TerminalClient,
        session: &Session<'_>,
        pane: Option<&str>,
    ) -> Option<Vec<togle_session::SharedTerminalPane>> {
        let visible = session.visible;
        if !visible {
            // The old pane still owns keys already committed by the user.
            // Only an IME pre-edit is canceled on losing focus.
            self.screen.stop_typing();
        }
        if let Err(error) = self.collect_picture() {
            self.fail(client, error.to_string());
            return None;
        }
        let found = if self.live.on {
            self.follow(ctx, client, session)
        } else {
            self.upload(ctx, client);
            self.answer(ctx, client);
            None
        };
        if let Some(ticket) = self.ticket {
            match client.call(Action::DeviceRead { ticket }) {
                Ok(Reply::DeviceReadPending) => {
                    let since = self.asked.map_or(SLOW, |at| at.elapsed());
                    if since >= SLOW && self.handle.is_none() && self.screen.frame.is_some() {
                        let text = "You see the last screen that came.";
                        self.screen.progress("Reconnecting…", text);
                    }
                    ctx.request_repaint_after(if since < SLOW { SOON } else { LATER });
                }
                Ok(Reply::PairedTerminal(view)) => {
                    self.ticket = None;
                    self.writing = false;
                    self.editing_fit = false;
                    match self.accept(ctx, session.ghostty, view, false) {
                        Ok(panes) => {
                            if self.edit.is_some()
                                || self.scroll.is_some()
                                || self.live.on
                                || !self.input.is_empty()
                            {
                                ctx.request_repaint();
                            } else {
                                let echo = self.echo.and_then(|echo| ECHOES.get(echo));
                                if let Some(wait) = echo.filter(|_| visible) {
                                    self.next_poll = Some(Instant::now() + *wait);
                                    self.echo = self.echo.map(|echo| echo + 1);
                                }
                                ctx.request_repaint_after(match echo {
                                    _ if !visible => HIDDEN_REFRESH,
                                    Some(wait) => *wait,
                                    None => REFRESH,
                                });
                            }
                            return panes.or(found);
                        }
                        Err(error) => self.fail(client, error.to_string()),
                    }
                }
                Ok(Reply::Error(error)) => {
                    let was_fit = std::mem::take(&mut self.editing_fit);
                    if self.handle.is_some() && error == "The terminal is in use on the host" {
                        self.ticket = None;
                        self.writing = false;
                        if !was_fit {
                            self.screen.told(&error);
                        }
                        ctx.request_repaint();
                        return found;
                    }
                    self.open_failed(ctx, client, error);
                }
                Err(error) if connection_lost(&error) => {
                    self.open_failed(ctx, client, live::LOST.into())
                }
                Err(error) => self.fail(client, error.to_string()),
                _ => self.fail(client, live::LOST.into()),
            }
            return found;
        }
        if self.fault.is_some() {
            return found;
        }
        let action = if let Some(handle) = self.handle {
            let request = if let Some(edit) = self.edit.take() {
                self.editing_fit = matches!(edit, PairedTerminalRequest::Fit { .. });
                self.writing = true;
                edit
            } else if let Some(rows) = self.scroll.take()
                && !(self.live.on && rows > 0 && rows == self.history)
            {
                self.back(rows)
            } else if self.live.on {
                let later = self.next_poll.is_some_and(|at| at > Instant::now());
                if self.history > 0 && self.live.stale && !later {
                    self.live.stale = false;
                    self.back(self.history)
                } else if let Some(rows) = self.further() {
                    self.live.further = true;
                    self.page(rows)
                } else {
                    return found;
                }
            } else if !self.read_only && self.history == 0 && !self.input.is_empty() {
                self.foresee();
                let end = piece(&self.input);
                self.sent(end);
                self.echo = Some(0);
                self.writing = true;
                let text = self.input.drain(..end).collect();
                self.keys(text)
            } else {
                if let Some(wait) = self
                    .next_poll
                    .and_then(|at| at.checked_duration_since(Instant::now()))
                {
                    ctx.request_repaint_after(wait);
                    return None;
                }
                if self.history == 0 {
                    // An older local host would relay this size as a
                    // resize, even for someone merely reading the pane.
                    PairedTerminalRequest::Read { size: None }
                } else {
                    self.back(self.history)
                }
            };
            Action::PairedTerminal { handle, request }
        } else if visible {
            if let Some((at, _)) = self.reopen
                && let Some(left) = at.checked_duration_since(Instant::now())
            {
                canvas::after(ctx, left);
                return found;
            }
            let open_size = self
                .size
                .or_else(|| ctx.data(|d| d.get_temp::<(u16, u16)>(paired_pane_size_id())));
            self.opening_size = open_size;
            Action::OpenPairedTerminal {
                device: session.device.to_owned(),
                task: session.task.to_owned(),
                pane: pane.map(str::to_owned),
                live: true,
                size: open_size,
            }
        } else {
            return found;
        };
        self.next_poll = Some(Instant::now() + if visible { REFRESH } else { HIDDEN_REFRESH });
        match client.call(action) {
            Ok(Reply::DeviceReadTicket(ticket)) => {
                self.ticket = Some(ticket);
                self.asked = Some(Instant::now());
                ctx.request_repaint_after(SOON);
            }
            Ok(Reply::Error(error)) => {
                let was_fit = std::mem::take(&mut self.editing_fit);
                if self.handle.is_some() && error == "The terminal is in use on the host" {
                    self.ticket = None;
                    self.writing = false;
                    if !was_fit {
                        self.screen.told(&error);
                    }
                    ctx.request_repaint();
                    return found;
                }
                self.open_failed(ctx, client, error);
            }
            Err(error) if connection_lost(&error) => {
                self.open_failed(ctx, client, live::LOST.into())
            }
            Err(error) => self.fail(client, error.to_string()),
            _ => self.fail(
                client,
                "The other computer could not open the terminal.".into(),
            ),
        }
        found
    }

    /// Keep moving the scrollbar immediately, even if several wheel events
    /// arrive in the time it takes to fetch one page.
    fn position(&self) -> u32 {
        self.scroll
            .or(self.seeking)
            .or_else(|| self.decoder.target())
            .unwrap_or(self.history)
    }

    fn seek(&mut self, rows: u32) {
        let current = self
            .seeking
            .or_else(|| self.decoder.target())
            .unwrap_or(self.history);
        self.scroll = (rows != current).then_some(rows);
        self.live.up = rows > current || rows == current && self.live.up;
        self.show_known(rows);
    }

    fn move_by(&mut self, rows: i32) {
        self.seek(self.position().saturating_add_signed(rows).min(BACK as u32));
    }

    /// Asks for the lines so many rows up from the ones on the screen. New
    /// lines since then pushed them further.
    fn back(&mut self, rows: u32) -> PairedTerminalRequest {
        self.seeking = Some(rows);
        self.page(rows)
    }

    fn page(&mut self, rows: u32) -> PairedTerminalRequest {
        let shown = self.screen.view.scrolled;
        let newest = self.live.newest.as_ref().map(|screen| screen.scrolled);
        self.printed = newest.unwrap_or(shown).max(shown);
        let more = self.printed - shown;
        let rows = match rows {
            0 => 0,
            rows => u64::from(rows).saturating_add(more).min(BACK) as u32,
        };
        self.asked_rows = rows;
        PairedTerminalRequest::History {
            rows,
            printed: (rows > 0).then_some(self.printed),
            drawing: self.screen.view.drawing.filter(|_| rows > 0),
        }
    }

    /// `pushed` says that the other device sent it without being asked.
    fn accept(
        &mut self,
        ctx: &egui::Context,
        ghostty: &Path,
        view: PairedTerminalView,
        pushed: bool,
    ) -> anyhow::Result<Option<Vec<togle_session::SharedTerminalPane>>> {
        anyhow::ensure!(
            self.handle.is_none_or(|handle| handle == view.handle),
            "The terminal connection changed. Reopen Terminal."
        );
        if !pushed && std::mem::take(&mut self.live.further) {
            if let Some(screen) = view.screen {
                self.decoder
                    .submit_further(ctx, ghostty, Arc::new(screen))?;
            }
            return Ok(None);
        }
        // The first screen is the newest one. Someone reads further back.
        let opens = self.handle.is_none();
        let returns =
            opens && self.screen.frame.is_some() && self.scroll.is_some_and(|rows| rows > 0);
        if opens {
            self.reopen = None;
            self.reported_size = self.opening_size.take();
            self.live.on = view.live;
            self.ahead = Ahead::default();
            self.told = 0;
            self.forget_old_words();
            if !returns {
                // A retained prompt belonged to the previous lease. It
                // cannot authorize preview or clicks on this connection. It
                // stays in sight, and with it the keyboard.
                self.earlier = self.screen.frame.is_some();
            }
            if self.upload.is_none() {
                self.screen.progress_over();
            }
        }
        // Pushed updates are independent of the request. A late page may
        // still carry permissions and acknowledgements, but it must never
        // displace a newer scroll target or a return to the prompt.
        let page = !pushed && self.seeking.take().is_some();
        let redirected = page && self.scroll.is_some();
        // A continued agent has a new handle. A pre-exit edit or page on
        // this handle cannot restore the old input lease or pane controls.
        let before_exit = self.read_only && view.panes.is_some() && !view.master_ended;
        // A page on the way to that target still shows that the wheel works.
        let target = self.scroll.unwrap_or(self.history);
        let passes = redirected
            && self.decoder.target().is_none()
            && view.screen.as_ref().is_some_and(|screen| {
                let (from, to) = (self.history.min(target), self.history.max(target));
                target > 0 && screen.history > from && screen.history < to
            });
        let skip = (!pushed && (std::mem::take(&mut self.live.skip) || redirected && !passes))
            || (before_exit && !page);
        if redirected
            && self.scroll == Some(0)
            && self.decoder.target().unwrap_or(self.history) == 0
        {
            self.scroll = None;
        }
        self.handle = Some(view.handle);
        // A page can also predate the latest list of shells. Applying its
        // list would close newer panes and discard their queued input. Keep
        // explicit change-pane replies, and honor a stopped master at once.
        let controls = !before_exit && (!self.live.on || !page && !skip);
        if controls {
            self.takes_files = view.files;
        }
        if opens {
            self.can_fit = view.can_fit;
        }
        self.helps |= view.shell_help;
        if view.panes.is_some() && view.master_ended {
            self.read_only = true;
        }
        // A history page or a late reply to a key can predate a pushed
        // status. The live stream is authoritative once it has opened.
        if !skip && !page && (opens || pushed || !self.live.on) {
            if let Some(status) = view.agent_status {
                self.status = Some(status);
            } else if view.master_ended {
                self.status = Some(AgentStatus::Stopped);
            }
            if let Some(usage) = view.usage {
                self.usage = Some(usage);
            }
        }
        if view.panes.is_some() && controls {
            self.token = view.pane_token;
            self.added = view.added_pane;
            self.title = if self.read_only || self.token.is_some() {
                "Agent terminal"
            } else {
                "Terminal"
            }
            .to_owned();
            if let Some(error) = view.pane_error {
                self.screen.told(&error);
            }
        }
        if self.read_only
            && (!self.input.is_empty()
                || self.files.is_some()
                || matches!(self.upload, Some((_, Some(_)))))
        {
            self.screen
                .told("The agent exited before the last input could be sent.");
        }
        if self.read_only || view.input_refused {
            self.screen.stop_typing();
            self.ahead.discard_unsent(self.told);
            self.told = 0;
            self.input.clear();
            self.live.partial = false;
            self.files = None;
            if let Some((_, words)) = &mut self.upload {
                *words = None;
            }
        } else if view.input_notice.is_some() {
            self.ahead.clear();
        }
        if let Some(notice) = view.input_notice {
            self.screen.told(&notice);
        }
        let newest = opens || pushed;
        let read = view.taken > self.live.taken;
        self.live.taken = view.taken.max(self.live.taken);
        // A receipt can arrive before its echo. The pixels we already have
        // predate that receipt and cannot say what the host did with the keys.
        if read && (view.screen.is_none() || skip) && self.history == 0 {
            self.receipt(view.still && !skip);
        }
        if let Some(screen) = view.screen.filter(|_| !skip) {
            let screen = Arc::new(screen);
            if pushed && self.position() > 0 && stands_still(self.screen.view.drawing) {
                // Someone reads in a drawing, and nothing moves there.
            } else if pushed && self.position() > 0 {
                // Someone reads further back. The rows there stay in place.
                let size = (usize::from(screen.cols), usize::from(screen.rows));
                self.live.pages.pushed(size, screen.scrolled);
                self.above = screen
                    .kept
                    .or_else(|| (screen.scrolled > 0).then_some(screen.scrolled));
                self.live.stale = true;
            } else if !returns {
                let more = screen.scrolled.saturating_sub(self.printed);
                let reads = (self.history > 0 || self.live.on) && screen.history > 0;
                // A host that counts them itself already sent the right rows.
                let exact = u64::from(self.asked_rows).saturating_add(more).min(BACK);
                let reads = reads && !(page && u64::from(screen.history) == exact);
                if reads && self.screen.frame.is_some() && more > 0 {
                    // New lines push the ones a person reads further back.
                    let back = u64::from(screen.history).saturating_add(more);
                    self.scroll.get_or_insert(back.min(BACK) as u32);
                }
                self.decoder.submit(ctx, ghostty, screen.clone())?;
            }
            if self.live.on && newest {
                self.live.newest = Some(screen);
            }
        }
        self.foresee();
        Ok(view.panes.filter(|_| controls))
    }

    fn display(&mut self, screen: &PairedTerminalScreen, picture: decode::Picture) {
        let frame = picture.frame;
        // Hosts that count these lines also know the wheel.
        let said = screen.kept.map(|_| screen.wheel);
        let wheel = |agent| Wheel::of_agent(agent, said, screen.scrolled);
        let view = ScreenView {
            cursor: picture.cursor,
            pastes: picture.pastes,
            scrolled: screen.scrolled,
            drawing: screen.drawing,
            clicks: screen.clicks,
            wheel: if screen.history == 0 {
                self.agent.map_or(screen.wheel, wheel)
            } else {
                Wheel::History
            },
            marks: screen.marks.clone(),
            ..ScreenView::default()
        };
        let size = |frame: &Frame| (frame.rows.first().map_or(0, Vec::len), frame.rows.len());
        // Only an edit still visible on the live screen can survive a
        // resize. Ahead verifies the new prompt and rebuilds its row there.
        if self.history > 0
            || self.screen.frame.as_ref().is_none_or(|before| {
                size(before) != size(&frame) && self.ahead.line(before, Instant::now()).is_none()
            })
        {
            self.ahead.clear();
        }
        // Only explicit mouse tracking from a live screen permits clicks.
        // Older agent hosts can infer wheel handling, never mouse input.
        let clicks = screen.clicks.or(said);
        self.screen.pointer = screen.history == 0
            && clicks.is_some_and(|w| matches!(w, Wheel::Mouse | Wheel::MouseBytes));
        if screen.kept.is_some() {
            self.remember_page(screen.history, &frame, &view);
        } else {
            self.live.pages.clear();
        }
        self.screen.set(frame, view);
        self.drawn += 1;
        self.earlier = false;
        self.history = screen.history;
        self.printed = screen.scrolled;
        self.above = screen
            .kept
            .or_else(|| (screen.scrolled > 0).then_some(screen.scrolled));
        self.real(screen.taken);
        self.foresee();
    }

    fn show(&mut self, ui: &mut egui::Ui, quiet: bool, keys_taken: &mut bool) -> bool {
        let pane = ui.available_rect_before_wrap();
        if let Some(fault) = &self.fault {
            // The line above the terminals says it for the agent.
            let own = self.number.is_some();
            let banner = own.then_some((fault.as_str(), Some("Reconnect Terminal")));
            if self.screen.notes(ui, pane, banner) {
                self.fault = None;
                self.next_poll = None;
                ui.ctx().request_repaint();
            }
            return false;
        }
        if self.screen.frame.is_none() {
            let colors = togle_native_terminal::theme::palette(ui.visuals());
            let words = match self.screen.waiting() {
                Some(waits) => format!("Opening the screen… {waits}"),
                None => "Opening the screen…".to_owned(),
            };
            let words = egui::RichText::new(words).color(colors.muted);
            ui.centered_and_justified(|ui| ui.label(words));
            self.screen.notes(ui, pane, None);
            return false;
        }
        // An earlier row is only a picture of what the program printed.
        let live = self.history == 0 && self.position() == 0;
        let look = Look {
            title: &self.title,
            fit: true,
            follows: true,
            writable: !self.read_only && (self.handle.is_some() || self.returns()),
            back: self.position(),
            shown: self.history,
            above: self.above,
            focus: std::mem::take(&mut self.focus),
            quiet,
            keys_taken: *keys_taken,
            files: Some(self.attaches()),
            away: true,
            uploads: self.files.is_some() || matches!(self.upload, Some((_, Some(_)))),
        };
        let (mut row, changes) = self.ahead();
        let screen = &mut self.screen;
        // A predicted row is only for display. It can't place a program
        // click until the host has confirmed the cells under the pointer.
        let pointer = screen.pointer;
        screen.pointer &= row.is_none() && live && self.handle.is_some() && !self.earlier;
        row.iter_mut().for_each(|row| row.swap(&mut screen.frame));
        let touched = screen.show_with_preview(ui, &look, row.as_ref().map(|row| row.place));
        row.iter_mut().for_each(|row| row.swap(&mut screen.frame));
        screen.pointer = pointer;
        if let Some(time) = changes {
            ui.ctx().request_repaint_after(time);
        }
        let response = touched.response;
        if response.clicked() {
            response.request_focus();
        }
        // A keystroke can arrive while this pane is still settling. The
        // program sees no later size-only update, so measure it now too.
        if touched.rests || !touched.words.is_empty() {
            let grid = egui::UiBuilder::new().max_rect(touched.room);
            let size = canvas::fit(&ui.new_child(grid), true);
            self.size = Some(size);
            ui.ctx()
                .data_mut(|d| d.insert_temp(paired_pane_size_id(), size));
            if touched.rests
                && self.can_fit
                && !self.read_only
                && self.history == 0
                && self.handle.is_some()
                && self.edit.is_none()
                && self.ticket.is_none()
                && self.reported_size != Some(size)
            {
                self.reported_size = Some(size);
                self.edit = Some(PairedTerminalRequest::Fit { size });
                ui.ctx().request_repaint();
            }
        }
        *keys_taken |= !look.focus && response.has_focus();
        if touched.scroll != 0 && self.input.is_empty() {
            self.move_by(touched.scroll);
            ui.ctx().request_repaint();
        }
        if touched.takes_back {
            // The files can arrive there, but nothing goes to the prompt.
            self.files = None;
            if let Some((_, words)) = &mut self.upload
                && words.take().is_some()
            {
                self.screen.progress_over();
            }
        }
        let words = touched.words + &touched.turns;
        self.write(ui.ctx(), &words);
        if !words.is_empty() {
            self.draw_again(ui.ctx(), row.as_ref());
        }
        if let Some(files) = touched.files {
            self.attach(files);
            if !touched.elsewhere {
                response.request_focus();
            }
            ui.ctx().request_repaint();
        }
        self.screen.notes(ui, pane, None);
        let id = ui.id().with("terminal-latest");
        if (self.position() > 0 || self.screen.scrolled_away())
            && latest_above(ui, pane, id, self.screen.dock_height())
        {
            self.seek(0);
            self.screen.jump_to_latest();
            response.request_focus();
            ui.ctx().request_repaint();
        }
        response.has_focus()
    }

    /// Files can go to the program now.
    fn attaches(&self) -> bool {
        // An earlier row is only a picture of what the program printed.
        let live = self.history == 0 && self.position() == 0;
        self.takes_files
            && live
            && self.handle.is_some()
            && !self.read_only
            && self.upload.is_none()
    }

    /// How it is, for the line below its screen.
    fn connection(&self) -> Connection {
        if self.fault.is_some() {
            return Connection::Offline;
        }
        if self.screen.frame.is_none() || self.earlier {
            return Connection::Opens;
        }
        Connection::Live {
            state: SessionStatus::Idle,
            says: None,
            reads: self.read_only,
        }
    }

    fn attach(&mut self, files: Files) {
        if !self.takes_files {
            let help = "Update the receiving device to attach in Terminal.";
            self.screen.note(ATTACH, help);
        } else if self.handle.is_none() || self.read_only {
            let help = "Wait for the terminal to reconnect.";
            self.screen.note(ATTACH, help);
        } else if self.files.is_none() && self.upload.is_none() {
            self.files = Some(files);
        }
    }

    /// Sends the files and types their paths once they are on the device.
    fn upload(&mut self, ctx: &egui::Context, client: &mut impl TerminalClient) {
        if let Some(handle) = self.handle
            && let Some(Files { paths, words, .. }) = self.files.take()
        {
            let request = PairedTerminalRequest::Files { paths };
            match client.call(Action::PairedTerminal { handle, request }) {
                Ok(Reply::DeviceReadTicket(ticket)) => {
                    self.upload = Some((ticket, Some(words)));
                    let text = "The file paths will appear at the prompt.";
                    self.screen.progress("Uploading files…", text);
                }
                Ok(Reply::Error(error)) => self.screen.note(ATTACH, error),
                _ => {
                    let help = "Wait for the terminal to reconnect.";
                    self.screen.note(ATTACH, help);
                }
            }
        }
        let Some((ticket, _)) = &self.upload else {
            return;
        };
        let reply = client.call(Action::DeviceRead { ticket: *ticket });
        if matches!(reply, Ok(Reply::DeviceReadPending)) {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        self.screen.progress_over();
        let Some((_, Some(words))) = self.upload.take() else {
            return;
        };
        let line = match reply {
            Ok(Reply::PairedTerminalFiles(paths)) => {
                let paths = paths.into_iter().map(Into::into).collect();
                let files = Files {
                    paths,
                    words,
                    pasted: false,
                };
                files.line().map_err(|error| error.to_string())
            }
            Ok(Reply::Error(error)) => Err(error),
            _ => Err("The device did not answer. Try again.".to_owned()),
        };
        match line {
            Ok(line) => {
                let words = togle_native_terminal::keyboard::paste(&line, self.screen.view.pastes);
                self.write(ctx, &words);
            }
            Err(error) => self.screen.note(ATTACH, error),
        }
    }

    /// Words wait here for the way to the other device.
    fn write(&mut self, ctx: &egui::Context, words: &str) {
        if words.is_empty() || self.read_only || (self.handle.is_none() && !self.returns()) {
            return;
        }
        if self.input.len() + words.len() <= PASTE {
            self.input.push_str(words);
            self.seek(0);
            self.screen.jump_to_latest();
            self.foresee();
            ctx.request_repaint();
        } else if words.len() > PASTE {
            self.screen
                .told("The paste is too large. Paste a smaller amount of text.");
        } else {
            self.screen
                .told("Wait for Terminal to finish sending the previous keys.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        enter::{ASKS, UNSENT, Wish},
        made_up_host::{codex_box, drawn},
    };
    use togle_native_terminal::{Cell, Frame, Rgb};

    #[test]
    fn all_paired_panes_draw_and_only_the_focused_pane_buffers_keys() {
        split_input(false);
    }

    #[test]
    fn the_first_click_in_another_split_reaches_its_terminal_before_typing() {
        split_input(true);
    }

    fn split_input(mouse: bool) {
        let pane = |title: &str, marker: &str| {
            let mut pane = Pane {
                title: title.into(),
                handle: Some(5),
                ..Pane::default()
            };
            pane.screen.frame = Some(Frame {
                rows: vec![vec![Cell {
                    text: marker.into(),
                    foreground: Rgb(250, 250, 250),
                    background: Rgb(20, 20, 20),
                    selected: false,
                    style: Default::default(),
                }]],
                background: Rgb(20, 20, 20),
                cursor: Some((0, 0)),
            });
            pane
        };
        let mut group = Terminals {
            panes: BTreeMap::from([
                (None, pane("Primary", "p")),
                (Some("first".into()), pane("First split", "q")),
                (Some("second".into()), pane("Second split", "r")),
            ]),
            ..Terminals::default()
        };
        group.arrange(None);
        let first_id = Some("first".to_owned());
        if mouse {
            let screen = &mut group.panes.get_mut(&first_id).unwrap().screen;
            screen.pointer = true;
            screen.view.wheel = Wheel::Mouse;
        }
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply_desktop(&ctx);
        let mut draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 500.0),
                    )),
                    events,
                    ..egui::RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| group.show(ui, None, &mut Default::default()));
                },
            )
        };
        let output = draw(vec![]);
        let position = |marker| {
            output
                .shapes
                .iter()
                .find_map(|shape| {
                    let egui::Shape::Text(text) = &shape.shape else {
                        return None;
                    };
                    (text.galley.text() == marker).then(|| text.visual_bounding_rect().center())
                })
                .expect("each pane rendered")
        };
        let primary = position("p");
        let first = position("q");
        let second = position("r");
        assert!(first.x > primary.x && second.y > primary.y);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // The first split initially lacks focus. The mouse click must
        // still reach its first cell exactly once without focus leakage.
        for target in [primary, first] {
            draw(vec![
                egui::Event::PointerMoved(target),
                button(target, true),
            ]);
            draw(vec![button(target, false)]);
        }
        draw(vec![egui::Event::Text("hello".into())]);
        let click = if mouse {
            "\x1b[<0;1;1M\x1b[<0;1;1m"
        } else {
            ""
        };
        assert_eq!(group.panes[&first_id].input, format!("{click}hello"));
        assert!(group.panes[&None].input.is_empty());
        assert!(group.panes[&Some("second".into())].input.is_empty());
        assert!(group.input_pending());
        let id = Some("first".into());
        group.panes.get_mut(&id).unwrap().input.clear();
        group.panes.get_mut(&id).unwrap().writing = true;
        assert!(group.input_pending());
        group.panes.get_mut(&id).unwrap().writing = false;
        assert!(!group.input_pending());
    }

    /// A device that answers in a fixed order.
    #[derive(Default)]
    struct Far {
        actions: Vec<Action>,
        replies: Vec<Reply>,
    }

    impl TerminalClient for Far {
        fn generation(&self) -> u64 {
            0
        }
        fn call(&mut self, action: Action) -> std::io::Result<Reply> {
            self.actions.push(action);
            Ok(self.replies.remove(0))
        }
    }

    impl Far {
        fn answers(replies: Vec<Reply>) -> Self {
            Self {
                replies,
                ..Self::default()
            }
        }
    }

    /// A screen with one row, and the cursor behind its words.
    fn says(words: &str) -> Frame {
        let cell = |letter: char| Cell {
            text: letter.to_string(),
            foreground: Rgb(250, 250, 250),
            background: Rgb(20, 20, 20),
            selected: false,
            style: Default::default(),
        };
        Frame {
            rows: vec![words.chars().map(cell).collect()],
            background: Rgb(20, 20, 20),
            cursor: Some((words.len() as u16 - 1, 0)),
        }
    }

    /// The page of an agent, with a shell beside it.
    struct Page {
        ctx: egui::Context,
        group: Terminals,
        wish: Wish,
    }

    impl Page {
        fn new() -> Self {
            let split = |handle| Pane {
                handle: Some(handle),
                ..Pane::default()
            };
            let mut group = Terminals {
                panes: BTreeMap::from([(None, split(5)), (Some("shell".into()), split(6))]),
                ..Terminals::default()
            };
            group.arrange(None);
            let ctx = egui::Context::default();
            togle_native_terminal::theme::apply_desktop(&ctx);
            let mut page = Self {
                ctx,
                group,
                wish: Wish::default(),
            };
            page.draws(Vec::new());
            page
        }

        /// Someone opens the agent, and the page draws it in the next frame.
        fn opens(&mut self) {
            self.wish = Wish::new(&self.ctx);
            self.draws(Vec::new());
        }

        fn draws(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 500.0),
                )),
                events,
                ..egui::RawInput::default()
            };
            self.ctx.clone().run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let place = self.group.place(ui.max_rect());
                    let says = self.wish.follow(ctx, &place);
                    self.group.hears(says);
                    if self.wish.holds() {
                        self.group.go_to_end();
                    }
                    self.group.show(ui, None, &mut self.wish);
                });
            })
        }

        fn types(&mut self, words: &str) {
            self.draws(vec![egui::Event::Text(words.into())]);
        }

        /// All words on the page.
        fn says(&mut self) -> String {
            let shapes = self.draws(Vec::new()).shapes;
            let words = shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            });
            words.collect::<Vec<_>>().join("\n")
        }

        /// The agent or the shell draws this, and the page a few times.
        fn shows(&mut self, shell: bool, frame: Frame) {
            self.pane(shell).screen.frame = Some(frame);
            for _ in 0..3 {
                self.draws(Vec::new());
            }
        }

        fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
            let event = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            };
            self.draws(vec![event(true), event(false)]);
        }

        fn enters(&mut self) {
            self.key(egui::Key::Enter, egui::Modifiers::NONE);
        }

        /// Someone presses the button with these words.
        fn presses(&mut self, words: &str) {
            let shapes = self.draws(Vec::new()).shapes;
            let mut shapes = shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == words => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            });
            let at = shapes.next().expect("the button");
            for pressed in [true, false] {
                let button = egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                self.draws(vec![egui::Event::PointerMoved(at), button]);
            }
        }

        fn pane(&mut self, shell: bool) -> &mut Pane {
            let key = shell.then(|| "shell".to_owned());
            self.group.panes.get_mut(&key).unwrap()
        }

        /// The programs draw their first screens, and the page a few times.
        fn ready(&mut self) {
            for shell in [false, true] {
                self.pane(shell).screen.frame = Some(says("$ "));
            }
            for _ in 0..3 {
                self.draws(Vec::new());
            }
        }

        /// What goes to the agent and to the shell.
        fn input(&mut self) -> [String; 2] {
            [false, true].map(|shell| self.pane(shell).input.clone())
        }
    }

    #[test]
    fn an_input_method_writes_in_a_paired_agent_without_a_cursor() {
        let mut page = Page::new();
        page.opens();
        page.ready();
        let mut frame = codex_box();
        let (x, y) = frame.cursor.take().unwrap();
        frame.rows[usize::from(y)][usize::from(x)].style.flags = togle_session::CellStyle::INVERSE;
        page.shows(false, frame);
        let composes = |page: &mut Page, word: &str| {
            let event = egui::Event::Ime(egui::ImeEvent::Preedit(word.into()));
            let output = page.draws(vec![event]);
            let ime = output.platform_output.ime?;
            let mut shapes = output.shapes.iter();
            let word = shapes.find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == word => Some(shape.clip_rect.min),
                _ => None,
            });
            Some((ime.rect.min, word?))
        };
        let (list, word) = composes(&mut page, "한").expect("the word at its place");
        assert!(list.distance(word) < 1., "{list} {word}");
        assert_eq!(page.input(), ["", ""]);
        page.draws(vec![egui::Event::Ime(egui::ImeEvent::Commit("한".into()))]);
        assert_eq!(page.input(), ["한", ""]);
        page.pane(false).read_only = true;
        page.draws(Vec::new());
        assert_eq!(composes(&mut page, "글"), None);
    }

    #[test]
    fn letters_typed_while_it_opens_reach_only_that_terminal() {
        let mut page = Page::new();
        page.opens();
        page.types("ls");
        page.types(" -a");
        assert_eq!(page.input(), ["", ""]);
        page.ready();
        assert_eq!(page.input(), ["ls -a", ""]);
        page.types("l");
        assert_eq!(page.input(), ["ls -al", ""]);

        // Someone goes to the shell beside it before there is a screen.
        let mut page = Page::new();
        page.opens();
        page.types("ls");
        page.group.layout.current = page.pane(true).view_id();
        page.ready();
        assert_eq!(page.input(), ["", ""]);

        // The device says why the terminal doesn't open.
        let mut page = Page::new();
        page.opens();
        page.types("ls");
        page.pane(false).fault = Some("The folder is gone.".into());
        page.draws(Vec::new());
        page.pane(false).fault = None;
        page.ready();
        assert_eq!(page.input(), ["", ""]);
    }

    #[test]
    fn letters_wait_for_the_new_screen_of_a_terminal_that_opens_again() {
        let mut page = Page::new();
        page.ready();
        // Someone comes back to it. The last screen stands there meanwhile,
        // further back than its end.
        let pane = page.pane(false);
        (pane.handle, pane.history, pane.scroll) = (None, 5, Some(5));
        page.opens();
        page.types("ls");
        assert_eq!(page.group.place(egui::Rect::EVERYTHING).most, 10.);
        assert_eq!(page.pane(false).position(), 0);
        // The device opened it, and its new screen is still on the way.
        let pane = page.pane(false);
        (pane.handle, pane.earlier) = (Some(7), true);
        page.types(" -a");
        page.draws(Vec::new());
        assert_eq!(page.input(), ["", ""]);
        let pane = page.pane(false);
        (pane.earlier, pane.history, pane.scroll) = (false, 0, None);
        page.ready();
        assert_eq!(page.input(), ["ls -a", ""]);
        assert_eq!(page.group.place(egui::Rect::EVERYTHING).most, 30.);
    }

    #[test]
    fn an_agent_gets_early_letters_only_in_its_box() {
        let opens = || {
            let mut page = Page::new();
            page.pane(false).agent = Some(Provider::Codex);
            page.opens();
            page.types("2 menus");
            page
        };
        let mut page = opens();
        page.shows(false, codex_box());
        assert_eq!(page.input(), ["2 menus", ""]);

        // It asks something that nobody has seen.
        let mut page = opens();
        page.shows(false, drawn(&["Which model?", "  1. Large", "› 2. Small|"]));
        assert!(page.says().contains(UNSENT) && page.says().contains(ASKS));
        page.types(" 1");
        page.enters();
        assert_eq!(page.input(), ["", ""]);
        page.types("1");
        assert_eq!(page.input(), ["1", ""]);

        // It has no prompt yet, and can still ask.
        let mut page = opens();
        page.shows(false, drawn(&["Loading the session|"]));
        for _ in 0..90 {
            page.draws(Vec::new());
        }
        assert_eq!(page.input(), ["", ""]);
        assert!(page.says().contains("7 letters wait."));
        page.shows(false, codex_box());
        assert_eq!(page.input(), ["2 menus", ""]);
        assert!(!page.says().contains("letters wait"));
    }

    #[test]
    fn a_shell_that_asks_gets_no_early_letters() {
        for asks in ["Password: ", "Overwrite the file (y/n)? "] {
            let mut page = Page::new();
            page.opens();
            page.types("yes");
            page.shows(false, says(asks));
            assert_eq!(page.input(), ["", ""], "{asks}");
            assert!(page.says().contains(UNSENT));
            // The note is a way into the terminal.
            page.presses(UNSENT);
            page.types("no");
            assert_eq!(page.input(), ["no", ""], "{asks}");
        }
    }

    /// An editor or `less` can be in it by now.
    #[test]
    fn a_shell_that_shows_another_row_after_it_opened_again_gets_nothing() {
        let mut page = Page::new();
        page.ready();
        page.pane(false).handle = None;
        page.opens();
        page.types("dd");
        let pane = page.pane(false);
        (pane.handle, pane.earlier) = (Some(7), true);
        page.draws(Vec::new());
        page.pane(false).earlier = false;
        page.shows(false, says("menu.txt "));
        assert_eq!(page.input(), ["", ""]);
        assert!(page.says().contains(UNSENT));
    }

    #[test]
    fn the_page_says_how_many_letters_wait() {
        let mut page = Page::new();
        page.opens();
        page.types("secret");
        let says = page.says();
        assert!(says.contains("Opening the screen… 6 letters wait."));
        assert!(!says.contains("secret"));
        page.enters();
        page.types("more");
        assert!(page.says().contains(UNSENT), "only one line can wait");
    }

    #[test]
    fn a_button_over_a_terminal_gives_the_keyboard_back() {
        let mut page = Page::new();
        page.ready();
        let pane = page.pane(false);
        (pane.history, pane.above) = (5, Some(5));
        page.presses("Jump to latest");
        page.types("ls");
        assert_eq!(page.input(), ["ls", ""]);

        for shell in [false, true] {
            let mut page = Page::new();
            page.pane(shell).fault = Some("The connection ended.".into());
            page.presses("Reconnect Terminal");
            page.types("ls");
            assert_eq!(page.input(), ["", ""]);
            page.ready();
            let mut expected = ["", ""];
            expected[usize::from(shell)] = "ls";
            assert_eq!(page.input(), expected);
        }
    }

    fn open_pane() -> Pane {
        let mut pane = Pane {
            handle: Some(5),
            takes_files: true,
            ..Pane::default()
        };
        pane.screen.view.pastes = true;
        pane
    }

    #[test]
    fn zoomed_out_splits_keep_their_lease_without_resizing_the_program() {
        let ctx = egui::Context::default();
        let mut group = Terminals::default();
        for (key, handle) in [(None, 5), (Some("shell".to_owned()), 6)] {
            let mut pane = open_pane();
            pane.live.on = true;
            pane.handle = Some(handle);
            pane.size = Some((100, 40));
            group.panes.insert(key, pane);
        }
        group.arrange(None);
        for (zoom, shown, hidden) in [(PaneId::Shell(1), 6, 5), (PaneId::Primary, 5, 6)] {
            group.layout.zoom = Some(zoom);
            let mut far = Far::answers(vec![Reply::DeviceReadPending, Reply::DeviceReadPending]);
            group.update(&ctx, &mut far, Path::new("unused"), "far", "7", true);
            assert_eq!(far.actions.len(), 2);
            for action in far.actions {
                let Action::PairedTerminal {
                    handle,
                    request: PairedTerminalRequest::Follow { size },
                } = action
                else {
                    panic!("a zoom change should only follow the existing leases")
                };
                assert_eq!(
                    (handle, size),
                    if handle == shown {
                        (shown, Some((100, 40)))
                    } else {
                        (hidden, None)
                    }
                );
            }
        }
    }

    fn files() -> Files {
        Files {
            paths: vec!["/here/a.png".into()],
            words: "Look at".into(),
            pasted: true,
        }
    }

    #[test]
    fn the_paths_of_files_come_to_the_prompt_after_the_files_arrived() {
        let ctx = egui::Context::default();
        let mut pane = open_pane();
        pane.attach(files());
        assert!(pane.needs_drain());
        let mut far = Far::answers(vec![
            Reply::DeviceReadTicket(9),
            Reply::DeviceReadPending,
            Reply::PairedTerminalFiles(vec!["/there/my files/a.png".into()]),
        ]);
        pane.upload(&ctx, &mut far);
        // One upload at a time.
        pane.attach(files());
        assert!(pane.files.is_none() && pane.input.is_empty());
        pane.upload(&ctx, &mut far);
        assert!(far.replies.is_empty());
        assert!(matches!(
            &far.actions[..],
            [
                Action::PairedTerminal { handle: 5, request: PairedTerminalRequest::Files { paths } },
                Action::DeviceRead { ticket: 9 },
                Action::DeviceRead { ticket: 9 },
            ] if paths == &files().paths
        ));
        let line = "\x1b[200~Look at \"/there/my files/a.png\" \x1b[201~";
        assert_eq!(pane.input, line);
        assert!(pane.upload.is_none());
    }

    #[test]
    fn a_question_after_a_picture_follows_it_to_the_other_computer() {
        let mut page = Page::new();
        page.opens();
        page.ready();
        let pane = page.pane(false);
        (pane.takes_files, pane.screen.view.pastes) = (true, true);
        let name = "show-2026-12-23T04-05-06-789Z.png";
        let picture = if cfg!(windows) {
            format!("C:\\pictures\\{name}")
        } else {
            format!("/pictures/{name}")
        };
        page.draws(vec![
            egui::Event::Paste(picture),
            egui::Event::Text("what".into()),
        ]);
        page.types(" is this?");
        assert_eq!(page.input(), ["", ""]);
        let mut far = Far::answers(vec![
            Reply::DeviceReadTicket(9),
            Reply::PairedTerminalFiles(vec!["/there/a.png".into()]),
        ]);
        let ctx = page.ctx.clone();
        page.pane(false).upload(&ctx, &mut far);
        page.draws(Vec::new());
        let line = "\x1b[200~/there/a.png \x1b[201~what is this?";
        assert_eq!(page.input(), [line, ""]);
    }

    #[test]
    fn ctrl_c_takes_back_files_on_their_way() {
        let page = || {
            let mut page = Page::new();
            page.opens();
            page.ready();
            let pane = page.pane(false);
            (pane.takes_files, pane.screen.view.pastes) = (true, true);
            page
        };
        let interrupts = |page: &mut Page| {
            page.types("what is this?");
            assert_eq!(page.input(), ["", ""]);
            page.key(egui::Key::C, egui::Modifiers::CTRL);
            page.types("ls");
            page.draws(Vec::new());
            assert_eq!(page.input(), ["\x03ls", ""]);
        };
        // They did not leave yet.
        let mut before = page();
        before.pane(false).attach(files());
        interrupts(&mut before);
        assert!(before.pane(false).files.is_none());

        let mut during = page();
        during.pane(false).attach(files());
        let ctx = during.ctx.clone();
        let mut far = Far::answers(vec![
            Reply::DeviceReadTicket(9),
            Reply::DeviceReadPending,
            Reply::PairedTerminalFiles(vec!["/there/a.png".into()]),
        ]);
        during.pane(false).upload(&ctx, &mut far);
        assert!(during.says().contains("Uploading files…"));
        interrupts(&mut during);
        assert!(!during.says().contains("Uploading files…"));
        // They arrive, and nothing of it comes to the prompt.
        during.pane(false).upload(&ctx, &mut far);
        assert!(during.pane(false).upload.is_none());
        assert_eq!(during.input(), ["\x03ls", ""]);
    }

    #[test]
    fn a_delayed_shell_report_cannot_roll_back_the_primary_agent() {
        let mut group = Terminals::default();
        group.panes.entry(None).or_default().status = Some(AgentStatus::Ready);
        assert_eq!(group.take_status(), Some(AgentStatus::Ready));
        let sibling = Some("shell".to_owned());
        group.panes.entry(sibling.clone()).or_default().status = Some(AgentStatus::Working);
        assert_eq!(group.take_status(), None);
        group.panes.get_mut(&None).unwrap().status = Some(AgentStatus::Failed);
        group.panes.get_mut(&sibling).unwrap().status = Some(AgentStatus::Waiting);
        assert_eq!(group.take_status(), Some(AgentStatus::Failed));
        assert_eq!(group.take_status(), None);
    }

    #[test]
    fn a_live_history_ticket_cannot_close_a_newer_split_or_replace_its_controls() {
        let ctx = egui::Context::default();
        let ghostty = Path::new("unused");
        for same_tick in [true, false] {
            for cancelled in [true, false] {
                let mut master = open_pane();
                master.live.on = true;
                master.ticket = Some(42);
                if cancelled {
                    // Jumping to the latest screen already consumed seeking.
                    master.live.skip = true;
                } else {
                    master.back(8);
                }
                let new = PairedTerminalView {
                    handle: 5,
                    panes: Some(vec![togle_session::SharedTerminalPane {
                        id: "shell".into(),
                        label: "New shell".into(),
                    }]),
                    pane_token: Some("current".into()),
                    files: true,
                    ..Default::default()
                };
                let push = if same_tick {
                    Reply::PairedTerminal(new)
                } else {
                    master.install(ghostty, new, true).unwrap();
                    Reply::DeviceReadPending
                };
                let page = PairedTerminalView {
                    handle: 5,
                    panes: Some(Vec::new()),
                    pane_token: Some("old".into()),
                    ..Default::default()
                };
                let mut shell = open_pane();
                shell.handle = Some(6);
                shell.live.on = true;
                shell.write(&ctx, "waiting");
                let key = Some("shell".to_owned());
                let mut group = Terminals::default();
                group.panes.insert(None, master);
                group.panes.insert(key.clone(), shell);
                group.arrange(None);
                let mut far = Far::answers(vec![
                    push,
                    Reply::PairedTerminal(page),
                    Reply::DeviceReadPending,
                    Reply::DeviceReadPending,
                ]);
                group.update(&ctx, &mut far, ghostty, "far", "7", true);
                assert_eq!(group.panes[&None].token.as_deref(), Some("current"));
                assert!(group.panes[&None].takes_files);
                assert_eq!(group.panes[&key].handle, Some(6));
                assert_eq!(group.panes[&key].input, "waiting");
                assert!(matches!(
                    far.actions.last(),
                    Some(Action::PairedTerminal {
                        handle: 6,
                        request: PairedTerminalRequest::Input { text, .. },
                    }) if text == "waiting"
                ));
            }
        }
    }

    #[test]
    fn explicit_edits_and_older_polling_hosts_still_report_their_splits() {
        for live in [false, true] {
            let mut pane = open_pane();
            pane.live.on = live;
            if !live {
                pane.back(6);
            }
            let reply = PairedTerminalView {
                handle: 5,
                panes: Some(vec![togle_session::SharedTerminalPane {
                    id: "shell".into(),
                    label: "Shell".into(),
                }]),
                pane_token: Some("current".into()),
                added_pane: live.then(|| "shell".into()),
                ..Default::default()
            };
            let panes = pane
                .install(Path::new("unused"), reply, false)
                .unwrap()
                .unwrap();
            assert_eq!(panes[0].id, "shell");
            assert_eq!(pane.token.as_deref(), Some("current"));
            assert_eq!(pane.added.as_deref(), live.then_some("shell"));
        }
    }

    #[test]
    fn a_late_history_page_cannot_restore_input_after_an_agent_exits() {
        let mut pane = open_pane();
        pane.live.on = true;
        pane.back(6);
        let view = |ended| PairedTerminalView {
            handle: 5,
            panes: Some(Vec::new()),
            master_ended: ended,
            ..Default::default()
        };
        pane.install(Path::new("unused"), view(true), true).unwrap();
        assert!(pane.read_only);
        pane.install(Path::new("unused"), view(false), false)
            .unwrap();
        assert!(pane.read_only);
    }

    #[test]
    fn a_late_change_pane_reply_cannot_reopen_an_exited_terminal() {
        let ctx = egui::Context::default();
        let mut pane = open_pane();
        pane.live.on = true;
        pane.edit = Some(PairedTerminalRequest::ChangePane {
            token: "before".into(),
            close: None,
        });
        let session = Session {
            ghostty: Path::new("unused"),
            device: "far",
            task: "7",
            visible: true,
        };
        let exit = PairedTerminalView {
            handle: 5,
            panes: Some(Vec::new()),
            pane_token: Some("after".into()),
            master_ended: true,
            agent_status: Some(AgentStatus::Failed),
            ..Default::default()
        };
        let delayed = PairedTerminalView {
            handle: 5,
            panes: Some(Vec::new()),
            pane_token: Some("before".into()),
            agent_status: Some(AgentStatus::Working),
            ..Default::default()
        };
        let mut far = Far::answers(vec![
            Reply::DeviceReadPending,
            Reply::DeviceReadTicket(42),
            Reply::PairedTerminal(exit),
            Reply::PairedTerminal(delayed),
            Reply::Ok,
        ]);
        pane.update(&ctx, &mut far, &session, None);
        assert_eq!(pane.ticket, Some(42));
        pane.update(&ctx, &mut far, &session, None);
        assert!(pane.read_only && pane.ticket.is_none());
        assert_eq!(pane.token.as_deref(), Some("after"));
        assert_eq!(pane.status, Some(AgentStatus::Failed));
        pane.write(&ctx, "late");
        assert!(pane.input.is_empty());
        // A continuation gets its own handle.
        pane.close(&mut far);
        let reopened = PairedTerminalView {
            handle: 6,
            panes: Some(Vec::new()),
            ..Default::default()
        };
        pane.install(session.ghostty, reopened, false).unwrap();
        pane.write(&ctx, "fresh");
        assert_eq!(pane.input, "fresh");
    }

    #[test]
    fn a_completed_upload_cannot_type_paths_after_the_agent_exits() {
        let ctx = egui::Context::default();
        let mut pane = open_pane();
        let mut far = Far::answers(vec![
            Reply::DeviceReadTicket(9),
            Reply::DeviceReadPending,
            Reply::PairedTerminalFiles(vec!["/there/a.png".into()]),
        ]);
        pane.attach(files());
        pane.upload(&ctx, &mut far);
        let stopped = PairedTerminalView {
            handle: 5,
            panes: Some(Vec::new()),
            master_ended: true,
            ..Default::default()
        };
        pane.install(Path::new("unused"), stopped, true).unwrap();
        pane.upload(&ctx, &mut far);
        assert!(pane.input.is_empty() && !pane.needs_drain());
        assert!(far.replies.is_empty());
    }

    #[test]
    fn an_upload_that_fails_types_nothing_and_says_why() {
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply_desktop(&ctx);
        let shown = |mut pane: Pane| {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let room = ui.max_rect();
                    pane.screen.notes(ui, room, None);
                });
            });
            let shapes = output.shapes.into_iter();
            let words = shapes.filter_map(|shape| match shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            });
            words.collect::<Vec<_>>().join(" ")
        };
        let mut pane = open_pane();
        pane.attach(files());
        let error = Reply::Error("Attach up to 8 files and 16 MB at a time.".into());
        let mut far = Far::answers(vec![Reply::DeviceReadTicket(9), error]);
        pane.upload(&ctx, &mut far);
        assert!(pane.input.is_empty() && !pane.needs_drain());
        let words = shown(pane);
        assert!(
            words.contains(ATTACH) && words.contains("8 files and 16 MB"),
            "{words}"
        );

        let mut pane = open_pane();
        pane.takes_files = false;
        pane.attach(files());
        assert!(pane.files.is_none());
        assert!(shown(pane).contains("Update the receiving device to attach in Terminal."));

        // The connection ends while the files are on their way.
        let mut pane = open_pane();
        pane.attach(files());
        let mut far = Far::answers(vec![
            Reply::DeviceReadTicket(9),
            Reply::DeviceReadPending,
            Reply::Ok,
        ]);
        pane.upload(&ctx, &mut far);
        pane.close(&mut far);
        assert!(pane.input.is_empty() && pane.upload.is_none());
        assert!(shown(pane).contains("before the paths could be pasted."));
    }

    #[test]
    fn a_polling_pane_only_sends_dimensions_with_real_keys() {
        let ctx = egui::Context::default();
        let asks = |visible, read_only| {
            let mut pane = Pane {
                size: Some((220, 64)),
                read_only,
                ..open_pane()
            };
            let mut far = Far::answers(vec![Reply::DeviceReadTicket(3)]);
            let session = Session {
                ghostty: Path::new("unused"),
                device: "far",
                task: "7",
                visible,
            };
            pane.update(&ctx, &mut far, &session, None);
            match far.actions.remove(0) {
                Action::PairedTerminal {
                    request: PairedTerminalRequest::Read { size },
                    ..
                } => size,
                action => panic!("Unexpected {action:?}"),
            }
        };
        assert_eq!(asks(true, false), None);
        assert_eq!(asks(false, false), None);
        assert_eq!(asks(true, true), None, "a stopped program keeps its size");
        let pane = Pane {
            size: Some((220, 64)),
            ..open_pane()
        };
        for (keys, expected) in [("z", pane.size), ("\x1b[<64;5;10M", None)] {
            let PairedTerminalRequest::Input { text, size } = pane.keys(keys.into()) else {
                unreachable!()
            };
            assert_eq!(text, keys);
            assert_eq!(size, expected);
        }
    }

    #[test]
    fn an_agent_gets_the_wheel_from_an_older_device_too() {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return;
        };
        let wheel = |agent, scrolled, kept: Option<u64>, wheel| {
            let mut pane = Pane {
                agent,
                ..open_pane()
            };
            let screen = PairedTerminalScreen {
                cols: 20,
                rows: 4,
                history: 0,
                taken: None,
                scrolled,
                kept,
                wheel,
                drawing: None,
                clicks: None,
                ansi: "one".into(),
                marks: Default::default(),
            };
            let view = PairedTerminalView {
                handle: 5,
                screen: Some(screen),
                ..Default::default()
            };
            pane.install(Path::new(&library), view, false).unwrap();
            pane.screen.view.wheel
        };
        let (claude, codex) = (Some(Provider::Claude), Some(Provider::Codex));
        // An older device says nothing about the wheel.
        let old = |agent, scrolled| wheel(agent, scrolled, None, Wheel::History);
        assert_eq!(old(claude, 0), Wheel::Claude);
        assert_eq!(old(codex, 0), Wheel::Codex);
        assert_eq!(old(claude, 90), Wheel::History);
        assert_eq!(old(None, 0), Wheel::History, "a shell of the project");
        // A newer one does.
        let new = |agent, says| wheel(agent, 0, Some(0), says);
        assert_eq!(new(claude, Wheel::History), Wheel::History);
        assert_eq!(new(codex, Wheel::Mouse), Wheel::Codex);
        assert_eq!(new(None, Wheel::Arrows), Wheel::Arrows);
    }

    #[test]
    fn whoever_goes_up_on_another_device_stays_in_one_drawing() {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return;
        };
        let library = Path::new(&library);
        let view = |history, drawing, words: &str| PairedTerminalView {
            handle: 5,
            screen: Some(PairedTerminalScreen {
                cols: 20,
                rows: 4,
                history,
                taken: None,
                scrolled: 1_000_000,
                kept: Some(if drawing == 9 { 500 } else { 1 }),
                wheel: Default::default(),
                drawing: Some(drawing),
                clicks: None,
                ansi: words.into(),
                marks: Default::default(),
            }),
            ..Default::default()
        };
        let asks = |pane: &mut Pane, rows| match pane.page(rows) {
            PairedTerminalRequest::History { rows, drawing, .. } => (rows, drawing),
            other => panic!("{other:?}"),
        };
        let mut pane = open_pane();
        pane.live.on = true;
        // The program works, so it has to draw for whoever goes up.
        pane.install(library, view(0, 0, "now"), false).unwrap();
        assert_eq!(asks(&mut pane, 3), (3, Some(0)));
        pane.install(library, view(3, 9, "earlier"), false).unwrap();
        assert_eq!((pane.history, pane.above), (3, Some(500)));
        assert_eq!(asks(&mut pane, 6), (6, Some(9)));
        // What the program does meanwhile changes nothing there.
        pane.install(library, view(0, 0, "later"), true).unwrap();
        assert_eq!((pane.history, pane.above), (3, Some(500)));
        assert!(!pane.live.stale);
        assert_eq!(asks(&mut pane, 6), (6, Some(9)));
        assert_eq!(asks(&mut pane, 0), (0, None));
    }

    #[test]
    fn new_output_leaves_the_lines_in_place_that_someone_reads() {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return;
        };
        let view = |history, scrolled| PairedTerminalView {
            handle: 5,
            screen: Some(togle_session::PairedTerminalScreen {
                cols: 20,
                rows: 4,
                history,
                taken: None,
                scrolled,
                kept: None,
                wheel: Default::default(),
                drawing: None,
                clicks: None,
                ansi: "one\r\ntwo\x1b[?2004h".into(),
                marks: Default::default(),
            }),
            files: true,
            ..Default::default()
        };
        let mut pane = open_pane();
        pane.screen.view.pastes = false;
        let library = Path::new(&library);
        pane.install(library, view(0, 100), false).unwrap();
        assert!(pane.screen.view.pastes && pane.takes_files);
        assert_eq!((pane.history, pane.scroll), (0, None));
        pane.install(library, view(30, 100), false).unwrap();
        assert_eq!((pane.history, pane.scroll), (30, None));
        // Twelve new lines came. The same rows are twelve further back now.
        pane.install(library, view(30, 112), false).unwrap();
        assert_eq!(pane.scroll, Some(42));
        // Typed words go to the newest line first.
        pane.write(&egui::Context::default(), "ls\r");
        assert_eq!(pane.scroll, Some(0));
    }

    #[test]
    fn in_use_error_keeps_open_paired_pane_alive_without_blanking() {
        let mut pane = Pane {
            handle: Some(5),
            ticket: Some(9),
            editing_fit: true,
            writing: true,
            ..Pane::default()
        };
        pane.screen.frame = Some(Frame {
            rows: vec![vec![Cell {
                text: ">".into(),
                foreground: Rgb(250, 250, 250),
                background: Rgb(20, 20, 20),
                selected: false,
                style: Default::default(),
            }]],
            background: Rgb(20, 20, 20),
            cursor: Some((1, 0)),
        });
        let mut client = Far {
            replies: vec![Reply::Error("The terminal is in use on the host".into())],
            ..Default::default()
        };
        let session = Session {
            ghostty: Path::new(""),
            device: "mac",
            task: "7",
            visible: true,
        };
        pane.update(&egui::Context::default(), &mut client, &session, None);
        assert_eq!(pane.handle, Some(5));
        assert!(pane.screen.frame.is_some());
        assert!(pane.fault.is_none());
        assert!(!pane.writing);
        assert!(pane.ticket.is_none());
        assert!(!pane.editing_fit);

        // A direct in-use error from a non-fit request also preserves the pane.
        let mut client = Far {
            replies: vec![Reply::Error("The terminal is in use on the host".into())],
            ..Default::default()
        };
        pane.edit = Some(PairedTerminalRequest::Read { size: None });
        pane.update(&egui::Context::default(), &mut client, &session, None);
        assert_eq!(pane.handle, Some(5));
        assert!(pane.screen.frame.is_some());
        assert!(pane.fault.is_none());
        assert!(!pane.writing);
    }
}
