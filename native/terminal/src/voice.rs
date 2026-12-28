//! Voice typing. Hold a key in any app, speak, and the words go where the
//! cursor is. A thread of its own has the keys, the bar and the typing, so
//! all of it works while Togle's window is hidden or busy. The window shows
//! what the thread knows, and knows its own fields.
mod bar;
mod controller;
mod field;
mod host;
mod keep;
mod own;
#[cfg(any(windows, test))]
mod paint;
#[cfg(any(windows, test))]
mod picture;
#[cfg(any(not(windows), test))]
mod plain;
#[cfg_attr(not(windows), allow(dead_code))]
mod remote;
mod service;
#[cfg_attr(not(windows), allow(dead_code))]
mod typist;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
use self::plain as system;
#[cfg(windows)]
use self::windows as system;
pub use controller::Page;
use egui::{Context, Event as Input, Frame, Key, Margin, RawInput, TopBottomPanel, Ui};
use own::{Own, Put};
#[cfg_attr(not(windows), allow(unused_imports))]
pub use remote::{Dictating, Order, Remote};
use service::{Ask, Board, Event, Look};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use togle_native_terminal::{
    pages::settings::{
        self, Part,
        voice::{Kind, Press as Choice, VoiceForm, VoiceView},
    },
    ui::{
        BannerButton, Density, banner,
        keys::{Hotkey, KeyChange, KeyEditor, KeyRow, Keys},
        page::{SmallStyle, Words},
        typing::{Takes, Talk, cursor, set_talk, take_press},
        voice_bar::BarPhase,
    },
};
use togle_session::voice::{Press, SpeechState, VoiceCommand, VoiceState};

/// This app runs beside the installed Togle, which has the plain keys. In
/// this window they work anyway.
const BESIDE: bool = true;
/// How often Settings looks whether speech is ready.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// Togle's window, which a key can bring to the front.
#[cfg(windows)]
pub type Main = crate::tray::WorkspaceWindow;
#[cfg(not(windows))]
pub type Main = ();

/// What the window should show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    Settings(Page),
    QuickTask,
}

pub struct Voice {
    board: Arc<Board>,
    bell: system::Bell,
    own: Own,
    look: Option<Look>,
    in_call: bool,
    /// How often the voice thread had started again when it heard of both.
    restarts: u64,
    /// The key that is down in this window, and how egui names it.
    down: Option<(Hotkey, Key)>,
    keys: KeyEditor,
    refused: Option<(Hotkey, String)>,
    form: VoiceForm,
    /// The frames in which Settings showed these.
    shows_keys: bool,
    shows_voice: bool,
    asked: Option<Instant>,
}

impl Voice {
    pub fn start(ctx: &Context, endpoint: PathBuf, main: Main) -> Option<Self> {
        let folder = togle_native_host::dev_home().ok()?;
        let board = Arc::new(Board::new(ctx.clone()));
        #[cfg(windows)]
        let bell = {
            let settings = system::Settings {
                endpoint,
                folder,
                dev: BESIDE,
                main,
            };
            system::start(settings, board.clone())
        };
        #[cfg(not(windows))]
        let bell = {
            let () = main;
            let settings = system::Settings {
                folder,
                dev: BESIDE,
                ctx: ctx.clone(),
            };
            let link = move || host::Host::new(endpoint.clone());
            system::start(settings, link, board.clone())
        };
        Some(Self::with(board, bell.ok()?))
    }

    fn with(board: Arc<Board>, bell: system::Bell) -> Self {
        Self {
            board,
            bell,
            own: Own::default(),
            look: None,
            in_call: false,
            restarts: 0,
            down: None,
            keys: KeyEditor::default(),
            refused: None,
            form: VoiceForm::default(),
            shows_keys: false,
            shows_voice: false,
            asked: None,
        }
    }

    /// For the tray, which has its own thread.
    #[cfg(windows)]
    pub fn remote(&self) -> Remote {
        Remote::new(self.board.clone(), self.bell.clone())
    }

