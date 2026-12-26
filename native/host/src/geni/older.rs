//! What is too old for a record of Geni moves here, one sealed entry each. A
//! record keeps its newest part, so it stays small however long someone uses
//! it.
use super::storage;
use crate::archive::{Archive, Row};
use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub(super) struct Older {
    root: PathBuf,
    archive: Archive,
}

fn name(shelf: &str, id: &str) -> String {
    format!("{shelf}/{id}")
}

impl Older {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            archive: Archive::new(root),
        }
    }

    /// Adds entries after the ones that the shelf has. They are on the disk
    /// when this returns.
    pub fn keep<'a, T: Serialize + 'a>(
        &self,
        shelf: &str,
        entries: impl IntoIterator<Item = (String, &'a T)>,
    ) -> Result<()> {
        let mut entries = entries.into_iter().peekable();
        if entries.peek().is_none() {
            return Ok(());
        }
        let last = self.archive.page(shelf, None, 1, 0)?;
        let first = last.first().map_or(0, |row| row.place) + 1;
        let sealer = storage::sealer(&self.root, true)?;
        let mut rows = Vec::new();
        for (place, (id, entry)) in (first..).zip(entries) {
            let text = Zeroizing::new(serde_json::to_vec(entry)?);
            let body = sealer.seal_entry(&name(shelf, &id), &text)?;
            rows.push((shelf, Row { place, id, body }));
        }
        self.archive.keep(rows)
    }

    fn open<T: DeserializeOwned>(&self, shelf: &str, row: &Row) -> Result<T> {
        let sealer = storage::sealer(&self.root, false)?;
        let text = sealer.open_entry(&name(shelf, &row.id), &row.body)?;
        serde_json::from_slice(&text).context("Could not read older history.")
    }

    /// The newest entries before this one, the newest first, and whether
    /// there are more. Without an entry of this name it starts with the last.
    pub fn page<T: DeserializeOwned>(
        &self,
        shelf: &str,
        before: Option<&str>,
        most: usize,
        bytes: usize,
    ) -> Result<(Vec<T>, bool)> {
        let before = before.map(|id| self.archive.get(shelf, id)).transpose()?;
        let before = before.flatten();
        let before = before.as_ref().map(|row| (row.place, row.id.as_str()));
        let rows = self.archive.page(shelf, before, most, bytes)?;
        let more = match rows.last() {
            Some(row) => {
                let before = Some((row.place, row.id.as_str()));
                !self.archive.page(shelf, before, 1, 0)?.is_empty()
            }
            None => false,
        };
        let rows = rows.iter().map(|row| self.open(shelf, row));
        Ok((rows.collect::<Result<_>>()?, more))
    }

    pub fn get<T: DeserializeOwned>(&self, shelf: &str, id: &str) -> Result<Option<T>> {
        let row = self.archive.get(shelf, id)?;
        row.map(|row| self.open(shelf, &row)).transpose()
    }

    pub fn has(&self, shelf: &str) -> bool {
        self.archive
            .page(shelf, None, 1, 0)
            .is_ok_and(|rows| !rows.is_empty())
    }

    pub fn count(&self, shelf: &str) -> u64 {
        let counts = self.archive.counts(shelf).unwrap_or_default();
        let mut counts = counts.into_iter();
        counts
            .find(|(name, _)| name == shelf)
            .map_or(0, |(_, count)| count)
    }

    pub fn take(&self, shelf: &str, id: &str) -> Result<()> {
        self.archive.take(shelf, id)
    }

    /// Someone removed what these shelves belong to.
    pub fn forget(&self, start: &str) -> Result<()> {
        self.archive.forget_all(start)
    }
}
