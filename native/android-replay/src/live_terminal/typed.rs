//! Letters show as soon as someone types them. The screen of the host that has
//! them comes a moment later.
use super::{INPUT_BATCH, LiveTerminal, MAX_PENDING_INPUT, MAX_TERMINAL_WRITE, Message};
use eframe::egui;
use std::{
    sync::mpsc::TrySendError,
    time::{Duration, Instant},
};
use togle_native_terminal::{Frame, ahead::Ahead, canvas::ScreenPlace};

/// So many swipes over a program can be on their way to it.
const SWIPES: usize = 3;

#[derive(Default)]
pub(super) struct Typed {
    /// Keys that wait here, and since when.
    pub keys: String,
    since: Option<Instant>,
    /// The host takes keys while others are on their way.
    pub instant: bool,
    ahead: Ahead,
    /// The newest screen of the host.
    screen: Option<(Frame, Option<ScreenPlace>)>,
    /// The page shows letters that are not on it, until then or longer.
    pub(super) shows: bool,
    until: Option<Instant>,
}

impl LiveTerminal {
    /// The host sent its screen. `taken` is how many of the typed bytes its
    /// program had time to show.
    pub(super) fn came(&mut self, frame: Frame, place: Option<ScreenPlace>, taken: Option<u64>) {
        self.typed.ahead.came(&frame, taken, Instant::now());
        self.typed.screen = Some((frame, place));
        self.draw_typed(true);
    }

    /// Shows the newest screen of the host with what was typed since.
    fn draw_typed(&mut self, new: bool) {
        let Some((frame, place)) = &self.typed.screen else {
            return;
        };
        let now = Instant::now();
        let ahead = self.typed.ahead.screen(frame, now);
        self.typed.until = self.typed.ahead.changes_in(now).map(|left| now + left);
        let shown = std::mem::replace(&mut self.typed.shows, ahead.is_some());
        if new || shown || self.typed.shows {
            let frame = ahead.unwrap_or_else(|| frame.clone());
            self.screen.live(frame, *place);
        }
    }

    /// Letters that the program does not show after a while go away again.
    pub(super) fn check_typed(&mut self, ctx: &egui::Context) {
        let left = |typed: &Typed| {
            let until = typed.until?;
            Some(until.saturating_duration_since(Instant::now()))
        };
        if left(&self.typed) == Some(Duration::ZERO) {
            self.draw_typed(false);
        }
        if let Some(left) = left(&self.typed) {
            ctx.request_repaint_after(left);
        }
    }

    /// No keys are on their way any more. Only what the host sent is true.
    pub(super) fn drop_typed(&mut self) {
        self.typed.keys.clear();
        self.typed.since = None;
        self.typed.ahead.clear();
        self.draw_typed(false);
    }

    /// An older host shows earlier lines in place of its live screen. Nobody
    /// types into them.
    pub(super) fn came_earlier(&mut self, frame: Frame) {
        self.typed = Typed::default();
        self.screen.live(frame, None);
    }

    /// Nothing of this terminal stays on the phone.
    pub(super) fn forget_screen(&mut self) {
        self.typed = Typed::default();
        self.marking = None;
        self.screen.forget();
    }

    /// The program gets a swipe over it. One that is busy gets the next one.
    pub(super) fn takes_swipes(&self) -> bool {
        let most = if self.typed.instant { SWIPES } else { 1 };
        self.typed.keys.is_empty() && self.worker.waiting() < most
    }

    /// Pointer reports must not move the viewport to the text cursor or wait
    /// in a batch of typed keys. Both could change the target of the next tap.
    pub(super) fn send_pointer(&mut self, keys: String) -> bool {
        let message = Message::Keys {
            pane: self.selected_pane(),
            bytes: keys.clone(),
        };
        if self.worker.try_send(message).is_err() {
            return false;
        }
        self.on_the_way(&keys);
        true
    }

    fn on_the_way(&mut self, keys: &str) {
        if let Some((frame, _)) = &self.typed.screen {
            self.typed.ahead.typed(frame, keys, Instant::now());
            self.draw_typed(false);
        }
    }

    pub(super) fn queue_input(&mut self, keys: &str) {
        if keys.is_empty() {
            return;
        }
        #[cfg(target_os = "android")]
        {
            self.last_edit = Some(Instant::now());
        }
        // Whoever types looks at what comes of it.
        self.screen.typed();
        if self.typed.keys.len() + keys.len() > MAX_PENDING_INPUT {
            self.shared
                .say("Terminal input is busy. Wait for the current input to arrive.");
            return;
        }
        self.typed.since.get_or_insert_with(Instant::now);
        self.typed.keys.push_str(keys);
        self.on_the_way(keys);
        if self.typed.shows {
            // The keyboard stands below the terminal, which was drawn before.
            self.shared.draw_again();
        }
    }

    /// Hands over the typed keys. An older host answers every message before
    /// it takes the next one, so letters go there together.
    pub(super) fn flush_input(&mut self, ui: &egui::Ui, force: bool) {
        while let Some(since) = self.typed.since {
            let keys = &self.typed.keys;
            let now = force
                || self.typed.instant
                || self.worker.idle()
                || keys.len() >= MAX_TERMINAL_WRITE
                || keys.contains('\r');
            if !now && since.elapsed() < INPUT_BATCH {
                break;
            }
            let end = keys.floor_char_boundary(keys.len().min(MAX_TERMINAL_WRITE));
            let write = Message::Keys {
                pane: self.selected_pane(),
                bytes: keys[..end].to_owned(),
            };
            match self.worker.try_send(write) {
                Ok(()) => {
                    self.typed.keys.drain(..end);
                    if self.typed.keys.is_empty() {
                        self.typed.since = None;
                    }
                }
                Err(TrySendError::Full(_)) => break,
                Err(TrySendError::Disconnected(_)) => {
                    self.failed("The terminal could not accept input. Reopen Terminal.".into());
                }
            }
        }
        if self.typed.since.is_some() {
            ui.ctx().request_repaint_after(INPUT_BATCH);
        }
    }
}
