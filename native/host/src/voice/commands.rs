//! What the desktop window asks for: settings, words, history and dictation.
use super::Voice;
use super::dictation::{self, Dictation, Editor, Job};
use super::input::Inputs;
use super::speech::{Ears, Online};
use super::store::Key;
use anyhow::{Context, Result, ensure};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, SyncSender};
use togle_session::voice::{
    DictationStatus, SpeechPlace, VoiceCommand, VoiceReply, VoiceSettings, VoiceState,
};

const NOT_INSTALLED: &str =
    "Voice typing is heard by this computer's speech recognition. Set it up in Settings.";

pub struct Answer {
    pub reply: VoiceReply,
    /// A new dictation whose words should be cleaned up.
    pub cleanup: Option<Cleanup>,
}

pub struct Cleanup {
    pub spellings: Vec<String>,
    /// Takes the connection, or None when there is none.
    pub editor: SyncSender<Option<Editor>>,
}

impl Voice {
    /// `editor` names the connection that cleans up text.
    pub fn command(
        &mut self,
        client: u64,
        command: VoiceCommand,
        editor: Option<String>,
    ) -> Result<Answer> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs() as i64;
        let root = self.root.clone();
        let known = self.key.clone();
        let key = move |create| audio_key(&root, known.as_ref(), create);
        let mut cleanup = None;
        let reply = match command {
            VoiceCommand::Read => {
                let _ = self.keep.history(now, &key);
                VoiceReply::State(self.voice_state(editor)?)
            }
            VoiceCommand::Save(settings) => {
                self.keep.save(settings)?;
                VoiceReply::State(self.voice_state(editor)?)
            }
            VoiceCommand::Edit(edit) => {
                self.keep.edit(edit, &key)?;
                VoiceReply::State(self.voice_state(editor)?)
            }
            VoiceCommand::Install(get) => {
                self.install_speech(get)?;
                VoiceReply::State(self.voice_state(editor)?)
            }
            VoiceCommand::Microphones => VoiceReply::Microphones(self.inputs.microphones()),
            VoiceCommand::Warm => {
                if self.keep.settings().place == SpeechPlace::Computer
                    && let Some(local) = self.speech.local()?
                {
                    local.warm();
                }
                VoiceReply::Done
            }
            VoiceCommand::Dictate { id, picture } => {
                let clean_up = self.keep.settings().clean_up;
                cleanup = Some(self.dictate(client, id, picture, clean_up)?);
                VoiceReply::Dictation(self.dictation_status(client, id))
            }
            VoiceCommand::Finish { id } => {
                self.own_dictation(client, id, Dictation::finish);
                VoiceReply::Dictation(self.dictation_status(client, id))
            }
            VoiceCommand::AsHeard { id } => {
                self.own_dictation(client, id, Dictation::as_heard);
                VoiceReply::Dictation(self.dictation_status(client, id))
            }
            VoiceCommand::Cancel { id } => {
                self.own_dictation(client, id, Dictation::cancel);
                self.dictation
                    .take_if(|running| running.owner == client && running.id == id);
                VoiceReply::Done
            }
            VoiceCommand::Dictation { id } => {
                VoiceReply::Dictation(self.dictation_status(client, id))
            }
            VoiceCommand::Delivered(receipt) => {
                self.keep.delivered(receipt, now, &key)?;
                VoiceReply::Done
            }
            VoiceCommand::History => VoiceReply::History(self.keep.history(now, &key)?),
            VoiceCommand::Forget { id } => {
                self.keep.forget(id, now, &key)?;
                VoiceReply::Done
            }
        };
        Ok(Answer { reply, cleanup })
    }

    fn voice_state(&mut self, editor: Option<String>) -> Result<VoiceState> {
        let settings = self.keep.settings();
        let root = self.root.clone();
        let known = self.key.clone();
        Ok(VoiceState {
            vocabulary: self
                .keep
                .words(|create| audio_key(&root, known.as_ref(), create))?,
            speech: self.speech.state(&settings.language_code()),
            online: crate::geni::api::load(&self.root)
                .ok()
                .flatten()
                .map(|_| "OpenAI".into()),
            editor,
            setup: Some(self.speech_setup()),
            settings,
        })
    }

    /// What hears speech, as the person set it.
    pub(super) fn ears(&mut self) -> Result<Arc<dyn Ears>> {
        match self.keep.settings().place {
            SpeechPlace::Online => Ok(Arc::new(Online(self.root.clone()))),
            SpeechPlace::Computer => {
                let local = self.speech.local()?.context(NOT_INSTALLED)?;
                Ok(local)
            }
        }
    }

    pub(super) fn dictate(
        &mut self,
        client: u64,
        id: u64,
        picture: bool,
        clean_up: bool,
    ) -> Result<Cleanup> {
        ensure!(
            !self
                .dictation
                .as_ref()
                .is_some_and(|running| running.owner != client && running.active()),
            "Another window is using dictation"
        );
        let ears = self.ears()?;
        let root = self.root.clone();
        let known = self.key.clone();
        // Unreadable words must not stop someone from speaking.
        let vocabulary = self
            .keep
            .words(|create| audio_key(&root, known.as_ref(), create))
            .unwrap_or_default();
        let settings: VoiceSettings = self.keep.settings();
        let (send, editor) = mpsc::sync_channel(1);
        let cleanup = Cleanup {
            spellings: dictation::spellings(&vocabulary),
            editor: send,
        };
        let inputs: Arc<dyn Inputs> = self.inputs.clone();
        self.dictation = Some(Dictation::start(
            client,
            id,
            Job {
                inputs,
                ears,
                language: settings.language_code(),
                microphone: settings.microphone,
                vocabulary,
                clean_up,
                limit: (!picture).then_some(dictation::LIMIT),
            },
            editor,
        )?);
        Ok(cleanup)
    }

    fn own_dictation(&self, client: u64, id: u64, act: impl FnOnce(&Dictation)) {
        if let Some(running) = &self.dictation
            && running.owner == client
            && running.id == id
        {
            act(running);
        }
    }

    pub(super) fn dictation_status(&self, client: u64, id: u64) -> DictationStatus {
        let mut status = DictationStatus::gone(id);
        self.own_dictation(client, id, |running| status = running.status());
        status
    }
}

