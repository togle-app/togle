use super::{
    Answer, Connection, Operation, clipboard::Clipboard, connect_device, remote_operation,
};
use anyhow::Result;
use eframe::egui::{self, Event, ImeEvent, Key};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender, TrySendError},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use togle_native_reach::{
    ClosedPane, DevicePane, DeviceTask, TerminalStream, TerminalUpdate, TerminalYolo,
};
use togle_native_terminal::{
    Frame, Terminal,
    canvas::{Selection, draw_terminal, draw_touch_selection},
};

enum Message {
    Select(Option<String>),
    Keys { pane: Option<String>, bytes: String },
    History(i32),
    Yolo(bool, TerminalYolo),
    Query(Operation, SyncSender<Answer>),
}

const INPUT_BATCH: Duration = Duration::from_millis(70);
const MAX_TERMINAL_WRITE: usize = 4096;
const MAX_PENDING_INPUT: usize = 32 * 1024;

type Screen = Arc<Mutex<Option<std::result::Result<(Frame, u32, Option<TerminalYolo>), String>>>>;

pub enum ViewAction {
    Back,
    Reconnect,
}

struct TerminalSelection {
    snapshot: Frame,
    rows_per_line: usize,
    cells: Selection,
}

pub struct LiveTerminal {
    host: String,
    task: DeviceTask,
    panes: Vec<DevicePane>,
    selected: usize,
    requested_pane: Option<Option<String>>,
    worker: SyncSender<Message>,
    finished: Option<JoinHandle<()>>,
    latest: Screen,
    closed: Arc<Mutex<Vec<String>>>,
    frame: Option<Frame>,
    selection: Option<TerminalSelection>,
    copied_at: Option<Instant>,
    history: u32,
    gesture: Option<(f32, f32)>,
    scratch: String,
    pending_input: String,
    input_since: Option<Instant>,
    error: Option<String>,
    last_view: Arc<Mutex<Instant>>,
    visible: Arc<AtomicBool>,
    yolo: Option<TerminalYolo>,
    notice: Arc<Mutex<Option<String>>>,
}

