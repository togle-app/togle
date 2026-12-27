//! The voice thread: the keys, the dictation and the bar belong to it, so
//! they work while Togle's window is hidden, busy or closed to the tray. The
//! computer around it is a small trait, and a pretend one runs in the tests.
use super::bar::{Bar, Place, inside, surface};
use super::controller::{Controller, Page, System};
use super::field::{Entered, Target};
use super::host::Said;
use super::keep::{BarPlace, KeySet, Offer, code_editor};
use super::typist::{Done, Order, Typist};
use egui::{Pos2, Rect, Vec2};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use togle_native_terminal::ui::{
    keys::{Hotkey, KeyChange, KeyRow, Keys},
    show::ShowAction,
    voice_bar::{BarAction, BarPhase, BarView, Wave},
};
use togle_session::voice::{Microphone, Receipt, VoiceCommand, VoiceReply, VoiceState};

/// Windows tells when a key goes down, not when it goes up.
const KEYS: Duration = Duration::from_millis(25);
const POINTER: Duration = Duration::from_millis(80);
/// Something can hide a window above every app, such as Show Desktop.
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// Settings was left while it waited for keys.
const RECORDING: Duration = Duration::from_secs(30);
/// Togle's own window answers with its next frame.
const OWN: Duration = Duration::from_secs(2);
const STOPPED: &str = "Dictation stopped. Try again.";
/// A press that comes sooner after a failure was meant to end the dictation
/// that failed.
pub const SETTLES: Duration = Duration::from_secs(1);

/// How the windows above other apps look. They are always dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// The person wants less motion.
    pub still: bool,
}

/// A screen, in its own pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub id: String,
    /// Without the taskbar.
    pub free: Rect,
    pub scale: f32,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub struct BarFrame<'a> {
    pub view: &'a BarView,
    pub open: bool,
    pub wave: &'a Wave,
    /// The picture that waits with the words.
    pub picture: Option<&'a Path>,
    /// Where the surface is, in pixels of all screens.
    pub place: Rect,
    pub scale: f32,
    pub look: Look,
}

#[derive(Default)]
pub struct Drawn {
    pub actions: Vec<BarAction>,
    /// Something in it moves on its own.
    pub again: Option<Instant>,
}

/// One look at the frozen screen.
#[derive(Default)]
pub struct ShowTurn {
    pub action: Option<ShowAction>,
    pub again: Option<Instant>,
}

/// What only the system can do.
pub trait Desktop {
    /// Takes keys from every app, or gives them back. False when another app
    /// has them.
    fn take(&mut self, what: Hotkey, keys: Option<&Keys>) -> bool;
    fn held(&self, keys: &Keys) -> bool;
    fn escape(&mut self, on: bool);
    /// The keys that paste are down.
    fn pastes(&self) -> bool;
    #[cfg_attr(not(windows), allow(dead_code))]
    fn front_program(&self) -> Option<String>;
    fn screens(&self) -> Vec<Screen>;
    fn pointer(&self) -> Pos2;
    /// Draws the bar, or puts it away.
    fn bar(&mut self, frame: Option<BarFrame<'_>>) -> Drawn;
    /// Brings Togle's window to the front.
    fn raise(&mut self);
    /// Whether the screen can be drawn on here.
    fn shows(&self) -> bool {
        false
    }
    /// Keeps the screen as it is now. False when it can't be taken.
    fn freeze(&mut self, look: Look, finish: &str) -> bool;
    /// Shows the frozen screen, and draws on it what the person does.
    fn draw_show(&mut self) -> ShowTurn {
        ShowTurn::default()
    }
    /// Leaves the words that are being typed on it. False when there are
    /// none.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn leave_words(&mut self) -> bool {
        false
    }
    /// Puts the screen away and saves the picture. `Wake::Picture` brings
    /// the file.
    fn take_picture(&mut self, id: u64);
    fn drop_picture(&mut self);
}

/// What the window asks for.
pub enum Ask {
    /// Keys pressed inside Togle, where no other app can have them.
    Press(Hotkey),
    Release(Hotkey),
    /// The microphone beside a field that has the cursor.
    Toggle,
    /// Ends a dictation and never starts one.
    Finish,
    Cancel,
    /// The words of an earlier dictation.
    Copy(String),
    Keys(KeyChange),
    AnswerOffer,
    Host(VoiceCommand),
    Look(Look),
    InCall(bool),
    Bar(BarAction),
    Noted(u64, Target),
    Entered(u64, Entered),
    Copied(u64, bool),
    Quit,
}

/// What the window should do.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Open(Page),
    QuickTask,
    /// Remember which field of the window has the cursor.
    Note {
        ticket: u64,
        picture: bool,
    },
    Enter {
        ticket: u64,
        text: String,
    },
    Picture {
        ticket: u64,
        file: PathBuf,
    },
    Copy {
        ticket: u64,
        text: String,
        picture: Option<PathBuf>,
    },
}

/// What the window can show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub state: Option<VoiceState>,
    /// The host is older, or has no voice typing.
    pub unsupported: bool,
    /// Goes up with every answer to a change of the settings.
    pub answers: u64,
    /// The newest change was not taken, for this reason.
    pub problem: Option<String>,
    pub rows: Vec<KeyRow>,
    pub refused: Option<(Hotkey, String)>,
    pub offer: Option<Offer>,
    pub microphones: Vec<Microphone>,
    pub history: Vec<Receipt>,
    /// The last dictations, newest first.
    pub recent: Vec<String>,
    /// A picture waits with the result on the bar.
    pub picture: bool,
    pub view: BarView,
    pub open: bool,
    /// Only where the window draws the bar itself.
    pub wave: Wave,
    pub level: u8,
    /// The voice thread failed, and nobody needed it since then.
    pub failed: bool,
    /// How often it started again after that.
    pub restarts: u64,
}

/// The window and the voice thread meet here.
pub struct Board {
    seen: Mutex<Seen>,
    events: Mutex<Vec<Event>>,
    ctx: egui::Context,
}

impl Board {
    pub fn new(ctx: egui::Context) -> Self {
        Self {
            seen: Mutex::default(),
            events: Mutex::default(),
            ctx,
        }
    }

    pub fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn events(&self) -> Vec<Event> {
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        std::mem::take(&mut events)
    }

