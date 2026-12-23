//! Unread badges are local presentation state. Store only numeric master
//! IDs and revisions. A read never touches the transcript or agent groups.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io,
    path::{Path, PathBuf},
};
use togle_session::Session;

const LIMIT: usize = 2000;
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ledger {
    version: u64,
    by_agent: BTreeMap<u64, u64>,
}

pub(super) struct Updates {
    ledger: Ledger,
    file: Option<PathBuf>,
}

impl Updates {
    pub fn open(root: &Path) -> Self {
        let file = root.join("agent-unread.json");
        let load = || -> io::Result<Ledger> {
            let read = match File::open(&file) {
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Ok(Ledger::default());
                }
                Err(error) => return Err(error),
            };
            if read.metadata()?.len() > 128 * 1024 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let ledger: Ledger = serde_json::from_reader(read)?;
            if ledger.by_agent.len() > LIMIT
                || ledger
                    .by_agent
                    .values()
                    .any(|v| *v == 0 || *v > ledger.version)
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(ledger)
        };
        match load() {
            Ok(ledger) => Self {
                file: Some(file),
                ledger,
            },
            // A preference error must not disable a terminal or replace
            // a file from a newer build.
            Err(_) => Self {
                file: None,
                ledger: Ledger::default(),
            },
        }
    }

    pub fn finished(&mut self, ids: impl Iterator<Item = u64>) {
        let mut changed = false;
        for id in ids {
            let Some(version) = self.ledger.version.checked_add(1) else {
                break;
            };
            self.ledger.version = version;
            self.ledger.by_agent.insert(id, version);
            changed = true;
        }
        if changed {
            while self.ledger.by_agent.len() > LIMIT {
                let oldest = *self
                    .ledger
                    .by_agent
                    .iter()
                    .min_by_key(|(_, version)| *version)
                    .unwrap()
                    .0;
                self.ledger.by_agent.remove(&oldest);
            }
            self.save();
        }
    }

    pub fn mark(&self, session: &mut Session) {
        if session.agent_item() && !session.ended && !session.working && session.waiting == 0 {
            session.new_turn = self.ledger.by_agent.get(&session.id).copied();
        }
    }

    pub fn seen(&mut self, id: u64, version: u64) {
        if self.ledger.by_agent.get(&id) == Some(&version) {
            self.ledger.by_agent.remove(&id);
            self.save();
        }
    }

    fn save(&self) {
        let Some(path) = self.file.as_deref() else {
            return;
        };
        let write = || -> io::Result<()> {
            let mut next = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
            serde_json::to_writer(&mut next, &self.ledger)?;
            next.as_file().sync_all()?;
            next.persist(path)?;
            Ok(())
        };
        // Keep the in-memory view available even with a read-only volume.
        let _ = write();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn agent(id: u64) -> Session {
        serde_json::from_value(serde_json::json!({"id":id,"pid":34,"folder":"Example","cli":{"id":"one","name":"Work","provider":"claude"}})).unwrap()
    }
    #[test]
    fn a_late_read_does_not_hide_another_turn_or_touch_a_matching_title() {
        let root = tempfile::tempdir().unwrap();
        let mut updates = Updates::open(root.path());
        let read = |updates: &Updates, id| {
            let mut session = agent(id);
            updates.mark(&mut session);
            session.new_turn
        };
        assert_eq!(read(&updates, 42), None);
        updates.finished([41, 42].into_iter());
        let first = read(&updates, 42).unwrap();
        updates.finished([42].into_iter());
        let second = read(&updates, 42).unwrap();
        updates.seen(42, first);
        let mut restored = Updates::open(root.path());
        assert_eq!(read(&restored, 42), Some(second));
        for mut session in [
            Session {
                working: true,
                ..agent(42)
            },
            Session {
                waiting: 1,
                ..agent(42)
            },
            Session {
                ended: true,
                ..agent(42)
            },
            Session {
                parent: Some(41),
                ..agent(42)
            },
            Session {
                background_job: Some(2),
                ..agent(42)
            },
        ] {
            restored.mark(&mut session);
            assert!(session.new_turn.is_none());
        }
        restored.seen(42, second);
        let restored = Updates::open(root.path());
        assert!(read(&restored, 42).is_none());
        assert!(read(&restored, 41).is_some());
    }

    #[test]
    fn unfamiliar_preferences_do_not_disable_the_live_badge_or_get_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("agent-unread.json");
        std::fs::write(&path, "future").unwrap();
        let mut updates = Updates::open(root.path());
        updates.finished([5].into_iter());
        let mut row = agent(5);
        updates.mark(&mut row);
        assert!(row.new_turn.is_some());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "future");
    }
}