impl LiveTerminal {
    pub(super) fn new(
        root: PathBuf,
        host: String,
        task: DeviceTask,
        connection: Option<Box<Connection>>,
        prior: Option<Self>,
        pane: Option<String>,
    ) -> Self {
        let (worker, input) = mpsc::sync_channel(16);
        let screen: Screen = Arc::default();
        let closed = Arc::new(Mutex::new(Vec::new()));
        let last_view = Arc::new(Mutex::new(Instant::now()));
        let visible = Arc::new(AtomicBool::new(true));
        let notice = Arc::new(Mutex::new(None));
        let panes = task.native_panes.clone().unwrap_or_default();
        let selected = pane
            .as_ref()
            .and_then(|id| panes.iter().position(|pane| pane.id == *id))
            .map_or(0, |index| index + 1);
        let mut state = Self {
            host: host.clone(),
            panes,
            selected,
            requested_pane: None,
            scratch: String::new(),
            pending_input: String::new(),
            input_since: None,
            worker,
            finished: None,
            latest: screen.clone(),
            closed: closed.clone(),
            frame: None,
            selection: None,
            copied_at: None,
            history: 0,
            gesture: None,
            error: None,
            last_view: last_view.clone(),
            visible: visible.clone(),
            yolo: None,
            notice: notice.clone(),
            task,
        };
        let key = state.task.key.clone();
        let mut active_pane = state.selected_pane();
        let generation = crate::foreground::generation();
        let started = std::thread::Builder::new()
            .name("togle-phone-terminal".into())
            .spawn(move || {
                let result = (|| -> Result<()> {
                    if let Some(prior) = prior {
                        prior.close();
                    }
                    if crate::foreground::generation() != generation {
                        return Ok(());
                    }
                    let reader = match connection {
                        Some(connection) => connection.reader,
                        None => connect_device(root, host)?,
                    };
                    let (mut stream, mut updates) =
                        TerminalStream::open(reader, &key, active_pane.as_deref(), 52, 32)?;
                    log::info!("Paired Terminal connected");
                    if active_pane.is_some() {
                        log::info!("Paired Terminal restored a split");
                    }
                    let mut renderer = new_renderer(52, 32)?;
                    let mut history = 0;
                    let mut seen_yolo = None;
                    loop {
                        let paused = || crate::foreground::generation() != generation;
                        if paused() {
                            stream.close();
                            return Ok(());
                        }
                        let since_view = last_view.lock().unwrap().elapsed();
                        if since_view >= Duration::from_secs(6) {
                            stream.close();
                            return Err(anyhow::anyhow!(
                                "Terminal disconnected while the app was away."
                            ));
                        }
                        stream.set_visible(
                            visible.load(Ordering::Acquire) && since_view < Duration::from_secs(2),
                        );
                        if !updates.is_empty() || stream.yolo() != seen_yolo {
                            apply(&mut renderer, updates)?;
                            seen_yolo = stream.yolo();
                            *screen.lock().unwrap() =
                                Some(Ok((renderer.frame()?, history, seen_yolo)));
                        }
                        let command = input.recv_timeout(Duration::from_millis(650));
                        // The lifecycle callback runs even when the UI surface cannot draw.
                        if paused() {
                            stream.close();
                            return Ok(());
                        }
                        let response = match command {
                            Ok(Message::Select(pane)) => {
                                active_pane = pane;
                                renderer = new_renderer(52, 32)?;
                                history = 0;
                                stream
                                    .select(&key, active_pane.as_deref(), 52, 32)
                                    .inspect(|_| {
                                        if active_pane.is_some() {
                                            log::info!("Paired Terminal selected a split");
                                        }
                                    })
                            }
                            Ok(Message::Keys { pane, bytes })
                                if history == 0 && pane == active_pane =>
                            {
                                stream.input(&bytes)
                            }
                            Ok(Message::Keys { .. }) => Ok(Vec::new()),
                            Ok(Message::Yolo(enabled, reviewed)) => {
                                match stream.set_yolo(enabled, reviewed) {
                                    Ok(updates) => {
                                        *notice.lock().unwrap() = None;
                                        Ok(updates)
                                    }
                                    Err(error) => {
                                        *notice.lock().unwrap() = Some(error.to_string());
                                        stream.read()
                                    }
                                }
                            }
                            Ok(Message::History(delta)) => {
                                let rows = history.saturating_add_signed(delta).min(50_000);
                                stream.history(rows).map(|(update, actual)| {
                                    history = actual;
                                    vec![update]
                                })
                            }
                            Ok(Message::Query(operation, reply)) => {
                                let result = remote_operation(stream.connection(), operation)
                                    .map(|update| (update, None));
                                let _ = reply.send(result);
                                Ok(Vec::new())
                            }
                            Err(RecvTimeoutError::Timeout) => stream
                                .read()
                                .map(|live| if history == 0 { live } else { Vec::new() }),
                            Err(RecvTimeoutError::Disconnected) => {
                                stream.close();
                                return Ok(());
                            }
                        };
                        updates = match response {
                            Ok(updates) => updates,
                            Err(error) if error.is::<ClosedPane>() && active_pane.is_some() => {
                                let pane = active_pane.take().expect("the split just closed");
                                let updates = stream.select(&key, None, 52, 32)?;
                                renderer = new_renderer(52, 32)?;
                                history = 0;
                                closed.lock().unwrap().push(pane);
                                log::info!("Paired Terminal returned to the primary pane");
                                updates
                            }
                            Err(error) => return Err(error),
                        };
                    }
                })();
                if let Err(error) = result {
                    *screen.lock().unwrap() = Some(Err(error.to_string()));
                }
            });
        match started {
            Ok(worker) => state.finished = Some(worker),
            Err(_) => state.error = Some("Could not open Terminal".into()),
        }
        state
    }

    pub fn matches(&self, host: &str, task: &str) -> bool {
        self.host == host && self.task.key == task && self.error.is_none()
    }

    pub fn keep_view(&self, visible: bool) {
        *self.last_view.lock().unwrap() = Instant::now();
        self.visible.store(visible, Ordering::Release);
    }

    pub fn session(&self) -> (String, DeviceTask) {
        let mut task = self.task.clone();
        if let Some(panes) = &mut task.native_panes {
            panes.clone_from(&self.panes);
        }
        (self.host.clone(), task)
    }

    pub fn selected_pane(&self) -> Option<String> {
        self.selected
            .checked_sub(1)
            .map(|index| self.panes[index].id.clone())
    }

