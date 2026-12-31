pub(crate) mod ahead;
mod attached;
#[cfg(feature = "reach-setup")]
pub(crate) mod picture;
mod shell;
mod status;
use crate::renderer::{
    DeferError, PtyInput, Renderer, RendererConfig, Snapshot, TurnInput, TurnTimings, Want,
    patience,
};
use anyhow::{Context, Result};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
pub(crate) use shell::ShellRead;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant};
use togle_session::{OUTPUT_BYTES, Output, Provider, Screen, Session};

/// A program starts with these columns and rows.
const SIZE: (u16, u16) = (80, 24);

#[derive(Default)]
struct Transcript {
    /// Only terminal agents need this. Chat agents use their own journal.
    monitor: Option<status::Monitor>,
    /// Universal OSC status scanner shared by every PTY tab.
    osc: status::OscScanner,
    osc_signal: Option<(status::OscSignal, u64)>,
    bytes: VecDeque<u8>,
    updated: Option<std::time::SystemTime>,
    next: u64,
    revision: u64,
    pending_input: bool,
    /// The sole PTY reader has bytes waiting on the full renderer queue.
    /// A prompt is no longer safe until those bytes have been published.
    feeding: bool,
    /// Chat is in the middle of a reviewed paste / echo / Enter exchange.
    /// Hold manual input for this PTY only, without advancing its sequence.
    chat_write: bool,
    manual_edit: bool,
    incomplete_input: bool,
    /// The last input was an Enter from the host. Any subsequent key,
    /// including history navigation or Home, invalidates this evidence.
    host_enter: bool,
    /// How often Enter went to the program.
    entered: u64,
    /// How often a person pressed Escape or Ctrl+C.
    interrupts: u64,
    /// Only a person's message submitted in an attached editor ends a stop.
    /// An Enter in an approval, a paste or a host write doesn't count.
    terminal_message: Option<u64>,
    /// The current turn came from the person, not a notification. Never
    /// restored across launches and never inferred from transcript text.
    #[cfg(feature = "geni-api")]
    personal_turn: bool,
    interrupted: Option<std::time::SystemTime>,
    /// Someone typed, or the agent got a message.
    used: bool,
    /// The host stopped the process deliberately. Shared with its journal.
    stopped: bool,
    exit_code: Option<u32>,
    /// The last screen that its agent's journal had, or can have next.
    looked: Option<(u64, Option<Snapshot>)>,
    /// How often anything went to the program.
    typed: u64,
}

impl Transcript {
    fn exit(&self) -> Option<togle_session::ProgramExit> {
        let code = self.exit_code?;
        let last = self.interrupted.zip(self.updated);
        let since = last.and_then(|(at, end)| end.duration_since(at).ok());
        Some(ending(code, self.stopped, since))
    }

    /// Only the PTY reader calls this. Keep byte order and bounded backpressure
    /// while leaving keyboard admission available during a long redraw.
    fn output(
        shared: &Mutex<Self>,
        turn_input: Option<&Mutex<TurnInput>>,
        bytes: &[u8],
        renderer: Option<&Renderer>,
    ) {
        let mut output = shared.lock().unwrap();
        // This read cannot acknowledge keys still waiting for the writer,
        // even if the channel drains while the renderer catches up.
        let before_keys = turn_input.is_some_and(|ti| ti.lock().unwrap().keys_pending());
        if let Some(renderer) = renderer
            && let Err(data) = renderer.try_feed(bytes)
        {
            output.feeding = true;
            // These bytes precede any keys admitted while we wait. They
            // cannot be the echo that acknowledges a later edit.
            output.pending_input = before_keys;
            drop(output);
            renderer.feed_pending(data);
            output = shared.lock().unwrap();
            output.feeding = false;
            let later_input = output.pending_input;
            if output.accept(turn_input, bytes) {
                output.pending_input = later_input;
            }
        } else if output.accept(turn_input, bytes) {
            output.pending_input |= before_keys;
        }
    }

    /// False for what the program draws for the screen of another device. That
    /// does not count here. But the program can say at any time that it is done.
    fn accept(&mut self, turn_input: Option<&Mutex<TurnInput>>, bytes: &[u8]) -> bool {
        let other = turn_input.is_some_and(|ti| ti.lock().unwrap().is_switching());
        if other {
            self.hear(bytes);
        } else {
            self.append(bytes);
        }
        !other
    }

    fn append(&mut self, bytes: &[u8]) {
        self.hear(bytes);
        self.keep(bytes);
    }

    /// What the program says about itself.
    fn hear(&mut self, bytes: &[u8]) {
        if let Some(monitor) = &mut self.monitor {
            monitor.observe(bytes);
        }
        if let Some(signal) = self.osc.observe(bytes) {
            let replace =
                signal.structured || !matches!(self.osc_signal, Some((prev, _)) if prev.structured);
            if replace {
                self.osc_signal = Some((signal, self.revision.wrapping_add(1)));
            }
        }
    }

    fn keep(&mut self, bytes: &[u8]) {
        self.revision = self.revision.wrapping_add(1);
        self.pending_input = false;
        self.updated = Some(std::time::SystemTime::now());
        self.bytes.extend(bytes);
        self.next += bytes.len() as u64;
        let excess = self.bytes.len().saturating_sub(OUTPUT_BYTES);
        self.bytes.drain(..excess);
    }

    /// Something goes to the program. A screen from before that says nothing
    /// about it any more.
    fn takes(&mut self) {
        self.used = true;
        self.pending_input = true;
        self.host_enter = false;
        self.typed += 1;
        if let Some((_, picture)) = &mut self.looked {
            *picture = None;
        }
    }

    /// Nothing was drawn or typed since this revision.
    fn still(&self, revision: u64) -> bool {
        self.revision == revision && !self.pending_input && !self.feeding
    }

    fn since(&self, after: u64) -> Result<Output> {
        anyhow::ensure!(after <= self.next, "Output cursor is ahead of the session");
        let oldest = self.next - self.bytes.len() as u64;
        let start = oldest.max(after);
        Ok(Output {
            start,
            next: self.next,
            bytes: self
                .bytes
                .iter()
                .skip((start - oldest) as usize)
                .copied()
                .collect(),
            exit_code: self.exit_code,
        })
    }
}

pub(crate) type Tell = Arc<dyn Fn() + Send + Sync>;

/// Tells someone once that the screen is not the one that they saw.
#[derive(Default)]
struct Watch {
    waits: AtomicBool,
    tell: Mutex<Option<Tell>>,
}

impl Watch {
    fn changed(&self) {
        if self.waits.swap(false, Ordering::AcqRel)
            && let Some(tell) = &*self.tell.lock().unwrap()
        {
            tell();
        }
    }
}

pub struct Process {
    pub session: Session,
    pub profile_home: Option<PathBuf>,
    line: Arc<Line>,
}

/// Keys, screens and the size of one terminal. A copy works without the
/// session table and ends nothing when it goes.
pub struct Line {
    attached: Mutex<attached::Keys>,
    transcript: Arc<Mutex<Transcript>>,
    live: Arc<Mutex<Option<LiveProcess>>>,
    input: Mutex<Option<PtyInput>>,
    renderer: Option<Renderer>,
    turn_input: Arc<Mutex<TurnInput>>,
    other_sizes: Mutex<Vec<(u16, u16)>>,
    /// The columns and rows that the program has.
    size: Mutex<(u16, u16)>,
    /// When a person last had its screen in a window or on a device.
    seen: Mutex<Instant>,
    watch: Arc<Watch>,
}

impl std::ops::Deref for Process {
    type Target = Line;

    fn deref(&self) -> &Line {
        &self.line
    }
}

/// A read can outlive its entry in the session table. It owns no keyboard
/// or process and can only ever sample this particular PTY.
pub(crate) struct ScreenRead {
    renderer: Renderer,
    transcript: Arc<Mutex<Transcript>>,
    program: bool,
}

