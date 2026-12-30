//! Display-only status for agents launched by command. The structured terminal
//! protocol takes precedence. Screen adapters can never allow sending input,
//! grant a permission, or mark a task done.
mod osc;
mod screen;
#[cfg(test)]
mod tests;

pub(crate) use osc::{Scanner as OscScanner, Signal as OscSignal};

use super::{CommandBuilder, Process, Renderer, Transcript};
use screen::{Adapter, Evidence};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use togle_session::{AgentStatus, Frame, ProgramExit};

pub(super) struct Monitor {
    adapter: Adapter,
    scanner: osc::Scanner,
    structured: bool,
    pub(super) turn: Turn,
    sampled: Option<u64>,
    sampled_prompt: bool,
    last_probe: Option<Instant>,
    pending: Option<(u64, mpsc::Receiver<Option<Evidence>>)>,
}

/// Only the effect of accepted keys is remembered. No draft text, prompts
/// or answers are stored. Paste mode can span several remote input packets.
#[derive(Clone, Copy)]
pub(super) struct Turn {
    status: AgentStatus,
    in_turn: bool,
    draft_len: usize,
    pasting: bool,
    submitted: Option<Instant>,
    last: Evidence,
    answer: Option<u64>,
}

impl Turn {
    fn display(&self, now: Instant) -> AgentStatus {
        // An Enter is provisional until the CLI reacts. An unchanged
        // editor settles to idle. Silence cannot finish a turn, and a real
        // spinner or structured work report remains valid across long pauses.
        if self.status == AgentStatus::Working
            && self
                .submitted
                .is_some_and(|at| now.duration_since(at) >= Duration::from_secs(1))
        {
            return match self.last {
                Evidence::Question(_) => AgentStatus::Waiting,
                Evidence::Unknown | Evidence::Working => AgentStatus::Working,
                _ => AgentStatus::Idle,
            };
        }
        self.status
    }

    fn keys(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let len = super::attached::key_length(bytes).unwrap_or(bytes.len());
            let (key, rest) = bytes.split_at(len);
            bytes = rest;
            match key {
                b"\x1b[200~" => self.pasting = true,
                b"\x1b[201~" => self.pasting = false,
                // Escape dismisses some menus but leaves other file-review
                // questions open. Wait for the new screen before resolving it.
                b"\x1b" if !self.pasting && self.status == AgentStatus::Waiting => {
                    self.draft_len = 0;
                }
                b"\x1b" | b"\x03" if !self.pasting => {
                    self.in_turn = false;
                    self.draft_len = 0;
                    self.status = AgentStatus::Idle;
                    self.submitted = None;
                }
                b"\x15" if !self.pasting => self.draft_len = 0,
                b"\x08" | b"\x7f" if !self.pasting => {
                    self.draft_len = self.draft_len.saturating_sub(1)
                }
                b"\r" | b"\n" if !self.pasting => {
                    let answering = self.status == AgentStatus::Waiting;
                    if self.draft_len > 0 || answering {
                        // Answering a login or trust dialog is not a new turn.
                        self.in_turn |= !answering;
                        self.submitted = Some(Instant::now());
                        self.status = if self.in_turn {
                            AgentStatus::Working
                        } else {
                            AgentStatus::Idle
                        };
                    }
                    self.draft_len = 0;
                }
                [b' '..=b'~' | 0xc0..=0xff] => self.draft_len = self.draft_len.saturating_add(1),
                _ => {} // Mouse, focus, cursor motion and UTF-8 continuation bytes.
            }
        }
    }
}

impl Monitor {
    pub(super) fn new(executable: &str, submitted: bool) -> Self {
        Self {
            adapter: Adapter::for_program(executable),
            scanner: osc::Scanner::default(),
            structured: false,
            turn: Turn {
                status: if submitted {
                    AgentStatus::Working
                } else {
                    AgentStatus::Idle
                },
                in_turn: submitted,
                draft_len: 0,
                pasting: false,
                submitted: submitted.then(Instant::now),
                last: Evidence::Unknown,
                answer: None,
            },
            sampled: None,
            sampled_prompt: false,
            last_probe: None,
            pending: None,
        }
    }

    /// The terminal engine may predate the OSC 7501 capability probe.
    /// Opt in for this process only and request reports without prompt text.
    pub(super) fn environment(&self, command: &mut CommandBuilder) {
        if self.adapter == Adapter::Antigravity {
            let mode = "AGY_CLI_OSC7501";
            if command
                .get_env(mode)
                .is_none_or(|value| value.eq_ignore_ascii_case("auto"))
            {
                command.env(mode, "on");
            }
            command.env("AGY_CLI_OSC7501_MESSAGES", "brief");
        }
    }

