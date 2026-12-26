//! The voice thread where Togle has no keys from other apps and no window
//! above them yet. Everything happens inside Togle's own window.
use super::host::{self, Link};
use super::service::{Ask, BarFrame, Board, Desktop, Drawn, Look, Screen, Service, Start, Wake};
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

pub fn start(
    settings: Settings,
    mut link: impl Link + Send + 'static,
    board: Arc<Board>,
) -> std::io::Result<Bell> {
    let (send, orders) = mpsc::channel();
    let bell = Bell(send);
    let (host, commands) = mpsc::channel();
    let answers = bell.clone();
    std::thread::Builder::new()
        .name("togle-voice-host".into())
        .spawn(move || host::run(&mut link, &commands, &|said| answers.ring(Wake::Host(said))))?;
    std::thread::Builder::new()
        .name("togle-voice".into())
        .spawn(move || {
            let start = Start {
                desktop: Window(settings.ctx),
                typist: None,
                host,
                board,
                holds: true,
                folder: settings.folder,
                dev: settings.dev,
            };
            run(Service::new(start, Instant::now()), &orders);
        })?;
    Ok(bell)
}

fn run(mut service: Service<Window>, orders: &Receiver<Wake>) {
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
    use super::super::service::Event;
    use super::*;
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
                VoiceCommand::Dictate { id, .. } => status(DictationPhase::Listening, id),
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

    #[test]
    fn a_dictation_goes_into_togles_window_without_any_help_of_the_system() {
        let folder = tempfile::tempdir().unwrap();
        let board = Arc::new(Board::new(Context::default()));
        let settings = Settings {
            folder: folder.path().to_owned(),
            dev: false,
            ctx: Context::default(),
        };
        let bell = start(settings, Pretend::default(), board.clone()).unwrap();
        until(|| board.seen().state.clone());
        assert!(board.seen().rows.iter().all(|row| !row.taken));
        // The microphone button.
        bell.ask(Ask::Toggle);
        let ticket = until(|| {
            board.events().into_iter().find_map(|event| match event {
                Event::Note { ticket, .. } => Some(ticket),
                _ => None,
            })
        });
        let target = Target {
            label: "Togle".into(),
            own: true,
            ..Target::default()
        };
        bell.ask(Ask::Noted(ticket, target));
        until(|| (board.seen().view.phase == BarPhase::Listening).then_some(()));
        bell.ask(Ask::Toggle);
        let (ticket, text) = until(|| {
            board.events().into_iter().find_map(|event| match event {
                Event::Enter { ticket, text } => Some((ticket, text)),
                _ => None,
            })
        });
        assert_eq!(text, "two boxes");
        bell.ask(Ask::Entered(ticket, Entered::Yes(None)));
        until(|| (board.seen().view.phase == BarPhase::Done).then_some(()));
        assert_eq!(board.seen().recent, ["two boxes"]);
        bell.ask(Ask::Quit);
    }
}
