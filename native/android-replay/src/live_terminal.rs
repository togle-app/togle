//! The page of a terminal on another computer. It shows the last screen of the
//! terminal at once, for reading, until the live one arrives.
#[path = "live_terminal/asks.rs"]
mod asks;
#[path = "live_terminal/commands.rs"]
mod commands;
#[path = "live_terminal/foot.rs"]
mod foot;
#[path = "live_terminal/header.rs"]
mod header;
#[path = "live_terminal/keyboard.rs"]
mod keyboard;
#[path = "live_terminal/pace.rs"]
mod pace;
#[path = "live_terminal/panes.rs"]
mod panes;
#[cfg(test)]
#[path = "live_terminal/played.rs"]
pub(super) mod played;
#[path = "live_terminal/room.rs"]
mod room;
#[path = "live_terminal/shells.rs"]
mod shells;
#[path = "live_terminal/strip.rs"]
mod strip;
#[cfg(test)]
#[path = "live_terminal/tests.rs"]
mod tests;
#[path = "live_terminal/typed.rs"]
mod typed;
#[path = "live_terminal/worker.rs"]
mod worker;
use super::{
    Answer, Connection, Operation, ProjectPage, agents::SessionHost, chat_update,
    clipboard::Clipboard, connect_device, remote_operation, session_bar::OverGeni,
    task_list::SessionAction,
};
use anyhow::Result;
pub(super) use asks::permission;
use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, SyncSender, TrySendError},
    thread::JoinHandle,
    time::{Duration, Instant},
};
use togle_native_reach::{DevicePane, DeviceTask, TerminalYolo};
use togle_native_terminal::{
    Terminal,
    canvas::{Frozen, KeptScreens, OpenScreen, Selection, TerminalKey, Turn, Viewer},
    pages::{
        session::{Press, waiting},
        terminal::FOOT,
    },
    terminal_look::TerminalLook,
    ui::{Density, provider_for},
    view,
};
use togle_session::shell::{Help, Output};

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
    /// The screen this many rows above the live one.
    Lines {
        pane: Option<String>,
        rows: u32,
    },
    /// An older host shows earlier or later lines.
    History(i32),
    /// Something about a shell that only its host knows.
    Shell {
        pane: Option<String>,
        help: Help,
        tell: shells::Tell,
    },
    Yolo {
        enabled: bool,
        reviewed: TerminalYolo,
        /// The waiting requests that the person saw before they said yes.
        seen: Option<Vec<togle_session::SeenRequest>>,
    },
    Query(Box<Operation>, SyncSender<Answer>),
}

const INPUT_BATCH: Duration = Duration::from_millis(70);
const MAX_TERMINAL_WRITE: usize = togle_session::INPUT_BYTES;
const MAX_PENDING_INPUT: usize = 32 * 1024;
/// The room beside the letters and above them.
const SIDE: f32 = 8.;
const TOP: f32 = 4.;

/// The thread of a terminal. Once its page was put away, it hands on the
/// connection. A new one takes much longer.
pub(super) type Stream = JoinHandle<Option<Box<Connection>>>;

pub enum ViewAction {
    Ended,
    Back,
    Task(SessionAction),
    Chat,
    /// The agent of this session gets the last output of the terminal with
    /// this name as a draft.
    Ask {
        output: Output,
        name: String,
    },
    Reconnect,
    /// Another button of its header, which leads away from the terminal.
    Leave(Press),
}

/// What Back leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Below {
    Agents,
    Page(ProjectPage),
    Conversation,
}

/// What the page knows besides its terminal.
pub(super) struct Around<'a> {
    pub host: SessionHost<'a>,
    pub below: Below,
    pub geni: Option<OverGeni>,
    /// It can have the whole screen, and whether it does.
    pub focus: Option<bool>,
    pub task: Option<SessionAction>,
    /// The task can open now, and does not wait for another request.
    pub ready: bool,
}

