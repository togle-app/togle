//! One terminal pane of the window: an agent's own CLI, a project shell or a
//! recording.
mod live;
mod preview;
#[cfg(test)]
mod scene;
mod screen;

use crate::{
    chat::{self, Go, Vacancy},
    enter::{First, Says, cursor_row},
    terminal_layout::{self, Command, Controls, Title},
};
use anyhow::Result;
use eframe::egui::{self, Rect, Ui, vec2};
pub(crate) use live::{Live, Order, connection_lost, host_changing};
use preview::Preview;
#[cfg(windows)]
pub(crate) use screen::latest;
pub(crate) use screen::{Files, Look, Screen, bar, latest_above};
use std::path::Path;
use togle_native_terminal::{
    Frame, Terminal, canvas,
    pages::terminal::Connection,
    ui::{AgentMark, Density, SessionStatus, Vacant},
};
use togle_session::Session;
pub(crate) use togle_session::terminal_chunk_len as piece;

/// More than anyone types, and more than an agent reads.
pub(crate) const PASTE: usize = 1024 * 1024;

/// What stays free around the letters of a terminal that is `alone` on its
/// page, or that has others beside it.
pub(crate) fn pad(alone: bool) -> egui::Vec2 {
    if alone {
        vec2(23., 18.)
    } else {
        vec2(15., 13.)
    }
}

pub(crate) struct Pane {
    terminal: Terminal,
    screen: Screen,
    preview: Preview,
    focus_on_open: bool,
    /// The picture is from the connection before this one.
    earlier: bool,
    pub(crate) live: Option<Live>,
    /// Why the program could not take a key or show its screen.
    pub(crate) message: Option<String>,
    pub(crate) shell_title: Option<String>,
    pub(crate) follow_failed: bool,
    /// The socket closed while keys were awaiting a receipt.
    unconfirmed_input: bool,
    /// The line that this terminal showed at the top when it was last open.
    look_back: Option<u64>,
    /// The agent that has nothing on its screen yet.
    opens: Option<&'static str>,
}

pub(crate) struct PaneView {
    /// Room temporarily occupied by an asynchronous question above Codex.
    pub(crate) question_height: f32,
    pub(crate) master_title: Option<&'static str>,
    /// The agent in it. A shell has none.
    pub(crate) mark: Option<AgentMark>,
    /// No other terminal shows beside it.
    pub(crate) alone: bool,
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
    /// The place of the line below its screen.
    pub(crate) bar: Option<Rect>,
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
            earlier: false,
            live,
            message: None,
            shell_title: None,
            follow_failed: false,
            unconfirmed_input: false,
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
        self.screen.forget_waiting();
        if self.follow_failed {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        live.pause_screen();
        let pending = live.pending_input();
        match live.suspend(ctx) {
            Ok(Some(note)) => {
                if note.denied {
                    self.preview.rejected();
                }
                self.screen.told(&note.message);
            }
            Ok(None) => {}
            Err(error) => self.lost(error, pending),
        }
    }

    fn lost(&mut self, error: anyhow::Error, pending: bool) {
        self.preview.cancel();
        self.screen.stop_typing();
        self.earlier = self.screen.frame.is_some();
        self.follow_failed = true;
        self.unconfirmed_input |= pending;
        let recovering = self.live.as_mut().is_some_and(|live| live.lost(&error));
        self.message = (!recovering).then(|| error.to_string());
    }