    /// The voice thread failed. The microphone closed, because the connection
    /// that opened it is gone too.
    fn failed(&self) {
        let mut seen = self.seen();
        let view = std::mem::take(&mut seen.view);
        seen.view = BarView {
            phase: BarPhase::Failed,
            message: STOPPED.into(),
            keys: view.keys,
            taken: view.taken,
            in_call: view.in_call,
            ..BarView::default()
        };
        seen.open = false;
        seen.wave = Wave::default();
        seen.level = 0;
        seen.picture = false;
        seen.failed = true;
        drop(seen);
        self.ctx.request_repaint();
    }

    fn tell(&self, event: Event) {
        self.events
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(event);
        self.ctx.request_repaint();
    }
}

/// Everything that can wake the voice thread.
pub enum Wake {
    Ask(Ask),
    Host(Said),
    #[cfg_attr(not(windows), allow(dead_code))]
    Typed(u64, Done),
    /// The picture of a dictation is saved, or None when that failed.
    #[cfg_attr(not(windows), allow(dead_code))]
    Picture(u64, Option<PathBuf>),
    /// Someone pressed this key in whichever app while no voice thread ran.
    #[cfg_attr(not(windows), allow(dead_code))]
    Key(Hotkey),
}

impl Wake {
    /// Whether it needs a voice thread. `settled` is false right after a
    /// failure. An answer to the thread that failed never does, and what the
    /// window says about itself comes again.
    fn wants(&self, settled: bool) -> bool {
        match self {
            Self::Key(Hotkey::Task) | Self::Ask(Ask::Press(Hotkey::Task)) => true,
            Self::Key(_) | Self::Ask(Ask::Press(_) | Ask::Toggle | Ask::Bar(BarAction::Toggle)) => {
                settled
            }
            // An open page of Settings asks for these again and again.
            Self::Ask(Ask::Host(
                VoiceCommand::Read | VoiceCommand::Microphones | VoiceCommand::History,
            )) => false,
            Self::Ask(ask) => matches!(
                ask,
                Ask::Copy(_) | Ask::Keys(_) | Ask::AnswerOffer | Ask::Host(_) | Ask::Bar(_)
            ),
            Self::Host(_) | Self::Typed(..) | Self::Picture(..) => false,
        }
    }
}

/// Runs the voice thread. When it fails, the window hears about it, and nothing
/// runs until someone needs the voice again. So a thread that fails at its
/// start does that once for each press. `rest` waits for what comes meanwhile.
pub fn keep_up(
    board: &Board,
    orders: &Receiver<Wake>,
    run: impl Fn(Option<Wake>),
    rest: impl Fn() -> Option<Wake>,
) {
    let quits = |wake: &Wake| matches!(wake, Wake::Ask(Ask::Quit));
    let mut first = None;
    loop {
        let work = AssertUnwindSafe(|| run(first.take()));
        if catch_unwind(work).is_ok() {
            return;
        }
        let failed = Instant::now();
        drop(catch_unwind(AssertUnwindSafe(|| board.failed())));
        // What came before that was for the thread that failed.
        if orders.try_iter().any(|wake| quits(&wake)) {
            return;
        }
        first = loop {
            let Some(wake) = rest().filter(|wake| !quits(wake)) else {
                return;
            };
            if wake.wants(failed.elapsed() >= SETTLES) {
                break Some(wake);
            }
        };
    }
}

pub struct Service<D> {
    controller: Controller,
    keys: KeySet,
    taken: [bool; 3],
    /// Settings waits for keys: none of them may act until then.
    recording: Option<Instant>,
    /// The key that is down, with the keys it was pressed with.
    down: Option<(Hotkey, Keys)>,
    /// The thread before this one failed, and no key went up since then.
    restarted: bool,
    /// A key went down inside the window. It goes up there too.
    inside: Option<Hotkey>,
    pasting: bool,
    bar: Bar,
    place: BarPlace,
    /// The screen of this dictation.
    screen: Option<String>,
    dictation: u64,
    listening: bool,
    /// From the corner of the surface to the pointer that drags it.
    grab: Option<Vec2>,
    rect: Rect,
    again: Option<Instant>,
    look_again: Option<Instant>,
    /// Something on the frozen screen moves on its own.
    show_again: Option<Instant>,
    look: Look,
    outside: Outside<D>,
}

/// The part that the controller reaches through `System`.
struct Outside<D> {
    desktop: D,
    /// None where Togle can't type into other apps.
    typist: Option<Typist>,
    host: Sender<VoiceCommand>,
    board: Arc<Board>,
    now: Instant,
    look: Look,
    finish: String,
    /// The window has this long to answer.
    own: Option<(u64, Instant)>,
    /// The screen could not be frozen.
    unfrozen: bool,
}

impl<D> Outside<D> {
    fn ask_window(&mut self, ticket: u64, event: Event) {
        self.own = Some((ticket, self.now + OWN));
        self.board.tell(event);
    }

    fn type_(&mut self, ticket: u64, order: Order) {
        if let Some(typist) = &mut self.typist {
            typist.ask(ticket, order, self.now);
        }
    }
}

impl<D: Desktop> System for Outside<D> {
    fn host(&mut self, command: VoiceCommand) {
        let _ = self.host.send(command);
    }

    fn note(&mut self, ticket: u64, picture: bool) {
        if self.typist.is_some() {
            self.type_(ticket, Order::Note { picture });
        } else {
            self.ask_window(ticket, Event::Note { ticket, picture });
        }
    }

    fn enter(&mut self, ticket: u64, target: &Target, text: &str) {
        let text = text.to_owned();
        match &target.field {
            Some(field) => {
                let field = field.clone();
                self.type_(ticket, Order::Enter { field, text });
            }
            None => self.ask_window(ticket, Event::Enter { ticket, text }),
        }
    }

    fn enter_picture(&mut self, ticket: u64, target: &Target, file: &Path) {
        let file = file.to_owned();
        match &target.field {
            Some(field) => {
                let field = field.clone();
                self.type_(ticket, Order::Picture { field, file });
            }
            None => self.ask_window(ticket, Event::Picture { ticket, file }),
        }
    }

    fn copy(&mut self, ticket: u64, text: &str, picture: Option<&Path>) {
        let (text, picture) = (text.to_owned(), picture.map(Path::to_owned));
        if self.typist.is_some() {
            self.type_(ticket, Order::Copy { text, picture });
        } else {
            let copy = Event::Copy {
                ticket,
                text,
                picture,
            };
            self.ask_window(ticket, copy);
        }
    }

    fn escape(&mut self, on: bool) {
        self.desktop.escape(on);
    }

    fn open(&mut self, page: Page) {
        self.desktop.raise();
        self.board.tell(Event::Open(page));
    }

