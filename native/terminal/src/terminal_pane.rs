//! One terminal pane of the window: an agent's own CLI, a project shell or a
//! recording.
mod live;
mod preview;
mod screen;

use crate::{
    chat::{self, Go, Vacancy},
    terminal_layout::{self, Command, Controls},
};
use anyhow::Result;
use eframe::egui::{self, Rect, Ui};
pub(crate) use live::{Live, after};
use preview::Preview;
pub(crate) use screen::{Files, Look, Screen, latest};
use std::path::Path;
use togle_native_terminal::{
    Frame, Terminal, canvas,
    ui::{Density, Vacant},
};
use togle_session::Session;
pub(crate) use togle_session::terminal_chunk_len as piece;

/// More than anyone types, and more than an agent reads.
const PASTE: usize = 1024 * 1024;

pub(crate) struct Pane {
    terminal: Terminal,
    screen: Screen,
    preview: Preview,
    focus_on_open: bool,
    pub(crate) live: Option<Live>,
    /// Why the program could not take a key or show its screen.
    pub(crate) message: Option<String>,
    pub(crate) shell_title: Option<String>,
    pub(crate) follow_failed: bool,
    /// The line that this terminal showed at the top when it was last open.
    look_back: Option<u64>,
    /// The agent that has nothing on its screen yet.
    opens: Option<&'static str>,
}

pub(crate) struct PaneView {
    pub(crate) master_title: Option<&'static str>,
    pub(crate) index: usize,
    pub(crate) active: bool,
    pub(crate) focus: bool,
    pub(crate) zoom: Option<Command>,
    pub(crate) controls: Option<Controls>,
    /// How its agent goes on, when it does not run here.
    pub(crate) vacancy: Option<Vacancy>,
}

/// What a person did with a pane.
#[derive(Default)]
pub(crate) struct Shown {
    /// The keyboard is here.
    pub(crate) focused: bool,
    pub(crate) command: Option<Command>,
    pub(crate) go: Option<Go>,
}

