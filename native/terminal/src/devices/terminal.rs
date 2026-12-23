use crate::terminal_pane::{Files, Look, Screen, latest, piece};
use eframe::egui;
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{Terminal, canvas};
use togle_session::{Action, PairedTerminalRequest, PairedTerminalView, Reply, ScreenView};

mod panes;
mod restore;
pub(super) use restore::PaneLayout;

const REFRESH: Duration = Duration::from_millis(550);
const HIDDEN_REFRESH: Duration = Duration::from_secs(4);
/// The most words that wait for the way to another device.
const PASTE: usize = 65_536;
const ATTACH: &str = "Couldn’t attach files.";

pub(super) trait TerminalClient {
    fn generation(&self) -> u64;
    fn call(&mut self, action: Action) -> std::io::Result<Reply>;
}

impl TerminalClient for Client {
    fn generation(&self) -> u64 {
        Client::generation(self)
    }
    fn call(&mut self, action: Action) -> std::io::Result<Reply> {
        Client::call(self, action)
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
    layout: panes::Layout,
    restore: Option<PaneLayout>,
    panes: BTreeMap<Option<String>, Pane>,
}

#[derive(Default)]
struct Pane {
    number: Option<u64>,
    token: Option<String>,
    read_only: bool,
    edit: Option<PairedTerminalRequest>,
    added: Option<String>,
    focus: bool,
    title: String,
    handle: Option<u64>,
    ticket: Option<u64>,
    screen: Screen,
    /// The columns and rows that fill the pane.
    size: Option<(u16, u16)>,
    next_poll: Option<Instant>,
    history: u32,
    scroll: Option<u32>,
    input: String,
    writing: bool,
    /// The other device takes files for its programs.
    takes_files: bool,
    /// Files that wait for the way there.
    files: Option<Files>,
    /// Files on their way, and the words that go in front of their paths.
    upload: Option<(u64, String)>,
    fault: Option<String>,
}

impl Terminals {
    pub fn input_pending(&self) -> bool {
        self.panes.values().any(|pane| {
            pane.writing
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
            if pane.needs_drain() && (pane.handle.is_some() || pane.ticket.is_some()) {
                pane.scroll = None;
                pane.update(ctx, client, &session, key.as_deref());
            }
            if !pane.needs_drain() || (pane.handle.is_none() && pane.ticket.is_none()) {
                pane.close(client);
            }
            pane.screen.frame = None;
        }
    }

    pub fn close(&mut self, client: &mut impl TerminalClient) {
        self.restore = None;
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
        let session = Session {
            ghostty,
            device,
            task,
            visible,
        };
        let primary = self.panes.entry(None).or_insert_with(|| Pane {
            title: "Terminal".into(),
            ..Pane::default()
        });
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
        for (id, pane) in &mut self.panes {
            if id.is_some() {
                pane.update(ctx, client, &session, id.as_deref());
            }
        }
    }
}

impl Pane {
    fn needs_drain(&self) -> bool {
        self.writing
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
        self.screen.frame = None;
        self.edit = None;
        self.token = None;
        self.read_only = false;
        self.added = None;
        self.focus = false;
        self.writing = false;
        self.screen.stop_typing();
        self.input.clear();
        self.files = None;
        if self.upload.take().is_some() {
            self.screen.note(
                ATTACH,
                "The terminal disconnected before the paths could be pasted.",
            );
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
        self.upload(ctx, client);
        if let Some(ticket) = self.ticket {
            match client.call(Action::DeviceRead { ticket }) {
                Ok(Reply::DeviceReadPending) => {
                    ctx.request_repaint_after(Duration::from_millis(100))
                }
                Ok(Reply::PairedTerminal(view)) => {
                    self.ticket = None;
                    self.writing = false;
                    match self.install(session.ghostty, view) {
                        Ok(panes) => {
                            if self.edit.is_some()
                                || self.scroll.is_some()
                                || !self.input.is_empty()
                            {
                                ctx.request_repaint();
                            } else {
                                ctx.request_repaint_after(if visible {
                                    REFRESH
                                } else {
                                    HIDDEN_REFRESH
                                });
                            }
                            return panes;
                        }
                        Err(error) => self.fail(client, error.to_string()),
                    }
                }
                Ok(Reply::Error(error)) => self.fail(client, error),
                _ => self.fail(client, "The paired terminal disconnected.".into()),
            }
            return None;
        }
        if self.fault.is_some() {
            return None;
        }
        let action = if let Some(handle) = self.handle {
            let request = if let Some(edit) = self.edit.take() {
                self.writing = true;
                edit
            } else if let Some(rows) = self.scroll.take() {
                PairedTerminalRequest::History { rows }
            } else if self.history == 0 && !self.input.is_empty() {
                let end = piece(&self.input);
                self.writing = true;
                PairedTerminalRequest::Input {
                    text: self.input.drain(..end).collect(),
                }
            } else {
                if let Some(wait) = self
                    .next_poll
                    .and_then(|at| at.checked_duration_since(Instant::now()))
                {
                    ctx.request_repaint_after(wait);
                    return None;
                }
                if self.history == 0 {
                    let size = self.size.filter(|_| visible && !self.read_only);
                    PairedTerminalRequest::Read { size }
                } else {
                    PairedTerminalRequest::History { rows: self.history }
                }
            };
            Action::PairedTerminal { handle, request }
        } else if visible {
            Action::OpenPairedTerminal {
                device: session.device.to_owned(),
                task: session.task.to_owned(),
                pane: pane.map(str::to_owned),
            }
        } else {
            return None;
        };
        self.next_poll = Some(Instant::now() + if visible { REFRESH } else { HIDDEN_REFRESH });
        match client.call(action) {
            Ok(Reply::DeviceReadTicket(ticket)) => {
                self.ticket = Some(ticket);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Ok(Reply::Error(error)) => self.fail(client, error),
            _ => self.fail(client, "The paired host could not open Terminal.".into()),
        }
        None
    }

    fn install(
        &mut self,
        ghostty: &Path,
        view: PairedTerminalView,
    ) -> anyhow::Result<Option<Vec<togle_session::SharedTerminalPane>>> {
        anyhow::ensure!(
            self.handle.is_none_or(|handle| handle == view.handle),
            "The terminal connection changed. Reopen Terminal."
        );
        self.handle = Some(view.handle);
        self.takes_files = view.files;
        if view.panes.is_some() {
            self.token = view.pane_token;
            self.added = view.added_pane;
            self.read_only = view.master_ended;
            if self.read_only {
                self.screen.stop_typing();
                if !self.input.is_empty() {
                    self.input.clear();
                    self.screen
                        .told("The agent exited before the last keys could be sent.");
                }
            }
            self.title = if self.read_only {
                "Agent terminal · Stopped"
            } else if self.token.is_some() {
                "Agent terminal"
            } else {
                "Terminal"
            }
            .to_owned();
            if let Some(error) = view.pane_error {
                self.screen.told(&error);
            }
        }
        if let Some(notice) = view.input_notice {
            self.screen.told(&notice);
        }
        if let Some(screen) = view.screen {
            // The host owns the authoritative screen and answers terminal queries.
            let mut decoder = unsafe { Terminal::load(ghostty, screen.cols, screen.rows)? };
            decoder.write(screen.ansi.as_bytes());
            let more = screen.scrolled.saturating_sub(self.screen.view.scrolled);
            if self.history > 0 && screen.history > 0 && self.screen.frame.is_some() && more > 0 {
                // New lines push the ones a person reads further back.
                let back = u64::from(screen.history).saturating_add(more);
                self.scroll.get_or_insert(back.min(50_000) as u32);
            }
            let view = ScreenView {
                pastes: decoder.pastes()?,
                scrolled: screen.scrolled,
                marks: screen.marks,
                packed: None,
            };
            self.screen.set(decoder.frame()?, view);
            self.history = screen.history;
        }
        Ok(view.panes)
    }

    fn show(&mut self, ui: &mut egui::Ui, input_handled: &mut bool) -> bool {
        let pane = ui.available_rect_before_wrap();
        if let Some(fault) = &self.fault {
            if self
                .screen
                .notes(ui, pane, Some((fault, Some("Reconnect Terminal"))))
            {
                self.fault = None;
                self.next_poll = None;
                ui.ctx().request_repaint();
            }
            return false;
        }
        if self.screen.frame.is_none() {
            let colors = togle_native_terminal::theme::palette(ui.visuals());
            let words = egui::RichText::new("Opening the screen…").color(colors.muted);
            ui.centered_and_justified(|ui| ui.label(words));
            return false;
        }
        // An earlier row is only a picture of what the program printed.
        let live = self.history == 0 && self.scroll.is_none();
        let look = Look {
            title: &self.title,
            fit: true,
            writable: live && !self.read_only,
            focus: std::mem::take(&mut self.focus),
            quiet: *input_handled,
            files: Some(self.takes_files && live && !self.read_only && self.upload.is_none()),
            away: true,
        };
        let touched = self.screen.show(ui, &look);
        let response = touched.response;
        if response.clicked() {
            response.request_focus();
        }
        let grid = egui::UiBuilder::new().max_rect(touched.room);
        self.size = Some(canvas::fit(&ui.new_child(grid), true));
        if touched.scroll != 0 && self.input.is_empty() {
            let from = self.scroll.unwrap_or(self.history);
            let rows = from.saturating_add_signed(touched.scroll).min(50_000);
            self.scroll = Some(rows).filter(|rows| *rows != self.history);
            ui.ctx().request_repaint();
        }
        *input_handled |= !look.focus && response.has_focus();
        self.write(ui.ctx(), &touched.words);
        if let Some(files) = touched.files {
            self.attach(files);
            response.request_focus();
            ui.ctx().request_repaint();
        }
        self.screen.notes(ui, pane, None);
        let id = ui.id().with("terminal-latest");
        if self.history > 0 && latest(ui, pane, id) {
            self.scroll = Some(0);
            ui.ctx().request_repaint();
        }
        response.has_focus()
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
                    self.upload = Some((ticket, words));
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
        let (_, words) = self.upload.take().unwrap_or_default();
        self.screen.progress_over();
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
        if words.is_empty() {
            return;
        }
        if self.input.len() + words.len() <= PASTE {
            self.input.push_str(words);
            if self.history > 0 {
                // The program only takes words at its newest line.
                self.scroll = Some(0);
            }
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
    use togle_native_terminal::{Cell, Frame, Rgb};

    #[test]
    fn all_paired_panes_draw_and_only_the_focused_pane_buffers_keys() {
        let pane = |title: &str, marker: &str| {
            let mut pane = Pane {
                title: title.into(),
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
            layout: Default::default(),
            restore: None,
            panes: BTreeMap::from([
                (None, pane("Primary", "p")),
                (Some("first".into()), pane("First split", "q")),
                (Some("second".into()), pane("Second split", "r")),
            ]),
        };
        group.arrange(None);
        let ctx = egui::Context::default();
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
                    egui::CentralPanel::default().show(ctx, |ui| group.show(ui, None));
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
        let button = |pressed| egui::Event::PointerButton {
            pos: first,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(first), button(true)]);
        draw(vec![button(false)]);
        draw(vec![egui::Event::Text("hello".into())]);
        assert_eq!(group.panes[&Some("first".into())].input, "hello");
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

    fn open_pane() -> Pane {
        let mut pane = Pane {
            handle: Some(5),
            takes_files: true,
            ..Pane::default()
        };
        pane.screen.view.pastes = true;
        pane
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
    fn a_visible_pane_asks_for_its_own_size() {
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
        assert_eq!(asks(true, false), Some((220, 64)));
        assert_eq!(asks(false, false), None);
        assert_eq!(asks(true, true), None, "a stopped program keeps its size");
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
                scrolled,
                ansi: "one\r\ntwo\x1b[?2004h".into(),
                marks: Default::default(),
            }),
            panes: None,
            pane_token: None,
            master_ended: false,
            pane_error: None,
            input_notice: None,
            added_pane: None,
            files: true,
        };
        let mut pane = open_pane();
        pane.screen.view.pastes = false;
        let library = Path::new(&library);
        pane.install(library, view(0, 100)).unwrap();
        assert!(pane.screen.view.pastes && pane.takes_files);
        assert_eq!((pane.history, pane.scroll), (0, None));
        pane.install(library, view(30, 100)).unwrap();
        assert_eq!((pane.history, pane.scroll), (30, None));
        // Twelve new lines came. The same rows are twelve further back now.
        pane.install(library, view(30, 112)).unwrap();
        assert_eq!(pane.scroll, Some(42));
        // Typed words go to the newest line first.
        pane.write(&egui::Context::default(), "ls\r");
        assert_eq!(pane.scroll, Some(0));
    }
}