    fn quick_task(&mut self) {
        self.desktop.raise();
        self.board.tell(Event::QuickTask);
    }

    fn freeze(&mut self, _: u64) {
        self.unfrozen = !self.desktop.freeze(self.look, &self.finish);
    }

    fn take_picture(&mut self, id: u64) {
        self.desktop.take_picture(id);
    }

    fn drop_picture(&mut self) {
        self.desktop.drop_picture();
    }
}

pub struct Start<D> {
    pub desktop: D,
    pub typist: Option<Typist>,
    pub host: Sender<VoiceCommand>,
    pub board: Arc<Board>,
    /// Whether a key's release can be seen.
    pub holds: bool,
    /// The keys and the place of the bar are kept here.
    pub folder: PathBuf,
    pub dev: bool,
}

impl<D: Desktop> Service<D> {
    pub fn new(start: Start<D>, now: Instant) -> Self {
        let mut service = Self {
            controller: Controller::new(start.holds, now),
            keys: KeySet::open(&start.folder, start.dev),
            taken: [false; 3],
            recording: None,
            down: None,
            restarted: false,
            inside: None,
            pasting: false,
            bar: Bar::new(false),
            place: BarPlace::open(&start.folder),
            screen: None,
            dictation: 0,
            listening: false,
            grab: None,
            rect: Rect::NOTHING,
            again: None,
            look_again: None,
            show_again: None,
            look: Look::default(),
            outside: Outside {
                desktop: start.desktop,
                typist: start.typist,
                host: start.host,
                board: start.board,
                now,
                look: Look::default(),
                finish: String::new(),
                own: None,
                unfrozen: false,
            },
        };
        service.register();
        let board = service.outside.board.clone();
        let mut seen = board.seen();
        if std::mem::take(&mut seen.failed) {
            seen.restarts += 1;
            service.restarted = true;
            service.controller.go_on(seen.restarts, seen.recent.clone());
            service.controller.in_call(seen.view.in_call);
            // A press doesn't wait for the settings.
            if let Some(state) = &seen.state {
                service.controller.known(state);
            }
        }
        drop(seen);
        // Whether voice typing is there at all shows with the answer. The
        // model loads now, so the first sentence does not wait for it.
        for command in [
            VoiceCommand::Read,
            VoiceCommand::Warm,
            VoiceCommand::Microphones,
        ] {
            service.outside.host(command);
        }
        service
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn desktop(&mut self) -> &mut D {
        &mut self.outside.desktop
    }

    fn row(&self, what: Hotkey) -> KeyRow {
        self.keys.row(what, self.taken[what as usize])
    }

    fn hotkeys(&self) -> impl Iterator<Item = Hotkey> + use<D> {
        let shows = self.outside.desktop.shows();
        let all = Hotkey::ALL.into_iter();
        all.filter(move |what| shows || *what != Hotkey::Show)
    }

    /// Takes the keys from every app.
    fn register(&mut self) {
        for what in self.hotkeys() {
            let keys = self.keys.of(what);
            let got = self.outside.desktop.take(what, keys.as_ref());
            self.taken[what as usize] = keys.is_some() && !got;
        }
        self.name_keys();
    }

    fn name_keys(&mut self) {
        let row = self.row(Hotkey::Talk);
        let keys = row.keys.map(|keys| keys.to_string()).unwrap_or_default();
        self.controller.keys(keys, row.taken);
        let finish = self.row(Hotkey::Show).keys.map(|keys| keys.to_string());
        self.outside.finish = finish.unwrap_or_default();
    }

    /// One of the three went down, in whichever app.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn press(&mut self, what: Hotkey, now: Instant) {
        self.outside.now = now;
        if self.recording.is_some() {
            return;
        }
        // The key that started this thread was registered again while someone
        // held it. Windows can report it a second time then.
        if self.restarted && self.down.as_ref().is_some_and(|(down, _)| *down == what) {
            return;
        }
        if let Some(keys) = self.keys.of(what) {
            self.down = (what != Hotkey::Task).then(|| (what, keys.clone()));
            let editor = self.outside.desktop.front_program();
            if let Some(editor) = editor.as_deref().and_then(code_editor) {
                self.keys.offer_change(&keys, editor);
            }
        }
        self.controller.press(what, now, &mut self.outside);
    }