    pub(super) fn observe(&mut self, bytes: &[u8]) {
        if let Some(signal) = self.scanner.observe(bytes) {
            if signal.structured {
                self.structured = true;
                self.turn.status = signal.status;
                self.turn.in_turn =
                    matches!(signal.status, AgentStatus::Working | AgentStatus::Waiting);
                self.turn.submitted = None;
            } else if !self.structured {
                self.turn.status = signal.status;
                self.turn.in_turn =
                    matches!(signal.status, AgentStatus::Working | AgentStatus::Waiting);
                self.turn.submitted = None;
            }
        }
    }

    // The caller applies this candidate only after the PTY accepted the write.
    pub(super) fn after_keys(&self, bytes: &[u8]) -> Option<Turn> {
        let mut turn = self.turn;
        if self.structured {
            if !bytes.contains(&b'\r') && !bytes.contains(&b'\n') {
                return None;
            }
            // Keep displaying the reported status, but an earlier Done can
            // no longer authorize a close after submitting another task.
            turn.in_turn = true;
        } else {
            turn.keys(bytes);
        }
        Some(turn)
    }

    fn apply(&mut self, evidence: Evidence) {
        let turn = &mut self.turn;
        if self.structured || evidence == Evidence::Unknown || evidence == turn.last {
            return;
        }
        let previous = turn.last;
        // An editor can briefly hide the diagnostic while redrawing a retry.
        // Seeing that same diagnostic again is not another failure.
        if matches!(previous, Evidence::Failed(_) | Evidence::Interrupted)
            && matches!(evidence, Evidence::Prompt(None) | Evidence::Draft(None))
        {
            return;
        }
        turn.last = evidence;
        turn.status = match evidence {
            Evidence::Working => {
                if matches!(previous, Evidence::Question(_)) {
                    turn.draft_len = 0;
                }
                turn.in_turn = true;
                turn.submitted = None;
                AgentStatus::Working
            }
            Evidence::Question(_) => AgentStatus::Waiting,
            Evidence::Interrupted => {
                turn.in_turn = false;
                AgentStatus::Idle
            }
            Evidence::Failed(_) => {
                turn.in_turn = false;
                AgentStatus::Failed
            }
            Evidence::Prompt(answer) | Evidence::Draft(answer) => {
                let fresh = answer.is_some() && answer != turn.answer;
                let prompt = matches!(evidence, Evidence::Prompt(_));
                if answer.is_some() && (!turn.in_turn || prompt) {
                    turn.answer = answer;
                }
                if turn.status == AgentStatus::Waiting {
                    turn.in_turn = false;
                    AgentStatus::Idle
                } else if turn.in_turn {
                    let answered = fresh && previous != Evidence::Unknown;
                    if !prompt || previous != Evidence::Working && !answered {
                        return;
                    }
                    turn.in_turn = false;
                    turn.submitted = None;
                    AgentStatus::Ready
                } else {
                    return;
                }
            }
            Evidence::Unknown => return,
        };
    }
}

impl Transcript {
    fn idle_for_update(&self, prompt: Option<u64>, renderer: bool) -> bool {
        if self.pending_input
            || self.chat_write
            || self.feeding
            || self.exit_code.is_some()
            || prompt.is_some_and(|revision| revision != self.revision)
        {
            return false;
        }
        let Some(monitor) = &self.monitor else {
            return !self.manual_edit;
        };
        let turn = &monitor.turn;
        if !matches!(turn.status, AgentStatus::Idle | AgentStatus::Ready) {
            return false;
        }
        if monitor.structured {
            // A redraw can clear pending_input before a new report arrives.
            return !self.manual_edit && !turn.in_turn;
        }
        // Display status can survive an unfamiliar screen. To offer a close,
        // a known adapter must positively see the empty prompt on this frame.
        let current = monitor.adapter == Adapter::Custom
            || renderer
                && monitor.sampled == Some(self.revision)
                && monitor.sampled_prompt
                && monitor.pending.is_none();
        current
            && !turn.in_turn
            && !turn.pasting
            && turn.draft_len == 0
            && !matches!(turn.last, Evidence::Draft(_))
    }

