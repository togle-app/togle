#[path = "live_terminal/commands.rs"]
mod commands;
#[path = "live_terminal/header.rs"]
mod header;
#[path = "live_terminal/keyboard.rs"]
mod keyboard;
#[path = "live_terminal/panes.rs"]
mod panes;
use super::{
    Answer, Connection, Operation, clipboard::Clipboard, connect_device, remote_operation,
    task_list::SessionAction,
};
use anyhow::Result;
use eframe::egui;
use panes::{Rendered, Screen};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{RecvTimeoutError, SyncSender, TrySendError},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use togle_native_reach::{
    ClosedPane, DevicePane, DeviceTask, TerminalStream, TerminalUpdate, TerminalYolo,
};
use togle_native_terminal::{
    Frame, Terminal,
    canvas::{Reflow, Selection, draw_touch_terminal},
};

enum Message {
    Select(Option<String>),
    Edit {
        token: String,
        pane: Option<String>,
        close: Option<String>,
    },
    Keys {
        pane: Option<String>,
        bytes: String,
    },
    History(i32),
    Yolo(bool, TerminalYolo),
    Query(Box<Operation>, SyncSender<Answer>),
}

const INPUT_BATCH: Duration = Duration::from_millis(70);
const MAX_TERMINAL_WRITE: usize = 4096;
const MAX_PENDING_INPUT: usize = 32 * 1024;

pub enum ViewAction {
    Ended,
    Back,
    Task(SessionAction),
    Chat,
    Reconnect,
}

struct TerminalSelection {
    snapshot: Reflow,
    cells: Selection,
}

