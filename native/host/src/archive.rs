//! What grew out of its record: earlier runs of schedules, earlier turns of a
//! conversation, earlier activity. A record keeps its newest part in a file of
//! its own. Everything before that is here, one row each, so nothing that is
//! old has to be written again for something new.
//!
//! A row goes in before the record leaves it out. When the host ends between
//! the two, it stands in both places, and the next time replaces it here.
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

const FILE: &str = "history.db";
const FORMAT: i64 = 1;

/// One saved entry. `place` puts the entries of a shelf in order, and `id`
/// tells two of the same place apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub place: i64,
    pub id: String,
    pub body: Vec<u8>,
}

pub(crate) struct Archive {
    path: PathBuf,
    open: Mutex<Option<Connection>>,
}

impl Archive {
    /// Nothing is read or created before someone asks for it.
    pub fn new(root: &Path) -> Self {
        Self {
            path: root.join(FILE),
            open: Mutex::new(None),
        }
    }

    /// None as long as nothing was ever kept.
    fn read<T>(&self, work: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<Option<T>> {
        let mut open = self.connection();
        if open.is_none() && !self.path.try_exists()? {
            return Ok(None);
        }
        let db = connected(&mut open, &self.path)?;
        work(db).map(Some).context("Could not read older history.")
    }

    fn connection(&self) -> MutexGuard<'_, Option<Connection>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self, work: impl FnOnce(&Connection) -> rusqlite::Result<()>) -> Result<()> {
        let mut open = self.connection();
        let db = connected(&mut open, &self.path)?;
        let work = || -> rusqlite::Result<()> {
            let change = db.unchecked_transaction()?;
            work(&change)?;
            change.commit()
        };
        work().context("Could not save older history.")
    }

    /// Adds entries. All of them are on the disk when this returns.
    pub fn keep<'a>(&self, rows: impl IntoIterator<Item = (&'a str, Row)>) -> Result<()> {
        self.write(|db| {
            let mut add =
                db.prepare("INSERT INTO kept (shelf, place, id, body) VALUES (?1, ?2, ?3, ?4)")?;
            // The same entry can come back with another place.
            let mut remove = db.prepare("DELETE FROM kept WHERE shelf = ?1 AND id = ?2")?;
            for (shelf, row) in rows {
                remove.execute(params![shelf, row.id])?;
                add.execute(params![shelf, row.place, row.id, row.body])?;
            }
            Ok(())
        })
    }

    /// The newest entries of a shelf before this one, the newest first. They
    /// stop after `bytes`, but there is always one if one is left.
    pub fn page(
        &self,
        shelf: &str,
        before: Option<(i64, &str)>,
        most: usize,
        bytes: usize,
    ) -> Result<Vec<Row>> {
        let mut rows = Vec::new();
        let mut size = 0;
        self.each(shelf, before, |row| {
            size += row.body.len();
            if rows.len() == most || !rows.is_empty() && size > bytes {
                return ControlFlow::Break(());
            }
            rows.push(row);
            ControlFlow::Continue(())
        })?;
        Ok(rows)
    }

    /// Visits the entries of a shelf before this one, the newest first.
    pub fn each(
        &self,
        shelf: &str,
        before: Option<(i64, &str)>,
        mut visit: impl FnMut(Row) -> ControlFlow<()>,
    ) -> Result<()> {
        let (place, id) = before.unwrap_or((i64::MAX, "\u{10ffff}"));
        self.read(|db| {
            let mut find = db.prepare(
                "SELECT place, id, body FROM kept WHERE shelf = ?1 AND (place, id) < (?2, ?3) \
                 ORDER BY place DESC, id DESC",
            )?;
            let mut rows = find.query(params![shelf, place, id])?;
            while let Some(row) = rows.next()? {
                let row = Row {
                    place: row.get(0)?,
                    id: row.get(1)?,
                    body: row.get(2)?,
                };
                if visit(row).is_break() {
                    break;
                }
            }
            Ok(())
        })
        .map(Option::unwrap_or_default)
    }

    pub fn get(&self, shelf: &str, id: &str) -> Result<Option<Row>> {
        let found = self.read(|db| {
            db.prepare("SELECT place, body FROM kept WHERE shelf = ?1 AND id = ?2")?
                .query_row(params![shelf, id], |row| {
                    Ok(Row {
                        place: row.get(0)?,
                        id: id.to_owned(),
                        body: row.get(1)?,
                    })
                })
                .optional()
        })?;
        Ok(found.flatten())
    }

    /// How many entries each shelf has whose name starts like this.
    pub fn counts(&self, start: &str) -> Result<Vec<(String, u64)>> {
        let found = self.read(|db| {
            db.prepare(
                "SELECT shelf, COUNT(*) FROM kept WHERE shelf >= ?1 AND shelf < ?2 GROUP BY shelf",
            )?
            .query_map(params![start, after(start)], |row| {
                Ok((row.get(0)?, row.get::<_, i64>(1)?.unsigned_abs()))
            })?
            .collect()
        })?;
        Ok(found.unwrap_or_default())
    }

    /// Removes one entry, such as one that is part of its record again.
    #[cfg(any(feature = "geni-api", test))]
    pub fn take(&self, shelf: &str, id: &str) -> Result<()> {
        if self.get(shelf, id)?.is_none() {
            return Ok(());
        }
        self.write(|db| {
            db.execute(
                "DELETE FROM kept WHERE shelf = ?1 AND id = ?2",
                params![shelf, id],
            )?;
            Ok(())
        })
    }

    /// Removes every shelf whose name starts like this.
    pub fn forget_all(&self, start: &str) -> Result<()> {
        for (shelf, _) in self.counts(start)? {
            self.forget(&shelf)?;
        }
        Ok(())
    }

    /// Removes the entries of a shelf that do not stay, all of them or none.
    pub fn sift(&self, shelf: &str, stays: impl Fn(&Row) -> bool) -> Result<()> {
        let mut gone = Vec::new();
        self.each(shelf, None, |row| {
            if !stays(&row) {
                gone.push(row.id);
            }
            ControlFlow::Continue(())
        })?;
        if gone.is_empty() {
            return Ok(());
        }
        self.write(|db| {
            let mut remove = db.prepare("DELETE FROM kept WHERE shelf = ?1 AND id = ?2")?;
            for id in gone {
                remove.execute(params![shelf, id])?;
            }
            Ok(())
        })
    }

    /// Someone removed the record that this shelf belongs to.
    pub fn forget(&self, shelf: &str) -> Result<()> {
        if self.page(shelf, None, 1, 0)?.is_empty() {
            return Ok(());
        }
        self.write(|db| {
            db.execute("DELETE FROM kept WHERE shelf = ?1", params![shelf])?;
            Ok(())
        })
    }
}