    pub(crate) fn refresh(&mut self, ctx: &egui::Context) {
        let Some(live) = &mut self.live else { return };
        if self.follow_failed {
            // A plain Disconnected pane has no refusal to show. Start the
            // same process check as Reconnect, without resetting a backoff.
            if self.message.is_none() && !live.ended && !live.recovering() {
                live.reconnect();
            }
            match live.recovered(ctx) {
                Ok(false) => return,
                Err(error) => {
                    self.message = Some(error.to_string());
                    return;
                }
                Ok(true) => {
                    self.follow_failed = false;
                    self.message = std::mem::take(&mut self.unconfirmed_input)
                        .then(|| "Check the last input before typing it again.".into());
                }
            }
        }
        let pending = live.pending_input();
        let first = live.revision.is_none() && self.screen.frame.is_none();
        if first {
            self.look_back = places(ctx, |places| places.get(&live.session).copied());
        }
        let update = live.collect(ctx).and_then(|note| {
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
                self.earlier = false;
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
                self.lost(error, pending);
                ctx.request_repaint();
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

    /// How it is, for the line below its screen.
    pub(crate) fn connection(&self) -> Connection {
        let live = |state| Connection::Live {
            state,
            says: None,
            reads: false,
        };
        match &self.live {
            _ if self.follow_failed => Connection::Offline,
            None => live(SessionStatus::Stopped),
            Some(live_now) if live_now.ended => live(SessionStatus::Stopped),
            Some(_) if self.screen.frame.is_none() => Connection::Opens,
            Some(_) => live(SessionStatus::Idle),
        }
    }

    /// Someone chooses files for it in the next frame.
    pub(crate) fn choose_files(&mut self) {
        self.screen.wants_files = true;
    }

    /// It waits for files that someone still chooses.
    pub(crate) fn chooses(&self) -> bool {
        self.screen.chooses()
    }

    /// The program is there and takes keys.
    pub(crate) fn runs(&self) -> bool {
        !self.follow_failed && self.live.as_ref().is_some_and(|live| !live.ended)
    }

    /// Whether its program takes words from someone who has not seen it yet.
    pub(crate) fn first(&self) -> First {
        let Some(live) = self.live.as_ref().filter(|live| !live.ended) else {
            return First::Never;
        };
        if self.follow_failed {
            // Early can hold new words while reconnect checks the process.
            // It compares the old prompt with the first fresh cursor row
            // before passing them on. Never append to unconfirmed input.
            if live.recovering() && self.old_shell() && !self.unconfirmed_input {
                return First::Opens;
            }
            return First::Never;
        }
        // Neither older lines nor a picture from the connection before show
        // the prompt.
        let now = !self.earlier && live.history_rows == 0 && live.shown() == 0;
        match (&self.screen.frame, live.agent_pid) {
            (Some(frame), Some(_)) if now => First::of_agent(frame),
            (Some(frame), None) if now => First::of_shell(frame),
            _ => First::Opens,
        }
    }

    /// Its connection is new, and the picture of this shell is from before.
    pub(crate) fn old_shell(&self) -> bool {
        let shell = |live: &Live| live.agent_pid.is_none();
        self.earlier && self.live.as_ref().is_some_and(shell)
    }

    /// The row of the cursor in a shell.
    pub(crate) fn shell_row(&self) -> Option<String> {
        let shell = self.live.as_ref()?.agent_pid.is_none();
        self.screen
            .frame
            .as_ref()
            .filter(|_| shell)
            .and_then(cursor_row)
    }

    /// What became of words that came before its prompt.
    pub(crate) fn hears(&mut self, says: Says) {
        self.screen.hears(says);
    }

    /// It takes the keyboard in the frame that has its first screen.
    pub(crate) fn takes_keyboard(&self) -> bool {
        self.focus_on_open
    }

    pub(crate) fn reconnect(&mut self) {
        self.preview.cancel();
        self.earlier = self.screen.frame.is_some();
        if let Some(live) = &mut self.live {
            live.reconnect();
            self.message = None;
            self.follow_failed = true;
        }
    }

    pub(crate) fn show(&mut self, parent: &mut Ui, bounds: Rect, view: Option<PaneView>) -> Shown {
        let session = self
            .live
            .as_ref()
            .map(|live| (live.session, live.agent_pid));
        let mut child = terminal_layout::pane_ui(parent, ("terminal-pane", session), bounds);
        let ui = &mut child;
        self.screen.question_height = view.as_ref().map_or(0., |view| view.question_height);
        self.screen.pad = view
            .as_ref()
            .map(|view| pad(view.alone))
            .unwrap_or_default();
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
            let name = Title {
                text: view.master_title.unwrap_or(&title),
                mark: view.mark,
                active: view.active,
            };
            let action = terminal_layout::pane_header(ui, name, view.zoom, view.controls);
            shown.bar = bar(ui.available_rect_before_wrap());
            focus |= action.focus;
            shown.command = action.command;
            if action.find {
                let back = self.live.as_ref().map_or(0, |live| live.history_rows);
                self.screen.look_for_words(back);
                focus |= !self.screen.finds_words();
            }
            vacancy = view.vacancy;
        }
        if let Some(vacancy) = vacancy.take_if(|_| self.live.is_none()) {
            let vacant = Vacant {
                text: &vacancy.text,
                problem: vacancy.problem.as_deref().or(self.screen.unsent()),
                busy: vacancy.busy,
                buttons: vacancy.buttons,
            };
            shown.go = vacant.show(ui, Density::Desktop);
            self.screen.free = None;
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
            _ if self.live.as_ref().and_then(Live::ordered) == Some(Order::Stop) => {
                "Closing…".to_owned()
            }
            view => self.name(view.map_or(0, |view| view.index)),
        }
    }

    /// What the window calls the shell in this place.
    pub(crate) fn name(&self, index: usize) -> String {
        let title = self.shell_title.clone();
        title.unwrap_or_else(|| match index {
            0 => "Terminal".to_owned(),
            _ => format!("Terminal {}", index + 1),
        })
    }

    /// The newest screen of a program that runs, with the number of its
    /// output. Nothing while someone looks back.
    pub(crate) fn newest(&self) -> Option<(u64, &Frame)> {
        let live = self.live.as_ref().filter(|_| self.runs())?;
        let frame = self.screen.frame.as_ref()?;
        (live.history_rows == 0).then_some((live.revision?, frame))
    }

    pub(crate) fn screen(&self) -> &Screen {
        &self.screen
    }

    pub(crate) fn tell(&mut self, title: &str, text: &str) {
        self.screen.note(title, text);
    }

    /// Another connection may type here now. Returns false while words from
    /// here are still on their way.
    pub(crate) fn lend(&mut self) -> bool {
        !self.screen.busy() && self.live.as_mut().is_some_and(Live::lend)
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
            shown: self.live.as_ref().map_or(0, Live::shown),
            above: self.live.as_ref().and_then(Live::above),
            focus,
            quiet,
            keys_taken: false,
            files: running.then_some(true),
            away: false,
            uploads: false,
        };
        let opens = self.opens.filter(|_| running).map(chat::opening);
        fn opening(text: &str) -> Vacant<'_, ()> {
            Vacant {
                text,
                problem: None,
                busy: true,
                buttons: Vec::new(),
            }
        }
        let says = |screen: &mut Screen, words: &str| match screen.waiting() {
            Some(waits) => format!("{words} {waits}"),
            None => words.to_owned(),
        };
        if self.screen.frame.is_none() {
            self.focus_on_open = focus && running;
            let words = opens.as_deref().unwrap_or("Opening the screen…");
            let words = says(&mut self.screen, words);
            opening(&words).show(ui, Density::Desktop);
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
            let room = self.screen.program_room(touched.room);
            let mut grid = ui.new_child(egui::UiBuilder::new().max_rect(room));
            self.resize(&mut grid);
        }
        if let Some(words) = &opens {
            let words = says(&mut self.screen, words);
            opening(&words).over(ui, touched.room, Density::Desktop);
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
                    if !touched.elsewhere {
                        response.request_focus();
                    }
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
        self.screen.jump_to_latest();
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
            (_, true) if self.live.as_ref().is_some_and(Live::recovering) => {
                let action =
                    (!self.live.as_ref().is_some_and(Live::checking)).then_some("Retry now");
                Some(("Reconnecting…".into(), action))
            }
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
            self.screen.take_keyboard(ui.ctx());
            // Without a screen the terminal takes it with the first one.
            self.focus_on_open = self.screen.frame.is_none();
            ui.ctx().request_repaint();
        }
        let id = ui.id().with("terminal-latest");
        let away = self.live.as_ref().is_some_and(|live| live.history_rows > 0)
            || self.screen.scrolled_away();
        if away && latest_above(ui, pane, id, self.screen.dock_height()) {
            if let Some(live) = &mut self.live {
                live.history(0);
            }
            self.screen.jump_to_latest();
            self.keep_place(ui.ctx());
            self.screen.take_keyboard(ui.ctx());
            ui.ctx().request_repaint();
        }
        None
    }

    /// Goes on to the newest lines.
    pub(crate) fn go_to_end(&mut self, ctx: &egui::Context) {
        self.screen.jump_to_latest();
        if let Some(live) = self.live.as_mut().filter(|live| live.history_rows > 0) {
            live.history(0);
            self.keep_place(ctx);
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

/// No local PTY does not imply the external program has stopped.
pub(crate) fn external_connection(session: &togle_session::Session) -> Connection {
    Connection::Live {
        state: SessionStatus::from_local(session),
        says: None,
        reads: true,
    }
}

#[cfg(test)]
#[test]
fn external_readonly_footer_uses_the_header_status() {
    let mut session: togle_session::Session = serde_json::from_value(serde_json::json!({
        "id": 7, "pid": 0, "folder": ".", "ended": true, "outside": "window"
    }))
    .unwrap();
    for status in [
        togle_session::AgentStatus::Working,
        togle_session::AgentStatus::Waiting,
        togle_session::AgentStatus::Ready,
        togle_session::AgentStatus::Idle,
    ] {
        session.set_agent_status(status);
        assert_eq!(
            external_connection(&session),
            Connection::Live {
                state: status.into(),
                says: None,
                reads: true
            }
        );
    }
}