    /// Before a frame: dictated words go in like a paste.
    pub fn hook(&mut self, ctx: &Context, input: &mut RawInput) {
        for (ticket, entered) in self.own.hook(ctx, input) {
            self.bell.ask(Ask::Entered(ticket, entered));
        }
    }

    /// Once a frame, before the pages.
    pub fn update(&mut self, ctx: &Context, in_call: bool) -> Vec<Open> {
        let look = Look {
            still: ctx.style().animation_time == 0.,
        };
        let restarts = self.board.seen().restarts;
        let anew = std::mem::replace(&mut self.restarts, restarts) != restarts;
        if self.look != Some(look) || anew {
            self.look = Some(look);
            self.bell.ask(Ask::Look(look));
        }
        if std::mem::replace(&mut self.in_call, in_call) != in_call || anew {
            self.bell.ask(Ask::InCall(in_call));
        }
        // Settings is gone, and the keys must work again.
        if !std::mem::take(&mut self.shows_keys)
            && let Some(change) = self.keys.leave()
        {
            self.bell.ask(Ask::Keys(change));
        }
        if !std::mem::take(&mut self.shows_voice) {
            self.asked = None;
        }
        self.press_keys(ctx);
        if take_press(ctx) {
            self.bell.ask(Ask::Toggle);
        }
        self.tell_fields(ctx);
        self.events(ctx)
    }

    fn events(&mut self, ctx: &Context) -> Vec<Open> {
        let mut opens = Vec::new();
        for event in self.board.events() {
            match event {
                Event::Open(page) => opens.push(Open::Settings(page)),
                Event::QuickTask => opens.push(Open::QuickTask),
                Event::Note { ticket, .. } => {
                    let target = self.own.note(ctx, ticket);
                    self.bell.ask(Ask::Noted(ticket, target));
                }
                Event::Enter { ticket, text } => self.own.put(ctx, ticket, Put::Words(text)),
                Event::Picture { ticket, file } => self.own.put(ctx, ticket, Put::Picture(file)),
                Event::Copy { ticket, text, .. } => {
                    ctx.copy_text(text);
                    self.bell.ask(Ask::Copied(ticket, true));
                }
            }
        }
        opens
    }

    /// Keys that only this window sees. The system gives the others straight
    /// to the voice thread.
    fn press_keys(&mut self, ctx: &Context) {
        if self.keys.recording() {
            return;
        }
        let rows = self.board.seen().rows.clone();
        // A program in a terminal may use the plain key itself.
        let terminal = matches!(cursor(ctx), Some((_, Takes::Line)));
        let mut pressed = None;
        let mut released = false;
        let (what, held) = self.down.unzip();
        // Its main key. Ctrl or Shift may go up first.
        let down = rows
            .iter()
            .find(|row| Some(row.what) == what)
            .and_then(|row| row.keys.as_ref())
            .map(|keys| keys.key.clone());
        ctx.input_mut(|input| {
            // A frame that failed before it came here can have had the event
            // of the key that went up. egui still knows that it is up.
            let up = held.is_some_and(|key| !input.key_down(key));
            released = down.is_some() && (up || !input.focused);
            input.events.retain(|event| {
                let Input::Key {
                    key,
                    physical_key,
                    pressed: goes_down,
                    repeat,
                    modifiers,
                } = event
                else {
                    return true;
                };
                let keys = Keys::pressed(*key, *physical_key, *modifiers);
                if !goes_down {
                    let ends = down.as_ref() == Some(&keys.key);
                    released |= ends;
                    return !ends;
                }
                let Some(what) = meant(&rows, &keys, terminal) else {
                    return true;
                };
                if !repeat {
                    pressed = Some((what, *key));
                }
                false
            });
        });
        if let Some((what, key)) = pressed {
            self.down = Some((what, key));
            self.bell.ask(Ask::Press(what));
        }
        if released && let Some((what, _)) = self.down.take() {
            self.bell.ask(Ask::Release(what));
        }
    }