/// The first text after everything that starts like this.
fn after(start: &str) -> String {
    format!("{start}\u{10ffff}")
}

fn connected<'a>(open: &'a mut Option<Connection>, path: &Path) -> Result<&'a Connection> {
    if open.is_none() {
        *open = Some(connect(path).context("Could not open older history.")?);
    }
    open.as_ref().context("Could not open older history.")
}

fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    // An answer that someone saw is on the disk, also after a power cut.
    db.pragma_update(None, "synchronous", "FULL")?;
    // What someone removes is gone from the file too.
    db.pragma_update(None, "secure_delete", "ON")?;
    let format: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    ensure!(format <= FORMAT, "Update Togle to open older history.");
    if format < FORMAT {
        db.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS kept (
                 shelf TEXT NOT NULL, place INTEGER NOT NULL, id TEXT NOT NULL,
                 body BLOB NOT NULL, PRIMARY KEY (shelf, place, id)
             ) WITHOUT ROWID;
             CREATE UNIQUE INDEX IF NOT EXISTS kept_id ON kept (shelf, id);
             PRAGMA user_version = 1;
             COMMIT;",
        )?;
    }
    Ok(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(place: i64, id: &str) -> Row {
        Row {
            place,
            id: id.into(),
            body: vec![b'x'; 100],
        }
    }

    #[test]
    fn older_entries_come_in_parts_and_stay_in_order_after_a_restart() -> Result<()> {
        let root = tempfile::tempdir()?;
        let archive = Archive::new(root.path());
        assert!(archive.page("a", None, 5, 1_000)?.is_empty());
        archive.forget("a")?;
        assert!(!root.path().join(FILE).exists());
        archive.keep((1..=7).map(|place| ("a", row(place, &place.to_string()))))?;
        archive.keep([("ab", row(3, "other")), ("a", row(3, "3b"))])?;
        // The same entry again, after a stop in the middle.
        archive.keep([("a", row(4, "4"))])?;
        drop(archive);
        let archive = Archive::new(root.path());
        let ids = |rows: Vec<Row>| rows.into_iter().map(|row| row.id).collect::<Vec<_>>();
        assert_eq!(ids(archive.page("a", None, 3, 1_000)?), ["7", "6", "5"]);
        let next = archive.page("a", Some((5, "5")), 3, 1_000)?;
        assert_eq!(ids(next), ["4", "3b", "3"]);
        // A large entry comes alone, and not never.
        assert_eq!(ids(archive.page("a", Some((3, "3b")), 9, 10)?), ["3"]);
        assert_eq!(archive.counts("a")?, [("a".into(), 8), ("ab".into(), 1)]);
        assert_eq!(archive.get("ab", "other")?, Some(row(3, "other")));
        archive.take("a", "7")?;
        assert!(archive.get("a", "7")?.is_none());
        archive.forget("a")?;
        assert_eq!(archive.counts("a")?, [("ab".into(), 1)]);
        Ok(())
    }
}