    pub(super) fn query(
        &self,
        operation: Operation,
        reply: SyncSender<Answer>,
    ) -> Option<Operation> {
        match self.worker.try_send(Message::Query(operation, reply)) {
            Ok(()) => None,
            Err(TrySendError::Disconnected(Message::Query(operation, _))) => Some(operation),
            Err(TrySendError::Full(Message::Query(_, reply))) => {
                let _ = reply.send(Err(anyhow::anyhow!(
                    "Terminal is busy. Try again in a moment."
                )));
                None
            }
            Err(_) => unreachable!("the terminal request is always a query"),
        }
    }

    pub fn close(self) {
        drop(self.worker);
        if let Some(worker) = self.finished {
            let _ = worker.join();
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, clipboard: Clipboard) -> Option<ViewAction> {
        for closed in self.closed.lock().unwrap().drain(..) {
            if let Some(index) = self.panes.iter().position(|pane| pane.id == closed) {
                self.panes.remove(index);
                if self.selected == index + 1 {
                    self.selected = 0;
                    self.selection = None;
                    self.pending_input.clear();
                    self.input_since = None;
                } else if self.selected > index + 1 {
                    self.selected -= 1;
                }
            }
        }
        if let Some(screen) = self.latest.lock().unwrap().take() {
            match screen {
                Ok((frame, history, yolo)) => {
                    self.frame = Some(frame);
                    self.history = history;
                    self.yolo = yolo;
                }
                Err(error) => {
                    self.frame = None;
                    self.error = Some(error);
                }
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(180));
        let native_host = self.task.native_panes.is_some();
        let writable = native_host && self.history == 0 && self.frame.is_some();
        let mut back = false;
        let mut select = false;
        let mut copy = false;
        let mut paste = false;
        ui.horizontal(|ui| {
            back = ui.button("‹").on_hover_text("Back").clicked();
            ui.strong(&self.task.title);
            if let Some(selection) = &self.selection {
                copy = ui
                    .add_enabled(
                        !selection.cells.is_empty(),
                        egui::Button::new("Copy").small(),
                    )
                    .clicked();
                if ui.small_button("Cancel").clicked() {
                    self.selection = None;
                }
            } else if self.frame.is_some() {
                let just_copied = self
                    .copied_at
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(2));
                select = ui
                    .small_button(if just_copied { "Copied" } else { "Select" })
                    .clicked();
                paste = writable && ui.small_button("Paste").clicked();
            }
            if let Some(yolo) = self.yolo {
                let label = if yolo.enabled() {
                    "YOLO on"
                } else {
                    "YOLO off"
                };
                if ui
                    .add_enabled(
                        yolo.controlled || !yolo.enabled(),
                        egui::Button::new(label).small(),
                    )
                    .on_hover_text(
                        "Use automatic approval only while this shared terminal is open.",
                    )
                    .clicked()
                {
                    self.send(Message::Yolo(!yolo.enabled(), yolo));
                }
            }
            if self.history > 0 && ui.small_button("Live").clicked() {
                self.send(Message::History(-(self.history as i32)));
            }
        });
        if back {
            return Some(ViewAction::Back);
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
            return ui
                .button("Reconnect Terminal")
                .clicked()
                .then_some(ViewAction::Reconnect);
        }
        if let Some(notice) = self.notice.lock().unwrap().as_deref() {
            ui.colored_label(ui.visuals().error_fg_color, notice);
        }
        if !self.panes.is_empty() {
            let previous = self.selected;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.selected, 0, "Agent");
                for (index, pane) in self.panes.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.selected,
                        index + 1,
                        pane.label
                            .clone()
                            .unwrap_or_else(|| format!("Terminal {}", index + 2)),
                    );
                }
            });
            if self.selected != previous {
                self.requested_pane = Some(
                    self.selected
                        .checked_sub(1)
                        .map(|index| self.panes[index].id.clone()),
                );
                self.selected = previous;
            }
        }
        if self.requested_pane.is_some() {
            self.flush_input(ui, true);
            if self.pending_input.is_empty() {
                self.select_requested_pane(ui);
            }
        }
        let Some(frame) = &self.frame else {
            ui.spinner();
            return None;
        };
        let input_id = ui.make_persistent_id("live-terminal-input");
        let cols = ui.fonts_mut(|fonts| fonts.glyph_width(&egui::FontId::monospace(14.0), 'M'));
        let width = (ui.available_width() / cols).floor().max(12.0) as usize;
        let fitted = wrap(frame, width);
        if select {
            self.selection = Some(TerminalSelection {
                snapshot: fitted.clone(),
                rows_per_line: frame
                    .rows
                    .first()
                    .map_or(1, |row| row.len().div_ceil(width).max(1)),
                cells: Selection::default(),
            });
            self.gesture = None;
            ui.memory_mut(|memory| memory.surrender_focus(input_id));
        }
        if copy && let Some(selection) = self.selection.take() {
            let text = selection.cells.text(&selection.snapshot, |row| {
                !(row + 1).is_multiple_of(selection.rows_per_line)
            });
            if text.is_empty() {
                self.selection = Some(selection);
            } else if clipboard.copy(&text).is_ok() {
                self.copied_at = Some(Instant::now());
            } else {
                self.selection = Some(selection);
                *self.notice.lock().unwrap() = Some("Could not copy to the clipboard.".into());
            }
        }
        let selecting = self.selection.is_some();
        let mut source = egui::scroll_area::ScrollSource::ALL;
        source.drag = !selecting;
        let mut activated = false;
        let output = egui::ScrollArea::vertical()
            .id_salt((&self.host, &self.task.key, self.selected))
            .max_height((ui.available_height() - if writable { 28.0 } else { 0.0 }).max(40.0))
            .stick_to_bottom(true)
            .scroll_source(source)
            .show(ui, |ui| {
                if let Some(selection) = &mut self.selection {
                    draw_touch_selection(ui, &selection.snapshot, &mut selection.cells);
                } else {
                    activated = draw_terminal(ui, &fitted, true).clicked();
                }
            });
        if native_host && !selecting {
            let (down, pointer, wheel) = ui.input(|input| {
                (
                    input.pointer.primary_down(),
                    input.pointer.latest_pos(),
                    input.smooth_scroll_delta.y,
                )
            });
            let step = fitted.rows.len().min(60) as i32 / 3;
            if down
                && let Some(pointer) = pointer.filter(|point| output.inner_rect.contains(*point))
            {
                let gesture = self.gesture.get_or_insert((pointer.y, pointer.y));
                gesture.1 = pointer.y;
            }
            let swipe = if down {
                0.0
            } else {
                self.gesture.take().map_or(0.0, |(start, end)| end - start)
            };
            let amount = if swipe.abs() >= 50.0 { swipe } else { wheel };
            if amount > 30.0 && output.state.offset.y < 1.0 && self.pending_input.is_empty() {
                self.send(Message::History(step.max(3)));
            } else if amount < -30.0 && self.history > 0 {
                self.send(Message::History(-step.max(3)));
            }
        }
        if writable && !selecting {
            if paste {
                let text = clipboard.paste().ok();
                match text.as_deref() {
                    Some(text)
                        if !text.is_empty()
                            && text.len() <= MAX_TERMINAL_WRITE
                            && !text.chars().any(char::is_control) =>
                    {
                        self.queue_input(text);
                    }
                    _ => {
                        *self.notice.lock().unwrap() =
                            Some("Paste up to 4 KB of single-line plain text.".into())
                    }
                }
            }
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.scratch)
                    .id(input_id)
                    .char_limit(4096)
                    .frame(false)
                    .desired_width(f32::INFINITY),
            );
            if activated || paste {
                response.request_focus();
            }
            if response.has_focus() || response.lost_focus() {
                let keys = ui.input(|input| key_bytes(&input.events));
                self.scratch.clear();
                self.queue_input(&keys);
                if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                    response.request_focus();
                }
            }
        }
        self.flush_input(ui, self.requested_pane.is_some());
        None
    }

    fn queue_input(&mut self, keys: &str) {
        if keys.is_empty() {
            return;
        }
        if self.pending_input.len() + keys.len() <= MAX_PENDING_INPUT {
            self.input_since.get_or_insert_with(Instant::now);
            self.pending_input.push_str(keys);
        } else {
            *self.notice.lock().unwrap() =
                Some("Terminal input is busy. Wait for the current input to arrive.".into());
        }
    }

    fn select_requested_pane(&mut self, ui: &egui::Ui) {
        let Some(pane) = self.requested_pane.take() else {
            return;
        };
        let selected = match &pane {
            Some(id) => {
                let Some(index) = self.panes.iter().position(|row| row.id == *id) else {
                    return;
                };
                index + 1
            }
            None => 0,
        };
        match self.worker.try_send(Message::Select(pane)) {
            Ok(()) => {
                self.selected = selected;
                self.frame = None;
                self.selection = None;
                self.yolo = None;
                self.history = 0;
                ui.ctx().request_repaint();
            }
            Err(TrySendError::Full(Message::Select(pane))) => {
                self.requested_pane = Some(pane);
                ui.ctx().request_repaint_after(INPUT_BATCH);
            }
            Err(_) => self.error = Some("Could not switch terminal panes. Reopen Terminal.".into()),
        }
    }

    fn flush_input(&mut self, ui: &egui::Ui, force: bool) {
        let Some(since) = self.input_since else {
            return;
        };
        let immediate = force
            || self.pending_input.len() >= MAX_TERMINAL_WRITE
            || self.pending_input.contains('\r');
        if !immediate && since.elapsed() < INPUT_BATCH {
            ui.ctx()
                .request_repaint_after(INPUT_BATCH.saturating_sub(since.elapsed()));
            return;
        }
        let end = self
            .pending_input
            .floor_char_boundary(self.pending_input.len().min(MAX_TERMINAL_WRITE));
        let write = Message::Keys {
            pane: self.selected_pane(),
            bytes: self.pending_input[..end].to_owned(),
        };
        match self.worker.try_send(write) {
            Ok(()) => {
                self.pending_input.drain(..end);
                if self.pending_input.is_empty() {
                    self.input_since = None;
                }
            }
            Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Disconnected(_)) => {
                self.error = Some("The terminal could not accept input. Reopen Terminal.".into());
                self.pending_input.clear();
                self.input_since = None;
            }
        }
        if self.input_since.is_some() {
            ui.ctx().request_repaint_after(INPUT_BATCH);
        }
    }

    fn send(&mut self, message: Message) {
        if self.worker.try_send(message).is_err() {
            self.error = Some("The terminal could not accept input. Reopen Terminal.".into());
        }
    }
}