impl ScreenRead {
    pub(crate) fn current(&self, line: &Line) -> bool {
        Arc::ptr_eq(&self.transcript, &line.transcript)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn viewer(
        &self,
        revision: Option<u64>,
        history_rows: u32,
        packed: bool,
    ) -> Result<Screen> {
        self.viewer_for(None, revision, history_rows, packed)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn viewer_for(
        &self,
        size: Option<(u16, u16)>,
        seen: Option<u64>,
        back: u32,
        packed: bool,
    ) -> Result<Screen> {
        let want = Want {
            seen,
            back,
            size,
            ..Want::default()
        };
        self.show(want, packed)
    }

    /// The picture for someone who looks at it.
    pub(crate) fn show(&self, want: Want, packed: bool) -> Result<Screen> {
        let want = Want {
            viewer: true,
            ..want
        };
        let (snapshot, exit_code) = self.snapshot_for(want)?;
        let mut screen = snapshot.sent(packed);
        screen.exit_code = exit_code;
        Ok(screen)
    }

    fn read(&self, seen: Option<u64>, back: u32) -> Result<Screen> {
        let want = Want {
            seen,
            back,
            ..Want::default()
        };
        let (snapshot, exit_code) = self.snapshot_for(want)?;
        let mut screen = snapshot.raw();
        screen.exit_code = exit_code;
        Ok(screen)
    }

    /// Nothing of the picture is copied yet. The exit code comes with it.
    fn snapshot_for(&self, want: Want) -> Result<(Snapshot, Option<u32>)> {
        let (exit_code, observed) = {
            let output = self.transcript.lock().unwrap();
            (output.exit_code, output.revision)
        };
        let snapshot = self.renderer.read_for(want)?;
        if want.size.is_none() && want.drawing.is_none() {
            self.inspect(want.back, observed, &snapshot);
        }
        Ok((snapshot, exit_code))
    }

    fn inspect(&self, history_rows: u32, observed: u64, snapshot: &Snapshot) {
        if history_rows == 0
            && self.program
            && let Some(frame) = snapshot.frame()
        {
            self.inspect_program(observed, frame);
        }
    }
}

/// The agent and Terminal share one PTY. This handle cannot launch a shell or
/// reconnect to a different process if the session is closed.
pub(crate) struct AgentPort {
    input: PtyInput,
    transcript: Arc<Mutex<Transcript>>,
    live: std::sync::Weak<dyn Program>,
    renderer: Option<Renderer>,
    turn_input: Arc<Mutex<TurnInput>>,
}

pub(crate) struct ChatWrite {
    transcript: Arc<Mutex<Transcript>>,
    turn_input: Arc<Mutex<TurnInput>>,
}

/// Only a refusal before PTY admission is retryable. A retained remote
/// burst must still belong to the same instance and unchanged prompt.
#[derive(Debug)]
pub(crate) struct InputFull {
    owner: std::sync::Weak<Mutex<Transcript>>,
    revision: u64,
}

impl InputFull {
    fn new(owner: &Arc<Mutex<Transcript>>, output: &Transcript) -> Self {
        Self {
            owner: Arc::downgrade(owner),
            revision: output.revision,
        }
    }

    fn current(&self, owner: &Arc<Mutex<Transcript>>, output: &Transcript) -> bool {
        self.owner.ptr_eq(&Arc::downgrade(owner))
            && self.revision == output.revision
            && !output.feeding
            && !output.pending_input
            && !output.stopped
            && output.exit_code.is_none()
    }
}

impl std::fmt::Display for InputFull {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Terminal input queue is full")
    }
}

impl std::error::Error for InputFull {}

/// The editor of an agent, as its terminal showed it at one moment. Some keys
/// depend on it.
pub(crate) struct Look {
    owner: std::sync::Weak<Mutex<Transcript>>,
    at: (u64, bool),
    editor: Option<attached::Editor>,
    began: Instant,
    count: u8,
}

impl Look {
    /// A terminal that draws all the time gets so many looks for the same keys.
    const MOST: u8 = 3;

    /// What the keys go into now.
    fn editor(
        &self,
        owner: &Arc<Mutex<Transcript>>,
        output: &Transcript,
    ) -> Result<Option<attached::Editor>> {
        let same = self.owner.ptr_eq(&Arc::downgrade(owner))
            && self.at == (output.revision, output.pending_input)
            && !output.feeding;
        if same || self.editor.is_none() {
            return Ok(self.editor.clone());
        }
        let last = self.count >= Self::MOST || self.began.elapsed() >= patience();
        anyhow::ensure!(last, LookFirst);
        Ok(self.editor.clone().map(attached::Editor::outdated))
    }
}

/// These keys depend on what the terminal shows. Nothing went in, so the same
/// ones can come again with a look at it.
#[derive(Debug)]
pub(crate) struct LookFirst;

impl std::fmt::Display for LookFirst {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The terminal could not be read")
    }
}

impl std::error::Error for LookFirst {}

#[cfg(test)]
#[test]
fn a_line_that_changes_all_the_time_counts_as_empty_after_a_while() {
    let owner = Arc::new(Mutex::new(Transcript::default()));
    let frame = crate::cli::scripted::screen("❯ words");
    let look = Look {
        owner: Arc::downgrade(&owner),
        at: (0, false),
        editor: Some(attached::Editor::read(&frame, Provider::Claude)),
        began: Instant::now(),
        count: 1,
    };
    let mut output = owner.lock().unwrap();
    let empty = |output: &Transcript| {
        let editor = look.editor(&owner, output)?;
        anyhow::Ok(editor.unwrap().empty())
    };
    assert!(!empty(&output).unwrap());
    output.append(b"more");
    assert!(empty(&output).unwrap_err().is::<LookFirst>());
    let over = crate::renderer::with_patience(Duration::ZERO, || empty(&output));
    assert!(over.unwrap());
}

#[cfg(test)]
#[test]
fn a_deferred_enter_can_only_reach_the_original_unmodified_terminal() {
    let owner = Arc::new(Mutex::new(Transcript::default()));
    let mut output = owner.lock().unwrap();
    let guard = InputFull::new(&owner, &output);
    assert_eq!(guard.to_string(), "Terminal input queue is full");
    assert!(guard.current(&owner, &output));
    assert!(!guard.current(&Arc::default(), &output));
    output.feeding = true;
    assert!(!guard.current(&owner, &output));
    output.feeding = false;
    output.pending_input = true;
    assert!(!guard.current(&owner, &output));
    output.append(b"Allow this action? [Y/n]");
    assert!(!guard.current(&owner, &output));
}

impl Drop for ChatWrite {
    fn drop(&mut self) {
        self.transcript.lock().unwrap().chat_write = false;
        self.turn_input.lock().unwrap().set_chat_writing(false);
    }
}

trait Program: Send + Sync {
    /// Keeps the program from closing meanwhile. None if it already ended.
    fn hold(&self) -> Option<Box<dyn Held + '_>>;
}

trait Held {}
impl<T> Held for T {}

impl Program for Mutex<Option<LiveProcess>> {
    fn hold(&self) -> Option<Box<dyn Held + '_>> {
        let live = self.lock().unwrap();
        live.is_some().then(|| Box::new(live) as Box<dyn Held>)
    }
}

impl Process {
    pub(crate) fn terminal_status(&self) -> Option<togle_session::AgentStatus> {
        self.transcript
            .lock()
            .unwrap()
            .osc_signal
            .map(|(signal, _)| signal.status)
    }

    pub(crate) fn agent_port(&self) -> Result<AgentPort> {
        Ok(AgentPort {
            input: self.sender()?,
            transcript: self.transcript.clone(),
            live: Arc::downgrade(&self.live) as _,
            renderer: self.renderer.clone(),
            turn_input: self.turn_input.clone(),
        })
    }
}

impl AgentPort {
    #[cfg(feature = "geni-api")]
    pub(crate) fn has_personal_input(&self) -> bool {
        let output = self.transcript.lock().unwrap();
        output.manual_edit
            || output.incomplete_input
            || self.turn_input.lock().unwrap().keys_pending()
    }

    #[cfg(feature = "geni-api")]
    pub(crate) fn at_idle_prompt(
        &self,
        observed: u64,
        send: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let mut output = self.transcript.lock().unwrap();
        anyhow::ensure!(
            output.still(observed)
                && !output.manual_edit
                && !output.incomplete_input
                && !self.turn_input.lock().unwrap().keys_pending()
                && !output.chat_write
                && !output.stopped
                && output.exit_code.is_none(),
            "The prompt changed"
        );
        output.personal_turn = false;
        send()
    }

    #[cfg(feature = "geni-api")]
    pub(crate) fn personal_turn(&self) -> bool {
        self.transcript.lock().unwrap().personal_turn
    }

    #[cfg(feature = "geni-api")]
    pub(crate) fn set_personal_turn(&self, personal: bool) {
        self.transcript.lock().unwrap().personal_turn = personal;
    }

    pub(crate) fn reserve_chat(&self) -> Result<ChatWrite> {
        let mut output = self.transcript.lock().unwrap();
        anyhow::ensure!(
            !output.chat_write,
            "A message is still sending. Try again shortly."
        );
        anyhow::ensure!(
            output.exit_code.is_none() && !output.stopped,
            "Session ended"
        );
        output.chat_write = true;
        drop(output);
        if self.turn_input.lock().unwrap().set_chat_writing(true)
            && let Some(renderer) = &self.renderer
        {
            renderer.hurry();
        }
        Ok(ChatWrite {
            transcript: self.transcript.clone(),
            turn_input: self.turn_input.clone(),
        })
    }

    pub(crate) fn exit(&self) -> Option<togle_session::ProgramExit> {
        self.transcript.lock().unwrap().exit()
    }

    pub(crate) fn ended(&self) -> bool {
        self.transcript.lock().unwrap().exit_code.is_some()
    }

    pub(crate) fn successful_exit_tail(&self) -> Option<Vec<u8>> {
        let transcript = self.transcript.lock().unwrap();
        (transcript.exit_code == Some(0)).then(|| {
            let start = transcript.bytes.len().saturating_sub(4096);
            transcript.bytes.range(start..).copied().collect()
        })
    }

    pub(crate) fn activity(&self) -> (u64, u64) {
        let transcript = self.transcript.lock().unwrap();
        let at = transcript
            .updated
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
            .unwrap_or_default();
        (transcript.revision, at)
    }

