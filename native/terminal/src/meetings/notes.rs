//! Private notes about meetings. They stay in a file of this computer, and
//! neither Geni nor a paired computer gets them.
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};

/// How long someone can type before the notes are written.
const PAUSE: Duration = Duration::from_millis(600);
/// More than anyone types in a meeting.
const MOST: usize = 40_000;

#[derive(Default)]
pub(super) struct Notes {
    file: Option<PathBuf>,
    all: Option<BTreeMap<u64, String>>,
    changed: Option<Instant>,
    /// They could not be written the last time.
    pub failed: bool,
}

fn file() -> Option<PathBuf> {
    let home = togle_native_host::dev_home().ok()?;
    Some(home.join("desktop-meeting-notes.json"))
}

impl Notes {
    fn all(&mut self) -> &mut BTreeMap<u64, String> {
        self.all.get_or_insert_with(|| {
            self.file = file();
            let kept = self.file.as_ref().and_then(|file| std::fs::read(file).ok());
            kept.and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default()
        })
    }

    /// The notes about a meeting, or an empty text.
    pub fn of(&mut self, meeting: u64) -> &str {
        self.all().get(&meeting).map_or("", String::as_str)
    }

    pub fn write(&mut self, meeting: u64, text: &str) {
        if self.of(meeting) == text {
            return;
        }
        let text: String = text.chars().take(MOST).collect();
        if text.trim().is_empty() {
            self.all().remove(&meeting);
        } else {
            self.all().insert(meeting, text);
        }
        self.changed = Some(Instant::now());
    }

    /// Something is not in the file yet.
    pub fn waits(&self) -> bool {
        self.changed.is_some()
    }

    /// Writes them after a pause, or at once when the window goes away.
    /// Returns when to come back.
    pub fn settle(&mut self, now: bool) -> Option<Duration> {
        let waited = self.changed?.elapsed();
        if !now && waited < PAUSE {
            return Some(PAUSE - waited);
        }
        self.changed = None;
        self.failed = !self.save();
        None
    }

    fn save(&mut self) -> bool {
        let Some(file) = self.file.clone() else {
            return false;
        };
        let all = self.all().clone();
        let write = || -> anyhow::Result<()> {
            let folder = file.parent().unwrap_or(&file).to_owned();
            std::fs::create_dir_all(&folder)?;
            let mut temp = tempfile::NamedTempFile::new_in(folder)?;
            serde_json::to_writer(temp.as_file_mut(), &all)?;
            temp.persist(&file)?;
            Ok(())
        };
        write().is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_belong_to_one_meeting_and_an_empty_text_leaves_nothing() {
        let mut notes = Notes {
            all: Some(BTreeMap::new()),
            ..Notes::default()
        };
        notes.write(7, "Ask Leo about Tokyo");
        assert!(notes.waits());
        assert_eq!(notes.of(7), "Ask Leo about Tokyo");
        assert_eq!(notes.of(8), "");
        // They wait until someone pauses.
        assert!(notes.settle(false).is_some() && notes.waits());
        notes.changed = None;
        notes.write(7, "Ask Leo about Tokyo");
        assert!(!notes.waits());
        notes.write(7, "  ");
        assert_eq!(notes.of(7), "");
        assert!(notes.all.as_ref().is_some_and(BTreeMap::is_empty));
    }
}