/// Someone marks words in rows that stay as they are meanwhile.
struct Marking {
    rows: Frozen,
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
    /// What the worker gets once it starts.
    input: Option<Receiver<commands::Delivery>>,
    #[cfg(target_os = "android")]
    last_edit: Option<Instant>,
    finished: Option<Stream>,
    shared: worker::Shared,
    offer: Option<togle_session::PaneOffer>,
    /// An update for the same session in the phone's other views.
    status_update: Option<togle_session::AgentStatus>,
    /// When the phone last read what the waiting agent asks.
    requests_read: Option<Instant>,
    editing: bool,
    screens: KeptScreens,
    screen: OpenScreen,
    /// The size that the host knows of.
    room: room::Room,
    /// How many rows the program has.
    rows: usize,
    /// The host sent the screen that is shown. Until then it is the last one
    /// of before.
    live: bool,
    marking: Option<Marking>,
    copied_at: Option<Instant>,
    /// How many rows back an older host shows its terminal.
    history: u32,
    keys: keyboard::Keyboard,
    /// Someone tapped the last screen, and wants to type once it is live.
    wants_keys: bool,
    /// Someone pressed Paste.
    wants_paste: bool,
    /// Someone chose other colors or another size.
    restyled: bool,
    typed: typed::Typed,
    shells: shells::Shells,
    error: Option<String>,
    yolo: Option<TerminalYolo>,
    usage: Option<togle_session::Usage>,
    yolo_control: togle_native_terminal::ui::YoloControl<TerminalYolo>,
    /// A test shows the screens. The made-up computer answers all else.
    #[cfg(test)]
    played: bool,
}

/// The tab of this pane. The first one belongs to the agent itself.
fn tab(panes: &[DevicePane], pane: Option<&str>) -> usize {
    let index = pane.and_then(|id| panes.iter().position(|pane| pane.id == id));
    index.map_or(0, |index| index + 1)
}

impl LiveTerminal {
    /// The page with the last screen of the terminal. `start` connects it.
    pub(super) fn new(
        screens: KeptScreens,
        ctx: egui::Context,
        host: String,
        task: DeviceTask,
        pane: Option<String>,
    ) -> Self {
        let shared = worker::Shared::new(ctx);
        let (worker, input) = commands::channel(16, shared.bell.clone());
        let panes = task.native_panes.clone().unwrap_or_default();
        let selected = tab(&panes, pane.as_deref());
        let screen = screens.open(TerminalKey {
            host: host.clone(),
            task: task.key.clone(),
            pane: pane.filter(|_| selected != 0),
        });
        Self {
            host,
            task,
            panes,
            selected,
            reveal_tab: selected != 0,
            details: false,
            requested_pane: None,
            worker,
            input: Some(input),
            #[cfg(target_os = "android")]
            last_edit: None,
            finished: None,
            shared,
            offer: None,
            status_update: None,
            requests_read: None,
            editing: false,
            screens,
            screen,
            room: room::Room::default(),
            rows: 0,
            live: false,
            marking: None,
            copied_at: None,
            history: 0,
            keys: keyboard::Keyboard::default(),
            wants_keys: false,
            wants_paste: false,
            restyled: false,
            typed: typed::Typed::default(),
            shells: shells::Shells::default(),
            error: None,
            yolo: None,
            usage: None,
            yolo_control: Default::default(),
            #[cfg(test)]
            played: false,
        }
    }

    /// Connects the page. `task` is what its computer just said about it, and
    /// `before` used the computer until now.
    pub(super) fn start(
        &mut self,
        root: PathBuf,
        task: DeviceTask,
        connection: Option<Box<Connection>>,
        before: Vec<Stream>,
    ) {
        let Some(input) = self.input.take() else {
            return;
        };
        let pane = self.selected_pane();
        self.panes = task.native_panes.clone().unwrap_or_default();
        self.task = task;
        self.selected = tab(&self.panes, pane.as_deref());
        if self.selected_pane() != pane {
            self.show_pane();
        }
        let worker = worker::Worker {
            root,
            host: self.host.clone(),
            task: self.task.key.clone(),
            screens: self.screens.clone(),
            agent: provider_for(&self.task.agent),
            pane: self.selected_pane(),
            connection,
            before,
            input,
            shared: self.shared.clone(),
            generation: crate::foreground::generation(),
            chat: None,
        };
        let started = std::thread::Builder::new()
            .name("togle-phone-terminal".into())
            .spawn(move || worker.run());
        match started {
            Ok(worker) => self.finished = Some(worker),
            Err(_) => self.failed("Could not open Terminal".into()),
        }
    }

