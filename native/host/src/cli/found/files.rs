//! What earlier looks learned about the files of the agents. Each look still
//! lists every folder, so a new conversation shows up at once. But Windows
//! opens a file to tell its size, and an agent keeps thousands of them. So a
//! look asks only the files that can have changed.
use super::Stamp;
use std::{
    collections::HashMap,
    fs::DirEntry,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// While a program has a file open, its folder can show an old size. So every
/// file that changed this lately is asked.
const LATELY: Duration = Duration::from_secs(24 * 60 * 60);
/// Somebody can write twice before the clock of the disk goes on.
const SETTLED: Duration = Duration::from_secs(2);
/// More files than this are asked each time.
const MOST: usize = 20_000;
/// A longer index is read each time.
const LONGEST: u64 = 16 * 1024 * 1024;

/// The name of each conversation in the index of Codex.
pub(super) type Names = HashMap<String, String>;

struct Asked {
    look: u64,
    /// What the folder said about it then.
    listed: Option<Stamp>,
    stamp: Stamp,
}

struct Index {
    look: u64,
    stamp: Stamp,
    names: Names,
}

#[derive(Default)]
pub(super) struct Files {
    look: u64,
    began: Option<SystemTime>,
    asked: HashMap<PathBuf, Asked>,
    indexes: HashMap<PathBuf, Index>,
}

/// What the folder says. About the file behind a link it says nothing.
fn listed(entry: &DirEntry) -> Option<Stamp> {
    Stamp::of(&entry.metadata().ok()?)
}

/// Whether the last change was longer ago than this when the look began.
fn older(began: Option<SystemTime>, stamp: Stamp, than: Duration) -> bool {
    began
        .and_then(|began| began.duration_since(stamp.changed).ok())
        .is_some_and(|age| age > than)
}

impl Files {
    /// A look at the `whole` starts from nothing. It finds a change that no
    /// folder showed.
    pub fn begin(&mut self, whole: bool) {
        if whole {
            self.asked.clear();
            self.indexes.clear();
        }
        self.look += 1;
        self.began = Some(SystemTime::now());
    }

    /// Forgets the files that this look didn't meet.
    pub fn end(&mut self) {
        let look = self.look;
        self.asked.retain(|_, file| file.look == look);
        self.indexes.retain(|_, index| index.look == look);
    }

    /// The size and time of a file. `open` says that a program has it open
    /// now.
    pub fn stamp(&mut self, entry: &DirEntry, path: &Path, open: bool) -> Option<Stamp> {
        // Elsewhere the list tells no size, and asking opens nothing.
        if !cfg!(windows) {
            return super::stamp(path);
        }
        let (began, listed) = (self.began, listed(entry));
        if !open
            && let Some(now) = listed
            && let Some(file) = self.asked.get_mut(path)
            && (file.listed == listed || file.stamp == now)
            && older(began, now, LATELY)
            && older(began, file.stamp, LATELY)
        {
            file.look = self.look;
            return Some(file.stamp);
        }
        let stamp = super::stamp(path)?;
        if self.asked.len() < MOST || self.asked.contains_key(path) {
            let asked = Asked {
                look: self.look,
                listed,
                stamp,
            };
            self.asked.insert(path.to_owned(), asked);
        }
        Some(stamp)
    }

    /// What `read` finds in an index, until the file changes. It also says
    /// whether it read to the end. A part of an index isn't kept.
    pub fn names(&mut self, path: &Path, read: impl FnOnce(&Path) -> (Names, bool)) -> Names {
        let stamp = super::stamp(path);
        if let Some(index) = self.indexes.get_mut(path)
            && Some(index.stamp) == stamp
        {
            index.look = self.look;
            return index.names.clone();
        }
        self.indexes.remove(path);
        let (names, complete) = read(path);
        if complete
            && let Some(stamp) = stamp
            && stamp.size <= LONGEST
            && older(self.began, stamp, SETTLED)
        {
            let index = Index {
                look: self.look,
                stamp,
                names: names.clone(),
            };
            self.indexes.insert(path.to_owned(), index);
        }
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, fs};

    #[test]
    fn an_index_is_read_again_only_after_a_change() -> anyhow::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("index");
        // The test sets each time, so it doesn't matter how long a step takes.
        let now = SystemTime::now();
        let (earlier, later) = (now - LATELY / 2, now - LATELY / 4);
        let put = |text: &str, changed: SystemTime| -> anyhow::Result<()> {
            fs::write(&path, text)?;
            fs::File::options()
                .write(true)
                .open(&path)?
                .set_modified(changed)?;
            Ok(())
        };
        let (mut files, mut reads) = (Files::default(), 0);
        let complete = Cell::new(true);
        let mut names = |whole| {
            files.begin(whole);
            let names = files.names(&path, |path| {
                reads += 1;
                let text = fs::read_to_string(path).unwrap_or_default();
                (Names::from([("one".into(), text)]), complete.get())
            });
            files.end();
            (names["one"].clone(), reads)
        };
        assert_eq!(names(false), (String::new(), 1), "no file yet");
        put("Fence", now + LATELY)?;
        assert_eq!(names(false), ("Fence".into(), 2));
        assert_eq!(names(false), ("Fence".into(), 3), "it can still change");
        put("Fence", earlier)?;
        assert_eq!(names(false), ("Fence".into(), 4));
        assert_eq!(names(false), ("Fence".into(), 4));
        put("Shed!", later)?;
        assert_eq!(names(false), ("Shed!".into(), 5), "another time");
        put("A shed", later)?;
        assert_eq!(names(false), ("A shed".into(), 6), "another size");
        assert_eq!(names(false), ("A shed".into(), 6));
        assert_eq!(names(true), ("A shed".into(), 7), "the whole again");
        complete.set(false);
        put("Half a", earlier)?;
        assert_eq!(names(false), ("Half a".into(), 8), "only a part of it");
        complete.set(true);
        assert_eq!(names(false), ("Half a".into(), 9));
        assert_eq!(names(false), ("Half a".into(), 9));
        fs::remove_file(&path)?;
        assert_eq!(names(false), (String::new(), 10));
        Ok(())
    }
}