    /// A session list or remote status report can hold the host lock. Only
    /// queue an inspection here. Leave screen reads on the renderer thread.
    fn inspect_later(&mut self, owner: &Arc<Mutex<Self>>, renderer: &Renderer, now: Instant) {
        let Some((revision, adapter)) = self.probe(now) else {
            return;
        };
        let (send, receive) = mpsc::sync_channel(1);
        self.monitor.as_mut().expect("reserved probe").pending = Some((revision, receive));
        let owner = Arc::downgrade(owner);
        renderer.inspect(move |frame| {
            let Some(owner) = owner.upgrade() else { return };
            let _ = send.try_send(frame.map(|frame| adapter.inspect(frame)));
            // Never hold up the renderer for a reader or a keystroke.
            if let Ok(mut output) = owner.try_lock() {
                output.collect_probe();
            }
        });
        // Also covers a full queue (sender dropped) or a cached frame that
        // was inspected before we even released the transcript lock.
        self.collect_probe();
    }

    fn collect_probe(&mut self) {
        let Some(monitor) = &mut self.monitor else {
            return;
        };
        let Some((revision, receive)) = &monitor.pending else {
            return;
        };
        let evidence = match receive.try_recv() {
            Ok(evidence) => evidence,
            Err(mpsc::TryRecvError::Disconnected) => None,
            Err(mpsc::TryRecvError::Empty) => return,
        };
        let revision = *revision;
        monitor.pending = None;
        self.sample(revision, evidence);
    }

    /// Reserve a revision before releasing the PTY lock. Window, device and
    /// session-list readers share one budget, including under rapid redraws.
    /// OSC reports update the monitor immediately and never use this budget.
    fn probe(&mut self, now: Instant) -> Option<(u64, Adapter)> {
        self.collect_probe();
        let monitor = self.monitor.as_mut()?;
        if self.pending_input
            || self.feeding
            || self.exit_code.is_some()
            || self.revision == 0
            || monitor.structured
            || monitor.adapter == Adapter::Custom
            || monitor.pending.is_some()
            || monitor.sampled == Some(self.revision)
            || monitor
                .last_probe
                .is_some_and(|at| now.duration_since(at) < Duration::from_millis(200))
        {
            return None;
        }
        monitor.sampled = Some(self.revision);
        // inspect_program releases the lock between reservation and inspection.
        monitor.sampled_prompt = false;
        monitor.last_probe = Some(now);
        Some((self.revision, monitor.adapter))
    }

    fn sample(&mut self, revision: u64, evidence: Option<Evidence>) {
        if self.revision == revision
            && !self.pending_input
            && !self.feeding
            && self.exit_code.is_none()
            && let Some(monitor) = self.monitor.as_mut()
        {
            monitor.sampled_prompt = matches!(evidence, Some(Evidence::Prompt(_)));
            if let Some(evidence) = evidence {
                monitor.apply(evidence);
            } else {
                // The renderer was busy. Nothing was read, so allow a retry
                // after the ordinary rate limit, even if output has stopped.
                monitor.sampled = None;
            }
        }
    }
}

impl Process {
    pub(crate) fn idle_for_update(&self, prompt: Option<u64>) -> bool {
        if self.session.sign_in
            || self.session.has_chat() && prompt.is_none()
            || self
                .session
                .program
                .as_ref()
                .is_some_and(|program| program.words.is_some())
        {
            return false;
        }
        let mut output = self.transcript.lock().unwrap();
        if let Some(renderer) = &self.renderer {
            output.inspect_later(&self.transcript, renderer, Instant::now());
        }
        output.idle_for_update(prompt, self.renderer.is_some())
    }

    pub(crate) fn program_status(&self) -> AgentStatus {
        self.program_state().0
    }

    /// The process might finish during a screen read. Publish its exit
    /// disposition and the visible activity from the same observation.
    pub(crate) fn program_state(&self) -> (AgentStatus, Option<ProgramExit>) {
        // Do not ask for Process::screen here. A background status check
        // must not change whether a terminal is considered unattended.
        let mut output = self.transcript.lock().unwrap();
        if let Some(renderer) = &self.renderer {
            output.inspect_later(&self.transcript, renderer, Instant::now());
        }
        let exit = output.exit();
        let status = match exit {
            Some(ProgramExit::Failed(_)) => AgentStatus::Failed,
            Some(_) => AgentStatus::Stopped,
            None => output.monitor.as_ref().map_or_else(
                || self.session.agent_status(),
                |monitor| monitor.turn.display(Instant::now()),
            ),
        };
        (status, exit)
    }
}

impl super::ScreenRead {
    /// Reuse a frame the terminal is drawing. Inspect outside the PTY lock.
    pub(super) fn inspect_program(&self, revision: u64, frame: &Frame) {
        let mut output = self.transcript.lock().unwrap();
        if output.revision == revision
            && let Some((_, adapter)) = output.probe(Instant::now())
        {
            drop(output);
            let evidence = adapter.inspect(frame);
            self.transcript
                .lock()
                .unwrap()
                .sample(revision, Some(evidence));
        }
    }
}