    /// The pages show the key and the microphone from here.
    fn tell_fields(&self, ctx: &Context) {
        let seen = self.board.seen();
        let talk = seen.state.as_ref().filter(|_| !seen.unsupported);
        let talk = talk.map(|state| {
            let row = seen.rows.iter().find(|row| row.what == Hotkey::Talk);
            let key = row.map(|row| match &row.keys {
                Some(keys) if BESIDE && *keys == row.default => row.what.default_keys(false),
                Some(keys) => keys.clone(),
                None => Keys::default(),
            });
            Talk {
                key: key.unwrap_or_default().to_string(),
                hold: state.settings.press == Press::Hold,
                listening: seen.view.phase == BarPhase::Listening,
                ready: seen.view.phase != BarPhase::Busy,
            }
        });
        set_talk(ctx, talk);
    }

    /// Someone speaks, or their words are on the way.
    pub fn busy(&self) -> bool {
        let phase = self.board.seen().view.phase;
        matches!(phase, BarPhase::Listening | BarPhase::Busy)
    }

    /// Something in Settings is not saved yet.
    pub fn unfinished(&self) -> bool {
        self.keys.recording() || self.form.unfinished()
    }

    /// A code editor uses the same key. The person decides once.
    pub fn offer(&self, ctx: &Context) -> Option<Open> {
        let offer = self.board.seen().offer.clone()?;
        let text = format!("{} is also a shortcut in {}.", offer.key, offer.editor);
        let keep = format!("Keep {}", offer.key);
        let button = |label, style, action| BannerButton {
            label,
            style,
            enabled: true,
            action,
        };
        let pressed = TopBottomPanel::top("keys-offer")
            .show_separator_line(false)
            .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 8)))
            .show(ctx, |ui| {
                let buttons = vec![
                    button(&keep, SmallStyle::Quiet, false),
                    button("Change shortcut", SmallStyle::Main, true),
                ];
                banner(ui, "keys-offer", &text, buttons)
            })
            .inner?;
        self.bell.ask(Ask::AnswerOffer);
        pressed.then_some(Open::Settings(Page::Keys))
    }

    /// The Voice section of Settings. `draw` shows it, and says what someone
    /// pressed and whether they left.
    pub fn settings(
        &mut self,
        ctx: &Context,
        draw: impl FnOnce(settings::Page<'_, Choice>) -> (Vec<Choice>, bool),
    ) -> bool {
        self.shows_voice = true;
        let seen = self.board.seen().clone();
        if self.asked.is_none() {
            self.form.open();
            self.bell.ask(Ask::Host(VoiceCommand::Microphones));
            self.bell.ask(Ask::Host(VoiceCommand::History));
        }
        let gets = |state: &VoiceState| {
            let setup = state.setup.as_ref();
            setup.is_some_and(|setup| setup.download.is_some())
        };
        // A download shows how far it is.
        let again = match &seen.state {
            Some(state) if matches!(state.speech, SpeechState::Ready { .. }) => None,
            Some(state) if gets(state) => Some(LOOK_AGAIN / 2),
            _ => Some(LOOK_AGAIN),
        };
        if let Some(again) = again
            && self.asked.is_none_or(|at| at.elapsed() > again)
        {
            self.asked = Some(Instant::now());
            self.bell.ask(Ask::Host(VoiceCommand::Read));
            ctx.request_repaint_after(again);
        }
        self.asked.get_or_insert_with(Instant::now);
        let about = |words: &str| vec![Part::About(words.to_owned())];
        if seen.unsupported {
            return draw(about("Update Togle on this computer to use voice typing.")).1;
        }
        let Some(state) = &seen.state else {
            return draw(about("Reading the voice settings…")).1;
        };
        let view = VoiceView {
            state,
            microphones: &seen.microphones,
            history: &seen.history,
            answers: seen.answers,
            problem: seen.problem.as_deref(),
        };
        let (pressed, close) = draw(self.form.page(&view));
        for press in pressed {
            match &press {
                Choice::Copy(text) => ctx.copy_text(text.clone()),
                // Its fields stand above the list.
                Choice::Edit(kind, _) => {
                    let first = match kind {
                        Kind::Word => "Spelling",
                        Kind::Snippet => "Spoken phrase",
                    };
                    let first = settings::field_id(first);
                    ctx.memory_mut(|memory| memory.request_focus(first));
                }
                _ => {}
            }
            let forgets = press == Choice::Forget;
            if let Some(command) = self.form.take(press, &view) {
                self.bell.ask(Ask::Host(command));
            }
            if forgets {
                self.bell.ask(Ask::Host(VoiceCommand::History));
            }
            ctx.request_repaint();
        }
        close
    }

    /// The Keys section of Settings.
    pub fn key_settings(&mut self, ui: &mut Ui) {
        self.shows_keys = true;
        let (rows, refused) = {
            let seen = self.board.seen();
            (seen.rows.clone(), seen.refused.clone())
        };
        if refused != self.refused {
            if let Some((what, reason)) = &refused {
                self.keys.refuse(*what, reason.clone());
            }
            self.refused = refused;
        }
        if let Some(change) = self.keys.show(ui, Density::Desktop, &rows) {
            // The keys pressed next are for this page alone.
            if change == KeyChange::Listen {
                self.down = None;
            }
            self.bell.ask(Ask::Keys(change));
        }
        if !cfg!(windows) {
            let text = "On this system the keys work while Togle's window is in front.";
            Words::Note.show(ui, Density::Desktop, text);
        }
    }

    /// The collapsed voice bar is a title bar control. Only the open details
    /// float over the page, and only at their current size.
    pub fn bar<A>(&self) -> Option<togle_native_terminal::view::El<'_, A>> {
        use egui::{Align2, Area, Id, Order, UiBuilder};
        use togle_native_terminal::{ui::voice_bar::voice_bar, view};
        let seen = self.board.seen();
        let shows = seen.state.as_ref().map(|state| state.settings.show_bar);
        if seen.view.phase == BarPhase::Idle && shows != Some(true) {
            return None;
        }
        let (view, open, wave) = (seen.view.clone(), seen.open, seen.wave.clone());
        drop(seen);
        let slot = view.size(false);
        let add = move |ui: &mut Ui| {
            let id = Id::new(("voice-bar", open));
            let press = if open {
                let size = view.size(true);
                Area::new(id)
                    .order(Order::Foreground)
                    .pivot(Align2::CENTER_TOP)
                    .fixed_pos(ui.max_rect().center_bottom())
                    .default_size(size)
                    .show(ui.ctx(), |ui| {
                        let (_, place) = ui.allocate_space(size);
                        let mut ui = ui.new_child(UiBuilder::new().max_rect(place));
                        voice_bar(&mut ui, id, &view, true, &wave)
                    })
                    .inner
            } else {
                voice_bar(ui, id, &view, false, &wave)
            };
            if let Some(action) = press {
                self.bell.ask(Ask::Bar(action));
            }
        };
        Some(view::widget(add).w(slot.x).h(slot.y.min(40.)).fixed())
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        // The microphone goes off with the window.
        self.bell.ask(Ask::Quit);
    }
}

