//! Keep completed conversations out of the size-limited permissions record.
//! In memory the order never changes. A page becomes permanent only when
//! every entry is final. Pages are written before the index, so a failed or
//! interrupted save leaves the previous index (and its history) intact.
use super::{Kind, Record, Rights};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::path::Path;
use togle_session::teams::Goal;

const PAGE: usize = 16;

fn key(start: usize, rows: &[Goal]) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(start, rows))?)
    ))
}

impl Rights {
    pub(super) fn read_history(&mut self, root: &Path) -> Result<()> {
        if self.pages.is_empty() {
            return Ok(());
        }
        let mut live = std::mem::take(&mut self.goals).into_iter();
        for (&start, id) in &self.pages {
            ensure!(
                start.is_multiple_of(PAGE)
                    && id.len() == 64
                    && id.bytes().all(|b| b.is_ascii_hexdigit()),
                "Invalid team history index."
            );
            let gap = start
                .checked_sub(self.goals.len())
                .context("Overlapping team history.")?;
            ensure!(gap <= live.len(), "Missing team history.");
            self.goals.extend(live.by_ref().take(gap));
            let page = Record::new(root, Kind::TeamHistory, id)
                .read(|rows: &Vec<Goal>| {
                    ensure!(
                        rows.len() == PAGE
                            && rows.iter().all(|g| !g.stage.open())
                            && key(start, rows)? == *id,
                        "Invalid team history page."
                    );
                    Ok(())
                })?
                .context("Team history is incomplete. Restore the saved page before continuing.")?;
            self.goals.extend(page);
        }
        self.goals.extend(live);
        Ok(())
    }

    pub(super) fn write_index(&mut self, root: &Path) -> Result<()> {
        let record = Record::new(root, Kind::Rights, "");
        // Keep the previous format for small workspaces. Once a page is
        // required older hosts must stop rather than overwrite its index.
        if self.goals.len() < PAGE
            || (self.pages.is_empty()
                && self.goals.len() < 256
                && serde_json::to_vec(self)?.len() < 512 * 1024)
        {
            return record.write(self);
        }
        let all = std::mem::take(&mut self.goals);
        for (i, rows) in all.chunks(PAGE).enumerate() {
            let start = i * PAGE;
            if self.pages.contains_key(&start) {
                continue;
            }
            if rows.len() == PAGE && rows.iter().all(|g| !g.stage.open()) {
                let id = key(start, rows)?;
                Record::new(root, Kind::TeamHistory, &id).write(&rows)?;
                self.pages.insert(start, id);
                self.format = 2;
            } else {
                self.goals.extend_from_slice(rows);
            }
        }
        record.write(self)?;
        self.goals = all;
        Ok(())
    }
}
