//! What the desktop window and its own host say to each other about speech
//! and dictation. None of this reaches a paired device.
use serde::{Deserialize, Serialize};

mod words;
pub use words::{Prepared, Snippet, Vocabulary, VocabularyEdit, Word, prepare};

/// The longest text dictation enters into another app at once.
pub const MAX_TEXT: usize = 16_000;

/// The languages speech can be set to, with their codes. The first one leaves
/// the choice to the recognizer.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("auto", "Detected"),
    ("en", "English"),
    ("hr", "Croatian"),
    ("sr", "Serbian"),
    ("bs", "Bosnian"),
    ("sl", "Slovenian"),
    ("sk", "Slovak"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("de", "German"),
    ("el", "Greek"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("pl", "Polish"),
    ("no", "Norwegian"),
    ("sv", "Swedish"),
    ("fi", "Finnish"),
    ("et", "Estonian"),
    ("lv", "Latvian"),
    ("lt", "Lithuanian"),
    ("ro", "Romanian"),
    ("hu", "Hungarian"),
    ("mt", "Maltese"),
    ("ru", "Russian"),
    ("uk", "Ukrainian"),
    ("bg", "Bulgarian"),
    ("tr", "Turkish"),
    ("ar", "Arabic"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("id", "Indonesian"),
    ("vi", "Vietnamese"),
    ("th", "Thai"),
    ("zh", "Chinese"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
];

/// "Croatian" for "hr". Detection is "every language".
pub fn language_name(code: &str) -> &str {
    match code {
        "" | "auto" => "every language",
        code => LANGUAGES
            .iter()
            .find(|(id, _)| *id == code)
            .map_or(code, |(_, name)| name),
    }
}

/// Where sound becomes text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeechPlace {
    /// The sound never leaves this computer.
    #[default]
    Computer,
    /// The person chose to send the sound to their AI service.
    Online,
}

/// How the dictation key works.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Speak while the key is down.
    #[default]
    Hold,
    /// One press starts, the next one ends.
    Once,
}

/// Settings of speech and dictation. The host keeps them, so a second window
/// shows the same ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceSettings {
    pub place: SpeechPlace,
    /// A code from `LANGUAGES`.
    pub language: String,
    /// The device's own ID. Empty follows the system's choice.
    pub microphone: String,
    /// Start Studio for meeting recordings and live captions on this host.
    pub studio_for_meetings: bool,
    /// Remove filler words and add punctuation with the connected AI model.
    pub clean_up: bool,
    pub press: Press,
    /// Keep the small voice bar on screen between dictations.
    pub show_bar: bool,
    /// Keep the last dictations for a week.
    pub keep_history: bool,
    /// Call apps that never bring up the notice about taking notes.
    pub quiet_apps: Vec<String>,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            place: SpeechPlace::Computer,
            language: "auto".into(),
            microphone: String::new(),
            studio_for_meetings: false,
            clean_up: true,
            press: if cfg!(windows) {
                Press::Hold
            } else {
                Press::Once
            },
            show_bar: true,
            keep_history: false,
            quiet_apps: Vec::new(),
        }
    }
}

impl VoiceSettings {
    /// The language as the recognizers know it: "pt-BR" becomes "pt".
    pub fn language_code(&self) -> String {
        let code = self
            .language
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_lowercase();
        if LANGUAGES.iter().any(|(id, _)| *id == code) {
            code
        } else {
            "auto".into()
        }
    }

    pub fn valid(&self) -> bool {
        self.language.len() <= 16
            && self.microphone.len() <= 512
            && self.quiet_apps.len() <= 32
            && self.quiet_apps.iter().all(|app| app.len() <= 32)
    }
}

/// A microphone the person can choose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Microphone {
    pub id: String,
    pub name: String,
}

/// Whether this computer can hear speech itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeechState {
    /// The files are not on this computer. `bytes` is what a download needs.
    Missing {
        what: Vec<String>,
        bytes: u64,
    },
    /// Installed. The first use loads it.
    Asleep,
    Loading,
    Ready {
        /// "Parakeet and Whisper large-v3-turbo · GPU"
        with: String,
    },
    Failed(String),
}