/// Which of the three these keys mean in this window.
fn meant(rows: &[KeyRow], keys: &Keys, terminal: bool) -> Option<Hotkey> {
    rows.iter()
        .find(|row| {
            let Some(own) = &row.keys else {
                return false;
            };
            let plain = BESIDE && !terminal && *own == row.default;
            own == keys || plain && *keys == row.what.default_keys(false)
        })
        .map(|row| row.what)
}

/// The host's side of the voice in a test. No key is held and no microphone
/// opens.
#[cfg(test)]
pub(crate) struct Pretend {
    board: Arc<Board>,
    asks: std::sync::mpsc::Receiver<service::Wake>,
    state: VoiceState,
    kept: Vec<togle_session::voice::Receipt>,
    /// What the page did with the three keys.
    pub changes: Vec<KeyChange>,
}

#[cfg(test)]
impl Pretend {
    pub fn start(
        ctx: &Context,
        state: VoiceState,
        kept: Vec<togle_session::voice::Receipt>,
    ) -> (Voice, Self) {
        let board = Arc::new(Board::new(ctx.clone()));
        let rows = Hotkey::ALL.map(|what| KeyRow {
            what,
            keys: Some(what.default_keys(true)),
            default: what.default_keys(true),
            taken: false,
        });
        board.seen().rows = rows.into();
        let (bell, asks) = system::Bell::pretend();
        let voice = Voice::with(board.clone(), bell);
        let own = Self {
            board,
            asks,
            state,
            kept,
            changes: Vec::new(),
        };
        (voice, own)
    }

