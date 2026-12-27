//! The voice thread where Togle has no keys from other apps and no window
//! above them yet. Everything happens inside Togle's own window.
use super::host::{self, Link};
use super::service::{
    Ask, BarFrame, Board, Desktop, Drawn, Look, Screen, Service, Start, Wake, keep_up,
};
use egui::{Context, Pos2, ViewportCommand};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Instant;
use togle_native_terminal::ui::keys::{Hotkey, Keys};

/// Reaches the voice thread from anywhere.
#[derive(Clone)]
pub struct Bell(Sender<Wake>);

impl Bell {
    /// Tells a test what the window asked for.
    #[cfg(all(test, not(windows)))]
    pub fn pretend() -> (Self, Receiver<Wake>) {
        let (send, asks) = mpsc::channel();
        (Self(send), asks)
    }

    pub fn ring(&self, wake: Wake) {
        let _ = self.0.send(wake);
    }

    pub fn ask(&self, ask: Ask) {
        self.ring(Wake::Ask(ask));
    }
}

pub struct Settings {
    pub folder: PathBuf,
    pub dev: bool,
    pub ctx: Context,
}

/// `link` makes the way to the host. After a failure there is a new one,
/// because the microphone closes only with the old one.
pub fn start<L: Link + Send + 'static>(
    settings: Settings,
    link: impl Fn() -> L + Send + 'static,
    board: Arc<Board>,
) -> std::io::Result<Bell> {
    let (send, orders) = mpsc::channel();
    let bell = Bell(send);
    let own = bell.clone();
    std::thread::Builder::new()
        .name("togle-voice".into())
        .spawn(move || {
            let work = |first| {
                if let Some(service) = service(&settings, link(), &board, &own) {
                    run(service, &orders, first);
                }
            };
            keep_up(&board, &orders, work, || orders.recv().ok());
        })?;
    Ok(bell)
}

/// None when the thread that asks the host can't start.
fn service<L: Link + Send + 'static>(
    settings: &Settings,
    mut link: L,
    board: &Arc<Board>,
    bell: &Bell,
) -> Option<Service<Window>> {
    let (host, commands) = mpsc::channel();
    let answers = bell.clone();
    std::thread::Builder::new()
        .name("togle-voice-host".into())
        .spawn(move || host::run(&mut link, &commands, &|said| answers.ring(Wake::Host(said))))
        .ok()?;
    let start = Start {
        desktop: Window(settings.ctx.clone()),
        typist: None,
        host,
        board: board.clone(),
        holds: true,
        folder: settings.folder.clone(),
        dev: settings.dev,
    };
    Some(Service::new(start, Instant::now()))
}