    /// It is not connected yet.
    pub(super) fn waits(&self) -> bool {
        self.input.is_some()
    }

    pub(super) fn is(&self, host: &str, task: &str) -> bool {
        self.host == host && self.task.key == task
    }

    pub fn matches(&self, host: &str, task: &str) -> bool {
        self.is(host, task)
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
            && self.typed.keys.is_empty()
            && self.requested_pane.is_none()
            && self.worker.idle()
            && !self.keys.reviewing_input()
    }

    pub(super) fn hide(&mut self) {
        self.keep_view(false);
        self.keys = Default::default();
        self.wants_keys = false;
        self.wants_paste = false;
        self.details = false;
        self.yolo_control.dismiss();
        self.marking = None;
        self.shells.rest();
        self.screen.to_latest();
    }

    pub fn keep_view(&self, visible: bool) {
        self.shared.look(visible);
    }

    pub(super) fn device(&self) -> &str {
        &self.host
    }

    pub fn session(&self) -> (String, DeviceTask) {
        let mut task = self.task.clone();
        if self.native_controls() {
            task.native_panes = Some(self.panes.clone());
        } else {
            task.native_panes = None;
        }
        (self.host.clone(), task)
    }

    pub(super) fn show_notice(&self, text: &str) {
        self.shared.say(text);
    }

    /// True once after someone changed how terminals look.
    pub(super) fn take_restyled(&mut self) -> bool {
        std::mem::take(&mut self.restyled)
    }

