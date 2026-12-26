//! What the person chose for speech: settings in a plain file, their words
//! and the history sealed with this computer's audio key.
use super::store::{Key, Sealed};
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Serialize, de::DeserializeOwned};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use togle_session::voice::{MAX_TEXT, Receipt, Vocabulary, VocabularyEdit, VoiceSettings};

const SETTINGS: &str = "voice-settings.json";
const HISTORY_ENTRIES: usize = 50;
const HISTORY_SECONDS: i64 = 7 * 24 * 60 * 60;

pub struct Keep {
    root: PathBuf,
    settings: Option<VoiceSettings>,
    words: Option<Vocabulary>,
    history: Option<Vec<Receipt>>,
}

impl Keep {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            settings: None,
            words: None,
            history: None,
        }
    }

    pub fn settings(&mut self) -> VoiceSettings {
        self.settings
            .get_or_insert_with(|| {
                std::fs::read(self.root.join(SETTINGS))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .filter(VoiceSettings::valid)
                    .unwrap_or_default()
            })
            .clone()
    }

    pub fn save(&mut self, settings: VoiceSettings) -> Result<()> {
        ensure!(settings.valid(), "Those speech settings are not valid");
        write(&self.root.join(SETTINGS), &serde_json::to_vec(&settings)?)?;
        self.settings = Some(settings);
        Ok(())
    }

    /// `key` opens the credential store, so it is asked for only when there
    /// is something to read or write.
    pub fn words(&mut self, key: impl FnOnce(bool) -> Result<Key>) -> Result<Vocabulary> {
        if self.words.is_none() {
            let saved = read(&self.root, Sealed::Words, || key(false))?;
            self.words = Some(saved.unwrap_or_default());
        }
        Ok(self.words.clone().unwrap_or_default())
    }

    pub fn edit(&mut self, edit: VocabularyEdit, key: impl Fn(bool) -> Result<Key>) -> Result<()> {
        let words = self.words(&key)?.edited(edit).map_err(|why| anyhow!(why))?;
        seal(&self.root, Sealed::Words, &words, &key(true)?)?;
        self.words = Some(words);
        Ok(())
    }

    pub fn history(&mut self, now: i64, key: impl Fn(bool) -> Result<Key>) -> Result<Vec<Receipt>> {
        if self.history.is_none() {
            let saved = read(&self.root, Sealed::History, || key(false))?;
            self.history = Some(saved.unwrap_or_default());
        }
        let entries = self.history.clone().unwrap_or_default();
        let fresh: Vec<_> = entries
            .iter()
            .filter(|entry| entry.at > now - HISTORY_SECONDS)
            .take(HISTORY_ENTRIES)
            .cloned()
            .collect();
        if fresh.len() != entries.len() {
            self.save_history(fresh.clone(), &key)?;
        }
        Ok(fresh)
    }

    /// Adds a finished dictation, only while the person keeps a history.
    pub fn delivered(
        &mut self,
        receipt: Receipt,
        now: i64,
        key: impl Fn(bool) -> Result<Key>,
    ) -> Result<()> {
        let usable = !receipt.text.trim().is_empty()
            && receipt.text.len() <= MAX_TEXT
            && receipt.heard.len() <= MAX_TEXT
            && receipt.destination.len() <= 400;
        if !self.settings().keep_history || !usable {
            return Ok(());
        }
        let mut entries = self.history(now, &key)?;
        let id = entries.iter().map(|entry| entry.id).max().unwrap_or(0) + 1;
        entries.insert(0, Receipt { id, ..receipt });
        entries.truncate(HISTORY_ENTRIES);
        self.save_history(entries, &key)
    }

    /// None removes every entry.
    pub fn forget(
        &mut self,
        id: Option<u64>,
        now: i64,
        key: impl Fn(bool) -> Result<Key>,
    ) -> Result<()> {
        let mut entries = match id {
            Some(_) => self.history(now, &key)?,
            None => Vec::new(),
        };
        entries.retain(|entry| Some(entry.id) != id);
        self.save_history(entries, &key)
    }

    fn save_history(
        &mut self,
        entries: Vec<Receipt>,
        key: impl Fn(bool) -> Result<Key>,
    ) -> Result<()> {
        if entries.is_empty() {
            match std::fs::remove_file(Sealed::History.path(&self.root)) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        } else {
            seal(&self.root, Sealed::History, &entries, &key(true)?)?;
        }
        self.history = Some(entries);
        Ok(())
    }
}