fn run(mut service: Service<Window>, orders: &Receiver<Wake>, first: Option<Wake>) {
    if let Some(first) = first {
        service.wake(first, Instant::now());
    }
    service.tick(Instant::now());
    loop {
        let now = Instant::now();
        let order = match service.next(now) {
            Some(at) => orders.recv_timeout(at.saturating_duration_since(now)),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let now = Instant::now();
        match order {
            Ok(wake) => {
                let quit = matches!(wake, Wake::Ask(Ask::Quit));
                service.wake(wake, now);
                if quit {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        service.tick(now);
    }
}

struct Window(Context);

impl Desktop for Window {
    /// The keys work inside the window, where no other app can have them.
    fn take(&mut self, _: Hotkey, _: Option<&Keys>) -> bool {
        true
    }
    fn held(&self, _: &Keys) -> bool {
        false
    }
    fn escape(&mut self, _: bool) {}
    fn pastes(&self) -> bool {
        false
    }
    fn front_program(&self) -> Option<String> {
        None
    }
    fn screens(&self) -> Vec<Screen> {
        Vec::new()
    }
    fn pointer(&self) -> Pos2 {
        Pos2::ZERO
    }
    fn bar(&mut self, _: Option<BarFrame<'_>>) -> Drawn {
        Drawn::default()
    }
    fn raise(&mut self) {
        self.0.send_viewport_cmd(ViewportCommand::Visible(true));
        self.0.send_viewport_cmd(ViewportCommand::Focus);
    }
    fn freeze(&mut self, _: Look, _: &str) -> bool {
        false
    }
    fn take_picture(&mut self, _: u64) {}
    fn drop_picture(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::super::field::{Entered, Target};
    use super::super::host::Problem;
    use super::super::service::{Event, SETTLES};
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;
    use togle_native_terminal::ui::voice_bar::BarPhase;
    use togle_session::voice::{
        DictationPhase, DictationStatus, SpeechState, VoiceCommand, VoiceReply, VoiceSettings,
        VoiceState,
    };

    /// Hears "two boxes" in every dictation.
    #[derive(Default)]
    struct Pretend {
        finished: bool,
    }

    impl Link for Pretend {
        fn call(&mut self, command: VoiceCommand) -> Result<VoiceReply, Problem> {
            let status = |phase, id| {
                Ok(VoiceReply::Dictation(DictationStatus {
                    phase,
                    text: (phase == DictationPhase::Ready).then(|| "two boxes".into()),
                    ..DictationStatus::gone(id)
                }))
            };
            match command {
                VoiceCommand::Read => Ok(VoiceReply::State(VoiceState {
                    settings: VoiceSettings::default(),
                    vocabulary: Default::default(),
                    speech: SpeechState::Asleep,
                    online: None,
                    editor: None,
                    setup: None,
                })),
                VoiceCommand::Finish { id } => {
                    self.finished = true;
                    status(DictationPhase::Hearing, id)
                }
                VoiceCommand::Dictate { id, .. } => {
                    self.finished = false;
                    status(DictationPhase::Listening, id)
                }
                VoiceCommand::Dictation { id } if self.finished => {
                    status(DictationPhase::Ready, id)
                }
                VoiceCommand::Dictation { id } => status(DictationPhase::Listening, id),
                _ => Ok(VoiceReply::Done),
            }
        }
    }

    fn until<T>(mut look: impl FnMut() -> Option<T>) -> T {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(found) = look() {
                return found;
            }
            assert!(Instant::now() < limit, "the voice thread did not answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The connection that has the microphone, and how many of them are open.
    struct Counted(Pretend, Arc<AtomicUsize>);

    impl Link for Counted {
        fn call(&mut self, command: VoiceCommand) -> Result<VoiceReply, Problem> {
            self.0.call(command)
        }
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            self.1.fetch_sub(1, Ordering::SeqCst);
        }
    }

    struct Stage {
        bell: Bell,
        board: Arc<Board>,
        _folder: tempfile::TempDir,
    }

    impl Stage {
        fn new<L: Link + Send + 'static>(
            ctx: &Context,
            link: impl Fn() -> L + Send + 'static,
        ) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let board = Arc::new(Board::new(ctx.clone()));
            let settings = Settings {
                folder: folder.path().to_owned(),
                dev: false,
                ctx: Context::default(),
            };
            let bell = start(settings, link, board.clone()).unwrap();
            until(|| board.seen().state.clone());
            Self {
                bell,
                board,
                _folder: folder,
            }
        }

        fn shows(&self, phase: BarPhase) {
            until(|| (self.board.seen().view.phase == phase).then_some(()));
        }

        /// The microphone button. Returns the ticket of the field.
        fn begin(&self) -> u64 {
            self.bell.ask(Ask::Toggle);
            let ticket = until(|| {
                let mut events = self.board.events().into_iter();
                events.find_map(|event| match event {
                    Event::Note { ticket, .. } => Some(ticket),
                    _ => None,
                })
            });
            let target = Target {
                label: "Togle".into(),
                own: true,
                ..Target::default()
            };
            self.bell.ask(Ask::Noted(ticket, target));
            self.shows(BarPhase::Listening);
            ticket
        }

        fn finish(&self) {
            self.bell.ask(Ask::Toggle);
            let (ticket, text) = until(|| {
                let mut events = self.board.events().into_iter();
                events.find_map(|event| match event {
                    Event::Enter { ticket, text } => Some((ticket, text)),
                    _ => None,
                })
            });
            assert_eq!(text, "two boxes");
            self.bell.ask(Ask::Entered(ticket, Entered::Yes(None)));
            self.shows(BarPhase::Done);
            assert_eq!(self.board.seen().recent, ["two boxes"]);
        }
    }

    #[test]
    fn a_dictation_goes_into_togles_window_without_any_help_of_the_system() {
        let stage = Stage::new(&Context::default(), Pretend::default);
        assert!(stage.board.seen().rows.iter().all(|row| !row.taken));
        stage.begin();
        stage.finish();
        stage.bell.ask(Ask::Quit);
    }

    /// Nobody goes on talking to a bar that listens no more.
    #[test]
    fn a_voice_thread_that_fails_says_so_and_starts_again_with_the_next_press() {
        let (ctx, fails) = (Context::default(), Arc::new(AtomicBool::new(false)));
        let due = fails.clone();
        ctx.set_request_repaint_callback(move |_| {
            let own = std::thread::current().name() == Some("togle-voice");
            assert!(!own || !due.swap(false, Ordering::SeqCst), "made up");
        });
        let open = Arc::new(AtomicUsize::new(0));
        let count = open.clone();
        let stage = Stage::new(&ctx, move || {
            count.fetch_add(1, Ordering::SeqCst);
            Counted(Pretend::default(), count.clone())
        });
        stage.begin();
        stage.finish();

        stage.bell.ask(Ask::InCall(true));
        let old = stage.begin();
        fails.store(true, Ordering::SeqCst);
        until(|| {
            // egui asks for a frame only once until that frame is there.
            let _ = ctx.run(egui::RawInput::default(), |_| {});
            stage.board.seen().failed.then_some(())
        });
        let view = stage.board.seen().view.clone();
        assert_eq!(view.phase, BarPhase::Failed);
        assert_eq!(view.message, "Dictation stopped. Try again.");
        // The host closes the microphone with its connection. Nothing opens it
        // until someone presses again.
        until(|| (open.load(Ordering::SeqCst) == 0).then_some(()));
        std::thread::sleep(SETTLES);
        stage.bell.ask(Ask::Release(Hotkey::Talk));
        stage.bell.ask(Ask::Finish);
        stage.bell.ask(Ask::Host(VoiceCommand::Read));
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(open.load(Ordering::SeqCst), 0);
        assert_eq!(stage.board.seen().restarts, 0);

        // An answer to the old one can still be on its way.
        assert!(stage.begin() > old + 1_000);
        assert_eq!(open.load(Ordering::SeqCst), 1);
        assert_eq!(stage.board.seen().recent, ["two boxes"]);
        assert_eq!(stage.board.seen().restarts, 1);
        assert!(stage.board.seen().view.in_call);
        stage.finish();
        stage.bell.ask(Ask::Quit);
    }
}
