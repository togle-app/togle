//! What the window says about recordings that this computer writes down
//! itself. The panel of Geni and the recordings of a meeting share it.
use togle_native_terminal::pages::{
    calendar::{Tone, Writing, WritingAction},
    settings::voice::{downloading, size},
};
use togle_session::{
    Action, MeetingAudio, MeetingClip,
    transcripts::{TranscriptCommand, WritingStep},
    voice::SpeechState,
};

const STAYS: &str = "The recording stays on this computer.";
/// Someone could also hand the recording to their account.
const CHOICE: &str = "The recording stays on this computer unless you choose OpenAI.";
const ONLINE: &str = "Transcribe with OpenAI";

/// The recordings after `after` that have no words yet.
fn open(audio: &MeetingAudio, after: u64) -> impl Iterator<Item = &MeetingClip> {
    let clips = audio.clips.iter().filter(move |clip| clip.id > after);
    clips.filter(|clip| clip.seconds > 0 && clip.transcript.is_none())
}

/// Whether the computer still changes something about these recordings.
pub(super) fn changes(audio: &MeetingAudio) -> bool {
    audio.local.as_ref().is_some_and(|local| {
        let works = matches!(
            local.step,
            Some(WritingStep::Waiting | WritingStep::Working(_))
        );
        local.download.is_some() || works
    }) || audio.clips.iter().any(|clip| clip.online.is_some())
}

/// What shows about the recordings after `after`. `online` is an account that
/// could write them down too. None when there is nothing to do or to say, or
/// when the host is too old to do it.
pub(super) fn writing(audio: &MeetingAudio, after: u64, online: bool) -> Option<Writing> {
    let local = audio.local.as_ref().filter(|_| !audio.capturing)?;
    let note = Some(if online { CHOICE } else { STAYS }.to_owned());
    let stop = || vec![(WritingAction::Stop, "Stop".to_owned())];
    let with_online = |first: Option<(WritingAction, String)>| {
        let online = online.then(|| (WritingAction::Online, ONLINE.to_owned()));
        first.into_iter().chain(online).collect::<Vec<_>>()
    };
    if let Some(progress) = local.download {
        let (text, part) = downloading(progress);
        return Some(Writing {
            text,
            tone: Tone::Working,
            part: Some(part),
            note: Some(format!("The transcript starts after it. {STAYS}")),
            offers: stop(),
        });
    }
    if let Some(step @ (WritingStep::Waiting | WritingStep::Working(_))) = &local.step {
        let (text, part) = match step {
            WritingStep::Working(part) => {
                (format!("Writing the transcript · {part}%"), Some(*part))
            }
            _ => (
                "The transcript waits for another recording or dictation.".into(),
                None,
            ),
        };
        return Some(Writing {
            text,
            tone: Tone::Working,
            part,
            note: Some(STAYS.into()),
            offers: stop(),
        });
    }
    let mut sent = open(audio, after).filter_map(|clip| clip.online);
    if let Some(part) = sent.next() {
        return Some(Writing {
            text: format!("OpenAI writes the transcript · {part}%"),
            tone: Tone::Working,
            part: Some(part),
            note: Some("OpenAI gets this recording. The transcript stays on this computer.".into()),
            offers: stop(),
        });
    }
    let count = open(audio, after).count();
    // An account writes one down now.
    if count == 0 || open(audio, after).any(|clip| clip.transcribing) {
        return None;
    }
    match &local.lacks {
        Some(SpeechState::Missing { what, bytes }) => {
            let size = size(*bytes);
            let (text, tone, words) = match &local.problem {
                Some(problem) => (problem.clone(), Tone::Problem, "Try again".to_owned()),
                None => (
                    format!(
                        "This computer can write the transcript. It needs speech recognition for that: {} ({size}).",
                        what.join(" and ")
                    ),
                    Tone::Plain,
                    format!("Download {size}"),
                ),
            };
            return Some(Writing {
                text,
                tone,
                part: None,
                note,
                offers: with_online(Some((WritingAction::Download, words))),
            });
        }
        // There is no speech recognition for this computer.
        Some(SpeechState::Failed(reason)) => {
            return Some(Writing {
                text: reason.clone(),
                note,
                offers: with_online(None),
                ..Writing::default()
            });
        }
        _ => {}
    }
    if let Some(WritingStep::Failed(why)) = &local.step {
        let why = why.trim_end_matches('.');
        return Some(Writing {
            text: format!("The transcript failed. {why}."),
            tone: Tone::Problem,
            part: None,
            note: Some(format!("You still have the recording. {STAYS}")),
            offers: with_online(Some((WritingAction::Here, "Try again".into()))),
        });
    }
    let notice = audio.notice.clone();
    let tone = notice.as_ref().map_or(Tone::Plain, |_| Tone::Problem);
    let begun = open(audio, after).any(|clip| clip.so_far.is_some());
    let ready = || match count {
        1 if begun => "This computer can write the rest of the transcript.".to_owned(),
        1 => "This computer can write the transcript.".to_owned(),
        _ => format!("This computer can write the transcript of {count} recordings."),
    };
    Some(Writing {
        text: notice.unwrap_or_else(ready),
        tone,
        part: None,
        note,
        offers: with_online(Some((WritingAction::Here, "Transcribe locally".into()))),
    })
}