impl SpeechState {
    pub fn usable(&self) -> bool {
        !matches!(self, Self::Missing { .. } | Self::Failed(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceState {
    pub settings: VoiceSettings,
    pub vocabulary: Vocabulary,
    pub speech: SpeechState,
    /// The service that would receive the sound, when one is connected.
    pub online: Option<String>,
    /// The connection that cleans up the text, when there is one.
    pub editor: Option<String>,
    /// How this computer gets its own speech recognition. None is a host from
    /// before it could.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<SpeechSetup>,
}

/// How far a download of speech recognition is, and why the last one failed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechSetup {
    pub download: Option<crate::InstallProgress>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DictationPhase {
    /// Waiting for the microphone.
    Opening,
    Listening,
    /// The microphone is closed and the last words are being heard.
    Hearing,
    CleaningUp,
    /// `text` holds the final words. None means that nothing was said.
    Ready,
    Failed,
    /// The host has no dictation with this number.
    Gone,
}

impl DictationPhase {
    pub fn active(self) -> bool {
        matches!(
            self,
            Self::Opening | Self::Listening | Self::Hearing | Self::CleaningUp
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictationStatus {
    pub id: u64,
    pub phase: DictationPhase,
    /// How loud the microphone is now, from 0 to 100.
    pub level: u8,
    /// The microphone's name once it is open.
    pub microphone: Option<String>,
    /// The microphone sends digital silence.
    pub muted: bool,
    /// The words so far, or the final ones in `Ready`.
    pub text: Option<String>,
    /// The final words before they were cleaned up.
    pub heard: Option<String>,
    /// Why the words were not cleaned up.
    pub as_heard: Option<String>,
    pub problem: Option<String>,
}

impl DictationStatus {
    pub fn gone(id: u64) -> Self {
        Self {
            id,
            phase: DictationPhase::Gone,
            level: 0,
            microphone: None,
            muted: false,
            text: None,
            heard: None,
            as_heard: None,
            problem: None,
        }
    }
}

/// One finished dictation in the history the person turned on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub id: u64,
    /// Seconds since 1970.
    pub at: i64,
    pub heard: String,
    pub text: String,
    /// The app and field the words went to.
    pub destination: String,
    pub entered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceCommand {
    /// Settings, words and the state of the recognizers.
    Read,
    Save(VoiceSettings),
    Edit(VocabularyEdit),
    Microphones,
    /// Get the speech recognition of this computer, or stop getting it.
    Install(bool),
    /// Load the recognizers before the first word.
    Warm,
    /// The window numbers its dictations, so a late answer never belongs to a
    /// newer one. A dictation for a picture has no time limit.
    Dictate {
        id: u64,
        picture: bool,
    },
    Finish {
        id: u64,
    },
    Cancel {
        id: u64,
    },
    /// Use the words as they were heard, without waiting for the cleanup.
    AsHeard {
        id: u64,
    },
    Dictation {
        id: u64,
    },
    /// Where the words went. The history keeps it when it is on.
    Delivered(Receipt),
    History,
    /// None clears everything.
    Forget {
        id: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceReply {
    State(VoiceState),
    Microphones(Vec<Microphone>),
    Dictation(DictationStatus),
    History(Vec<Receipt>),
    Done,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_settings_keep_the_choices_they_hold_and_stay_on_this_computer() {
        let settings: VoiceSettings =
            serde_json::from_str(r#"{"language":"pt-BR","clean_up":false}"#).unwrap();
        assert_eq!(settings.place, SpeechPlace::Computer);
        assert!(!settings.clean_up);
        assert!(!settings.studio_for_meetings);
        assert!(settings.show_bar);
        assert_eq!(settings.language_code(), "pt");
        let unknown = VoiceSettings {
            language: "xx".into(),
            ..settings
        };
        assert_eq!(unknown.language_code(), "auto");
    }

    #[test]
    fn languages_have_one_name_each() {
        assert_eq!(language_name("hr"), "Croatian");
        assert_eq!(language_name("auto"), "every language");
        let mut codes: Vec<_> = LANGUAGES.iter().map(|(code, _)| code).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), LANGUAGES.len());
    }
}
