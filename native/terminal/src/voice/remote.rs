//! The dictation as the tray menu shows it. The menu has its own thread, so
//! it works while Togle's window is hidden.
use super::controller::recent_label;
use super::service::{Ask, Board, Seen};
use super::system::Bell;
use std::sync::Arc;
use togle_native_terminal::ui::{
    keys::Hotkey,
    voice_bar::{BarAction, BarPhase},
};
use togle_session::voice::VoiceCommand;

/// What a line of the menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Finish,
    Cancel,
    ShowBar(bool),
    /// The result that waits on the bar.
    CopyResult,
    Copy(String),
    Settings,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dictating {
    pub status: &'static str,
    /// Empty when they are off or another app has them.
    pub keys: String,
    pub listening: bool,
    /// The words are on their way.
    pub busy: bool,
    /// They are going into the app. Nothing can stop that.
    pub entering: bool,
    pub in_call: bool,
    pub shows_bar: bool,
    pub last: Option<(&'static str, Order)>,
    /// What each says in one line, and all of it. Newest first.
    pub recent: Vec<(String, Order)>,
}

#[derive(Clone)]
pub struct Remote {
    board: Arc<Board>,
    bell: Bell,
}

impl Remote {
    pub(super) fn new(board: Arc<Board>, bell: Bell) -> Self {
        Self { board, bell }
    }

    /// None while this computer has no voice typing.
    pub fn look(&self) -> Option<Dictating> {
        dictating(&self.board.seen())
    }

    pub fn ask(&self, order: Order) {
        self.bell.ask(match order {
            Order::Finish => Ask::Toggle,
            Order::Cancel => Ask::Cancel,
            Order::CopyResult => Ask::Bar(BarAction::Copy),
            Order::Copy(text) => Ask::Copy(text),
            Order::Settings => Ask::Bar(BarAction::ChangeMicrophone),
            Order::ShowBar(on) => {
                let settings = self
                    .board
                    .seen()
                    .state
                    .as_ref()
                    .map(|state| state.settings.clone());
                let Some(mut settings) = settings else {
                    return;
                };
                settings.show_bar = on;
                Ask::Host(VoiceCommand::Save(settings))
            }
        });
    }
}

fn dictating(seen: &Seen) -> Option<Dictating> {
    let state = seen.state.as_ref().filter(|_| !seen.unsupported)?;
    let view = &seen.view;
    let listening = view.phase == BarPhase::Listening;
    let busy = view.phase == BarPhase::Busy;
    let entering =
        busy && (view.message.starts_with("Enter") || view.message.starts_with("Insert"));
    let status = match view.phase {
        BarPhase::Listening if view.microphone.is_none() => "Preparing dictation",
        BarPhase::Listening => "Listening to dictation",
        BarPhase::Busy if entering => "Entering dictated text",
        BarPhase::Busy if view.message.starts_with("Clean") => "Cleaning up dictation",
        BarPhase::Busy => "Transcribing dictation",
        BarPhase::Failed => "Dictation needs attention",
        BarPhase::Ready => "Dictation ready to review",
        BarPhase::Idle | BarPhase::Done if view.in_call => "Writing down a call",
        BarPhase::Idle | BarPhase::Done => "Ready to dictate",
    };
    let row = seen.rows.iter().find(|row| row.what == Hotkey::Talk);
    let keys = row
        .filter(|row| !row.taken)
        .and_then(|row| row.keys.as_ref())
        .map(ToString::to_string);
    let last = match (seen.picture, view.text.is_empty()) {
        (true, true) => Some(("Copy screenshot", Order::CopyResult)),
        (true, false) => Some(("Copy screenshot and text", Order::CopyResult)),
        (false, _) => {
            let text = seen.recent.first();
            text.map(|text| ("Copy last dictation", Order::Copy(text.clone())))
        }
    };
    let recent = seen.recent.iter();
    Some(Dictating {
        status,
        keys: keys.unwrap_or_default(),
        listening,
        busy,
        entering,
        in_call: view.in_call,
        shows_bar: state.settings.show_bar,
        last: last.filter(|_| !listening && !busy),
        recent: recent
            .map(|text| (recent_label(text), Order::Copy(text.clone())))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_terminal::ui::keys::KeyRow;
    use togle_session::voice::{SpeechState, Vocabulary, VoiceSettings, VoiceState};

    #[test]
    fn the_menu_says_what_the_dictation_does_and_what_can_be_copied() {
        let mut seen = Seen {
            state: Some(VoiceState {
                settings: VoiceSettings::default(),
                vocabulary: Vocabulary::default(),
                speech: SpeechState::Asleep,
                online: None,
                editor: None,
                setup: None,
            }),
            rows: vec![KeyRow {
                what: Hotkey::Talk,
                keys: Some(Hotkey::Talk.default_keys(false)),
                default: Hotkey::Talk.default_keys(false),
                taken: false,
            }],
            ..Seen::default()
        };
        let calm = dictating(&seen).unwrap();
        assert_eq!(
            (calm.status, calm.keys.as_str()),
            ("Ready to dictate", "F9")
        );
        assert!(calm.last.is_none() && calm.recent.is_empty());

        seen.view.phase = BarPhase::Listening;
        assert_eq!(dictating(&seen).unwrap().status, "Preparing dictation");
        seen.view.microphone = Some("Headset".into());
        let listens = dictating(&seen).unwrap();
        assert!(listens.listening && listens.status == "Listening to dictation");

        seen.view.phase = BarPhase::Busy;
        seen.recent = vec!["one  two\nthree".into(), "x".repeat(60)];
        for (message, status, entering) in [
            ("Transcribing…", "Transcribing dictation", false),
            ("Cleaning up your text…", "Cleaning up dictation", false),
            ("Entering text…", "Entering dictated text", true),
            ("Inserting screenshot…", "Entering dictated text", true),
        ] {
            seen.view.message = message.into();
            let busy = dictating(&seen).unwrap();
            assert_eq!((busy.status, busy.entering), (status, entering));
            assert!(busy.busy && busy.last.is_none());
        }

        seen.view.phase = BarPhase::Ready;
        seen.rows[0].taken = true;
        let ready = dictating(&seen).unwrap();
        assert_eq!(ready.keys, "");
        let (label, order) = ready.last.unwrap();
        assert_eq!(label, "Copy last dictation");
        assert_eq!(order, Order::Copy("one  two\nthree".into()));
        assert_eq!(ready.recent[0].0, "one two three");
        assert_eq!(ready.recent[1].0.chars().count(), 48);
        seen.picture = true;
        assert_eq!(dictating(&seen).unwrap().last.unwrap().0, "Copy screenshot");
        seen.view.text = "words".into();
        let both = dictating(&seen).unwrap().last.unwrap();
        assert_eq!(both, ("Copy screenshot and text", Order::CopyResult));
        seen.unsupported = true;
        assert_eq!(dictating(&seen), None);
    }
}