    /// As after the initial read of the voice settings on startup.
    pub fn ready(&self) {
        self.board.seen().state = Some(self.state.clone());
    }

    /// Answers like the host, and returns what the window asked for.
    pub fn answer(&mut self) -> Vec<VoiceCommand> {
        let mut commands = Vec::new();
        while let Ok(wake) = self.asks.try_recv() {
            let command = match wake {
                service::Wake::Ask(Ask::Host(command)) => command,
                service::Wake::Ask(Ask::Keys(change)) => {
                    if let KeyChange::Set(what, keys) = &change {
                        let mut seen = self.board.seen();
                        let mut rows = seen.rows.iter_mut();
                        let row = rows.find(|row| row.what == *what);
                        row.expect("all three have a row").keys = keys.clone();
                    }
                    self.changes.push(change);
                    continue;
                }
                _ => continue,
            };
            let mut seen = self.board.seen();
            match &command {
                VoiceCommand::Save(settings) => self.state.settings = settings.clone(),
                VoiceCommand::Edit(edit) => {
                    let edited = self.state.vocabulary.edited(edit.clone());
                    self.state.vocabulary = edited.expect("the page checks it first");
                }
                VoiceCommand::Forget { .. } => self.kept.clear(),
                VoiceCommand::History => seen.history = self.kept.clone(),
                VoiceCommand::Microphones => {
                    seen.microphones = vec![togle_session::voice::Microphone {
                        id: "headset".into(),
                        name: "Headset".into(),
                    }];
                }
                _ => {}
            }
            if matches!(
                command,
                VoiceCommand::Read | VoiceCommand::Save(_) | VoiceCommand::Edit(_)
            ) {
                seen.state = Some(self.state.clone());
                seen.answers += 1;
                seen.problem = None;
            }
            drop(seen);
            commands.push(command);
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers, TextEdit};
    use service::Wake;
    use std::sync::mpsc::Receiver;
    use togle_native_terminal::ui::typing::takes;
    use togle_session::voice::{Vocabulary, VoiceSettings, VoiceState};

    struct Stage {
        ctx: Context,
        voice: Voice,
        asks: Receiver<Wake>,
        terminal: bool,
    }

    #[test]
    fn the_page_of_settings_asks_the_host_and_sends_what_is_chosen() {
        let mut stage = Stage::new();
        let ctx = stage.ctx.clone();
        let hosts = |stage: &Stage| -> Vec<VoiceCommand> {
            let asked = stage.asked().into_iter();
            asked
                .filter_map(|ask| match ask {
                    Ask::Host(command) => Some(command),
                    _ => None,
                })
                .collect()
        };
        let left = stage.voice.settings(&ctx, |page| {
            assert_eq!(page.len(), 1);
            (Vec::new(), false)
        });
        assert!(!left);
        let first = [
            VoiceCommand::Microphones,
            VoiceCommand::History,
            VoiceCommand::Read,
        ];
        assert_eq!(hosts(&stage), first);
        let settings = VoiceSettings {
            clean_up: false,
            ..VoiceSettings::default()
        };
        let pressed = vec![Choice::Save(Box::new(settings.clone())), Choice::Forget];
        assert!(stage.voice.settings(&ctx, |_| (pressed, true)));
        let sent = [
            VoiceCommand::Save(settings),
            VoiceCommand::Forget { id: None },
            VoiceCommand::History,
        ];
        assert_eq!(hosts(&stage), sent);
    }

    impl Stage {
        fn new() -> Self {
            let ctx = Context::default();
            togle_native_terminal::theme::apply_desktop_style(&ctx);
            ctx.enable_accesskit();
            let board = Arc::new(Board::new(ctx.clone()));
            {
                let mut seen = board.seen();
                seen.rows = Hotkey::ALL
                    .into_iter()
                    .map(|what| KeyRow {
                        what,
                        keys: Some(what.default_keys(true)),
                        default: what.default_keys(true),
                        taken: false,
                    })
                    .collect();
                seen.state = Some(VoiceState {
                    settings: VoiceSettings {
                        show_bar: true,
                        ..VoiceSettings::default()
                    },
                    vocabulary: Vocabulary::default(),
                    speech: SpeechState::Asleep,
                    online: None,
                    editor: None,
                    setup: None,
                });
            }
            let (bell, asks) = system::Bell::pretend();
            let mut stage = Self {
                ctx,
                voice: Voice::with(board, bell),
                asks,
                terminal: false,
            };
            stage.frame(Vec::new());
            stage.asked();
            stage
        }

        /// One frame of the window with one field that has the cursor.
        fn frame(&mut self, events: Vec<Input>) -> (Vec<Open>, egui::FullOutput) {
            let mut input = RawInput {
                focused: true,
                events,
                ..RawInput::default()
            };
            self.voice.hook(&self.ctx, &mut input);
            let mut opens = Vec::new();
            let what = if self.terminal {
                Takes::Line
            } else {
                Takes::Words
            };
            let output = self.ctx.run(input, |ctx| {
                opens = self.voice.update(ctx, false);
                opens.extend(self.voice.offer(ctx));
                if let Some(bar) = self.voice.bar::<()>() {
                    TopBottomPanel::top("voice-test")
                        .exact_height(46.)
                        .show(ctx, |ui| {
                            togle_native_terminal::view::show(ui, ui.max_rect(), bar);
                        });
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    let field = ui.add(TextEdit::singleline(&mut String::new()));
                    field.request_focus();
                    takes(ctx, field.id, what);
                });
            });
            (opens, output)
        }

        fn press(&mut self, label: &str) -> Vec<Open> {
            let output = self.frame(Vec::new()).1;
            let nodes = output.platform_output.accesskit_update.unwrap().nodes;
            let (target, _) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap_or_else(|| panic!("no {label}"));
            let request = egui::accesskit::ActionRequest {
                target: *target,
                action: egui::accesskit::Action::Click,
                data: None,
            };
            self.frame(vec![Input::AccessKitActionRequest(request)]).0
        }

        fn asked(&self) -> Vec<Ask> {
            let asks = self.asks.try_iter();
            asks.filter_map(|wake| match wake {
                Wake::Ask(ask) => Some(ask),
                _ => None,
            })
            .collect()
        }
    }

