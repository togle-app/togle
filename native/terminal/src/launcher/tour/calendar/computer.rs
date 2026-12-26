//! The speech recognition of the made-up host. Nothing is downloaded, and no
//! model hears anything: each look at the recordings goes one step on.
use togle_session::{
    InstallProgress, MeetingClip,
    transcripts::{LocalTranscripts, TranscriptCommand, WritingStep},
    voice::SpeechState,
};

const BYTES: u64 = 867_771_246;
/// Looks until a download or a transcript is there.
const LOOKS: u64 = 6;

#[derive(Default)]
pub struct Computer {
    /// Its files aren't here.
    pub lacks: bool,
    /// What the next download or transcript ends with.
    pub fails: Option<&'static str>,
    /// Nobody speaks in what it hears.
    pub silent: bool,
    download: Option<u64>,
    problem: Option<String>,
    /// The meeting that it writes down, and how far it is.
    writes: Option<(u64, u64)>,
    /// The meeting that waits for the download.
    waits: Option<u64>,
    failed: Option<(u64, String)>,
}

impl Computer {
    /// Starts by itself after a recording, unless something is missing.
    pub fn recorded(&mut self, meeting: u64) {
        if !self.lacks {
            self.act(meeting, TranscriptCommand::Write);
        }
    }

    pub fn act(&mut self, meeting: u64, command: TranscriptCommand) {
        match command {
            TranscriptCommand::Write => {
                self.failed = None;
                self.writes = Some((meeting, 0));
            }
            TranscriptCommand::Stop => {
                (self.writes, self.waits, self.download) = (None, None, None);
                self.problem = None;
            }
            TranscriptCommand::Download => {
                self.problem = None;
                self.waits = Some(meeting);
                self.download = Some(0);
            }
        }
    }

    /// Goes one step on for this meeting and says how far it is.
    pub fn look(
        &mut self,
        meeting: u64,
        clips: &mut [MeetingClip],
        said: &str,
    ) -> LocalTranscripts {
        if let Some(step) = &mut self.download {
            *step += 1;
            if *step > LOOKS {
                self.download = None;
                self.problem = self.fails.take().map(str::to_owned);
                if self.problem.is_none() {
                    self.lacks = false;
                    self.writes = self.waits.take().map(|meeting| (meeting, 0));
                }
            }
        } else if let Some((_, step)) = self.writes.as_mut().filter(|one| one.0 == meeting) {
            *step += 1;
            if *step > LOOKS {
                self.writes = None;
                self.failed = self.fails.take().map(|why| (meeting, why.to_owned()));
                let text = if self.silent { "" } else { said };
                let open = clips.iter_mut().filter(|clip| clip.transcript.is_none());
                for clip in open.filter(|_| self.failed.is_none()) {
                    clip.transcript = Some(text.to_owned());
                }
            }
        }
        let writes = self.writes.filter(|one| one.0 == meeting);
        for clip in clips.iter_mut() {
            clip.transcribing = writes.is_some() && clip.transcript.is_none();
        }
        let failed = self.failed.as_ref().filter(|one| one.0 == meeting);
        let failed = failed.map(|one| WritingStep::Failed(one.1.clone()));
        LocalTranscripts {
            lacks: self.lacks.then(|| SpeechState::Missing {
                what: vec!["Parakeet".into(), "Whisper small".into()],
                bytes: BYTES,
            }),
            download: self.download.map(|step| InstallProgress {
                received: BYTES * step / (LOOKS + 1),
                total: Some(BYTES),
            }),
            problem: self.problem.clone(),
            step: writes
                .map(|(_, step)| WritingStep::Working((step * 100 / (LOOKS + 1)) as u8))
                .or(failed),
        }
    }
}
