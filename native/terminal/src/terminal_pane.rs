//! One terminal pane of the window: an agent's own CLI, a project shell or a
//! recording.
mod live;
mod screen;

use crate::terminal_layout::{self, Command, Controls};
use anyhow::Result;
use eframe::egui::{self, Rect, Ui};
pub(crate) use live::Live;
pub(crate) use screen::{Files, Look, Screen, latest};
use std::{path::Path, time::Duration};
use togle_native_terminal::{Terminal, canvas};
use togle_session::{INPUT_BYTES, Session};

/// More than anyone types, and more than an agent reads.
const PASTE: usize = 1024 * 1024;

/// How much of these words goes to a program in one piece. A key sequence
/// stays whole, because the start of one is the Escape key.
pub(crate) fn piece(words: &str) -> usize {
    let end = words.floor_char_boundary(words.len().min(INPUT_BYTES));
    let escape = words.as_bytes()[..end].iter().rposition(|b| *b == 0x1b);
    match escape {
        Some(at) if end < words.len() && at > 0 && end - at < 8 => at,
        _ => end,
    }
}

pub(crate) struct Pane {
    terminal: Terminal,
    screen: Screen,
    pub(crate) live: Option<Live>,
    /// Why the program could not take a key or show its screen.
    pub(crate) message: Option<String>,
    pub(crate) shell_title: Option<String>,
    pub(crate) follow_failed: bool,
    /// The line that this terminal showed at the top when it was last open.
    look_back: Option<u64>,
}

pub(crate) struct PaneView {
    pub(crate) master_title: Option<&'static str>,
    pub(crate) index: usize,
    pub(crate) active: bool,
    pub(crate) focus: bool,
    pub(crate) zoom: Option<Command>,
    pub(crate) controls: Option<Controls>,
}

impl Pane {
    pub(crate) fn new(mut terminal: Terminal, live: Option<Live>) -> Result<Self> {
        let mut screen = Screen::default();
        if live.is_none() {
            screen.set(terminal.frame()?, Default::default());
        }
        Ok(Self {
            terminal,
            screen,
            live,
            message: None,
            shell_title: None,
            follow_failed: false,
            look_back: None,
        })
    }

    pub(crate) fn shell(ghostty: &Path, endpoint: &Path, session: &Session) -> Result<Self> {
        let mut pane = Self::attach(ghostty, endpoint, session)?;
        pane.shell_title = session.label.clone();
        Ok(pane)
    }

    pub(crate) fn attach(ghostty: &Path, endpoint: &Path, session: &Session) -> Result<Self> {
        let live = Live::connect(endpoint, session)?;
        let terminal = unsafe { Terminal::load(ghostty, 80, 24)? };
        Self::new(terminal, Some(live))
    }

    /// Someone is typing here, or typed words are still on their way.
    pub(crate) fn typing(&self) -> bool {
        self.screen.busy() || self.live.as_ref().is_some_and(Live::sending)
    }

    pub(crate) fn refresh(&mut self, ctx: &egui::Context) {
        if self.follow_failed {
            return;
        }
        let Some(live) = &mut self.live else { return };
        let first = live.revision.is_none() && self.screen.frame.is_none();
        if first {
            self.look_back = places(ctx, |places| places.get(&live.session).copied());
        }
        let update = live.refresh(&mut self.terminal).and_then(|frame| {
            if let Some(frame) = frame {
                let view = live.view.clone().unwrap_or_default();
                self.screen.set(frame, view);
                if let Some(line) = self.look_back.take() {
                    live.look_back_to(line);
                }
            }
            live.flush()
        });
        match update {
            Err(error) => {
                // Release the lease on a connection that can no longer show fresh output.
                if live.input.is_some() {
                    let _ = live.release();
                }
                self.follow_failed = true;
                self.message = Some(error.to_string());
                self.screen.stop_typing();
            }
            Ok(Some(note)) => self.screen.told(&note),
            // A resize or acquire can race the last screen. The status below
            // already conveys that result. Keep unrelated errors visible.
            Ok(None) if live.ended => {
                if self.message.as_deref() == Some("Session ended") {
                    self.message = None;
                }
            }
            Ok(None) => ctx.request_repaint_after(Duration::from_millis(40)),
        }
    }

