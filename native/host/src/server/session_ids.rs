//! Session links, titles and saved tabs can outlive the local transcript.
//! Reserve the ID before spawning so neither a failed launch nor removing a
//! transcript lets a different CLI inherit those references after a restart.
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const BASE: u64 = 1 << 50;
const LIMIT: u64 = crate::cli::found::BASE;

pub(super) struct CliIds {
    path: PathBuf,
    last: u64,
}

impl CliIds {
    pub(super) fn new(root: &Path, existing: impl Iterator<Item = u64>) -> Self {
        Self {
            path: root.join("last-terminal-session-id"),
            last: existing
                .filter(|id| (BASE..LIMIT).contains(id))
                .max()
                .unwrap_or(BASE),
        }
    }

    // The host owns the data directory lock, and all launches (including
    // scheduled jobs) run under the same host mutex. A staged host can list
    // sessions without touching the counter.
    pub(super) fn reserve(&mut self) -> Result<u64> {
        match File::open(&self.path) {
            Ok(mut file) => {
                let mut bytes = [0; 8];
                ensure!(
                    file.metadata()?.len() == 8,
                    "Invalid terminal session counter"
                );
                file.read_exact(&mut bytes)?;
                let saved = u64::from_le_bytes(bytes);
                ensure!(
                    (BASE..LIMIT).contains(&saved),
                    "Invalid terminal session counter"
                );
                self.last = self.last.max(saved);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let next = self
            .last
            .checked_add(1)
            .filter(|id| *id < LIMIT)
            .context("No more terminal session IDs are available")?;
        let root = self.path.parent().context("Missing session directory")?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&next.to_le_bytes())?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        self.last = next;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_survive_removed_transcripts_and_incomplete_launches() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut first = CliIds::new(root.path(), [17, BASE + 2, LIMIT + 5].into_iter());
        assert!(!first.path.exists());
        assert_eq!(first.reserve()?, BASE + 3);
        assert_eq!(first.reserve()?, BASE + 4);
        // A restart with no transcripts should never reuse an ID.
        let mut restarted = CliIds::new(root.path(), std::iter::empty());
        assert_eq!(restarted.reserve()?, BASE + 5);
        // An older host may have written newer transcripts in the meantime.
        let mut upgraded = CliIds::new(root.path(), std::iter::once(BASE + 12));
        assert_eq!(upgraded.reserve()?, BASE + 13);
        Ok(())
    }

    #[test]
    fn invalid_counters_do_not_reset_ownership_or_enter_imported_ids() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ids = CliIds::new(root.path(), std::iter::empty());
        for invalid in [
            &[1u8][..],
            &0u64.to_le_bytes(),
            &(LIMIT - 1).to_le_bytes(),
            &LIMIT.to_le_bytes(),
        ] {
            std::fs::write(&ids.path, invalid)?;
            assert!(ids.reserve().is_err());
            assert_eq!(std::fs::read(&ids.path)?, invalid);
        }
        Ok(())
    }
}