    pub(super) fn take_status(&mut self) -> Option<togle_session::AgentStatus> {
        self.status_update.take()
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
        #[cfg(test)]
        if self.played {
            return Some(operation);
        }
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

    /// The same terminal connects again, and its page stays where it is.
    pub(super) fn stay(&mut self) {
        self.screen.stay();
    }

    /// Ends the stream, and keeps the screen for the next time. Whoever needs
    /// the computer next waits for the worker.
    pub(super) fn put_away(mut self) -> Option<Stream> {
        self.receive_hidden();
        self.drop_typed();
        self.finished
    }

    /// The connection is gone. The last screen stays, for reading only.
    pub(super) fn failed(&mut self, problem: String) {
        self.status_update = Some(togle_session::AgentStatus::Offline);
        self.input = None;
        self.live = false;
        self.editing = false;
        self.wants_keys = false;
        self.shells = Default::default();
        self.drop_typed();
        self.error = Some(problem);
    }

    /// Continuing a saved conversation can re-enable Terminal before the
    /// next session list. The new lease also supplies a validated pane offer.
    /// Neither a screen alone nor an old offer after revocation grants input.
    fn native_controls(&self) -> bool {
        self.task.remote_terminal
            && (self.task.native_panes.is_some()
                || (self.live && self.offer.is_some() && self.error.is_none()))
    }

    /// The program gets what someone types.
    fn writable(&self) -> bool {
        self.native_controls()
            && self.live
            && self.history == 0
            && self.error.is_none()
            && !self.editing
            && !self.stopped_master()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        clipboard: Clipboard,
        around: &Around<'_>,
    ) -> Option<ViewAction> {
        if self.receive_screen() {
            return Some(ViewAction::Ended);
        }
        // The worker asks for a frame when it has news. The stream ends when
        // the page was not drawn for a while.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        // The terminal begins right below what stands over it.
        ui.spacing_mut().item_spacing.y = 0.;
        let mut action = self.header(ui, around);
        // The focus mode changes only what stands around the terminal, so
        // someone who types in it goes on typing.
        let focus = action.take_if(|action| matches!(action, ViewAction::Leave(Press::Focus)));
        if let Some(action) = action
            && let Some(action) = self.leaves(ui, action)
        {
            return Some(action);
        }
        self.page(ui, clipboard, around).or(focus)
    }

    /// Leads away from the terminal, once everything that someone typed went
    /// out.
    fn leaves(&mut self, ui: &mut egui::Ui, action: ViewAction) -> Option<ViewAction> {
        if self.editing {
            return None;
        }
        self.flush_input(ui, true);
        if !self.typed.keys.is_empty() {
            return None;
        }
        self.stop_typing(ui);
        Some(action)
    }

    /// What stands below the header: the terminals, the screen of the one that
    /// is open, and one line or the keys.
    fn page(
        &mut self,
        ui: &mut egui::Ui,
        clipboard: Clipboard,
        around: &Around<'_>,
    ) -> Option<ViewAction> {
        let mut action = None;
        if self.stopped_master() {
            let words = "Agent stopped. You can still use the other terminals.";
            header::note(ui, words, None);
        }
        if let Some(error) = &self.error {
            if header::note(ui, error, Some("Reconnect Terminal")) {
                action = Some(ViewAction::Reconnect);
            }
        } else {
            if let Some(notice) = self.shared.notice().as_deref() {
                header::note(ui, notice, None);
            }
            if let Some(waits) = self.waits_for() {
                // The conversation has the review and the answers.
                let line = waiting(view::colors(ui), waits, ());
                if !view::show_flow(ui, line).actions.is_empty() {
                    action = self.leaves(ui, ViewAction::Chat);
                }
            }
        }
        self.tabs(ui);
        if self.marking.is_none() {
            self.screen.search_line(ui);
        }
        if self.requested_pane.is_some() {
            self.flush_input(ui, true);
            if self.typed.keys.is_empty() {
                self.select_requested_pane(ui);
            }
        }
        let writable = self.writable();
        if !writable {
            self.stop_typing(ui);
        }
        self.check_typed(ui.ctx());
        let asks = if self.asks() { shells::ASK } else { 0. };
        let usage_bar = if self.selected == 0 && self.usage.is_some() {
            22.
        } else {
            0.
        };
        let height = (ui.available_height() - FOOT - asks - usage_bar).max(40.);
        let margin = egui::Margin::symmetric(SIDE as i8, 0);
        egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
            let screen = egui::vec2(ui.available_width(), height);
            let screen = egui::Rect::from_min_size(ui.cursor().min, screen);
            let tapped = self.terminal(ui, height, writable);
            self.wants_keys |= tapped && self.error.is_none();
            self.port_help(ui, screen, around.host.name);
            if asks > 0. {
                self.ask_agent(ui);
            }
        });
        // Only a live screen says whether it takes keys.
        self.wants_keys &= writable || !self.live;
        let paste = std::mem::take(&mut self.wants_paste);
        if !self.keyboard(ui, paste, || clipboard.paste()) {
            if self.selected == 0
                && let Some(usage) = &self.usage
            {
                let margin = egui::Margin::symmetric(SIDE as i8, 0);
                egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |at| at.as_secs());
                    togle_native_terminal::ui::usage_line(ui, usage, now);
                });
            }
            action = self.foot(ui, &clipboard, around).or(action);
        }
        self.flush_input(ui, self.requested_pane.is_some());
        action.or_else(|| self.output())
    }

    /// The screen of the program and the lines above it. Returns whether
    /// a tap should activate the keyboard.
    fn terminal(&mut self, ui: &mut egui::Ui, height: f32, writable: bool) -> bool {
        let look = TerminalLook::of(ui.ctx());
        let palette = look.palette(ui.visuals());
        let size = egui::vec2(ui.available_width(), height);
        let ground = egui::Rect::from_min_size(ui.cursor().min, size);
        // Its colors go to both sides of the page.
        let ground = ground.expand2(egui::vec2(SIDE, 0.));
        let color = togle_native_terminal::canvas::pane_background(
            self.screen.received(),
            palette.background,
        );
        ui.painter().rect_filled(ground, 0, color);
        ui.add_space(TOP);
        let height = height - TOP;
        if let Some(marking) = &mut self.marking {
            marking.rows.show(ui, height, &mut marking.cells);
            return false;
        }
        let native = self.native_controls();
        let available = !self.details
            && !self.yolo_control.is_open()
            && self.requested_pane.is_none()
            && !self.keys.reviewing_input();
        let viewer = Viewer {
            types: writable && available,
            clicks: self.keys.accepts_clicks(ui.ctx())
                && !self.typed.shows
                && self.typed.keys.is_empty(),
            free: self.takes_swipes(),
            loads: self.live && self.history == 0 && self.error.is_none(),
            away: self.history > 0,
        };
        let viewed = self.screen.show(ui, height, viewer);
        if let Some(size) = self.screen.size() {
            if let Some(size) = self.room.fits(size, Instant::now()) {
                self.shared.set_size(size);
            }
            if self.room.waits() {
                ui.ctx().request_repaint_after(room::STAYS);
            }
        }
        if self.screen.is_empty() && self.error.is_none() {
            let font = egui::FontId::monospace(look.size(Density::Touch));
            let words = egui::RichText::new("Opening terminal…").font(font);
            let words = words.color(palette.foreground.gamma_multiply(0.7));
            let place = ground.shrink2(egui::vec2(SIDE, TOP));
            ui.new_child(egui::UiBuilder::new().max_rect(place))
                .label(words);
        }
        self.restyled |= viewed.resized;
        if let Some(at) = viewed.held
            && available
            && let Some(mut rows) = self.screen.freeze(ui)
            && let Some(cells) = rows.word(at)
        {
            self.wants_keys = false;
            self.marking = Some(Marking { rows, cells });
            self.stop_typing(ui);
        }
        // Web links open on this phone, even in a read-only terminal.
        if let Some(url) = viewed.link {
            if available {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        } else if let Some(click) = viewed.click
            && !self.send_pointer(click)
        {
            self.shared.say("The terminal was busy. Tap again.");
        }
        if let Some(keys) = viewed.keys {
            self.send_pointer(keys);
        }
        if let Some(rows) = viewed.load {
            let pane = self.selected_pane();
            if !self.worker.ask(Message::Lines { pane, rows }) {
                self.screen.unanswered();
            }
        }
        if native && self.typed.keys.is_empty() {
            let step = (self.rows.min(60) as i32 / 3).max(3);
            match viewed.turn {
                Some(Turn::Earlier) => self.send(Message::History(step)),
                Some(Turn::Later) if self.history > 0 => self.send(Message::History(-step)),
                _ => {}
            }
        }
        if viewed.latest && self.history > 0 {
            self.send(Message::History(-(self.history as i32)));
        }
        viewed.tapped
    }

    fn select_requested_pane(&mut self, ui: &egui::Ui) {
        let Some(pane) = self.requested_pane.take() else {
            return;
        };
        let selected = tab(&self.panes, pane.as_deref());
        if pane.is_some() && selected == 0 {
            return;
        }
        // Without a connection its last screen is all there is.
        if !self.waits() && self.error.is_none() {
            match self.worker.try_send(Message::Select(pane)) {
                Ok(()) => {}
                Err(TrySendError::Full(Message::Select(pane))) => {
                    self.requested_pane = Some(pane);
                    ui.ctx().request_repaint_after(INPUT_BATCH);
                    return;
                }
                Err(_) => {
                    let problem = "Could not switch terminal panes. Reopen Terminal.";
                    self.failed(problem.into());
                    return;
                }
            }
        }
        self.selected = selected;
        self.reveal_tab = true;
        self.show_pane();
        ui.ctx().request_repaint();
    }

    /// The selected terminal takes the page, with its last screen until the
    /// live one arrives.
    fn show_pane(&mut self) {
        // The next terminal counts its keys from zero.
        self.drop_typed();
        self.typed = typed::Typed::default();
        self.shells = Default::default();
        self.screen.turn(TerminalKey {
            host: self.host.clone(),
            task: self.task.key.clone(),
            pane: self.selected_pane(),
        });
        self.live = false;
        self.history = 0;
        self.marking = None;
        self.keys = Default::default();
        self.wants_keys = false;
        self.wants_paste = false;
    }

    fn send(&mut self, message: Message) {
        if self.worker.try_send(message).is_err() {
            self.failed("The terminal could not accept input. Reopen Terminal.".into());
        }
    }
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