    pub(crate) fn ended(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.ended)
    }

    /// Returns whether the pane has the keyboard, and what its header asked for.
    pub(crate) fn show(
        &mut self,
        parent: &mut Ui,
        bounds: Rect,
        view: Option<PaneView>,
    ) -> (bool, Option<Command>) {
        let session = self
            .live
            .as_ref()
            .map(|live| (live.session, live.agent_pid));
        let mut child = terminal_layout::pane_ui(
            parent,
            ("terminal-pane", session),
            bounds,
            view.as_ref().map(|v| v.active),
        );
        let ui = &mut child;
        let title = self.title(view.as_ref());
        let mut focus = view.as_ref().is_some_and(|view| view.focus);
        let mut command = None;
        let mut toggle = false;
        let has_header = view.is_some();
        if let Some(view) = view {
            let input = self
                .live
                .as_ref()
                .filter(|live| !live.ended && !self.follow_failed)
                .map(|live| live.input.is_some());
            let action = terminal_layout::pane_header(
                ui,
                view.master_title.unwrap_or(&title),
                view.zoom,
                view.controls,
                input,
            );
            focus |= action.focus;
            command = action.command;
            toggle = action.toggle_input;
        } else if let Some(live) = self.live.as_ref().filter(|live| !live.ended)
            && !self.follow_failed
        {
            let label = if live.input.is_some() {
                "Release input"
            } else {
                "Take input"
            };
            toggle = ui.button(label).clicked();
        }
        if toggle && let Some(live) = &mut self.live {
            if live.input.is_some() {
                self.message = live.release().err().map(|error| error.to_string());
            } else {
                focus |= self.take_input();
            }
        }
        let pane = ui.available_rect_before_wrap();
        let has_focus = self.program(ui, &title, focus, command.is_some(), has_header);
        self.overlay(ui, pane);
        (has_focus, command)
    }

    fn title(&self, view: Option<&PaneView>) -> String {
        match view {
            Some(view) if view.master_title.is_some() => "Agent terminal".to_owned(),
            Some(view) if view.index > 0 => {
                let numbered = || format!("Terminal {}", view.index + 1);
                self.shell_title.clone().unwrap_or_else(numbered)
            }
            _ => {
                let title = self.shell_title.clone();
                title.unwrap_or_else(|| "Terminal".to_owned())
            }
        }
    }

    /// Returns whether this window can type into the program now.
    fn take_input(&mut self) -> bool {
        let Some(live) = &mut self.live else {
            return false;
        };
        self.message = live.take_input().err().map(|error| error.to_string());
        self.message.is_none()
    }

    /// The screen, and what someone typed, pasted or dropped on it.
    fn program(
        &mut self,
        ui: &mut Ui,
        title: &str,
        focus: bool,
        quiet: bool,
        has_header: bool,
    ) -> bool {
        let running = !self.follow_failed && self.live.as_ref().is_some_and(|live| !live.ended);
        let writable = running && self.live.as_ref().is_some_and(|live| live.input.is_some());
        let look = Look {
            title,
            fit: self.live.as_ref().is_some_and(|live| live.host_screen),
            writable,
            focus,
            quiet,
            files: running.then_some(true),
            away: false,
        };
        if self.screen.frame.is_none() {
            let colors = togle_native_terminal::theme::palette(ui.visuals());
            let words = egui::RichText::new("Opening the screen…").color(colors.muted);
            ui.centered_and_justified(|ui| ui.label(words));
            return false;
        }
        let touched = self.screen.show(ui, &look);
        if look.fit && writable {
            let mut grid = ui.new_child(egui::UiBuilder::new().max_rect(touched.room));
            self.resize(&mut grid);
        }
        let response = touched.response;
        if response.clicked() {
            let ready = writable || !running || !has_header || self.take_input();
            if ready {
                response.request_focus();
            }
        }
        if touched.scroll != 0
            && let Some(live) = &mut self.live
        {
            live.history(live.history_rows.saturating_add_signed(touched.scroll));
            self.keep_place(ui.ctx());
        }
        let mut words = touched.words;
        if let Some(files) = touched.files {
            match files.line() {
                Ok(paths) if writable || self.take_input() => {
                    let paste = togle_native_terminal::keyboard::paste;
                    words += &paste(&paths, self.screen.view.pastes);
                    response.request_focus();
                }
                Ok(_) => {}
                Err(error) => self
                    .screen
                    .note("Couldn’t attach the file.", error.to_string()),
            }
        }
        self.send(ui.ctx(), &words);
        response.has_focus()
    }

    fn send(&mut self, ctx: &egui::Context, words: &str) {
        let Some(live) = self.live.as_mut().filter(|_| !words.is_empty()) else {
            return;
        };
        if words.len() > PASTE {
            let title = "The paste is too large.";
            self.screen.note(title, "Paste a smaller amount of text.");
            return;
        }
        live.history(0);
        let sent = live.send(words);
        self.message = None;
        match sent {
            Ok(note) => note.iter().for_each(|note| self.screen.told(note)),
            Err(error) => self.message = Some(error.to_string()),
        }
        self.keep_place(ctx);
    }

    /// The program gets the size of its pane while this window types into it.
    fn resize(&mut self, ui: &mut Ui) {
        if let Some(live) = &mut self.live {
            let (cols, rows) = canvas::fit(ui, live.large());
            if let Err(error) = live.resize(cols, rows) {
                self.message = Some(error.to_string());
            }
        }
    }

    /// What stands over the screen: how the connection is, and the way back
    /// to the newest lines.
    fn overlay(&mut self, ui: &mut Ui, pane: Rect) {
        let failed = self.follow_failed;
        let banner = match (&self.message, failed) {
            (Some(message), true) => Some((message.clone(), Some("Reconnect"))),
            (None, true) => Some(("Disconnected".to_owned(), Some("Reconnect"))),
            (Some(message), false) => Some((message.clone(), None)),
            (None, false) if self.ended() => Some(("Session ended".to_owned(), None)),
            _ => None,
        };
        let banner = banner
            .as_ref()
            .map(|(text, action)| (text.as_str(), *action));
        if self.screen.notes(ui, pane, banner) {
            let again = self.live.as_mut().map(Live::reconnect);
            self.message = again.and_then(Result::err).map(|error| error.to_string());
            self.follow_failed = self.message.is_some();
            ui.ctx().request_repaint();
        }
        let id = ui.id().with("terminal-latest");
        if self.live.as_ref().is_some_and(|live| live.history_rows > 0)
            && latest(ui, pane, id)
            && let Some(live) = &mut self.live
        {
            live.history(0);
            self.keep_place(ui.ctx());
        }
    }

    /// Another look at this terminal starts at the same line.
    fn keep_place(&self, ctx: &egui::Context) {
        if let Some(live) = &self.live {
            let line = live.top_line();
            places(ctx, |places| match line {
                Some(line) => places.insert(live.session, line),
                None => places.remove(&live.session),
            });
        }
    }
}

type Places = std::collections::BTreeMap<u64, u64>;

fn places<R>(ctx: &egui::Context, read: impl FnOnce(&mut Places) -> R) -> R {
    let id = egui::Id::new("terminal-places");
    ctx.data_mut(|data| read(data.get_temp_mut_or_default(id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_words_leave_in_pieces_that_a_program_can_read() {
        let words = "é".repeat(INPUT_BYTES);
        let end = piece(&words);
        assert!(words.is_char_boundary(end) && (INPUT_BYTES - 1..=INPUT_BYTES).contains(&end));
        // The end of a paste must not arrive as the Escape key and a rest.
        let words = format!("{}\x1b[201~", "a".repeat(INPUT_BYTES - 3));
        let end = piece(&words);
        assert_eq!(end, INPUT_BYTES - 3);
        assert_eq!(piece(&words[end..]), 6);
        assert_eq!(piece("\x1b[A"), 3);
    }
}