fn audio_key(root: &Path, known: Option<&Key>, create: bool) -> Result<Key> {
    match known {
        Some(key) => Ok(key.clone()),
        None => Key::load(root, create),
    }
}

#[cfg(test)]
mod tests {
    use super::super::input::fixture::Tape;
    use super::super::sound::tone;
    use super::super::store::fixture_key;
    use super::*;
    use togle_session::voice::{DictationPhase, SpeechState, VocabularyEdit};

    fn voice(root: &Path) -> Voice {
        let mut voice = Voice::new(root.into());
        voice.key = Some(fixture_key());
        voice.speech = super::super::speech::Speech::new(Some(root.join("speech")));
        voice.inputs = Arc::new(Tape::says(tone(30, 0.05).concat()));
        voice
    }

    fn ask(voice: &mut Voice, client: u64, command: VoiceCommand) -> Result<VoiceReply> {
        Ok(voice.command(client, command, None)?.reply)
    }

    #[test]
    fn dictation_without_speech_files_says_where_to_set_it_up() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let mut voice = voice(folder.path());
        let start = VoiceCommand::Dictate {
            id: 1,
            picture: false,
        };
        let error = ask(&mut voice, 1, start).unwrap_err().to_string();
        assert_eq!(error, NOT_INSTALLED);
        // The microphone was never opened.
        assert!(voice.dictation.is_none());
        let VoiceReply::State(state) = ask(&mut voice, 1, VoiceCommand::Read)? else {
            panic!("the state");
        };
        assert!(matches!(state.speech, SpeechState::Missing { bytes, .. } if bytes > 0));
        Ok(())
    }

    #[test]
    fn a_window_controls_only_its_own_dictation() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let mut voice = voice(folder.path());
        let online = VoiceSettings {
            place: SpeechPlace::Online,
            clean_up: false,
            ..VoiceSettings::default()
        };
        ask(&mut voice, 1, VoiceCommand::Save(online))?;
        let start = |id| VoiceCommand::Dictate { id, picture: false };
        ask(&mut voice, 1, start(7))?;
        assert!(ask(&mut voice, 2, start(8)).is_err());
        let other = ask(&mut voice, 2, VoiceCommand::Dictation { id: 7 })?;
        assert_eq!(other, VoiceReply::Dictation(DictationStatus::gone(7)));
        ask(&mut voice, 2, VoiceCommand::Cancel { id: 7 })?;
        assert!(voice.busy());
        // A new one of the same window replaces it.
        ask(&mut voice, 1, start(9))?;
        let VoiceReply::Dictation(status) = ask(&mut voice, 1, VoiceCommand::Dictation { id: 9 })?
        else {
            panic!("the status");
        };
        assert_ne!(status.phase, DictationPhase::Gone);
        ask(&mut voice, 1, VoiceCommand::Cancel { id: 9 })?;
        assert!(!voice.busy());
        ask(&mut voice, 1, start(10))?;
        voice.disconnect(1);
        assert!(!voice.busy());
        Ok(())
    }

    #[test]
    fn words_reach_the_recognizer_and_the_editor() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let mut voice = voice(folder.path());
        let edit = VocabularyEdit::Word {
            id: None,
            word: "Debezium".into(),
            heard_as: String::new(),
        };
        let VoiceReply::State(state) = ask(&mut voice, 1, VoiceCommand::Edit(edit))? else {
            panic!("the state");
        };
        assert_eq!(state.vocabulary.words[0].word, "Debezium");
        voice.keep.save(VoiceSettings {
            place: SpeechPlace::Online,
            ..VoiceSettings::default()
        })?;
        let start = VoiceCommand::Dictate {
            id: 1,
            picture: false,
        };
        let cleanup = voice.command(1, start, None)?.cleanup.unwrap();
        assert_eq!(cleanup.spellings, ["Debezium"]);
        Ok(())
    }
}