fn blank(frame: &Frame) -> bool {
    let mut cells = frame.rows.iter().flatten();
    cells.all(|cell| cell.text.trim().is_empty())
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
            preview: Preview::default(),
            focus_on_open: false,
            live,
            message: None,
            shell_title: None,
            follow_failed: false,
            look_back: None,
            opens: None,
        })
    }

    /// Stands where the terminal of an agent goes once it runs.
    pub(crate) fn vacant(ghostty: &Path) -> Result<Self> {
        Self::new(unsafe { Terminal::load(ghostty, 80, 24)? }, None)
    }

    pub(crate) fn shell(ghostty: &Path, endpoint: &Path, session: &Session) -> Result<Self> {
        let mut pane = Self::attach(ghostty, endpoint, session)?;
        pane.shell_title = session.label.clone();
        Ok(pane)
    }

    pub(crate) fn attach(ghostty: &Path, endpoint: &Path, session: &Session) -> Result<Self> {
        let live = Live::connect(endpoint, session)?;
        let terminal = unsafe { Terminal::load(ghostty, 80, 24)? };
        let mut pane = Self::new(terminal, Some(live))?;
        pane.preview = Preview::for_session(session);
        pane.opens =
            (session.has_chat() && !session.ended).then(|| chat::provider(session).label());
        Ok(pane)
    }

    /// Someone is typing here, or typed words are still on their way.
    pub(crate) fn typing(&self) -> bool {
        self.screen.busy() || self.live.as_ref().is_some_and(Live::pending_input)
    }

    /// Stop reading hidden output immediately. Let a paste already accepted
    /// by the UI finish on its own writer without waking the renderer.
    pub(crate) fn hide(&mut self, ctx: Option<&egui::Context>) {
        self.focus_on_open = false;
        self.preview.cancel();
        let Some(live) = self.live.as_mut() else {
            return;
        };
        live.pause_screen();
        match live.suspend(ctx) {
            Ok(Some(note)) => {
                if note.denied {
                    self.preview.rejected();
                }
                self.screen.told(&note.message);
            }
            Ok(None) => {}
            Err(error) => {
                self.message = Some(error.to_string());
                self.follow_failed = true;
                let _ = live.release();
            }
        }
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
        let update = live.collect().and_then(|note| {
            live.rest(ctx);
            let frame = live.refresh(&mut self.terminal, ctx)?;
            live.dispatch(ctx)?;
            if let Some(frame) = frame {
                let view = live.view.clone().unwrap_or_default();
                self.screen.pointer = live.reports_mouse();
                if self.opens.is_some() && !blank(&frame) {
                    self.opens = None;
                }
                self.preview.came(live, &frame);
                self.screen.set(frame, view);
                if let Some(line) = self.look_back.take() {
                    live.look_back_to(line);
                    if live.revision.is_none() {
                        ctx.request_repaint();
                    }
                }
            }
            Ok(note)
        });
        match update {
            Err(error) => {
                self.preview.cancel();
                live.pause_screen();
                // Release the lease on a connection that can no longer show fresh output.
                if live.input.is_some() || live.sending() {
                    let _ = live.release();
                }
                self.follow_failed = true;
                self.message = Some(error.to_string());
                self.screen.stop_typing();
            }
            Ok(Some(note)) => {
                if note.denied {
                    self.preview.rejected();
                } else {
                    self.preview.cancel();
                }
                self.screen.told(&note.message);
                live.schedule(ctx);
            }
            // A resize or acquire can race the last screen. The status below
            // already conveys that result. Keep unrelated errors visible.
            Ok(None) if live.ended => {
                if self.message.as_deref() == Some("Session ended") {
                    self.message = None;
                }
            }
            Ok(None) => live.schedule(ctx),
        }
    }

    pub(crate) fn ended(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.ended)
    }

    /// The program is there and takes keys.
    pub(crate) fn runs(&self) -> bool {
        !self.follow_failed && self.live.as_ref().is_some_and(|live| !live.ended)
    }

    pub(crate) fn reconnect(&mut self) {
        self.preview.cancel();
        let again = self.live.as_mut().map(Live::reconnect);
        self.message = again.and_then(Result::err).map(|error| error.to_string());
        self.follow_failed = self.message.is_some();
    }

    pub(crate) fn show(&mut self, parent: &mut Ui, bounds: Rect, view: Option<PaneView>) -> Shown {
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
        // The first picture can arrive after the frame that selected the
        // pane. Preserve that intent unless the user has focused elsewhere.
        focus |= std::mem::take(&mut self.focus_on_open)
            && view.as_ref().is_none_or(|v| v.active)
            && ui.memory(|memory| memory.focused().is_none());
        let mut shown = Shown::default();
        let mut vacancy = None;
        if let Some(view) = view {
            let action = terminal_layout::pane_header(
                ui,
                view.master_title.unwrap_or(&title),
                view.zoom,
                view.controls,
                None,
            );
            focus |= action.focus;
            shown.command = action.command;
            vacancy = view.vacancy;
        }
        if let Some(vacancy) = vacancy.take_if(|_| self.live.is_none()) {
            let vacant = Vacant {
                text: &vacancy.text,
                problem: vacancy.problem.as_deref(),
                busy: vacancy.busy,
                buttons: vacancy.buttons,
            };
            shown.go = vacant.show(ui, Density::Desktop);
            return shown;
        }
        let pane = ui.available_rect_before_wrap();
        shown.focused = self.program(ui, &title, focus, shown.command.is_some());
        shown.go = self.overlay(ui, pane, vacancy);
        shown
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

    /// The screen, and what someone typed, pasted or dropped on it.
    fn program(&mut self, ui: &mut Ui, title: &str, focus: bool, quiet: bool) -> bool {
        let running = self.runs();
        let mut look = Look {
            title,
            fit: self.live.as_ref().is_some_and(|live| live.host_screen),
            follows: true,
            writable: running,
            back: self.live.as_ref().map_or(0, |live| live.history_rows),
            above: self.live.as_ref().and_then(Live::above),
            focus,
            quiet,
            keys_taken: false,
            files: running.then_some(true),
            away: false,
        };
        let opens = self.opens.filter(|_| running).map(chat::opening);
        let opening = |text| Vacant::<()> {
            text,
            problem: None,
            busy: true,
            buttons: Vec::new(),
        };
        if self.screen.frame.is_none() {
            self.focus_on_open = focus && running;
            let words = opens.as_deref().unwrap_or("Opening the screen…");
            opening(words).show(ui, Density::Desktop);
            return false;
        }
        if let Some((words, id)) =
            self.preview
                .early(ui, &mut look, &self.screen, self.live.as_ref())
        {
            self.send(ui.ctx(), &words, Some(id), true);
        }
        let (touched, typing) = self
            .preview
            .show(ui, &look, &mut self.screen, self.live.as_ref());
        if look.fit && running && touched.rests {
            let mut grid = ui.new_child(egui::UiBuilder::new().max_rect(touched.room));
            self.resize(&mut grid);
        }
        if let Some(words) = &opens {
            opening(words).over(ui, touched.room, Density::Desktop);
        }
        let response = touched.response;
        if response.clicked() {
            response.request_focus();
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
                Ok(paths) => {
                    let paste = togle_native_terminal::keyboard::paste;
                    words += &paste(&paths, self.screen.view.pastes);
                    response.request_focus();
                }
                Err(error) => self
                    .screen
                    .note("Couldn’t attach the file.", error.to_string()),
            }
        }
        self.send(ui.ctx(), &words, typing, false);
        if !touched.turns.is_empty()
            && let Some(live) = &mut self.live
            && let Err(error) = live.send(ui.ctx(), &touched.turns)
        {
            self.message = Some(error.to_string());
        }
        response.has_focus()
    }

    fn send(
        &mut self,
        ctx: &egui::Context,
        words: &str,
        typing: Option<egui::Id>,
        before_paint: bool,
    ) {
        let Some(live) = self.live.as_mut().filter(|_| !words.is_empty()) else {
            return;
        };
        if words.len() > PASTE {
            self.preview.cancel();
            let title = "The paste is too large.";
            self.screen.note(title, "Paste a smaller amount of text.");
            return;
        }
        live.history(0);
        let sequence = live.queue_serial();
        let sent = live.send(ctx, words);
        let queued = sent.is_ok().then_some(sequence);
        self.preview
            .sent(live, self.screen.frame.as_ref(), typing, words, queued);
        if !before_paint || sent.is_err() {
            ctx.request_repaint();
        }
        self.message = None;
        match sent {
            Ok(()) => {}
            Err(error) => self.message = Some(error.to_string()),
        }
        self.keep_place(ctx);
    }

    /// The program gets the size of its pane.
    fn resize(&mut self, ui: &mut Ui) {
        if let Some(live) = &mut self.live {
            let (cols, rows) = canvas::fit(ui, live.large());
            match live.resize(cols, rows, ui.ctx()) {
                Ok(true) => {
                    self.preview.cancel();
                    ui.ctx().request_repaint();
                }
                Ok(false) => {}
                Err(error) => {
                    self.preview.cancel();
                    self.message = Some(error.to_string());
                    // A temporary resize lease still needs releasing.
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    /// What stands over the screen: how the connection is, how an agent that
    /// ended goes on, and the way back to the newest lines.
    fn overlay(&mut self, ui: &mut Ui, pane: Rect, vacancy: Option<Vacancy>) -> Option<Go> {
        let failed = self.follow_failed;
        let ended = !failed && self.ended();
        let vacancy = vacancy.filter(|_| ended);
        let next = vacancy.as_ref().and_then(|vacancy| vacancy.buttons.first());
        let next = next.filter(|button| button.action == Go::Here);
        let banner = match (&self.message, failed) {
            (Some(message), true) => Some((message.clone(), Some("Reconnect"))),
            (None, true) => Some(("Disconnected".to_owned(), Some("Reconnect"))),
            (Some(message), false) => Some((message.clone(), None)),
            (None, false) if ended => {
                let going = vacancy.as_ref().filter(|vacancy| vacancy.busy);
                let words = match (going, vacancy.as_ref().and_then(|v| v.problem.as_ref())) {
                    (Some(vacancy), _) => vacancy.text.clone(),
                    (None, Some(problem)) => problem.clone(),
                    (None, None) => "Session ended".to_owned(),
                };
                Some((words, next.map(|button| button.label)))
            }
            _ => None,
        };
        let banner = banner
            .as_ref()
            .map(|(text, action)| (text.as_str(), *action));
        if self.screen.notes(ui, pane, banner) {
            if !failed {
                return next.map(|button| button.action);
            }
            self.reconnect();
            ui.ctx().request_repaint();
        }
        let id = ui.id().with("terminal-latest");
        if self.live.as_ref().is_some_and(|live| live.history_rows > 0)
            && latest(ui, pane, id)
            && let Some(live) = &mut self.live
        {
            live.history(0);
            self.keep_place(ui.ctx());
            ui.ctx().request_repaint();
        }
        None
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
    use togle_session::INPUT_BYTES;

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
        let report = "\x1b[<0;114;208M";
        for split in 1..report.len() {
            let start = INPUT_BYTES - split;
            assert_eq!(piece(&format!("{}{report}", "x".repeat(start))), start);
        }
    }
}