    fn key(key: Key, modifiers: Modifiers, pressed: bool) -> Input {
        Input::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn plain_keys_work_in_this_window_but_not_in_a_terminal() {
        let mut stage = Stage::new();
        stage.frame(vec![key(Key::F9, Modifiers::NONE, true)]);
        assert!(matches!(stage.asked()[..], [Ask::Press(Hotkey::Talk)]));
        stage.frame(vec![key(Key::F9, Modifiers::NONE, false)]);
        assert!(matches!(stage.asked()[..], [Ask::Release(Hotkey::Talk)]));
        // An editor in the terminal may use F9 itself.
        stage.terminal = true;
        stage.frame(Vec::new());
        stage.frame(vec![key(Key::F9, Modifiers::NONE, true)]);
        stage.frame(vec![key(Key::F9, Modifiers::NONE, false)]);
        assert!(stage.asked().is_empty());
        let both = Modifiers::CTRL | Modifiers::SHIFT;
        stage.frame(vec![key(Key::F9, both, true)]);
        assert!(matches!(stage.asked()[..], [Ask::Press(Hotkey::Talk)]));
        // Ctrl goes up first. The key itself ends it.
        stage.frame(vec![key(Key::F9, Modifiers::SHIFT, false)]);
        assert!(matches!(stage.asked()[..], [Ask::Release(Hotkey::Talk)]));
    }

    /// Nobody keeps talking to a microphone that they think is off.
    #[test]
    fn a_key_that_went_up_in_a_failed_frame_counts_as_up_in_the_next_one() {
        let mut stage = Stage::new();
        stage.frame(vec![key(Key::F9, Modifiers::NONE, true)]);
        assert!(matches!(stage.asked()[..], [Ask::Press(Hotkey::Talk)]));
        stage.frame(Vec::new());
        assert!(stage.asked().is_empty(), "it is still down");
        // This frame ends before anyone looks at the keys.
        let input = RawInput {
            focused: true,
            events: vec![key(Key::F9, Modifiers::NONE, false)],
            ..RawInput::default()
        };
        let _ = stage.ctx.run(input, |_| {});
        stage.frame(Vec::new());
        assert!(matches!(stage.asked()[..], [Ask::Release(Hotkey::Talk)]));
        stage.frame(Vec::new());
        assert!(stage.asked().is_empty());
    }

    #[test]
    fn a_voice_thread_that_starts_again_hears_what_the_old_one_knew() {
        let mut stage = Stage::new();
        stage.voice.update(&stage.ctx.clone(), true);
        assert!(matches!(stage.asked()[..], [Ask::InCall(true)]));
        stage.voice.update(&stage.ctx.clone(), true);
        assert!(stage.asked().is_empty());
        stage.voice.board.seen().restarts = 1;
        for told in [true, false] {
            stage.voice.update(&stage.ctx.clone(), true);
            let asked = stage.asked();
            let both = matches!(asked[..], [Ask::Look(_), Ask::InCall(true)]);
            assert_eq!((both, asked.is_empty()), (told, !told));
        }
        // The call can end while no thread runs.
        stage.voice.update(&stage.ctx.clone(), false);
        stage.asked();
        stage.voice.board.seen().restarts = 2;
        stage.voice.update(&stage.ctx.clone(), false);
        assert!(matches!(
            stage.asked()[..],
            [Ask::Look(_), Ask::InCall(false)]
        ));
    }

    #[test]
    fn a_key_that_a_code_editor_uses_too_is_asked_about_once() {
        let mut stage = Stage::new();
        stage.voice.board.seen().offer = Some(keep::Offer {
            key: "F9".into(),
            editor: "VS Code".into(),
            answered: false,
        });
        assert_eq!(stage.press("Change shortcut"), [Open::Settings(Page::Keys)]);
        assert!(matches!(stage.asked()[..], [Ask::AnswerOffer]));
        assert!(stage.press("Keep F9").is_empty());
        assert!(matches!(stage.asked()[..], [Ask::AnswerOffer]));
    }

    #[test]
    fn the_bar_shows_in_this_window_where_no_other_place_exists() {
        let mut stage = Stage::new();
        stage.press("Start dictation");
        assert!(matches!(
            stage.asked()[..],
            [Ask::Bar(
                togle_native_terminal::ui::voice_bar::BarAction::Toggle
            )]
        ));
        let state = stage.voice.board.seen().state.take();
        assert!(state.is_some());
        let output = stage.frame(Vec::new()).1;
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        assert!(
            !nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Start dictation"))
        );
    }

    #[test]
    fn a_page_opens_and_the_fields_know_the_key() {
        let mut stage = Stage::new();
        let talk = togle_native_terminal::ui::typing::talk(&stage.ctx).unwrap();
        assert_eq!(
            (talk.key.as_str(), talk.listening, talk.ready),
            ("F9", false, true)
        );
        stage.voice.board.seen().unsupported = true;
        stage.frame(Vec::new());
        assert!(togle_native_terminal::ui::typing::talk(&stage.ctx).is_none());
        assert!(!stage.voice.busy() && !stage.voice.unfinished());
    }
}
