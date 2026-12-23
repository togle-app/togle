//! A call that is being written down: what a window asks for, and what it
//! hears of it. The finished lines are in the saved call (`crate::calls`).
//! Times are milliseconds since 1970 on this computer.
use crate::calls::{Speaker, Voice};
use serde::{Deserialize, Serialize};

/// What Togle does with the sound, to say or paste in the call.
pub fn tell_others(place: super::SpeechPlace) -> &'static str {
    match place {
        super::SpeechPlace::Computer => {
            "I'm writing this call down with Togle. The sound stays on my computer."
        }
        super::SpeechPlace::Online => {
            "I'm writing this call down with Togle. My AI service turns the sound into text."
        }
    }
}

/// The question before Togle opens a microphone.
pub fn ask_others(place: super::SpeechPlace) -> &'static str {
    match place {
        super::SpeechPlace::Computer => {
            "Is everyone okay with Togle transcribing this call? The audio stays on my computer. The transcript may go to my connected AI service to prepare the notes."
        }
        super::SpeechPlace::Online => {
            "Is everyone okay with Togle transcribing this call? The audio goes to my connected AI service, which turns it into text and prepares the notes."
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallOrder {
    /// The window that starts a call also ends it when it goes away.
    Start(StartCall),
    /// `left` is when the person left the call. What the computer played
    /// after that does not belong to it.
    Stop {
        left: Option<i64>,
    },
    Status,
    /// Closes one side, or listens to it again.
    Pause {
        side: Speaker,
        paused: bool,
    },
    /// The microphone listens while the button in the call app is open.
    /// Without a button the person decides in Togle.
    Follow(Option<CallButton>),
    /// Marks this moment.
    Mark,
    MarkLine {
        line: u64,
        on: bool,
    },
    ToldOthers {
        told: bool,
    },
    /// Opens a side again that could not be heard.
    Reconnect,
    Record {
        on: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartCall {
    /// None for quick notes.
    pub meeting: Option<u64>,
    /// Everyone agreed before it started.
    pub told: bool,
    /// Keeps the sound as well, in recordings of the meeting.
    pub record: bool,
    /// The microphone stays closed until the person opens it.
    pub quiet: bool,
    pub follow: Option<CallButton>,
}

/// The person's microphone in the call app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Open,
    Muted,
    /// It can't be read now, so nobody listens.
    Unknown,
}

/// The microphone button of the call app, as it was read last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallButton {
    /// "Zoom"
    pub app: String,
    pub button: Button,
    /// It says so since then, without a gap.
    pub since: i64,
    pub read: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SideState {
    #[default]
    Connecting,
    Ready,
    Paused,
    /// Togle can't hear this side. The other one goes on.
    Unavailable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSide {
    pub state: SideState,
    /// How loud it is now, from 0 to 100.
    pub level: u8,
    /// Someone speaks now.
    pub speaking: bool,
    /// Why it is unavailable, as the person can fix it.
    pub problem: Option<String>,
    pub device: Option<String>,
}

/// Words that are still being said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caption {
    pub phrase: u64,
    pub speaker: Speaker,
    pub text: String,
    pub at: i64,
    #[serde(default)]
    pub voice: Option<Voice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallNow {
    /// The number of the saved call.
    pub id: u64,
    pub title: String,
    pub meeting: Option<u64>,
    pub started_at: i64,
    pub me: CallSide,
    pub them: CallSide,
    /// The call app that decides about the microphone.
    pub follow: Option<CallButton>,
    pub captions: Vec<Caption>,
    /// The saved call changed when this did.
    pub version: u64,
    pub marks: usize,
    pub told: bool,
    /// When the recording began.
    pub recording: Option<i64>,
    /// The person ended it, and the last words are being heard.
    pub ending: bool,
    /// Something went wrong while the call went on.
    pub notice: Option<String>,
}

impl CallNow {
    pub fn side(&self, speaker: Speaker) -> &CallSide {
        match speaker {
            Speaker::Me => &self.me,
            Speaker::Them => &self.them,
        }
    }

    /// The microphone is closed because of the call app, and why.
    pub fn muted_by(&self) -> Option<String> {
        let follow = self.follow.as_ref()?;
        match follow.button {
            Button::Open => None,
            Button::Muted if follow.app.is_empty() => Some("Muted in call".into()),
            Button::Muted => Some(format!("Muted in {}", follow.app)),
            Button::Unknown => Some("Mic paused · call controls unavailable".into()),
        }
    }

    /// What Togle can't hear, in one sentence.
    pub fn problem(&self) -> Option<String> {
        let gone = |side: &CallSide| side.state == SideState::Unavailable;
        let paused = self.me.state == SideState::Paused;
        let (text, side) = match (gone(&self.me), gone(&self.them)) {
            (false, false) => return None,
            (true, true) => (
                "Togle can't hear your microphone or the call's sound.",
                &self.them,
            ),
            (false, true) if paused => (
                "Togle can't hear the call's sound. Your microphone is paused.",
                &self.them,
            ),
            (false, true) => (
                "Togle can't hear the call's sound. It still hears you.",
                &self.them,
            ),
            (true, false) => (
                "Togle can't hear your microphone. It still hears the call.",
                &self.me,
            ),
        };
        let reason = side.problem.as_deref().unwrap_or_default();
        Some(format!("{text} {reason}").trim_end().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> CallNow {
        CallNow {
            id: 1,
            title: "Menu tasting".into(),
            meeting: None,
            started_at: 0,
            me: CallSide::default(),
            them: CallSide::default(),
            follow: None,
            captions: Vec::new(),
            version: 1,
            marks: 0,
            told: true,
            recording: None,
            ending: false,
            notice: None,
        }
    }

    #[test]
    fn a_side_that_is_not_heard_says_why_and_what_still_works() {
        let mut call = now();
        assert_eq!(call.problem(), None);
        call.them = CallSide {
            state: SideState::Unavailable,
            problem: Some("Reconnect the headphones.".into()),
            ..CallSide::default()
        };
        let problem = "Togle can't hear the call's sound. It still hears you. Reconnect the headphones.";
        assert_eq!(call.problem().unwrap(), problem);
        call.me.state = SideState::Paused;
        assert!(call.problem().unwrap().contains("Your microphone is paused."));
        call.me.state = SideState::Unavailable;
        assert!(call.problem().unwrap().starts_with("Togle can't hear your microphone or"));
    }

    #[test]
    fn a_closed_microphone_names_the_app_that_closed_it() {
        let mut call = now();
        assert_eq!(call.muted_by(), None);
        let mut button = CallButton {
            app: "Zoom".into(),
            button: Button::Muted,
            since: 0,
            read: 0,
        };
        call.follow = Some(button.clone());
        assert_eq!(call.muted_by().unwrap(), "Muted in Zoom");
        button.button = Button::Unknown;
        call.follow = Some(button.clone());
        assert!(call.muted_by().unwrap().contains("call controls unavailable"));
        button.button = Button::Open;
        call.follow = Some(button);
        assert_eq!(call.muted_by(), None);
    }

    #[test]
    fn the_line_for_the_others_says_where_the_sound_goes() {
        use crate::voice::SpeechPlace;
        assert!(tell_others(SpeechPlace::Computer).ends_with("The sound stays on my computer."));
        assert!(!tell_others(SpeechPlace::Online).contains("stays"));
        assert!(!ask_others(SpeechPlace::Online).contains("stays"));
    }
}