    pub(crate) fn osc_status(&self) -> Option<(togle_session::AgentStatus, bool, u64)> {
        self.transcript
            .lock()
            .unwrap()
            .osc_signal
            .map(|(signal, rev)| (signal.status, signal.structured, rev))
    }

    pub(crate) fn interrupts(&self) -> u64 {
        self.transcript.lock().unwrap().interrupts
    }

    pub(crate) fn stopped_since(&self, acknowledged: u64) -> bool {
        let output = self.transcript.lock().unwrap();
        output.interrupts != acknowledged && output.terminal_message.is_none()
    }

    /// Interrupts accounted for by a later terminal message. A new Escape
    /// clears the marker under the same lock, before any other key can win.
    pub(crate) fn continued_after(&self, entry: u64) -> Option<u64> {
        let output = self.transcript.lock().unwrap();
        (output.terminal_message? > entry).then_some(output.interrupts)
    }

    /// How often Enter went to the program, by hand or with a message.
    pub(crate) fn entered(&self) -> u64 {
        self.transcript.lock().unwrap().entered
    }

    pub(crate) fn last_input_was_host_enter(&self) -> bool {
        self.transcript.lock().unwrap().host_enter
    }

    /// Does this while Togle still holds the program. Its number belongs to no
    /// other one until then, even when it just ended.
    pub(crate) fn while_held<T>(&self, work: impl FnOnce() -> T) -> Option<T> {
        let live = self.live.upgrade()?;
        let _open = live.hold()?;
        Some(work())
    }

    pub(crate) fn frame(&self, observed: u64) -> Option<(togle_session::Frame, bool)> {
        let mut output = self.transcript.lock().unwrap();
        if !output.still(observed) {
            return None;
        }
        let editing = output.manual_edit;
        let look = output.looked.take_if(|look| look.0 == observed);
        let ready = look.and_then(|(_, picture)| picture);
        if ready.is_none() && !ahead::waits() {
            return None;
        }
        drop(output);
        let frame = match ready {
            Some(picture) => picture.raw().frame?,
            None => self.renderer.as_ref()?.snapshot(None, 0).ok()?.frame?,
        };
        let mut output = self.transcript.lock().unwrap();
        if !output.still(observed) {
            return None;
        }
        output.looked = Some((observed, None));
        Some((frame, editing))
    }

    /// The newest screen that nobody has read yet, also if the terminal has
    /// drawn since. It is good enough to show what the agent does. Nobody may
    /// type by it.
    pub(crate) fn earlier_frame(&self) -> Option<(togle_session::Frame, bool)> {
        let mut output = self.transcript.lock().unwrap();
        let picture = output.looked.as_mut()?.1.take()?;
        let editing = output.manual_edit;
        drop(output);
        Some((picture.raw().frame?, editing))
    }

    /// Only paste into the same unmodified prompt that was inspected. False
    /// means that no input was queued. The caller must validate a fresh
    /// screen before considering any further action.
    pub(crate) fn paste_if_current(&self, observed: u64, bytes: Vec<u8>) -> Result<bool> {
        let live = self.live.upgrade().context("The session ended")?;
        let _open = live.hold().context("The session ended")?;
        let mut output = self.transcript.lock().unwrap();
        if output.revision != observed || output.pending_input || output.feeding || output.stopped {
            return Ok(false);
        }
        {
            let mut turn_input = self.turn_input.lock().unwrap();
            if output.incomplete_input || turn_input.keys_pending() {
                return Ok(false);
            }
            if turn_input.request_hurry() {
                drop(turn_input);
                drop(output);
                if let Some(renderer) = &self.renderer {
                    renderer.hurry();
                }
                return Ok(false);
            }
            let enters = enters(&bytes);
            self.input.try_send(bytes).map_err(|_| {
                anyhow::anyhow!("Terminal input is busy. Check the session and try again.")
            })?;
            turn_input.record_chat_sent();
            output.entered = output.entered.wrapping_add(enters.into());
            output.takes();
            output.host_enter = enters;
        }
        Ok(true)
    }
}

/// Whether Enter is in there. A terminal that is attached from outside can also
/// send it as the number of the key, see `attached::encoding`.
fn enters(bytes: &[u8]) -> bool {
    bytes.iter().any(|byte| matches!(byte, b'\r' | b'\n'))
        || bytes
            .windows(4)
            .any(|part| part == b"\x1b[13" || part == b";13~")
}

#[cfg(test)]
#[test]
fn enter_counts_in_each_form_that_a_terminal_sends() {
    for keys in [
        "\r",
        "/new\r",
        "\n",
        "\x1b[13u",
        "\x1b[13;1:2u",
        "\x1b[27;1;13~",
    ] {
        assert!(enters(keys.as_bytes()), "{keys:?}");
    }
    for keys in ["", "a", "13", "\x1b", "\x1b[1;3A", "\x1b[113u"] {
        assert!(!enters(keys.as_bytes()), "{keys:?}");
    }
}

/// Ctrl+C shortly before the end was a wish to stop the program, whatever its
/// exit code says.
fn ending(code: u32, stopped: bool, since: Option<Duration>) -> togle_session::ProgramExit {
    use togle_session::ProgramExit;
    match code {
        _ if stopped || since.is_some_and(|since| since < Duration::from_secs(10)) => {
            ProgramExit::Stopped
        }
        0 => ProgramExit::Done,
        code => ProgramExit::Failed(code),
    }
}

#[cfg(test)]
#[test]
fn a_program_that_someone_stopped_did_not_fail() {
    use togle_session::ProgramExit;
    let seconds = |count| Some(Duration::from_secs(count));
    assert_eq!(ending(0, false, None), ProgramExit::Done);
    assert_eq!(ending(3, false, None), ProgramExit::Failed(3));
    assert_eq!(ending(1, true, None), ProgramExit::Stopped);
    assert_eq!(ending(130, false, seconds(2)), ProgramExit::Stopped);
    assert_eq!(ending(130, false, seconds(40)), ProgramExit::Failed(130));
}

/// The screen of a pretend agent. A test draws it.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Stage {
    screen: Arc<Mutex<togle_session::Frame>>,
    transcript: Arc<Mutex<Transcript>>,
    live: Arc<Mutex<bool>>,
}

#[cfg(test)]
impl Program for Mutex<bool> {
    fn hold(&self) -> Option<Box<dyn Held + '_>> {
        let live = self.lock().unwrap();
        (*live).then(|| Box::new(live) as Box<dyn Held>)
    }
}

#[cfg(test)]
impl Stage {
    /// Also returns everything that is typed into it.
    pub(crate) fn new(first: togle_session::Frame) -> (Self, AgentPort, mpsc::Receiver<Vec<u8>>) {
        let screen = Arc::new(Mutex::new(first));
        let transcript = Arc::new(Mutex::new(Transcript::default()));
        let live = Arc::new(Mutex::new(true));
        let (input, typed) = mpsc::sync_channel(32);
        let port = AgentPort {
            input: PtyInput::Screen(input),
            transcript: transcript.clone(),
            live: Arc::downgrade(&live) as _,
            renderer: Some(Renderer::drawn(screen.clone())),
            turn_input: Arc::new(Mutex::new(TurnInput::new())),
        };
        let stage = Self {
            screen,
            transcript,
            live,
        };
        (stage, port, typed)
    }

    /// Its renderer draws nothing until this value goes away.
    pub(crate) fn hold(&self) -> std::sync::MutexGuard<'_, togle_session::Frame> {
        self.screen.lock().unwrap()
    }

    pub(crate) fn show(&self, frame: togle_session::Frame) {
        let mut transcript = self.transcript.lock().unwrap();
        *self.screen.lock().unwrap() = frame;
        transcript.append(&[]);
    }

    /// A person pressed Escape in the terminal.
    pub(crate) fn interrupted(&self) {
        let mut output = self.transcript.lock().unwrap();
        output.interrupts += 1;
        output.terminal_message = None;
    }

    pub(crate) fn end(&self) {
        self.finish(0);
    }

    pub(crate) fn fail(&self, code: u32) {
        assert_ne!(code, 0);
        self.finish(code);
    }

    /// Somebody presses Enter in it.
    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) fn enter(&self) {
        self.transcript.lock().unwrap().entered += 1;
    }

    fn finish(&self, code: u32) {
        *self.live.lock().unwrap() = false;
        self.transcript.lock().unwrap().exit_code = Some(code);
    }
}

struct LiveProcess {
    #[cfg(windows)]
    job: std::os::windows::io::OwnedHandle,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    /// How often the host looked whether the program ended.
    #[cfg(test)]
    looks: u64,
    /// Goes away with the program.
    #[cfg(test)]
    also: Option<Box<dyn std::any::Any + Send>>,
}

/// The end of a program. Whoever waits here sleeps until the system tells it.
struct End {
    #[cfg(windows)]
    process: Option<std::os::windows::io::OwnedHandle>,
    #[cfg(unix)]
    process: Option<libc::id_t>,
}

