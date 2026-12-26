//! Transcribe one encrypted microphone clip with the installed recognizer.
//! There is no network or provider selection in this worker.
use super::{
    sound::{Convert, Cut, Cutter, FRAME, FRAME_MS},
    speech::{Clip, Ears, Source},
    store::{self, Key, Scope},
};
use anyhow::{Context, Result};
use std::{fs::File, path::Path};
use zeroize::Zeroizing;

pub(super) const MISSING: &str =
    "Local speech recognition isn’t installed on this computer. No audio was sent.";

pub(super) fn transcribe(
    path: &Path,
    scope: Scope,
    key: &Key,
    ears: &dyn Ears,
    language: &str,
) -> Result<String> {
    let mut pcm = Zeroizing::new(Vec::new());
    let (rate, _) = store::scan(
        File::open(path).context("The recording is unavailable")?,
        scope,
        Some((key, &mut pcm)),
    )?;
    let mut convert = Convert::new(rate);
    let mut cutter = Cutter::new(false, 160);
    let mut output = String::new();
    let mut hear = |cut: Cut| -> Result<()> {
        let line = ears
            .sentence(Clip {
                source: Source::Me,
                sound: &cut.sound,
                language,
                words: "",
                partial: false,
            })?
            .context("Local transcription was interrupted. Try again.")?;
        let line = line.trim();
        if !line.is_empty() {
            if !output.is_empty() {
                output.push('\n');
            }
            output.push_str(line);
        }
        Ok(())
    };
    // The recording is mono signed 16-bit PCM. Keep the filter and phrase
    // detector alive across blocks, including the last partial frame.
    let mut pending = Vec::new();
    let mut input = Vec::new();
    let mut now = 0;
    for part in pcm.chunks(8192) {
        input.clear();
        input.extend(
            part.as_chunks()
                .0
                .iter()
                .map(|sample| f32::from(i16::from_le_bytes(*sample)) / 32768.0),
        );
        convert.push(&input, &mut pending);
        let complete = pending.len() / FRAME * FRAME;
        for frame in pending.as_chunks::<FRAME>().0 {
            now += FRAME_MS;
            if let Some(cut) = cutter.push(frame.to_vec(), now) {
                hear(cut)?;
            }
        }
        pending.drain(..complete);
    }
    if !pending.is_empty() {
        pending.resize(FRAME, 0.0);
        if let Some(cut) = cutter.push(pending, now + FRAME_MS) {
            hear(cut)?;
        }
    }
    if let Some(cut) = cutter.finish() {
        hear(cut)?;
    }
    // Empty when nobody spoke.
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::{
        Voice, audio_path,
        speech::{Speech, fixture::Counting},
    };
    use std::fs;

    fn save(path: &Path, key: &Key, rate: u32, seconds: usize, silent: bool) -> Result<Scope> {
        let scope = Scope {
            meeting: 7,
            clip: 1,
            rate,
        };
        let mut file = File::create(path)?;
        store::header(&mut file, rate)?;
        for block in 0..seconds {
            let mut bytes = Vec::new();
            for i in 0..rate {
                let quiet = silent || i < rate / 16;
                let sample: i16 = if quiet {
                    0
                } else if i % 32 < 16 {
                    8000
                } else {
                    -8000
                };
                bytes.extend(sample.to_le_bytes());
            }
            key.seal(&mut file, scope, block as u32, &bytes)?;
        }
        Ok(scope)
    }

    #[test]
    fn no_model_never_uses_an_online_service() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut voice = Voice::new(dir.path().to_owned());
        voice.speech = Speech::new(None);
        let key = store::fixture_key();
        let directory = voice.directory(7);
        fs::create_dir_all(&directory)?;
        save(&audio_path(&directory, 1), &key, 16_000, 1, false)?;
        voice.key = Some(key);
        assert_eq!(
            voice.transcribe(7, 1, true).unwrap_err().to_string(),
            MISSING
        );
        assert!(voice.transcription.is_none());
        assert_eq!(voice.status(1, 7)?.local_transcription, Some(false));
        assert!(voice.meeting_transcript(7, 1).is_err());
        Ok(())
    }

    #[test]
    fn converts_pcm_and_finishes_each_long_phrase_in_order() -> Result<()> {
        struct Probe;
        impl Ears for Probe {
            fn dictation(&self, _: &[f32], _: &str, _: &str) -> Result<String> {
                panic!("Expected a meeting phrase")
            }
            fn sentence(&self, clip: Clip<'_>) -> Result<Option<String>> {
                assert!(!clip.partial && clip.source == Source::Me);
                assert_eq!(clip.language, "en");
                assert!((15_900..=16_512).contains(&clip.sound.len()));
                assert!(clip.sound.iter().any(|sample| *sample > 0.2));
                assert!(clip.sound.iter().any(|sample| *sample < -0.2));
                Ok(Some("one".into()))
            }
            fn live(&self) -> bool {
                false
            }
        }
        let dir = tempfile::tempdir()?;
        let path = audio_path(dir.path(), 1);
        let key = store::fixture_key();
        let scope = save(&path, &key, 8000, 1, false)?;
        assert_eq!(transcribe(&path, scope, &key, &Probe, "en")?, "one");
        let scope = save(&path, &key, 16_000, 35, false)?;
        assert_eq!(
            transcribe(&path, scope, &key, &Counting::new(), "en")?,
            "one\ntwo"
        );
        let scope = save(&path, &key, 16_000, 1, true)?;
        assert_eq!(transcribe(&path, scope, &key, &Counting::new(), "en")?, "");
        Ok(())
    }
}
