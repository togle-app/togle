//! Budget only the empty notification. The original letter or team message
//! keeps its single delivery claim, even across a restart and a lost response.
use super::{BTreeSet, Book, Deserialize, Result, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub(super) struct Budget {
    count: u8,
    at: u64,
}

impl Budget {
    fn due(self, now: u64) -> bool {
        let wait = match self.count {
            1 => 60_000,
            2 => 180_000,
            _ => return false,
        };
        now.saturating_sub(self.at) >= wait || self.at.saturating_sub(now) > wait
    }
}

pub(crate) struct Reservation(Vec<(String, Option<Budget>)>);

impl Book {
    // IDs have separate "m:" (mail) and "t:" (team) namespaces.
    // A pre-upgrade signal or a manual pickup may have no timer. Give
    // that claim at most two more opportunities once the recipient is idle.
    pub(crate) fn reminder_due(&mut self, key: &str, now: u64) -> Result<bool> {
        Ok(self.rights()?.wakeups.get(key).is_none_or(|b| b.due(now)))
    }
    pub(crate) fn reminders_spent(&self, key: &str) -> bool {
        self.rights
            .as_ref()
            .and_then(|r| r.wakeups.get(key))
            .is_some_and(|b| b.count >= 3)
    }

    /// Persist before talking to the provider. Only a proven zero-write
    /// may return the budget. No records contain a request, a reply or a draft.
    pub(crate) fn reserve_reminders(
        &mut self,
        fresh: &[String],
        due: &[String],
        now: u64,
    ) -> Result<Reservation> {
        let mut rights = self.rights()?.clone();
        if rights.wakeups.len() >= 64 {
            let mut open: BTreeSet<String> = self
                .all()?
                .letters
                .iter()
                .filter(|k| k.needs_pickup())
                .map(|k| format!("m:{}", k.letter.id))
                .collect();
            open.extend(
                rights
                    .goals
                    .iter()
                    .filter(|g| g.stage.open())
                    .map(|g| format!("t:{}", g.id)),
            );
            rights.wakeups.retain(|k, _| open.contains(k));
        }
        let mut undo = Vec::new();
        for k in fresh {
            let old = rights
                .wakeups
                .insert(k.clone(), Budget { count: 1, at: now });
            undo.push((k.clone(), old));
        }
        for k in due {
            let old = rights.wakeups.get(k).copied();
            anyhow::ensure!(
                old.is_none_or(|b| b.due(now)),
                "Pickup has already been signalled."
            );
            rights.wakeups.insert(
                k.clone(),
                Budget {
                    count: old.map_or(2, |b| b.count + 1),
                    at: now,
                },
            );
            undo.push((k.clone(), old));
        }
        if !undo.is_empty() {
            self.keep_rights(rights)?;
        }
        Ok(Reservation(undo))
    }

    pub(crate) fn return_reminders(&mut self, reservation: Reservation) -> Result<()> {
        if reservation.0.is_empty() {
            return Ok(());
        }
        let mut rights = self.rights()?.clone();
        for (k, old) in reservation.0 {
            if let Some(b) = old {
                rights.wakeups.insert(k, b);
            } else {
                rights.wakeups.remove(&k);
            }
        }
        self.keep_rights(rights)
    }
}