    /// Esc went down while it cancels something here.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn escape(&mut self, now: Instant) {
        self.outside.now = now;
        if self.controller.draws() && self.outside.desktop.leave_words() {
            return;
        }
        self.controller.cancel(&mut self.outside);
    }

    pub fn wake(&mut self, wake: Wake, now: Instant) {
        self.outside.now = now;
        match wake {
            Wake::Ask(ask) => self.asked(ask, now),
            Wake::Host(said) => self.told(said, now),
            Wake::Key(what) => self.press(what, now),
            Wake::Typed(ticket, done) => {
                let waited = self
                    .outside
                    .typist
                    .as_mut()
                    .is_some_and(|typist| typist.answered(ticket));
                if waited {
                    self.typed(ticket, done);
                }
            }
            Wake::Picture(id, file) => {
                if let Some(file) = self.controller.picture(id, file, &mut self.outside) {
                    let _ = std::fs::remove_file(file);
                }
            }
        }
    }

    fn typed(&mut self, ticket: u64, done: Done) {
        let outside = &mut self.outside;
        match done {
            // Togle's window knows its own fields.
            Done::Noted(target) if target.own => outside.ask_window(
                ticket,
                Event::Note {
                    ticket,
                    picture: self.controller.showing(),
                },
            ),
            Done::Noted(target) => self.controller.noted(ticket, target, outside),
            Done::Entered(entered) => self.controller.entered(ticket, entered, outside),
            Done::Copied(copied) => self.controller.copied(ticket, copied, outside),
            Done::Pasted(true) => self.controller.pasted(outside),
            Done::Pasted(false) => {}
        }
    }

    fn asked(&mut self, ask: Ask, now: Instant) {
        let outside = &mut self.outside;
        let answered = |own: &mut Option<(u64, Instant)>, ticket| {
            own.take_if(|(waiting, _)| *waiting == ticket).is_some()
        };
        match ask {
            Ask::Press(what) if self.recording.is_none() => {
                self.inside = Some(what);
                self.controller.press(what, now, outside);
            }
            Ask::Press(_) => {}
            Ask::Release(what) => {
                if self.inside.take_if(|inside| *inside == what).is_some() {
                    self.controller.release(what, now, outside);
                }
            }
            Ask::Toggle => self.controller.toggle(now, outside),
            Ask::Finish if self.controller.active() => self.controller.toggle(now, outside),
            Ask::Finish => {}
            Ask::Cancel => self.controller.cancel(outside),
            Ask::Copy(text) => {
                // Nothing waits for this answer: the menu that asked is gone.
                outside.copy(u64::MAX, &text, None);
            }
            Ask::Keys(change) => self.change_keys(change, now),
            Ask::AnswerOffer => self.keys.answer_offer(),
            Ask::Host(command) => outside.host(command),
            Ask::Look(look) => {
                self.look = look;
                outside.look = look;
                self.again = Some(now);
            }
            Ask::InCall(on) => self.controller.in_call(on),
            Ask::Bar(action) => self.bar_action(action, now),
            Ask::Noted(ticket, target) => {
                if answered(&mut outside.own, ticket) {
                    self.controller.noted(ticket, target, outside);
                }
            }
            Ask::Entered(ticket, entered) => {
                if answered(&mut outside.own, ticket) {
                    self.controller.entered(ticket, entered, outside);
                }
            }
            Ask::Copied(ticket, copied) => {
                if answered(&mut outside.own, ticket) {
                    self.controller.copied(ticket, copied, outside);
                }
            }
            // The microphone goes off with the program, not later.
            Ask::Quit => {
                self.controller.cancel(outside);
                for what in Hotkey::ALL {
                    outside.desktop.take(what, None);
                }
            }
        }
    }

    fn change_keys(&mut self, change: KeyChange, now: Instant) {
        self.outside.board.seen().refused = None;
        match change {
            KeyChange::Listen => {
                // A key that is held can't be let go any more.
                if self.down.take().is_some() {
                    self.controller.cancel(&mut self.outside);
                }
                self.recording = Some(now + RECORDING);
                for what in Hotkey::ALL {
                    self.outside.desktop.take(what, None);
                }
            }
            KeyChange::Stop => {
                self.recording = None;
                self.register();
            }
            KeyChange::Set(what, keys) => {
                self.recording = None;
                let refused = self.set_keys(what, keys.as_ref()).err();
                self.outside.board.seen().refused = refused.map(|reason| (what, reason));
                self.register();
            }
        }
    }

    fn set_keys(&mut self, what: Hotkey, keys: Option<&Keys>) -> Result<(), String> {
        if let Some(keys) = keys {
            if let Some(reason) = self.keys.refuses(what, keys) {
                return Err(reason);
            }
            let same = self.keys.of(what).as_ref() == Some(keys);
            if !same && !self.outside.desktop.take(what, Some(keys)) {
                return Err(format!(
                    "Windows or another app uses {keys} already: pick other keys."
                ));
            }
        }
        self.keys.set(what, keys)
    }

    fn told(&mut self, said: Said, now: Instant) {
        let board = self.outside.board.clone();
        match said {
            Said::Status(status) => {
                board.seen().level = if status.muted { 0 } else { status.level };
                self.controller.status(status, now, &mut self.outside);
            }
            Said::Reply(VoiceReply::State(state)) => {
                self.controller.known(&state);
                let pointer = self.outside.desktop.pointer();
                self.bar.keep(state.settings.show_bar, pointer);
                let mut seen = board.seen();
                seen.state = Some(state);
                seen.unsupported = false;
                seen.answers += 1;
                seen.problem = None;
            }
            Said::Reply(VoiceReply::Microphones(found)) => board.seen().microphones = found,
            Said::Reply(VoiceReply::History(history)) => board.seen().history = history,
            Said::Reply(VoiceReply::Dictation(_) | VoiceReply::Done) => {}
            Said::Refused(reason) => {
                let mut seen = board.seen();
                seen.answers += 1;
                seen.problem = Some(reason);
            }
            Said::Lost(reason) => self.controller.lost(&reason, &mut self.outside),
            Said::Unsupported => {
                board.seen().unsupported = true;
                self.controller.lost(
                    "Update Togle on this computer to use voice typing.",
                    &mut self.outside,
                );
            }
        }
        board.ctx.request_repaint();
    }

    fn bar_action(&mut self, action: BarAction, now: Instant) {
        let outside = &mut self.outside;
        match action {
            BarAction::Toggle => self.controller.toggle(now, outside),
            BarAction::Open => self.bar.unfold(),
            BarAction::Fold => self.bar.fold(),
            BarAction::Dismiss => self.controller.cancel(outside),
            BarAction::Copy => self.controller.copy_again(outside),
            BarAction::ChangeKey => outside.open(Page::Keys),
            BarAction::ChangeMicrophone => outside.open(Page::Microphone),
            BarAction::DragStart => {
                self.bar.fold();
                self.bar.dragging = true;
                self.grab = Some(outside.desktop.pointer() - self.rect.min);
            }
            BarAction::Drag => self.drag(),
            BarAction::DragEnd => {
                self.drag();
                self.grab = None;
                self.bar.dragging = false;
                self.place.save();
            }
        }
    }

    /// The surface stays under the pointer, on the pointer's screen.
    fn drag(&mut self) {
        let Some(grab) = self.grab else {
            return;
        };
        let pointer = self.outside.desktop.pointer();
        let screens = self.outside.desktop.screens();
        let Some(screen) = nearest(&screens, pointer) else {
            return;
        };
        let moved = Rect::from_min_size(pointer - grab, self.rect.size());
        let place = inside(screen.free, moved);
        let foot = egui::pos2(place.center().x, place.bottom());
        self.screen = Some(screen.id.clone());
        self.place.place = Some(Place::of(&screen.id, screen.free, foot));
        self.rect = place;
    }

    /// When `tick` has something to do.
    pub fn next(&self, now: Instant) -> Option<Instant> {
        let keys = self.down.is_some() || self.controller.waits_for_paste();
        let watches = self.bar.visible() && self.bar.watches();
        [
            keys.then(|| now + KEYS),
            watches.then(|| now + POINTER),
            self.controller.next(),
            self.bar.next(),
            self.again,
            self.look_again,
            self.show_again,
            self.recording,
            self.outside.own.map(|own| own.1),
            self.outside.typist.as_ref().and_then(Typist::next),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Looks at the keys, the pointer and the clock, and draws the bar.
    pub fn tick(&mut self, now: Instant) {
        self.outside.now = now;
        if self.recording.is_some_and(|until| until <= now) {
            self.recording = None;
            self.register();
        }
        if let Some((what, keys)) = &self.down
            && !self.outside.desktop.held(keys)
        {
            let what = *what;
            self.down = None;
            self.restarted = false;
            self.controller.release(what, now, &mut self.outside);
        }
        self.watch_paste();
        let given_up = self.outside.typist.as_mut().map(|typist| typist.tick(now));
        for (ticket, done) in given_up.into_iter().flatten() {
            self.typed(ticket, done);
        }
        if let Some((ticket, _)) = self.outside.own.take_if(|own| own.1 <= now) {
            // The window is busy. Each of these matches at most one question.
            let outside = &mut self.outside;
            let reason = "Togle's window did not respond.";
            self.controller
                .noted(ticket, Target::unknown(reason), outside);
            self.controller
                .entered(ticket, Entered::No(reason.into()), outside);
            self.controller.copied(ticket, false, outside);
        }
        if std::mem::take(&mut self.outside.unfrozen) {
            self.controller.no_screen(&mut self.outside);
        }
        self.controller.tick(now, &mut self.outside);
        self.draw_show(now);
        self.draw(now);
        self.publish();
    }

    fn draw_show(&mut self, now: Instant) {
        self.show_again = None;
        if !self.controller.draws() {
            return;
        }
        let turn = self.outside.desktop.draw_show();
        self.show_again = turn.again;
        let outside = &mut self.outside;
        match turn.action {
            Some(ShowAction::Finish) => self.controller.press(Hotkey::Show, now, outside),
            Some(ShowAction::Cancel) => self.controller.cancel(outside),
            None => {}
        }
    }

    /// A pasted result needs no bar any more.
    fn watch_paste(&mut self) {
        if !self.controller.waits_for_paste() {
            self.pasting = false;
            return;
        }
        let pasting = self.outside.desktop.pastes();
        if pasting && !self.pasting {
            let ticket = u64::MAX - 1;
            self.outside.type_(ticket, Order::Pasted);
        }
        self.pasting = pasting;
    }

    fn draw(&mut self, now: Instant) {
        let view = self.controller.view().clone();
        let listening = view.phase == BarPhase::Listening;
        if listening && !self.listening {
            self.dictation += 1;
        }
        let begins = listening && !self.listening;
        self.listening = listening;
        let screens = self.outside.desktop.screens();
        let pointer = self.outside.desktop.pointer();
        if let Some((rect, scale)) = self.stand(&screens, pointer, begins) {
            if self.grab.is_none() {
                self.rect = rect;
            }
            let point = (pointer - self.rect.min) / scale;
            let point = point.to_pos2();
            self.bar.update(view, self.dictation, point, now);
            // While Show has the screen, its own controls say what happens.
            let visible = self.bar.visible() && !self.controller.showing();
            if visible {
                self.bar.pointer(self.bar.over(point), point, now);
                self.bar.tick(now);
            }
            let shown = self.bar.shown();
            let frame = visible.then(|| BarFrame {
                view: &shown,
                open: self.bar.is_open(),
                wave: self.controller.wave(),
                picture: self.controller.held_picture(),
                place: self.rect,
                scale,
                look: self.look,
            });
            let drawn = self.outside.desktop.bar(frame);
            self.again = drawn.again;
            self.look_again = visible.then(|| now + LOOK_AGAIN);
            let acted = !drawn.actions.is_empty();
            for action in drawn.actions {
                self.bar_action(action, now);
            }
            if acted {
                // What the press changed shows with the next turn, at once.
                self.again = Some(now);
            }
        } else {
            self.bar.update(view, self.dictation, Pos2::ZERO, now);
            self.bar.tick(now);
            self.again = None;
        }
    }

    /// The surface of the bar. One screen for the whole dictation: where the
    /// person put it, or the screen they work on.
    fn stand(&mut self, screens: &[Screen], pointer: Pos2, begins: bool) -> Option<(Rect, f32)> {
        let kept = self.place.place.as_ref();
        let find = |id: &str| screens.iter().find(|screen| screen.id == id);
        let screen = match kept.and_then(|place| find(&place.screen)) {
            Some(screen) => screen,
            None => {
                let same = self.screen.as_deref().filter(|_| !begins).and_then(find);
                same.or_else(|| nearest(screens, pointer))?
            }
        };
        let place = kept.filter(|place| place.screen == screen.id);
        let rect = surface(screen.free, place, screen.scale);
        let scale = screen.scale;
        self.screen = Some(screen.id.clone());
        Some((rect, scale))
    }

    fn publish(&mut self) {
        let board = &self.outside.board;
        let mut seen = board.seen();
        let rows: Vec<_> = self
            .hotkeys()
            .map(|what| self.keys.row(what, self.taken[what as usize]))
            .collect();
        let offer = self.keys.offer().cloned();
        let view = self.bar.shown();
        let draws_itself = self.outside.typist.is_none();
        let wave = if draws_itself {
            self.controller.wave().clone()
        } else {
            Wave::default()
        };
        let open = self.bar.is_open();
        let picture = self.controller.held_picture().is_some();
        let changed = seen.rows != rows
            || seen.offer != offer
            || seen.view != view
            || seen.open != open
            || seen.wave != wave
            || seen.picture != picture
            || seen.recent != self.controller.recent();
        if changed {
            seen.rows = rows;
            seen.offer = offer;
            seen.view = view;
            seen.open = open;
            seen.wave = wave;
            seen.picture = picture;
            seen.recent = self.controller.recent().to_vec();
            drop(seen);
            board.ctx.request_repaint();
        }
    }
}

/// The screen under a point, or the closest one.
fn nearest(screens: &[Screen], point: Pos2) -> Option<&Screen> {
    let far = |screen: &&Screen| screen.free.distance_sq_to_pos(point);
    screens
        .iter()
        .min_by(|one, two| far(one).total_cmp(&far(two)))
}

#[cfg(test)]
mod tests {
    use super::super::field::fixture::{Box_, Pretend};
    use super::*;
    use egui::{pos2, vec2};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc::{self, Receiver};
    use togle_session::voice::{
        DictationPhase, DictationStatus, Press, SpeechState, VoiceSettings, VoiceState,
    };

    #[derive(Default)]
    struct Room {
        /// Keys that another app has.
        gone: Vec<String>,
        taken: Vec<(Hotkey, Option<String>)>,
        down: bool,
        pastes: bool,
        escape: bool,
        raised: usize,
        front: Option<String>,
        pointer: Pos2,
        bar: Option<(BarView, bool, Rect)>,
        press: Vec<BarAction>,
        /// The frozen screen, and whether it was shown.
        frozen: Option<bool>,
        show: Option<ShowAction>,
        words: bool,
        picture: Option<u64>,
    }

    #[derive(Clone, Default)]
    struct Computer(Rc<RefCell<Room>>);

    impl Desktop for Computer {
        fn take(&mut self, what: Hotkey, keys: Option<&Keys>) -> bool {
            let mut room = self.0.borrow_mut();
            let keys = keys.map(Keys::to_string);
            let free = keys.as_ref().is_none_or(|keys| !room.gone.contains(keys));
            room.taken.retain(|taken| taken.0 != what);
            if free {
                room.taken.push((what, keys));
            }
            free
        }
        fn held(&self, _: &Keys) -> bool {
            self.0.borrow().down
        }
        fn escape(&mut self, on: bool) {
            self.0.borrow_mut().escape = on;
        }
        fn pastes(&self) -> bool {
            self.0.borrow().pastes
        }
        fn front_program(&self) -> Option<String> {
            self.0.borrow().front.clone()
        }
        fn screens(&self) -> Vec<Screen> {
            let screen = |id: &str, left: f32| Screen {
                id: id.into(),
                free: Rect::from_min_size(pos2(left, 0.), vec2(1_000., 800.)),
                scale: 1.,
            };
            vec![screen("one", 0.), screen("two", 1_000.)]
        }
        fn pointer(&self) -> Pos2 {
            self.0.borrow().pointer
        }
        fn bar(&mut self, frame: Option<BarFrame<'_>>) -> Drawn {
            let mut room = self.0.borrow_mut();
            room.bar = frame.map(|frame| (frame.view.clone(), frame.open, frame.place));
            Drawn {
                actions: std::mem::take(&mut room.press),
                again: None,
            }
        }
        fn raise(&mut self) {
            self.0.borrow_mut().raised += 1;
        }
        fn shows(&self) -> bool {
            true
        }
        fn freeze(&mut self, _: Look, keys: &str) -> bool {
            assert_eq!(keys, "F8");
            let mut room = self.0.borrow_mut();
            room.frozen = Some(false);
            !room.gone.contains(&"screen".into())
        }
        fn draw_show(&mut self) -> ShowTurn {
            let mut room = self.0.borrow_mut();
            room.frozen = Some(true);
            ShowTurn {
                action: room.show.take(),
                again: None,
            }
        }
        fn leave_words(&mut self) -> bool {
            std::mem::take(&mut self.0.borrow_mut().words)
        }
        fn take_picture(&mut self, id: u64) {
            let mut room = self.0.borrow_mut();
            room.frozen = None;
            room.picture = Some(id);
        }
        fn drop_picture(&mut self) {
            self.0.borrow_mut().frozen = None;
        }
    }

    struct Stage {
        service: Service<Computer>,
        computer: Computer,
        board: Arc<Board>,
        host: Receiver<VoiceCommand>,
        typed: Option<Receiver<(u64, Done)>>,
        now: Instant,
        _folder: tempfile::TempDir,
    }

    impl Stage {
        fn new(typing: bool, computer: Computer) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let (send, host) = mpsc::channel();
            let board = Arc::new(Board::new(egui::Context::default()));
            let (say, typed) = mpsc::channel();
            let say = Mutex::new(say);
            let typist = typing.then(|| {
                Typist::new(
                    Arc::new(|| Box::new(Pretend::with(Box_::default()))),
                    Arc::new(move |ticket, done| {
                        let _ = say.lock().unwrap().send((ticket, done));
                    }),
                )
            });
            let now = Instant::now();
            let start = Start {
                desktop: computer.clone(),
                typist,
                host: send,
                board: board.clone(),
                holds: true,
                folder: folder.path().to_owned(),
                dev: false,
            };
            let mut stage = Self {
                service: Service::new(start, now),
                computer,
                board,
                host,
                typed: typing.then_some(typed),
                now,
                _folder: folder,
            };
            stage.told(Said::Reply(VoiceReply::State(VoiceState {
                // Only Windows holds a key unless someone chose otherwise.
                settings: VoiceSettings {
                    press: Press::Hold,
                    ..VoiceSettings::default()
                },
                vocabulary: Default::default(),
                speech: SpeechState::Asleep,
                online: None,
                editor: None,
                setup: None,
            })));
            stage.sent();
            stage
        }

        fn sent(&self) -> Vec<VoiceCommand> {
            self.host.try_iter().collect()
        }

        fn told(&mut self, said: Said) {
            self.service.wake(Wake::Host(said), self.now);
            self.service.tick(self.now);
        }

        fn later(&mut self, time: u64) {
            self.now += Duration::from_millis(time);
            self.service.tick(self.now);
        }

        fn ask(&mut self, ask: Ask) {
            self.service.wake(Wake::Ask(ask), self.now);
            self.service.tick(self.now);
        }

        fn typed(&mut self) {
            let typed = self.typed.as_ref().unwrap();
            let (ticket, done) = typed.recv_timeout(Duration::from_secs(5)).unwrap();
            self.service.wake(Wake::Typed(ticket, done), self.now);
            self.service.tick(self.now);
        }

        fn ready(&mut self, id: u64, text: &str) {
            self.told(Said::Status(DictationStatus {
                phase: DictationPhase::Ready,
                text: Some(text.into()),
                ..DictationStatus::gone(id)
            }));
        }

        fn bar(&self) -> Option<(BarView, bool, Rect)> {
            self.computer.0.borrow().bar.clone()
        }
    }

    fn started(sent: &[VoiceCommand]) -> u64 {
        match sent {
            [VoiceCommand::Dictate { id, .. }, ..] => *id,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_held_key_dictates_into_another_app_with_the_window_closed() {
        let mut stage = Stage::new(true, Computer::default());
        stage.computer.0.borrow_mut().down = true;
        stage.service.press(Hotkey::Talk, stage.now);
        let id = started(&stage.sent());
        stage.typed();
        assert!(stage.computer.0.borrow().escape);
        let (view, open, _) = stage.bar().unwrap();
        assert_eq!((view.phase, open), (BarPhase::Listening, false));
        assert_eq!(view.destination, "notepad");
        // The key goes up. No message says so: it is looked at.
        stage.later(400);
        assert!(stage.sent().is_empty());
        stage.computer.0.borrow_mut().down = false;
        stage.later(25);
        assert!(matches!(stage.sent()[..], [VoiceCommand::Finish { .. }]));
        stage.typed();
        stage.ready(id, "two boxes");
        stage.typed();
        let sent = stage.sent();
        assert!(matches!(&sent[..], [VoiceCommand::Delivered(receipt)]
            if receipt.entered && receipt.destination == "notepad"));
        assert!(!stage.computer.0.borrow().escape);
        assert_eq!(stage.bar().unwrap().0.message, "Text entered");
        assert_eq!(stage.board.seen().recent, ["two boxes"]);
        stage.later(1_900);
        assert_eq!(stage.bar().unwrap().0.phase, BarPhase::Idle);
    }

    #[test]
    fn a_press_for_the_dictation_that_failed_starts_no_other() {
        let board = Board::new(egui::Context::default());
        let (send, orders) = mpsc::channel();
        for ask in [Ask::Toggle, Ask::AnswerOffer] {
            send.send(Wake::Ask(ask)).unwrap();
        }
        let (runs, rests) = (RefCell::new(0), RefCell::new(0));
        keep_up(
            &board,
            &orders,
            |first| {
                *runs.borrow_mut() += 1;
                assert!(first.is_some(), "made up");
            },
            || {
                *rests.borrow_mut() += 1;
                let rest = *rests.borrow();
                if rest == 3 {
                    std::thread::sleep(SETTLES);
                }
                Some(match rest {
                    2 => Wake::Ask(Ask::Host(VoiceCommand::Read)),
                    _ => Wake::Key(Hotkey::Talk),
                })
            },
        );
        assert_eq!((runs.into_inner(), rests.into_inner()), (2, 3));
        assert!(orders.try_recv().is_err(), "it was for the old one");
    }

    #[test]
    fn a_tray_menu_that_was_open_ends_a_dictation_and_starts_none() {
        let mut stage = Stage::new(false, Computer::default());
        stage.ask(Ask::Finish);
        assert!(stage.sent().is_empty());
        stage.ask(Ask::Toggle);
        started(&stage.sent());
        stage.ask(Ask::Finish);
        assert!(matches!(stage.sent()[..], [VoiceCommand::Finish { .. }]));
    }

    #[test]
    fn a_key_that_is_reported_twice_after_a_restart_counts_once() {
        let mut stage = Stage::new(true, Computer::default());
        let mut state = stage.board.seen().state.clone().unwrap();
        state.settings.press = Press::Once;
        stage.told(Said::Reply(VoiceReply::State(state)));
        stage.service.restarted = true;
        stage.computer.0.borrow_mut().down = true;
        stage.service.press(Hotkey::Talk, stage.now);
        stage.service.press(Hotkey::Talk, stage.now);
        let sent = stage.sent();
        started(&sent);
        assert_eq!(sent.len(), 1, "it goes on");
        stage.computer.0.borrow_mut().down = false;
        stage.later(25);
        stage.service.press(Hotkey::Talk, stage.now);
        assert!(matches!(stage.sent()[..], [VoiceCommand::Finish { .. }]));
    }

    #[test]
    fn a_picture_of_the_screen_goes_in_before_the_words() {
        let mut stage = Stage::new(true, Computer::default());
        stage.computer.0.borrow_mut().down = true;
        stage.service.press(Hotkey::Show, stage.now);
        stage.service.tick(stage.now);
        assert!(stage.sent().is_empty());
        stage.computer.0.borrow_mut().down = false;
        stage.later(25);
        let id = started(&stage.sent());
        // The screen is kept, and shows once the field is known.
        assert_eq!(stage.computer.0.borrow().frozen, Some(false));
        stage.typed();
        assert_eq!(stage.computer.0.borrow().frozen, Some(true));
        assert!(stage.computer.0.borrow().escape && stage.bar().is_none());
        // Esc leaves the typed words first.
        stage.computer.0.borrow_mut().words = true;
        stage.service.escape(stage.now);
        assert!(stage.service.controller.showing());
        stage.computer.0.borrow_mut().show = Some(ShowAction::Finish);
        stage.later(100);
        assert_eq!(stage.computer.0.borrow().picture, Some(id));
        assert!(matches!(stage.sent()[..], [VoiceCommand::Finish { .. }]));
        assert_eq!(stage.bar().unwrap().0.phase, BarPhase::Busy);
        stage.ready(id, "this one");
        let file = stage._folder.path().join("show.png");
        std::fs::write(&file, "picture").unwrap();
        let bring = |stage: &mut Stage| {
            let wake = Wake::Picture(id, Some(file.clone()));
            stage.service.wake(wake, stage.now);
            stage.service.tick(stage.now);
        };
        bring(&mut stage);
        stage.typed();
        stage.typed();
        let message = stage.bar().unwrap().0.message;
        assert_eq!(message, "Screenshot and text entered");
        assert!(file.exists());
        // The same one again: nobody waits for it, so it is deleted.
        bring(&mut stage);
        assert!(!file.exists());
    }

    #[test]
    fn a_screen_that_can_not_be_taken_ends_it_with_a_reason() {
        let computer = Computer::default();
        computer.0.borrow_mut().gone = vec!["screen".into()];
        let mut stage = Stage::new(true, computer);
        stage.service.press(Hotkey::Show, stage.now);
        stage.later(25);
        stage.later(25);
        let sent = stage.sent();
        assert!(matches!(sent.last(), Some(VoiceCommand::Cancel { .. })));
        let view = stage.bar().unwrap().0;
        assert_eq!(view.phase, BarPhase::Failed);
        assert!(view.message.contains("couldn't take a picture"));
    }

    #[test]
    fn togles_own_window_answers_for_its_fields_or_the_words_are_copied() {
        let mut stage = Stage::new(false, Computer::default());
        stage.ask(Ask::Press(Hotkey::Talk));
        let id = started(&stage.sent());
        let events = stage.board.events();
        let [Event::Note { ticket, .. }] = events[..] else {
            panic!("{events:?}");
        };
        let reply = Target {
            label: "Reply".into(),
            own: true,
            ..Target::default()
        };
        stage.ask(Ask::Noted(ticket, reply.clone()));
        stage.later(500);
        stage.ask(Ask::Release(Hotkey::Talk));
        let events = stage.board.events();
        let [Event::Note { ticket, .. }] = events[..] else {
            panic!("{events:?}");
        };
        stage.ask(Ask::Noted(ticket, reply));
        stage.ready(id, "words");
        let events = stage.board.events();
        assert!(matches!(&events[..], [Event::Enter { text, .. }] if text == "words"));
        // The window hangs. The words are copied by the next question.
        stage.later(2_100);
        let events = stage.board.events();
        assert!(matches!(&events[..], [Event::Copy { text, .. }] if text == "words"));
        stage.ask(Ask::Copied(ticket, true));
        assert_eq!(stage.board.seen().view.phase, BarPhase::Ready);
    }

    #[test]
    fn keys_change_only_when_windows_gives_them() {
        let computer = Computer::default();
        computer.0.borrow_mut().gone = vec!["F9".into(), "Ctrl+Alt+Shift+K".into()];
        let mut stage = Stage::new(true, computer);
        let row = |stage: &Stage| stage.board.seen().rows[0].clone();
        assert!(row(&stage).taken);
        assert!(stage.bar().unwrap().0.taken);
        stage.ask(Ask::Keys(KeyChange::Listen));
        assert!(
            stage
                .computer
                .0
                .borrow()
                .taken
                .iter()
                .all(|taken| taken.1.is_none())
        );
        let wanted = Keys::parse("Ctrl+Alt+Shift+K");
        stage.ask(Ask::Keys(KeyChange::Set(Hotkey::Talk, Some(wanted))));
        let refused = stage.board.seen().refused.clone().unwrap();
        assert!(
            refused
                .1
                .starts_with("Windows or another app uses Ctrl+Alt+Shift+K")
        );
        assert_eq!(row(&stage).keys.unwrap().to_string(), "F9");
        let free = Keys::parse("Ctrl+Alt+Space");
        stage.ask(Ask::Keys(KeyChange::Set(Hotkey::Talk, Some(free.clone()))));
        assert_eq!(stage.board.seen().refused, None);
        assert_eq!((row(&stage).keys, row(&stage).taken), (Some(free), false));
        stage.ask(Ask::Keys(KeyChange::Set(Hotkey::Task, None)));
        assert_eq!(stage.board.seen().rows[2].keys, None);
        assert!(
            stage
                .computer
                .0
                .borrow()
                .taken
                .contains(&(Hotkey::Task, None))
        );
        // Settings was left in the middle: the keys come back on their own.
        stage.ask(Ask::Keys(KeyChange::Listen));
        stage.service.press(Hotkey::Talk, stage.now);
        assert!(stage.sent().is_empty());
        stage.later(30_100);
        assert!(
            stage
                .computer
                .0
                .borrow()
                .taken
                .iter()
                .any(|taken| taken.1.is_some())
        );
    }

    #[test]
    fn a_code_editor_in_front_brings_the_offer_once() {
        let mut stage = Stage::new(true, Computer::default());
        stage.computer.0.borrow_mut().front = Some("Code".into());
        stage.service.press(Hotkey::Talk, stage.now);
        stage.service.tick(stage.now);
        let offer = stage.board.seen().offer.clone().unwrap();
        assert_eq!(
            (offer.key.as_str(), offer.editor.as_str()),
            ("F9", "VS Code")
        );
        stage.ask(Ask::AnswerOffer);
        assert_eq!(stage.board.seen().offer, None);
    }

    #[test]
    fn a_paste_puts_the_copied_words_away() {
        let mut stage = Stage::new(true, Computer::default());
        stage.computer.0.borrow_mut().press = vec![BarAction::Toggle];
        stage.service.tick(stage.now);
        let id = started(&stage.sent());
        stage.typed();
        stage.computer.0.borrow_mut().press = vec![BarAction::Toggle];
        stage.later(500);
        assert!(matches!(stage.sent()[..], [VoiceCommand::Finish { .. }]));
        stage.told(Said::Status(DictationStatus {
            phase: DictationPhase::Ready,
            text: Some("one\u{7}two".into()),
            ..DictationStatus::gone(id)
        }));
        // Control characters are refused, so the words are copied.
        stage.typed();
        stage.typed();
        assert!(stage.service.controller.waits_for_paste());
        assert!(stage.service.next(stage.now).unwrap() <= stage.now + KEYS);
        stage.computer.0.borrow_mut().pastes = true;
        stage.later(25);
        stage.typed();
        assert_eq!(stage.bar().unwrap().0.phase, BarPhase::Idle);
    }

    #[test]
    fn the_bar_follows_the_drag_and_stays_there() {
        let mut stage = Stage::new(true, Computer::default());
        stage.later(10);
        let (.., place) = stage.bar().unwrap();
        assert_eq!(place.center().x, 500.);
        assert_eq!(place.bottom(), 788.);
        let grip = pos2(500., 775.);
        let at = |stage: &mut Stage, pointer: Pos2, action| {
            let mut room = stage.computer.0.borrow_mut();
            room.pointer = pointer;
            room.press = vec![action];
            drop(room);
            stage.later(16);
            stage.later(1);
        };
        at(&mut stage, grip, BarAction::DragStart);
        at(&mut stage, pos2(1_600., 500.), BarAction::Drag);
        at(&mut stage, pos2(1_600., 500.), BarAction::DragEnd);
        let (.., place) = stage.bar().unwrap();
        assert_eq!(place.center().x, 1_600.);
        assert_eq!(place.bottom(), 513.);
        assert_eq!(stage.service.place.place.as_ref().unwrap().screen, "two");
        // The pointer goes elsewhere, and the bar stays on its screen.
        stage.computer.0.borrow_mut().pointer = pos2(100., 100.);
        stage.later(10);
        assert_eq!(stage.bar().unwrap().2, place);
    }

    #[test]
    fn a_bar_that_is_turned_off_shows_only_while_it_is_needed() {
        let mut stage = Stage::new(true, Computer::default());
        assert!(stage.bar().is_some());
        let state = stage.board.seen().state.clone().unwrap();
        let settings = VoiceSettings {
            show_bar: false,
            ..state.settings.clone()
        };
        stage.told(Said::Reply(VoiceReply::State(VoiceState {
            settings,
            ..state
        })));
        assert!(stage.bar().is_none());
        stage.computer.0.borrow_mut().down = true;
        stage.service.press(Hotkey::Talk, stage.now);
        stage.later(1);
        assert!(stage.bar().is_some());
        stage.service.escape(stage.now);
        stage.later(1);
        assert!(stage.bar().is_none());
        assert_eq!(stage.board.seen().problem, None);
        stage.told(Said::Refused("Those speech settings are not valid".into()));
        assert!(stage.board.seen().problem.is_some());
        stage.ask(Ask::Quit);
        assert!(
            stage
                .computer
                .0
                .borrow()
                .taken
                .iter()
                .all(|taken| taken.1.is_none())
        );
    }
}