/// Whether there are recordings after `after`, and nobody spoke in them.
pub(super) fn silent(audio: &MeetingAudio, after: u64) -> bool {
    let clips = || audio.clips.iter().filter(|clip| clip.id > after);
    let nothing = |clip: &MeetingClip| {
        let words = clip.transcript.as_deref();
        clip.seconds == 0 || words.is_some_and(|words| words.trim().is_empty())
    };
    clips().any(|clip| clip.seconds > 0) && clips().all(nothing)
}

/// What the host gets for a press. `after` as in `writing`.
pub(super) fn request(
    action: WritingAction,
    id: u64,
    audio: &MeetingAudio,
    after: u64,
) -> Option<Action> {
    let command = match action {
        WritingAction::Online => {
            let clip = open(audio, after).next()?.id;
            return Some(Action::TranscribeMeetingClip { id, clip });
        }
        WritingAction::Here => TranscriptCommand::Write,
        WritingAction::Stop => TranscriptCommand::Stop,
        WritingAction::Download => TranscriptCommand::Download,
    };
    Some(Action::MeetingTranscript { id, command })
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{InstallProgress, transcripts::LocalTranscripts};

    fn audio(clips: &[(u64, Option<&str>)]) -> MeetingAudio {
        let clips = clips.iter().map(|(id, words)| {
            serde_json::json!({
                "id": id, "seconds": 30, "transcribing": false, "transcript": words,
            })
        });
        let mut audio: MeetingAudio = serde_json::from_value(serde_json::json!({
            "available": true, "capturing": false, "paused": false,
            "can_control": true, "notice": null, "clips": clips.collect::<Vec<_>>(),
        }))
        .unwrap();
        audio.local = Some(LocalTranscripts::default());
        audio
    }

    fn words(one: &Writing) -> Vec<&str> {
        one.offers.iter().map(|(_, words)| words.as_str()).collect()
    }

    #[test]
    fn a_recording_offers_this_computer_first_and_says_that_it_stays() {
        let audio = audio(&[(1, None), (2, None)]);
        let one = writing(&audio, 0, false).unwrap();
        assert_eq!(
            one.text,
            "This computer can write the transcript of 2 recordings."
        );
        assert_eq!(one.note.as_deref(), Some(STAYS));
        assert_eq!(words(&one), ["Transcribe locally"]);
        let one = writing(&audio, 1, true).unwrap();
        assert_eq!(one.text, "This computer can write the transcript.");
        assert_eq!(words(&one), ["Transcribe locally", ONLINE]);
        assert_eq!(one.note.as_deref(), Some(CHOICE));
        assert!(writing(&audio, 2, true).is_none());
        // A host that is older than this offers it its own way.
        let mut old = audio.clone();
        old.local = None;
        assert!(writing(&old, 0, true).is_none());
        let Some(Action::TranscribeMeetingClip { id: 7, clip: 2 }) =
            request(WritingAction::Online, 7, &audio, 1)
        else {
            panic!("the first one without words");
        };
    }

    #[test]
    fn speech_recognition_is_offered_with_its_size_and_shows_how_far_it_is() {
        let mut audio = audio(&[(1, None)]);
        let local = audio.local.as_mut().unwrap();
        local.lacks = Some(SpeechState::Missing {
            what: vec!["Parakeet".into(), "Whisper small".into()],
            bytes: 867_771_246,
        });
        let one = writing(&audio, 0, false).unwrap();
        assert!(one.text.ends_with("Parakeet and Whisper small (868 MB)."));
        assert_eq!(words(&one), ["Download 868 MB"]);
        assert!(!changes(&audio));

        audio.local.as_mut().unwrap().download = Some(InstallProgress {
            received: 120_000_000,
            total: Some(867_771_246),
        });
        let one = writing(&audio, 0, true).unwrap();
        assert_eq!(one.text, "Downloading speech recognition · 120 of 868 MB");
        assert_eq!((one.part, words(&one)), (Some(13), vec!["Stop"]));
        assert!(changes(&audio));

        let local = audio.local.as_mut().unwrap();
        local.download = None;
        local.problem = Some("The download broke off.".into());
        let one = writing(&audio, 0, true).unwrap();
        assert_eq!(one.tone, Tone::Problem);
        assert_eq!(words(&one), ["Try again", ONLINE]);
        assert_eq!(one.offers[0].0, WritingAction::Download);

        // Without a build for this computer only an account is left.
        let local = audio.local.as_mut().unwrap();
        local.lacks = Some(SpeechState::Failed("No build.".into()));
        assert_eq!(words(&writing(&audio, 0, true).unwrap()), [ONLINE]);
        assert!(words(&writing(&audio, 0, false).unwrap()).is_empty());
    }

    #[test]
    fn the_work_shows_its_progress_and_a_failure_can_be_tried_again() {
        let mut audio = audio(&[(1, None)]);
        audio.clips[0].transcribing = true;
        audio.local.as_mut().unwrap().step = Some(WritingStep::Working(42));
        let one = writing(&audio, 0, true).unwrap();
        assert_eq!(one.text, "Writing the transcript · 42%");
        assert_eq!((one.part, words(&one)), (Some(42), vec!["Stop"]));
        audio.local.as_mut().unwrap().step = Some(WritingStep::Waiting);
        let one = writing(&audio, 0, true).unwrap();
        assert!(one.part.is_none() && changes(&audio));
        // An account does it instead.
        audio.local.as_mut().unwrap().step = None;
        assert!(writing(&audio, 0, true).is_none());
        audio.clips[0].online = Some(30);
        let one = writing(&audio, 0, true).unwrap();
        assert_eq!(one.text, "OpenAI writes the transcript · 30%");
        assert_eq!((one.part, words(&one)), (Some(30), vec!["Stop"]));
        assert!(one.note.unwrap().starts_with("OpenAI gets") && changes(&audio));
        // After a stop only the rest is open.
        audio.clips[0].online = None;
        audio.clips[0].transcribing = false;
        audio.clips[0].so_far = Some("We ship.".into());
        let one = writing(&audio, 0, true).unwrap();
        assert_eq!(
            one.text,
            "This computer can write the rest of the transcript."
        );
        audio.clips[0].so_far = None;

        audio.clips[0].transcribing = false;
        audio.local.as_mut().unwrap().step = Some(WritingStep::Failed("The engine broke".into()));
        let one = writing(&audio, 0, false).unwrap();
        assert_eq!(one.text, "The transcript failed. The engine broke.");
        assert!(
            one.note
                .unwrap()
                .starts_with("You still have the recording.")
        );
        assert_eq!(one.offers, [(WritingAction::Here, "Try again".to_owned())]);
        assert!(!changes(&audio));
        audio.capturing = true;
        assert!(writing(&audio, 0, false).is_none());
    }

    #[test]
    fn a_recording_of_silence_is_done() {
        let audio = audio(&[(1, Some("We ship.")), (2, Some(" ")), (3, Some(""))]);
        assert!(!silent(&audio, 0) && silent(&audio, 1) && !silent(&audio, 3));
        assert!(writing(&audio, 0, false).is_none());
    }
}