pub struct LiveTerminal {
    host: String,
    task: DeviceTask,
    panes: Vec<DevicePane>,
    selected: usize,
    reveal_tab: bool,
    details: bool,
    requested_pane: Option<Option<String>>,
    worker: commands::Sender,
    #[cfg(target_os = "android")]
    last_edit: Option<Instant>,
    finished: Option<JoinHandle<()>>,
    latest: Screen,
    offer: Option<togle_session::PaneOffer>,
    editing: bool,
    frame: Option<Frame>,
    selection: Option<TerminalSelection>,
    copied_at: Option<Instant>,
    history: u32,
    gesture: Option<(f32, f32)>,
    keys: keyboard::Keyboard,
    pending_input: String,
    input_since: Option<Instant>,
    error: Option<String>,
    last_view: Arc<Mutex<Instant>>,
    visible: Arc<AtomicBool>,
    yolo: Option<TerminalYolo>,
    yolo_control: togle_native_terminal::ui::YoloControl<TerminalYolo>,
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
        let (worker, input) = commands::channel(16);
        let screen: Screen = Arc::default();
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
            reveal_tab: selected != 0,
            details: false,
            requested_pane: None,
            keys: keyboard::Keyboard::default(),
            pending_input: String::new(),
            input_since: None,
            worker,
            #[cfg(target_os = "android")]
            last_edit: None,
            finished: None,
            latest: screen.clone(),
            offer: None,
            editing: false,
            frame: None,
            selection: None,
            copied_at: None,
            history: 0,
            gesture: None,
            error: None,
            last_view: last_view.clone(),
            visible: visible.clone(),
            yolo: None,
            yolo_control: Default::default(),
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
                    let mut seen_offer = None;
                    let mut added = None;
                    let mut closed = None;
                    let mut edited = false;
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
                        if !updates.is_empty()
                            || stream.yolo() != seen_yolo
                            || edited
                            || stream.panes() != seen_offer.as_ref()
                            || closed.is_some()
                        {
                            apply(&mut renderer, updates)?;
                            seen_yolo = stream.yolo();
                            seen_offer = stream.panes().cloned();
                            let result = Rendered {
                                pane: active_pane.clone(),
                                frame: renderer.frame()?,
                                history,
                                yolo: seen_yolo,
                                offer: seen_offer.clone(),
                            };
                            let mut screen = screen.lock().unwrap();
                            screen.result = Some(Ok(result));
                            if let Some(id) = closed.take() {
                                screen.closed.push(id);
                            }
                            if added.is_some() {
                                screen.added = added.take();
                            }
                            screen.edited |= std::mem::take(&mut edited);
                        }
                        // Hold the receipt until the host has answered this command.
                        let (command, _receipt) =
                            match input.recv_timeout(Duration::from_millis(650)) {
                                Ok((command, receipt)) => (Ok(command), Some(receipt)),
                                Err(error) => (Err(error), None),
                            };
                        // The lifecycle callback runs even when the UI surface cannot draw.
                        if paused() {
                            stream.close();
                            return Ok(());
                        }
                        let response = match command {
                            Ok(Message::Edit { token, pane, close }) => {
                                edited = true;
                                if pane != active_pane
                                    || history != 0
                                    || !visible.load(Ordering::Acquire)
                                {
                                    *notice.lock().unwrap() =
                                        Some("Check the selected terminal and try again.".into());
                                    Ok(Vec::new())
                                } else {
                                    match stream.change_pane(&token, close.as_deref()) {
                                        Ok((updates, opened)) => {
                                            *notice.lock().unwrap() = None;
                                            added = opened;
                                            Ok(updates)
                                        }
                                        Err(error) if error.is::<ClosedPane>() => Err(error),
                                        Err(error) => {
                                            *notice.lock().unwrap() = Some(error.to_string());
                                            stream.read()
                                        }
                                    }
                                }
                            }
                            Ok(Message::Select(pane)) => {
                                active_pane = pane;
                                renderer = new_renderer(52, 32)?;
                                history = 0;
                                stream
                                    .select(&key, active_pane.as_deref(), 52, 32)
                                    .inspect(|_| {
                                        *notice.lock().unwrap() = None;
                                        if active_pane.is_some() {
                                            log::info!("Paired Terminal selected a split");
                                        }
                                    })
                            }
                            Ok(Message::Keys { pane, bytes })
                                if history == 0
                                    && pane == active_pane
                                    && (pane.is_some()
                                        || !stream.panes().is_some_and(|o| o.master_ended)) =>
                            {
                                stream.input(&bytes).inspect(|_| {
                                    *notice.lock().unwrap() =
                                        stream.input_notice().map(str::to_owned);
                                })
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
                                let result = remote_operation(stream.connection(), *operation)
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
                                closed = Some(pane);
                                log::info!("Paired Terminal returned to the primary pane");
                                updates
                            }
                            Err(error) => return Err(error),
                        };
                    }
                })();
                if let Err(error) = result {
                    let mut screen = screen.lock().unwrap();
                    // A closed split already fell back to the master above. If
                    // the master is also closed, refresh the item and its grants
                    // instead of offering to reconnect a nonexistent terminal.
                    if error.is::<ClosedPane>() && active_pane.is_none() {
                        screen.master_closed = true;
                    } else {
                        screen.result = Some(Err(error.to_string()));
                    }
                }
            });
        match started {
            Ok(worker) => state.finished = Some(worker),
            Err(_) => state.error = Some("Could not open Terminal".into()),
        }
        state
    }

    pub fn matches(&self, host: &str, task: &str) -> bool {
        self.host == host
            && self.task.key == task
            && self.error.is_none()
            && self
                .finished
                .as_ref()
                .is_some_and(|worker| !worker.is_finished())
    }

    /// A tab change can release one-shot modifiers, but must wait until
    /// every queued write and pane operation is settled on its own stream.
    pub(super) fn can_leave(&self) -> bool {
        !self.editing
            && self.pending_input.is_empty()
            && self.input_since.is_none()
            && self.requested_pane.is_none()
            && self.worker.idle()
            && !self.keys.reviewing_input()
    }

    pub(super) fn hide(&mut self) {
        self.keep_view(false);
        self.keys = Default::default();
        self.details = false;
        self.yolo_control.dismiss();
        self.selection = None;
        self.gesture = None;
    }

    pub fn keep_view(&self, visible: bool) {
        *self.last_view.lock().unwrap() = Instant::now();
        self.visible.store(visible, Ordering::Release);
    }

    pub(super) fn device(&self) -> &str {
        &self.host
    }

    pub fn session(&self) -> (String, DeviceTask) {
        let mut task = self.task.clone();
        if let Some(panes) = &mut task.native_panes {
            panes.clone_from(&self.panes);
        }
        (self.host.clone(), task)
    }

    pub(super) fn show_notice(&self, text: &str) {
        *self.notice.lock().unwrap() = Some(text.into());
    }

    pub(super) fn update_summary(&mut self, task: DeviceTask, pane: Option<String>) {
        // The stream owns live pane order, but grants, title and task links
        // must reflect the latest report when reusing a hidden stream.
        debug_assert_eq!(self.task.key, task.key);
        self.task = task;
        // A notice can target the master while a hidden stream still shows
        // a shell. Use the same ordered switch as an explicit tab press.
        if self.selected_pane() != pane {
            self.requested_pane = Some(pane);
        }
    }

    pub(super) fn task_action(
        &self,
        ctx: &egui::Context,
        personal: Option<&super::task_list::PersonalTasks>,
    ) -> Option<SessionAction> {
        super::task_list::session_action(ctx, personal, &self.host, &self.task)
    }

    pub fn selected_pane(&self) -> Option<String> {
        self.selected
            .checked_sub(1)
            .and_then(|index| self.panes.get(index))
            .map(|pane| pane.id.clone())
    }

    pub(super) fn query(
        &self,
        operation: Operation,
        reply: SyncSender<Answer>,
    ) -> Option<Operation> {
        match self
            .worker
            .try_send(Message::Query(Box::new(operation), reply))
        {
            Ok(()) => None,
            Err(TrySendError::Disconnected(Message::Query(operation, _))) => Some(*operation),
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

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        clipboard: Clipboard,
        host: super::agents::SessionHost<'_>,
        from_chat: bool,
        task_action: Option<SessionAction>,
    ) -> Option<ViewAction> {
        if self.receive_screen() {
            return Some(ViewAction::Ended);
        }
        ui.ctx().request_repaint_after(Duration::from_millis(180));
        let native_host = self.task.native_panes.is_some();
        let writable = native_host
            && self.history == 0
            && self.frame.is_some()
            && !self.editing
            && !self.stopped_master();
        let controls = self.header(ui, host, from_chat, writable, task_action);
        if controls.action.is_some() && !self.editing {
            self.flush_input(ui, true);
            if self.pending_input.is_empty() {
                self.stop_typing(ui);
                return controls.action;
            }
        }
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(8, 0))
            .show(ui, |ui| self.page(ui, clipboard, controls, writable))
            .inner
    }

    /// What stands below the bar: the screen of the program and its keys.
    fn page(
        &mut self,
        ui: &mut egui::Ui,
        clipboard: Clipboard,
        controls: header::Controls,
        writable: bool,
    ) -> Option<ViewAction> {
        let header::Controls {
            select,
            copy,
            paste,
            action: _,
        } = controls;
        let native_host = self.task.native_panes.is_some();
        if self.stopped_master() {
            ui.weak("Agent stopped. You can still use the other terminals.");
        }
        if !writable {
            self.stop_typing(ui);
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
        let input_id = self.input_id();
        let cols = ui.fonts_mut(|fonts| fonts.glyph_width(&egui::FontId::monospace(14.0), 'M'));
        let width = (ui.available_width() / cols).floor().max(12.0) as usize;
        let fitted = Reflow::fit(frame, width);
        if select {
            self.selection = Some(TerminalSelection {
                snapshot: Reflow::fit(frame, width),
                cells: Selection::default(),
            });
            self.gesture = None;
            ui.memory_mut(|memory| memory.surrender_focus(input_id));
        }
        if copy && let Some(selection) = self.selection.take() {
            let text = selection.snapshot.selected_text(&selection.cells);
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
        let tab_height = if self.panes.is_empty() && self.offer.is_none() && !self.keys.active {
            0.
        } else {
            50.
        };
        let height = (ui.available_height() - tab_height).max(40.0);
        let output = egui::ScrollArea::vertical()
            .id_salt((&self.host, &self.task.key, self.selected))
            .max_height(height)
            .stick_to_bottom(true)
            .scroll_source(source)
            .show(ui, |ui| {
                if let Some(selection) = &mut self.selection {
                    draw_touch_terminal(
                        ui,
                        &selection.snapshot.frame,
                        Some(&mut selection.cells),
                        height,
                    );
                } else {
                    activated = draw_touch_terminal(ui, &fitted.frame, None, height).clicked();
                }
            });
        if native_host && !selecting && !self.yolo_control.is_open() {
            let (down, pointer, wheel) = ui.input(|input| {
                (
                    input.pointer.primary_down(),
                    input.pointer.latest_pos(),
                    input.smooth_scroll_delta.y,
                )
            });
            let step = frame.rows.len().min(60) as i32 / 3;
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
        if writable && !selecting && !self.yolo_control.is_open() {
            self.keyboard(ui, &clipboard, activated, paste);
        } else {
            self.stop_typing(ui);
            self.tabs(ui);
        }
        self.flush_input(ui, self.requested_pane.is_some());
        None
    }

    fn queue_input(&mut self, keys: &str) {
        if keys.is_empty() {
            return;
        }
        #[cfg(target_os = "android")]
        {
            self.last_edit = Some(Instant::now());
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
                self.reveal_tab = true;
                self.offer = None;
                self.keys = keyboard::Keyboard::default();
                self.gesture = None;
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