fn read<T: DeserializeOwned>(
    root: &Path,
    what: Sealed,
    key: impl FnOnce() -> Result<Key>,
) -> Result<Option<T>> {
    let bytes = match std::fs::read(what.path(root)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let plain = key()?.open_all(what, &bytes)?;
    serde_json::from_slice(&plain)
        .map(Some)
        .with_context(|| format!("{} cannot be read", what.path(root).display()))
}

fn seal(root: &Path, what: Sealed, value: &impl Serialize, key: &Key) -> Result<()> {
    let plain = zeroize::Zeroizing::new(serde_json::to_vec(value)?);
    write(&what.path(root), &key.seal_all(what, &plain)?)
}

/// Replaces the file in one step, so a full disk never leaves half of it.
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().context("The data folder is missing")?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::store::fixture_key;
    use super::*;
    use togle_session::voice::SpeechPlace;

    fn key(_: bool) -> Result<Key> {
        Ok(fixture_key())
    }

    fn receipt(at: i64, text: &str) -> Receipt {
        Receipt {
            id: 0,
            at,
            heard: text.into(),
            text: text.into(),
            destination: "Notepad".into(),
            entered: true,
        }
    }

    #[test]
    fn choices_and_words_come_back_after_a_restart_and_words_are_sealed() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().to_path_buf();
        let mut keep = Keep::new(root.clone());
        assert_eq!(keep.settings().place, SpeechPlace::Computer);
        // Nothing saved yet: the credential store stays closed.
        let words = keep.words(|_| anyhow::bail!("not needed"))?;
        assert!(words.is_empty());
        let online = VoiceSettings {
            place: SpeechPlace::Online,
            language: "hr".into(),
            studio_for_meetings: true,
            ..VoiceSettings::default()
        };
        keep.save(online.clone())?;
        let word = VocabularyEdit::Word {
            id: None,
            word: "Debezium".into(),
            heard_as: "the bees yum".into(),
        };
        keep.edit(word.clone(), key)?;
        assert!(keep.edit(word, key).is_err());

        let mut again = Keep::new(root.clone());
        assert_eq!(again.settings(), online);
        assert_eq!(again.words(key)?.words[0].word, "Debezium");
        let sealed = std::fs::read(Sealed::Words.path(&root))?;
        let text = String::from_utf8_lossy(&sealed);
        assert!(!text.contains("Debezium"));
        assert!(Keep::new(root).words(|_| Key::temporary()).is_err());
        Ok(())
    }

    #[test]
    fn history_is_kept_only_when_chosen_and_for_a_week() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let mut keep = Keep::new(folder.path().into());
        let day = 24 * 60 * 60;
        keep.delivered(receipt(10 * day, "not kept"), 10 * day, key)?;
        assert!(keep.history(10 * day, key)?.is_empty());
        keep.save(VoiceSettings {
            keep_history: true,
            ..VoiceSettings::default()
        })?;
        for number in 0..60 {
            let text = format!("entry {number}");
            keep.delivered(receipt(10 * day + number, &text), 10 * day + number, key)?;
        }
        let entries = keep.history(10 * day + 60, key)?;
        assert_eq!(entries.len(), 50);
        assert_eq!(entries[0].text, "entry 59");
        keep.forget(Some(entries[0].id), 10 * day + 60, key)?;
        assert_eq!(keep.history(10 * day + 60, key)?[0].text, "entry 58");

        // A week later nothing is left, on disk as well.
        let mut later = Keep::new(folder.path().into());
        assert!(later.history(18 * day, key)?.is_empty());
        assert!(!Sealed::History.path(folder.path()).exists());
        Ok(())
    }
}