impl End {
    fn of(child: &(dyn Child + Send + Sync)) -> Self {
        #[cfg(windows)]
        let process = child.as_raw_handle().and_then(|handle| {
            // SAFETY: The child keeps its handle open during this call.
            let handle = unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(handle) };
            handle.try_clone_to_owned().ok()
        });
        #[cfg(unix)]
        let process = child.process_id();
        Self { process }
    }

    /// Returns when the program ended, or when it is time to look once more.
    /// `true` means that the system told the end. A system that can't tell it
    /// returns at once.
    #[cfg(windows)]
    fn wait(&self) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        /// Windows can know the exit code of a program that still hangs in a
        /// driver and doesn't end.
        const LOOK: u32 = 1000;
        self.process.as_ref().is_some_and(|process| {
            // SAFETY: The handle is owned and stays open meanwhile.
            let told = unsafe { WaitForSingleObject(process.as_raw_handle(), LOOK) };
            told == WAIT_OBJECT_0
        })
    }

    #[cfg(unix)]
    fn wait(&self) -> bool {
        let Some(process) = self.process else {
            return false;
        };
        // The child stays a zombie, so its number can't pass to another
        // program before the caller takes the exit code.
        let look = |how| {
            // SAFETY: The system only fills in the record.
            let mut about: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let told = unsafe { libc::waitid(libc::P_PID, process, &mut about, how) };
            (told == 0, about.si_code)
        };
        loop {
            let (told, code) = look(libc::WEXITED | libc::WNOWAIT);
            let ends = [libc::CLD_EXITED, libc::CLD_KILLED, libc::CLD_DUMPED];
            if told && ends.contains(&code) {
                return true;
            }
            if told {
                // macOS also tells that a program was paused. It did not end.
                // Take that word, or the next look returns at once again.
                look(libc::WSTOPPED | libc::WNOHANG);
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return false;
            }
        }
    }
}

#[cfg(test)]
#[test]
fn whoever_waits_for_the_end_of_a_program_sleeps_until_then() -> Result<()> {
    use std::process::{Command, Stdio};
    // It ends when its input does.
    let mut program = if cfg!(windows) {
        let mut program = Command::new("cmd");
        program.args(["/d", "/c", "set /p line="]);
        program
    } else {
        Command::new("cat")
    };
    let program = program.stdin(Stdio::piped()).stdout(Stdio::null());
    let mut child = program.spawn()?;
    let input = child.stdin.take();
    let end = End::of(&child);
    let (tell, waits) = mpsc::channel();
    let waiting = thread::spawn(move || {
        let start = Instant::now();
        tell.send(()).unwrap();
        end.wait();
        (end, start.elapsed())
    });
    waits.recv()?;
    let pause = Duration::from_millis(100);
    thread::sleep(pause);
    anyhow::ensure!(child.try_wait()?.is_none(), "it ended too early");
    drop(input);
    let (end, slept) = waiting.join().unwrap();
    assert!(slept >= pause, "it returned after {slept:?}");
    // On a busy computer the end can come after the first look.
    while child.try_wait()?.is_none() {
        end.wait();
    }
    // Afterwards nobody waits any more.
    end.wait();
    Ok(())
}