fn apply(renderer: &mut Terminal, updates: Vec<TerminalUpdate>) -> Result<()> {
    for update in updates {
        if let Some((cols, rows)) = update.size {
            if update.reset {
                *renderer = new_renderer(cols, rows)?;
            } else {
                renderer.resize(cols, rows)?;
            }
        }
        renderer.write(&update.bytes);
    }
    Ok(())
}

fn new_renderer(cols: u16, rows: u16) -> Result<Terminal> {
    #[cfg(target_os = "android")]
    {
        Terminal::load_packaged(cols, rows)
    }
    #[cfg(target_os = "ios")]
    {
        let library = crate::ghostty_library()?;
        unsafe { Terminal::load(&library, cols, rows) }
    }
}

fn wrap(frame: &Frame, cols: usize) -> Frame {
    if frame.rows.first().is_none_or(|row| row.len() <= cols) {
        return frame.clone();
    }
    let mut rows = Vec::new();
    let mut cursor = None;
    for (y, row) in frame.rows.iter().enumerate() {
        if let Some((x, _)) = frame.cursor.filter(|(_, cy)| usize::from(*cy) == y) {
            let offset = usize::from(x);
            cursor = Some(((offset % cols) as u16, (rows.len() + offset / cols) as u16));
        }
        rows.extend(row.chunks(cols).map(<[_]>::to_vec));
    }
    Frame {
        rows,
        cursor,
        background: frame.background,
    }
}

fn key_bytes(events: &[Event]) -> String {
    let mut text = String::new();
    let composing = events.iter().any(|event| {
        matches!(
            event,
            Event::Ime(ImeEvent::Preedit(_) | ImeEvent::Commit(_))
        )
    });
    for event in events {
        match event {
            Event::Text(value) if !composing => text.push_str(value),
            Event::Ime(ImeEvent::Commit(value)) => text.push_str(value),
            Event::Paste(value) if !value.contains(['\r', '\n']) => text.push_str(value),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if !composing => {
                text.push_str(match (key, modifiers.ctrl) {
                    (Key::Enter, false) => "\r",
                    (Key::Backspace, false) => "\x7f",
                    (Key::Tab, false) => "\t",
                    (Key::ArrowUp, false) => "\x1b[A",
                    (Key::ArrowDown, false) => "\x1b[B",
                    (Key::ArrowRight, false) => "\x1b[C",
                    (Key::ArrowLeft, false) => "\x1b[D",
                    (Key::C, true) => "\x03",
                    _ => "",
                });
            }
            _ => {}
        }
    }
    text.truncate(text.floor_char_boundary(4096));
    text
}
