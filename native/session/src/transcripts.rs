//! Transcripts that the computer with the recordings writes itself. No
//! account takes part, and the sound stays on that computer.
use crate::{InstallProgress, voice::SpeechState};
use serde::{Deserialize, Serialize};

/// What someone wants for the recordings of one meeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptCommand {
    /// Writes down every recording that has no transcript yet, also after a
    /// failure.
    Write,
    /// Ends that, or the download before it. The recordings stay.
    Stop,
    /// Brings speech recognition to this computer, then writes.
    Download,
}

/// How far the transcripts of one meeting are.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LocalTranscripts {
    /// What has to come to this computer first: `Missing` with its size, or
    /// `Failed` where there is no speech recognition for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lacks: Option<SpeechState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download: Option<InstallProgress>,
    /// Why the last download did not finish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<WritingStep>,
}

/// How much longer the recording that runs can go on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingRoom {
    pub seconds: u64,
    /// The disk ends it. Otherwise it is the most that one recording can have.
    pub disk: bool,
    /// The bytes that an hour takes with this microphone.
    pub hour: u64,
}

/// A page of a transcript that is too long to come with the state of its
/// meeting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptPage {
    pub text: String,
    /// Counted from 0.
    pub page: u32,
    pub pages: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WritingStep {
    /// Something else goes first: a recording, dictation or another meeting.
    Waiting,
    /// Of a hundred.
    Working(u8),
    /// The recording is still there.
    Failed(String),
}