#[cfg(all(unix, test))]
#[test]
fn a_paused_program_has_not_ended_and_holds_nobody_up() -> Result<()> {
    let program = PathBuf::from("/bin/cat");
    let process = Process::spawn(7, program, Vec::new(), std::env::temp_dir())?;
    let pid = process.session.pid as libc::pid_t;
    let signal = |signal| {
        // SAFETY: The program is a child of this test and still runs.
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0);
        thread::sleep(Duration::from_millis(200));
    };
    let process = Arc::new(process);
    for cols in [101, 102] {
        signal(libc::SIGSTOP);
        let (done, resized) = mpsc::channel();
        let paused = Arc::clone(&process);
        thread::spawn(move || done.send(paused.resize(cols, 30)));
        let resized = resized.recv_timeout(Duration::from_secs(3));
        resized.context("The terminal of a paused program is stuck")??;
        signal(libc::SIGCONT);
        assert_eq!(process.read(0)?.exit_code, None);
    }
    process.send(b"still here\n".to_vec())?;
    let began = Instant::now();
    while !String::from_utf8_lossy(&process.read(0)?.bytes).contains("still here") {
        anyhow::ensure!(began.elapsed() < Duration::from_secs(5), "No answer");
        thread::sleep(Duration::from_millis(10));
    }
    // SAFETY: As above.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    while process.read(0)?.exit_code.is_none() {
        anyhow::ensure!(began.elapsed() < Duration::from_secs(9), "It never ended");
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// Windows gives this code for a program that still runs too.
#[cfg(all(windows, test))]
#[test]
fn a_program_that_ends_with_259_has_ended() -> Result<()> {
    let program = PathBuf::from(std::env::var("SystemRoot")?).join(r"System32\cmd.exe");
    let args = ["/D", "/C", "exit 259"].map(String::from).to_vec();
    let process = Process::spawn(7, program, args, std::env::temp_dir())?;
    let began = Instant::now();
    let code = loop {
        if let Some(code) = process.read(0)?.exit_code {
            break code;
        }
        anyhow::ensure!(
            began.elapsed() < Duration::from_secs(60),
            "It still counts as running"
        );
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(code, 259);
    Ok(())
}

#[cfg(test)]
#[test]
fn a_quiet_session_is_hardly_looked_at() -> Result<()> {
    let process = waiting()?;
    let looks = || {
        let live = process.live.lock().unwrap();
        live.as_ref().map(|live| live.looks).context("It ended")
    };
    let (start, before) = (Instant::now(), looks()?);
    thread::sleep(Duration::from_millis(700));
    let more = looks()? - before;
    // Windows looks once a second. Without a wait it would be 50 times.
    let most = 2 + start.elapsed().as_secs();
    assert!(more <= most, "{more} looks");
    Ok(())
}

/// A program that waits for input that never comes.
#[cfg(test)]
fn waiting() -> Result<Process> {
    let (program, args) = if cfg!(windows) {
        let program = PathBuf::from(std::env::var("SystemRoot")?).join(r"System32\cmd.exe");
        (program, vec!["/D".into(), "/Q".into()])
    } else {
        (PathBuf::from("/bin/cat"), Vec::new())
    };
    Process::spawn(7, program, args, std::env::temp_dir())
}

#[cfg(test)]
#[test]
fn a_slow_look_does_not_cut_a_key() -> Result<()> {
    let empty = Arc::new(Mutex::new(crate::cli::scripted::screen("❯ ")));
    let mut process = waiting()?;
    let typed = process.as_agent(Provider::Claude, Renderer::drawn(empty));
    let agent = process.agent();
    let began = Instant::now();
    // A lone Escape now depends on what Claude is showing. The first
    // attempt must request a look without passing part of the key on.
    let retry = process.line.send(agent, b"\x1b".to_vec(), None, None);
    assert!(retry.unwrap_err().is::<LookFirst>());
    assert!(typed.try_recv().is_err());
    process.send(b"\x1b".to_vec())?;
    let look = Look {
        began,
        ..process.line.look(Provider::Claude, None)
    };
    // The two halves of a key never come this far apart.
    thread::sleep(Duration::from_millis(80));
    let rest = b"[D\r".to_vec();
    let notice = process.line.send(agent, rest, None, Some(&look))?;
    // It is still the key that leaves an agent from an empty line.
    assert!(notice.is_some());
    assert_eq!(typed.try_iter().flatten().collect::<Vec<_>>(), b"\x1b\r");
    Ok(())
}

#[cfg(test)]
#[test]
fn keys_that_wait_with_the_session_table_get_one_look() -> Result<()> {
    let (renderer, asked, show) = Renderer::held();
    let mut process = waiting()?;
    let typed = process.as_agent(Provider::Claude, renderer);
    let line = process.line();
    thread::scope(|scope| -> Result<()> {
        let sent = scope.spawn(|| process.send(b"\x04".to_vec()));
        asked.recv()?;
        // It draws all the time, so nobody can say what is in its line.
        line.prints(b"more");
        show.send(crate::cli::scripted::screen("❯ words"))?;
        assert!(sent.join().unwrap()?.is_some());
        Ok(())
    })?;
    assert!(asked.try_recv().is_err() && typed.try_recv().is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn nobody_waits_while_the_terminal_of_an_ended_program_closes() -> Result<()> {
    struct Closes(mpsc::Sender<()>, mpsc::Receiver<()>);
    impl Drop for Closes {
        fn drop(&mut self) {
            let _ = self.0.send(());
            let _ = self.1.recv();
        }
    }
    let mut process = waiting()?;
    let (tell, closes) = mpsc::channel();
    let (go_on, waits) = mpsc::channel();
    let mut live = process.live.lock().unwrap();
    live.as_mut().context("It ended")?.also = Some(Box::new(Closes(tell, waits)));
    drop(live);
    process.stop()?;
    closes.recv_timeout(Duration::from_secs(60))?;
    let free = process.live.try_lock().is_ok_and(|live| live.is_none());
    anyhow::ensure!(free, "Its keys and sizes wait until the terminal is closed");
    // Its session can't start again before that is over.
    assert!(!process.ended());
    go_on.send(())?;
    let start = Instant::now();
    while !process.ended() {
        anyhow::ensure!(start.elapsed() < Duration::from_secs(60), "It never ended");
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// PowerShell renders verbatim paths as provider-qualified prompts. Use the
/// ordinary drive path for the child only if it resolves to the same folder.
/// The saved identity, grant checks, UNC paths and long paths stay unchanged.
#[cfg(windows)]
fn windows_working_directory(folder: &std::path::Path) -> &std::path::Path {
    use std::path::{Component, Path, Prefix};
    let Some(short) = folder
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .map(Path::new)
    else {
        return folder;
    };
    if matches!(short.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
        && short.is_absolute()
        && short.as_os_str().len() < 248
        && short
            .canonicalize()
            .is_ok_and(|resolved| resolved == folder)
    {
        return short;
    }
    folder
}

#[cfg(all(test, windows))]
#[test]
fn paired_project_uses_the_same_directory_with_a_standard_shell_prompt() {
    let parent = tempfile::tempdir().unwrap();
    let folder = parent.path().join("Project with spaces");
    std::fs::create_dir(&folder).unwrap();
    let original = folder.canonicalize().unwrap();
    let cwd = windows_working_directory(&original);
    assert_eq!(cwd.canonicalize().unwrap(), original);
    assert!(!cwd.to_string_lossy().starts_with(r"\\?\"));
    for name in [
        r"\\?\UNC\server\folder",
        r"\\?\GLOBALROOT\Device\volume",
        r"relative\path",
    ] {
        let path = std::path::Path::new(name);
        assert_eq!(windows_working_directory(path), path);
    }
}

// portable-pty overlays Windows registry settings on top of the host's
// environment. That can restore a provider home or key the host explicitly
// removed, even for an isolated session. Use the actual parent environment,
// then apply the selected profile below.
#[cfg(windows)]
fn inherit_windows_environment(command: &mut CommandBuilder) {
    command.env_clear();
    for (name, value) in std::env::vars_os() {
        command.env(name, value);
    }
}

/// The host can start from an agent's own shell or a build script. Those turn
/// colors and pagers off for output that no person reads, and every terminal
/// of the host would keep that.
fn show_colors(command: &mut CommandBuilder) {
    const PAGERS: [&str; 3] = ["PAGER", "GIT_PAGER", "GH_PAGER"];
    for name in ["NO_COLOR", "FORCE_COLOR", "NODE_DISABLE_COLORS", "CLICOLOR"] {
        command.env_remove(name);
    }
    // A person who wants no pager sets one of them, not all three.
    let plain = |name: &&str| command.get_env(name).is_some_and(|value| value == "cat");
    if PAGERS.iter().all(plain) {
        for name in PAGERS {
            command.env_remove(name);
        }
    }
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
}

#[cfg(test)]
#[test]
fn a_terminal_has_colors_even_when_the_host_started_without_them() {
    let mut command = CommandBuilder::new("unused");
    command.env_clear();
    for (name, value) in [
        ("NO_COLOR", "1"),
        ("FORCE_COLOR", "0"),
        ("COLORTERM", ""),
        ("TERM", "dumb"),
        ("PAGER", "cat"),
        ("GIT_PAGER", "cat"),
        ("GH_PAGER", "cat"),
        ("EDITOR", "vim"),
    ] {
        command.env(name, value);
    }
    show_colors(&mut command);
    let left = |command: &CommandBuilder, name: &str| {
        let value = command.get_env(name)?;
        Some(value.to_string_lossy().into_owned())
    };
    for gone in ["NO_COLOR", "FORCE_COLOR", "PAGER", "GIT_PAGER", "GH_PAGER"] {
        assert_eq!(left(&command, gone), None, "{gone}");
    }
    assert_eq!(left(&command, "TERM").as_deref(), Some("xterm-256color"));
    assert_eq!(left(&command, "COLORTERM").as_deref(), Some("truecolor"));
    assert_eq!(left(&command, "EDITOR").as_deref(), Some("vim"));

    command.env("GIT_PAGER", "cat");
    show_colors(&mut command);
    assert_eq!(left(&command, "GIT_PAGER").as_deref(), Some("cat"));
}

#[cfg(all(windows, test))]
#[test]
fn a_terminal_does_not_restore_overrides_missing_from_the_parent() {
    let mut command = CommandBuilder::new("unused.exe");
    let key = "TOGLE_TEST_REGISTRY_ONLY_API_KEY";
    command.env(key, "registry value");
    command.env("HERMES_HOME", "registry profile");
    inherit_windows_environment(&mut command);
    for name in [key, "HERMES_HOME", "PATH", "TEMP"] {
        assert_eq!(command.get_env(name), std::env::var_os(name).as_deref());
    }
}

/// The command prompt used to end right after such a start. Only a test that
/// typed late enough noticed.
#[cfg(all(windows, test))]
#[test]
fn a_program_runs_whichever_slash_its_path_has() -> Result<()> {
    let windows = std::env::var("SystemRoot")?;
    for path in [r"System32\cmd.exe", "System32/cmd.exe"] {
        let program = PathBuf::from(format!(r"{windows}\{path}"));
        let args = vec!["/D".into(), "/Q".into()];
        let process = Process::spawn(7, program, args, std::env::temp_dir())?;
        let (began, mut typed) = (Instant::now(), false);
        let code = loop {
            anyhow::ensure!(
                began.elapsed() < Duration::from_secs(60),
                "{path} is silent"
            );
            let output = process.read(0)?;
            if let Some(code) = output.exit_code {
                break code;
            }
            if !typed && output.bytes.contains(&b'>') {
                process.send(b"exit 23\r".to_vec())?;
                typed = true;
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert_eq!((typed, code), (true, 23), "{path}");
    }
    Ok(())
}

impl Process {
    pub fn spawn(id: u64, program: PathBuf, args: Vec<String>, folder: PathBuf) -> Result<Self> {
        Self::spawn_in(id, program, args, folder, None)
    }

    pub fn spawn_in(
        id: u64,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        profile: Option<(Provider, &std::path::Path)>,
    ) -> Result<Self> {
        Self::spawn_configured(id, program, args, folder, profile, None, None)
    }

    /// An agent with the key for its tools. Nothing but its environment has it.
    pub(crate) fn spawn_agent(
        id: u64,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        profile: (Provider, &std::path::Path),
        key: Option<&togle_session::SecretText>,
    ) -> Result<Self> {
        Self::spawn_configured(id, program, args, folder, Some(profile), None, key)
    }

    pub(crate) fn spawn_program(
        id: u64,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        executable: &str,
        submitted: bool,
    ) -> Result<Self> {
        let monitor = status::Monitor::new(executable, submitted);
        let mut process =
            Self::spawn_configured(id, program, args, folder, None, Some(monitor), None)?;
        process.session.set_agent_status(process.program_status());
        Ok(process)
    }

    fn spawn_configured(
        id: u64,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        profile: Option<(Provider, &std::path::Path)>,
        monitor: Option<status::Monitor>,
        key: Option<&togle_session::SecretText>,
    ) -> Result<Self> {
        Self::spawn_with_timings(
            id,
            program,
            args,
            folder,
            profile,
            monitor,
            key,
            TurnTimings::default(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_with_timings(
        id: u64,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        profile: Option<(Provider, &std::path::Path)>,
        monitor: Option<status::Monitor>,
        key: Option<&togle_session::SecretText>,
        timings: TurnTimings,
    ) -> Result<Self> {
        anyhow::ensure!(
            program.is_absolute() && program.is_file(),
            "Choose an absolute executable path"
        );
        anyhow::ensure!(
            folder.is_absolute() && folder.is_dir(),
            "Choose an existing absolute folder"
        );
        let (input, queued) = mpsc::sync_channel(32);
        let input = PtyInput::Writer(input);
        let watch = Arc::<Watch>::default();
        let live: Arc<Mutex<Option<LiveProcess>>> = Arc::new(Mutex::new(None));
        #[cfg(windows)]
        let monitored = monitor.is_some();
        let transcript = Arc::new(Mutex::new(Transcript {
            monitor,
            updated: Some(std::time::SystemTime::now()),
            ..Transcript::default()
        }));
        let turn_input = Arc::new(Mutex::new(TurnInput::new()));
        let renderer = std::env::var_os("TOGLE_GHOSTTY_VT")
            .map(PathBuf::from)
            .map(|path| {
                let watched = watch.clone();
                let notify = Arc::new(move || watched.changed());
                let pty_live = Arc::downgrade(&live);
                let pty_resize: crate::renderer::PtyResize = Arc::new(move |cols, rows| {
                    let live = pty_live.upgrade().context("Session ended")?;
                    let guard = live.lock().unwrap();
                    let live = guard.as_ref().context("Session ended")?;
                    live.master.resize(grid(cols, rows))
                });
                let held_tx = Arc::downgrade(&transcript);
                let on_held_output: crate::renderer::HeldNotify = Arc::new(move |bytes| {
                    if let Some(tx) = held_tx.upgrade() {
                        // A held redraw predates deferred keyboard input.
                        let mut output = tx.lock().unwrap();
                        let pending = output.pending_input;
                        output.keep(bytes);
                        output.pending_input |= pending;
                    }
                });
                let main_tx = Arc::downgrade(&transcript);
                let on_main_changed: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                    if let Some(tx) = main_tx.upgrade() {
                        let mut output = tx.lock().unwrap();
                        output.revision = output.revision.wrapping_add(1);
                        output.updated = Some(std::time::SystemTime::now());
                    }
                });
                Renderer::start_configured(RendererConfig {
                    library: path,
                    input: input.clone(),
                    on_change: Some(notify),
                    pty_resize: Some(pty_resize),
                    on_held_output: Some(on_held_output),
                    on_main_changed: Some(on_main_changed),
                    turn_input: turn_input.clone(),
                    timings,
                })
            })
            .transpose()?;
        let pair = native_pty_system().openpty(grid(SIZE.0, SIZE.1))?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        // cmd.exe looks for its options in its own path too, and takes
        // `System32/cmd.exe` for `/c md.exe`.
        #[cfg(windows)]
        let program: PathBuf = program.components().collect();
        let mut command = CommandBuilder::new(program);
        #[cfg(windows)]
        inherit_windows_environment(&mut command);
        command.args(args);
        #[cfg(windows)]
        command.cwd(windows_working_directory(&folder));
        #[cfg(not(windows))]
        command.cwd(&folder);
        for (name, value) in crate::local::environment(profile)? {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            }
        }
        if let Some(key) = key {
            command.env(crate::cli::tools::KEY, &key.0);
        }
        show_colors(&mut command);
        if let Some(monitor) = &transcript.lock().unwrap().monitor {
            monitor.environment(&mut command);
        }
        let mut child = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        let Some(pid) = child.process_id() else {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Terminal process has no PID");
        };
        #[cfg(windows)]
        let job = match child
            .as_raw_handle()
            .context("Missing terminal process handle")
            .and_then(|handle| {
                if monitored {
                    agents::enter(handle)?;
                }
                process_job(handle, profile.map(|(provider, _)| provider))
            }) {
            Ok(job) => job,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let end = End::of(&*child);
        let live_process = LiveProcess {
            master: pair.master,
            child,
            #[cfg(windows)]
            job,
            #[cfg(test)]
            looks: 0,
            #[cfg(test)]
            also: None,
        };
        *live.lock().unwrap() = Some(live_process);
        let output = Arc::clone(&transcript);
        let ti = Arc::clone(&turn_input);
        let screen = renderer.clone();
        let watched = watch.clone();
        #[cfg(windows)]
        let (cursor_request, starting) = mpsc::channel();
        let read = thread::spawn(move || {
            #[cfg(windows)]
            {
                // portable-pty enables PSEUDOCONSOLE_INHERIT_CURSOR. ConPTY
                // pauses startup until the host reports the initial cursor.
                let mut prefix = Vec::new();
                let _ = reader.by_ref().take(4).read_to_end(&mut prefix);
                let reply = prefix == b"\x1b[6n";
                let _ = cursor_request.send(reply);
                if !reply {
                    Transcript::output(&output, Some(&ti), &prefix, screen.as_ref());
                }
            }
            let mut bytes = [0u8; 4096];
            loop {
                match reader.read(&mut bytes) {
                    Ok(0) => break,
                    Ok(count) => {
                        Transcript::output(&output, Some(&ti), &bytes[..count], screen.as_ref());
                        if screen.is_none() {
                            watched.changed();
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
        let writes = turn_input.clone();
        thread::spawn(move || {
            #[cfg(windows)]
            if starting.recv().unwrap_or(false)
                && writer
                    .write_all(b"\x1b[1;1R")
                    .and_then(|()| writer.flush())
                    .is_err()
            {
                writes.lock().unwrap().writer_failed();
                return;
            }
            for packet in queued {
                if writer
                    .write_all(&packet.bytes)
                    .and_then(|()| writer.flush())
                    .is_err()
                {
                    writes.lock().unwrap().writer_failed();
                    break;
                }
                writes.lock().unwrap().flushed(packet.keyboard);
            }
        });
        let active = Arc::clone(&live);
        let output = Arc::clone(&transcript);
        let watched = watch.clone();
        thread::spawn(move || {
            let mut ended = false;
            let (code, gone) = loop {
                {
                    let mut active = active.lock().unwrap();
                    let live = active.as_mut().unwrap();
                    #[cfg(test)]
                    {
                        live.looks += 1;
                    }
                    // A program can end with 259. Windows gives the same code
                    // for one that still runs, so `try_wait` never sees its end.
                    // Nobody else may wait here. Everyone needs this lock.
                    let status = if ended && cfg!(windows) {
                        live.child.wait().map(Some)
                    } else {
                        live.child.try_wait()
                    };
                    let code = match status {
                        Ok(None) => None,
                        Ok(Some(status)) => Some(status.exit_code()),
                        Err(_) => Some(1),
                    };
                    if let Some(code) = code {
                        break (code, active.take());
                    }
                }
                // The last output can still be on its way to the PTY, so it
                // stays open for a moment after the end.
                ended = end.wait();
                thread::sleep(Duration::from_millis(20));
            };
            // Close the PTY before joining its reader so final output precedes exit.
            // Windows can take a while for that, so nobody waits for it.
            drop(gone);
            let _ = read.join();
            let mut output = output.lock().unwrap();
            output.exit_code = Some(code);
            output.updated = Some(std::time::SystemTime::now());
            drop(output);
            watched.changed();
        });
        Ok(Self {
            session: Session {
                id,
                pid,
                folder,
                parent: None,
                ended: false,
                codex_profile: None,
                label: None,
                sign_in: false,
                waiting: 0,
                commands_running: false,
                new_turn: None,
                agent_status: None,
                working: false,
                background_job: None,
                account_agent: false,
                queued_start: false,
                can_resume: false,
                legacy_chat: false,
                cli: None,
                program: None,
                updated_at: 0,
                imported: None,
                outside: None,
            },
            profile_home: profile.map(|(_, home)| home.to_owned()),
            line: Arc::new(Line {
                attached: Mutex::default(),
                transcript,
                live,
                input: Mutex::new(Some(input)),
                renderer,
                turn_input,
                other_sizes: Mutex::new(Vec::new()),
                size: Mutex::new(SIZE),
                seen: Mutex::new(Instant::now()),
                watch,
            }),
        })
    }

    /// A terminal without a program behind it.
    #[cfg(test)]
    pub(crate) fn pretended(session: Session, updated: std::time::SystemTime) -> Self {
        let transcript = Transcript {
            exit_code: session.ended.then_some(0),
            updated: Some(updated),
            ..Transcript::default()
        };
        Self {
            session,
            profile_home: None,
            line: Arc::new(Line {
                attached: Mutex::default(),
                transcript: Arc::new(Mutex::new(transcript)),
                live: Arc::default(),
                input: Mutex::new(None),
                renderer: None,
                turn_input: Arc::new(Mutex::new(TurnInput::new())),
                other_sizes: Mutex::new(Vec::new()),
                size: Mutex::new(SIZE),
                seen: Mutex::new(Instant::now()),
                watch: Arc::default(),
            }),
        }
    }

    /// The terminal of a pretend agent.
    #[cfg(test)]
    pub(crate) fn of(port: &AgentPort, session: Session) -> Self {
        let mut process = Self::pretended(session, std::time::SystemTime::now());
        let line = Arc::get_mut(&mut process.line).unwrap();
        line.transcript = port.transcript.clone();
        line.renderer = port.renderer.clone();
        line.turn_input = port.turn_input.clone();
        line.input = Mutex::new(Some(port.input.clone()));
        process
    }

    /// A one-slot PTY channel whose writer is driven by the test.
    #[cfg(all(test, feature = "geni-api"))]
    pub(crate) fn fixture_writer(&self) -> mpsc::Receiver<crate::renderer::turns::PtyWrite> {
        let (tx, rx) = mpsc::sync_channel(1);
        *self.input.lock().unwrap() = Some(PtyInput::Writer(tx));
        self.turn_input
            .lock()
            .unwrap()
            .try_begin_turn(Instant::now(), Duration::ZERO)
            .unwrap();
        rx
    }

    #[cfg(all(test, feature = "geni-api"))]
    pub(crate) fn fixture_finish_turn(&self) {
        self.turn_input
            .lock()
            .unwrap()
            .finish_turn(&self.sender().unwrap());
    }

    #[cfg(all(test, feature = "geni-api"))]
    pub(crate) fn fixture_flush(&self, packet: crate::renderer::turns::PtyWrite) {
        assert!(packet.keyboard);
        self.turn_input.lock().unwrap().flushed(packet.keyboard);
    }

    /// Same keyboard, editor and input queue as a person uses. A scripted
    /// agent has a test channel in place of a live OS process.
    #[cfg(all(test, feature = "geni-api"))]
    pub(crate) fn scripted_keys(&self, keys: &[u8]) {
        let provider = self.session.cli.as_ref().unwrap().provider;
        let look = self.line.look(provider, None);
        self.line
            .send_open(Some(provider), keys.to_vec(), None, Some(&look))
            .unwrap();
    }

    /// Makes an agent of it that draws with `renderer`. What is typed into it
    /// comes out of the returned end.
    #[cfg(test)]
    pub(crate) fn as_agent(
        &mut self,
        provider: Provider,
        renderer: Renderer,
    ) -> mpsc::Receiver<Vec<u8>> {
        let profile = serde_json::json!({"provider": provider, "id": "test", "name": "Test"});
        self.session.cli = Some(serde_json::from_value(profile).unwrap());
        self.draws_with(renderer)
    }

    /// What is typed into it comes out of the returned end.
    #[cfg(test)]
    pub(crate) fn draws_with(&mut self, renderer: Renderer) -> mpsc::Receiver<Vec<u8>> {
        let (input, typed) = mpsc::sync_channel(32);
        let line = Arc::new(Line {
            attached: Mutex::default(),
            transcript: Arc::default(),
            live: self.live.clone(),
            input: Mutex::new(Some(PtyInput::Screen(input))),
            renderer: Some(renderer),
            turn_input: Arc::new(Mutex::new(TurnInput::new())),
            other_sizes: Mutex::new(Vec::new()),
            size: Mutex::new(SIZE),
            seen: Mutex::new(Instant::now()),
            watch: Arc::default(),
        });
        // The real program runs on only while its keyboard is there.
        std::mem::forget(std::mem::replace(&mut self.line, line));
        typed
    }

    pub(crate) fn line(&self) -> Arc<Line> {
        self.line.clone()
    }

    /// The agent that this terminal stays on.
    pub(crate) fn agent(&self) -> Option<Provider> {
        let cli = self.session.cli.as_ref();
        cli.filter(|_| self.session.agent_item())
            .map(|profile| profile.provider)
    }

    pub(crate) fn screen_read(&self) -> Option<ScreenRead> {
        self.line.screen_read(self.session.program.is_some())
    }

    pub fn screen(&self, revision: Option<u64>, history_rows: u32) -> Result<Option<Screen>> {
        self.looked();
        self.screen_read()
            .map(|reader| reader.read(revision, history_rows))
            .transpose()
    }

    pub fn send(&self, bytes: Vec<u8>) -> Result<Option<String>> {
        let mut look = None;
        loop {
            let sent = self.send_by(bytes.clone(), None, look.as_ref());
            match (&sent, self.agent()) {
                (Err(error), Some(agent)) if error.is::<LookFirst>() => {
                    // Whoever calls this has the session table, so one look
                    // has to do.
                    look = Some(Look {
                        count: Look::MOST,
                        ..self.line.look(agent, look)
                    });
                }
                _ => return sent,
            }
        }
    }

    /// Never waits. Some keys fail with `LookFirst` without a look.
    pub(crate) fn send_by(
        &self,
        bytes: Vec<u8>,
        retry: Option<&InputFull>,
        look: Option<&Look>,
    ) -> Result<Option<String>> {
        self.line.send(self.agent(), bytes, retry, look)
    }

    pub fn stop(&mut self) -> Result<()> {
        if let Some(live) = self.live.lock().unwrap().as_mut() {
            live.stop()?;
            self.transcript.lock().unwrap().stopped = true;
        }
        self.input.lock().unwrap().take();
        Ok(())
    }
}

impl Line {
    fn sender(&self) -> Result<PtyInput> {
        let input = self.input.lock().unwrap();
        input.clone().context("Session is stopping")
    }

    /// `tell` hears of the next change of the screen, once.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn watch(&self, tell: &Tell) {
        *self.watch.tell.lock().unwrap() = Some(tell.clone());
        self.watch.waits.store(true, Ordering::Release);
    }

    /// Whether anything happened on the screen since `watch`.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn changed(&self) -> bool {
        !self.watch.waits.load(Ordering::Acquire)
    }

    /// How long nobody looked at a program that nobody typed into.
    pub(crate) fn unused_for(&self) -> Option<Duration> {
        let transcript = self.transcript.lock().unwrap();
        let unused = !transcript.used && transcript.exit_code.is_none();
        unused.then(|| self.seen.lock().unwrap().elapsed())
    }

    pub(crate) fn updated_millis(&self) -> u64 {
        self.transcript
            .lock()
            .unwrap()
            .updated
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
            .unwrap_or_default()
    }

    pub fn read(&self, after: u64) -> Result<Output> {
        self.transcript.lock().unwrap().since(after)
    }

    pub fn ended(&self) -> bool {
        // A new process must not reuse an archive until the last write to
        // this one's journal is durable, including a failed delivery.
        let output = self.transcript.lock().unwrap();
        output.exit_code.is_some() && !output.chat_write
    }

    /// How the program ended.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn exit(&self) -> Option<togle_session::ProgramExit> {
        self.transcript.lock().unwrap().exit()
    }

    /// Whether a window or a device asked for its screen in this time.
    pub(crate) fn looked_within(&self, time: Duration) -> bool {
        self.seen.lock().unwrap().elapsed() < time
    }

    /// A person has it in a window or on a device.
    pub(crate) fn looked(&self) {
        *self.seen.lock().unwrap() = Instant::now();
    }

    /// `program` says that Togle knows the agent only by its screen.
    pub(crate) fn screen_read(&self, program: bool) -> Option<ScreenRead> {
        let renderer = self.renderer.clone()?;
        Some(ScreenRead {
            renderer,
            transcript: self.transcript.clone(),
            program,
        })
    }

    /// The program draws something.
    #[cfg(test)]
    pub(crate) fn prints(&self, bytes: &[u8]) {
        Transcript::output(&self.transcript, Some(&self.turn_input), bytes, None);
        self.watch.changed();
    }

    /// Waits for the renderer, so nobody should hold anything meanwhile.
    pub(crate) fn look(&self, agent: Provider, earlier: Option<Look>) -> Look {
        let (began, count) = earlier.map_or((Instant::now(), 0), |look| (look.began, look.count));
        let output = self.transcript.lock().unwrap();
        let at = (output.revision, output.pending_input);
        drop(output);
        let frame = self
            .screen_read(false)
            .and_then(|reader| reader.read(None, 0).ok()?.frame);
        Look {
            owner: Arc::downgrade(&self.transcript),
            at,
            editor: frame.map(|frame| attached::Editor::read(&frame, agent)),
            began,
            count: count + 1,
        }
    }

    /// Keys of a person. `agent` keeps the terminal on its conversation. Some
    /// of its keys need a `look` and fail with `LookFirst` without one.
    pub(crate) fn send(
        &self,
        agent: Option<Provider>,
        bytes: Vec<u8>,
        retry: Option<&InputFull>,
        look: Option<&Look>,
    ) -> Result<Option<String>> {
        anyhow::ensure!(self.live.lock().unwrap().is_some(), "Session ended");
        self.send_open(agent, bytes, retry, look)
    }

    fn send_open(
        &self,
        agent: Option<Provider>,
        bytes: Vec<u8>,
        retry: Option<&InputFull>,
        look: Option<&Look>,
    ) -> Result<Option<String>> {
        // The owner retries a full queue on the same input sequence. Do
        // not even update its key filter while Chat is checking an echo.
        self.check_input(&self.transcript.lock().unwrap(), retry)?;
        if let Some(provider) = agent {
            let mut keys = self.attached.lock().unwrap();
            let mut next = keys.clone();
            // The terminal draws nothing between this and the keys.
            let mut output = self.transcript.lock().unwrap();
            let editor = match look {
                Some(look) => look.editor(&self.transcript, &output)?,
                None => None,
            };
            let mut needed = false;
            // A look takes no part in the time between two keys.
            let now = look.map_or_else(Instant::now, |look| look.began);
            let filtered = next.filter_at(now, provider, &bytes, || {
                needed = true;
                editor
            });
            anyhow::ensure!(!needed || look.is_some(), LookFirst);
            // Commit the line only after the PTY accepted the write. On a
            // full queue the same sequence can safely be tried again.
            if !filtered.bytes.is_empty() {
                self.enqueue_checked(
                    &mut output,
                    filtered.bytes,
                    filtered.editing,
                    retry,
                    filtered.dismissal,
                )?;
                if filtered.message {
                    output.terminal_message = Some(output.entered);
                    #[cfg(feature = "geni-api")]
                    {
                        output.personal_turn = true;
                    }
                }
            }
            // A split marker can be accepted without producing any bytes.
            output.incomplete_input = next.incomplete();
            *keys = next;
            return Ok(filtered.notice);
        }
        let submitted = matches!(bytes.last(), Some(b'\r' | b'\n' | 3));
        let empty = matches!(bytes.as_slice(), b"\r" | b"\n" | b"\r\n" | [3]);
        if !empty
            && let Some(renderer) = &self.renderer
            && !self.transcript.lock().unwrap().manual_edit
        {
            renderer.begin();
        }
        let mut output = self.transcript.lock().unwrap();
        let cancelled = output.manual_edit && bytes == [3];
        self.enqueue_checked(&mut output, bytes, Some(!submitted), retry, false)?;
        if cancelled && let Some(renderer) = &self.renderer {
            renderer.cancel_line();
        }
        Ok(None)
    }

    fn check_input(&self, output: &Transcript, retry: Option<&InputFull>) -> Result<()> {
        anyhow::ensure!(
            retry.is_none_or(|held| held.current(&self.transcript, output)),
            "The terminal prompt changed"
        );
        anyhow::ensure!(!output.chat_write, InputFull::new(&self.transcript, output));
        Ok(())
    }

    #[cfg(test)]
    fn enqueue(&self, bytes: Vec<u8>, editing: Option<bool>) -> Result<()> {
        self.enqueue_checked(
            &mut self.transcript.lock().unwrap(),
            bytes,
            editing,
            None,
            false,
        )
    }

    fn enqueue_checked(
        &self,
        output: &mut Transcript,
        bytes: Vec<u8>,
        editing: Option<bool>,
        retry: Option<&InputFull>,
        dismissal: bool,
    ) -> Result<()> {
        // A longer sequence that starts with Escape is another key.
        let interrupts = bytes == b"\x1b" && !dismissal || bytes.contains(&3);
        let enters = enters(&bytes);
        self.check_input(output, retry)?;
        let next = output
            .monitor
            .as_ref()
            .and_then(|monitor| monitor.after_keys(&bytes));
        let sender = self.sender()?;
        let deferred = self
            .turn_input
            .lock()
            .unwrap()
            .record_typed_or_defer(bytes, &sender)
            .map_err(|error| match error {
                DeferError::Full => anyhow::Error::new(InputFull::new(&self.transcript, output)),
                DeferError::Disconnected => anyhow::anyhow!("Terminal stopped accepting input"),
            })?;
        if deferred && let Some(renderer) = &self.renderer {
            renderer.hurry();
        }
        output.revision = output.revision.wrapping_add(1);
        output.takes();
        if let (Some(monitor), Some(turn)) = (&mut output.monitor, next) {
            monitor.turn = turn;
        }
        output.entered = output.entered.wrapping_add(enters.into());
        if interrupts {
            #[cfg(feature = "geni-api")]
            {
                output.personal_turn = false;
            }
            output.interrupts = output.interrupts.wrapping_add(1);
            output.terminal_message = None;
            output.interrupted = Some(std::time::SystemTime::now());
        }
        if let Some(editing) = editing {
            output.manual_edit = editing;
        }
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        self.resize_changed(cols, rows).map(|_| ())
    }

    pub fn resize_changed(&self, cols: u16, rows: u16) -> Result<bool> {
        self.sender()?;
        let live = self.live.lock().unwrap();
        let live = live.as_ref().context("Session ended")?;
        let mut size = self.size.lock().unwrap();
        if *size == (cols, rows) {
            // A program draws everything again when it gets a size.
            return Ok(false);
        }
        let switching = if let Some(renderer) = &self.renderer {
            anyhow::ensure!(
                u32::from(cols) * u32::from(rows) <= togle_session::LARGE_TERMINAL_CELLS,
                "Terminal grid is too large"
            );
            let mut output = self.transcript.lock().unwrap();
            anyhow::ensure!(!output.feeding, "Ghostty renderer is busy");
            renderer.resize(cols, rows)?;
            output.revision = output.revision.wrapping_add(1);
            drop(output);
            self.turn_input.lock().unwrap().request_hurry()
        } else {
            false
        };
        if !switching {
            live.master.resize(grid(cols, rows))?;
        }
        *size = (cols, rows);
        if self.renderer.is_none() {
            self.watch.changed();
        }
        Ok(true)
    }

    pub(crate) fn set_other_sizes(&self, sizes: Vec<(u16, u16)>) {
        let mut current = self.other_sizes.lock().unwrap();
        if *current == sizes {
            return;
        }
        *current = sizes.clone();
        drop(current);
        if let Some(renderer) = &self.renderer {
            renderer.set_other_sizes(sizes);
        }
    }

    /// The next keys come from a device with a screen of this size. None for
    /// the main one. The program draws for that device first.
    pub(crate) fn types_on(&self, size: Option<(u16, u16)>) {
        self.turn_input.lock().unwrap().types_on(size);
    }

    #[cfg(all(test, unix))]
    pub(crate) fn device_drawing(
        &self,
        size: (u16, u16),
    ) -> Result<Option<crate::renderer::DeviceDrawing>> {
        self.renderer
            .as_ref()
            .context("No renderer")?
            .device_drawing(size)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn turn_stats(&self) -> Result<crate::renderer::turns::TurnStats> {
        self.renderer.as_ref().context("No renderer")?.turn_stats()
    }

    #[cfg(all(test, unix))]
    pub(crate) fn spawn_for_turn_test(
        id: u64,
        program: PathBuf,
        args: Vec<String>,
        folder: PathBuf,
        timings: TurnTimings,
    ) -> Result<Process> {
        Process::spawn_with_timings(id, program, args, folder, None, None, None, timings)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl Process {
    /// Whether this program runs in the terminal, or something that runs there
    /// started it. A program that left the terminal's job or its Unix session
    /// does not count, and neither does one that nobody can ask about.
    pub(crate) fn started(&self, pid: u32) -> bool {
        let live = self.live.lock().unwrap();
        live.as_ref().is_some_and(|live| live.started(pid))
    }
}

fn grid(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl LiveProcess {
    /// Every terminal is a session of its own, and its programs stay in it.
    #[cfg(unix)]
    fn runs(&self, pid: u32) -> bool {
        let leader = self
            .child
            .process_id()
            .and_then(|pid| i32::try_from(pid).ok());
        let session = i32::try_from(pid).map(|pid| unsafe { libc::getsid(pid) });
        leader.is_some_and(|leader| session == Ok(leader))
    }

    #[cfg(windows)]
    fn runs(&self, pid: u32) -> bool {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::{
            JobObjects::IsProcessInJob,
            Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        };

        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return false;
        }
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut inside = 0;
        let job = self.job.as_raw_handle();
        let asked = unsafe { IsProcessInJob(process.as_raw_handle(), job, &mut inside) };
        asked != 0 && inside != 0
    }

    #[cfg(unix)]
    fn stop(&mut self) -> Result<()> {
        let leader = self
            .child
            .process_id()
            .context("Missing process group leader")? as libc::pid_t;
        let foreground = self
            .master
            .process_group_leader()
            .filter(|&group| group > 0 && group != leader);
        for group in foreground.into_iter().chain([leader]) {
            // portable-pty creates a new session with the CLI as its leader.
            if unsafe { libc::killpg(group, libc::SIGKILL) } == -1 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(error.into());
                }
            }
        }
        Ok(())
    }

    #[cfg(windows)]
    fn started(&self, pid: u32) -> bool {
        in_job(pid, &self.job) == Some(true)
    }

    #[cfg(unix)]
    fn started(&self, pid: u32) -> bool {
        // portable-pty makes the CLI the leader of a session of its own.
        let Some(leader) = self.child.process_id() else {
            return false;
        };
        let session = unsafe { libc::getsid(pid as libc::pid_t) };
        session > 0 && session as u32 == leader
    }

    #[cfg(windows)]
    fn stop(&mut self) -> Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;

        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

/// Whether a program belongs to a job. `None` when Windows does not say.
#[cfg(windows)]
fn in_job(pid: u32, job: &std::os::windows::io::OwnedHandle) -> Option<bool> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::{
        JobObjects::IsProcessInJob,
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };

    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return None;
    }
    // The handle has no other owner.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut inside = 0;
    let asked = unsafe {
        IsProcessInJob(
            process.as_raw_handle(),
            job.as_raw_handle(),
            &raw mut inside,
        )
    };
    (asked != 0).then_some(inside != 0)
}

/// One Windows job around every agent that this host starts, with everything
/// that such an agent starts. It ends nothing and limits nothing. It only says
/// who belongs to an agent.
#[cfg(windows)]
pub(crate) mod agents {
    use anyhow::{Context, Result};
    use std::{
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
        sync::LazyLock,
    };
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};

    static JOB: LazyLock<Option<OwnedHandle>> = LazyLock::new(|| {
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        (!raw.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(raw) })
    });

    /// The agent enters it before its own job, which then lies inside.
    pub fn enter(process: RawHandle) -> Result<()> {
        let job = JOB
            .as_ref()
            .context("Could not make the job of the agents")?;
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } == 0 {
            return Err(std::io::Error::last_os_error())
                .context("Could not assign the agent to its Windows job");
        }
        Ok(())
    }

    pub fn has(pid: u32) -> Option<bool> {
        super::in_job(pid, JOB.as_ref()?)
    }
}

/// With a provider the program is an agent.
#[cfg(windows)]
pub(crate) fn process_job(
    process: std::os::windows::io::RawHandle,
    provider: Option<Provider>,
) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::System::JobObjects::*;

    if provider.is_some() {
        agents::enter(process)?;
    }

    // The owned handle is the only owner of this unnamed job.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let job = unsafe { std::os::windows::io::OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // The installed Hermes CLI explicitly detaches its own per-profile
    // gateway on Windows. Keep the terminal and ordinary children in this
    // job. Only an explicit CREATE_BREAKAWAY_FROM_JOB request can leave it.
    if provider == Some(Provider::Hermes) {
        limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    }
    let configured = unsafe {
        SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) != 0
            && AssignProcessToJobObject(raw, process) != 0
    };
    if !configured {
        return Err(std::io::Error::last_os_error())
            .context("Could not assign terminal to its Windows job");
    }
    Ok(job)
}
