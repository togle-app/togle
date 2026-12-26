//! Saved files that Togle can't read when it starts. A power loss or a full
//! disk can leave one. It gets another name and keeps what is in it. The host
//! goes on without it, and the window tells the person until they have seen it.
//!
//! A file that is whole and that this version doesn't understand can come from
//! a later version. It keeps its name.
use crate::save;
use anyhow::Result;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};
use togle_session::DamagedFile;

const LIST: &str = "damaged-files.json";
const SESSION: &str = "Session";
/// Another program can have a file open for a moment. So often all of them
/// together are looked at again.
const LOOKS: u32 = 20;

#[derive(Serialize, Deserialize)]
struct Entry {
    file: DamagedFile,
    /// Someone has read about it.
    #[serde(default)]
    seen: bool,
}

pub(crate) struct Damage {
    list: PathBuf,
    /// An update still checks this host, so every file keeps its name.
    staged: bool,
    looks: u32,
    /// These get another name once the host may change files.
    broken: Vec<(PathBuf, &'static str)>,
    /// The version before this one went on without these too.
    known: Vec<PathBuf>,
    entries: Vec<Entry>,
}

/// Whether this is a complete JSON file, of whatever version.
pub(crate) fn whole(text: &[u8]) -> bool {
    serde_json::from_slice::<IgnoredAny>(text).is_ok()
}

fn broken(file: &Path) -> bool {
    fs::read(file).is_ok_and(|text| !whole(&text))
}

/// The file is there and does not open.
fn locked(file: &Path) -> bool {
    File::open(file).is_err_and(|error| error.kind() != ErrorKind::NotFound)
}

fn moved(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default();
    name.to_string_lossy().contains(save::DAMAGED)
}

impl Damage {
    pub fn open(root: &Path, staged: bool) -> Self {
        let list = root.join(LIST);
        let entries = fs::read(&list).ok();
        let entries = entries.and_then(|text| serde_json::from_slice(&text).ok());
        let mut entries: Vec<Entry> = entries.unwrap_or_default();
        let known = entries.iter().map(|entry| entry.file.kept.clone());
        let known = known.collect();
        // This start looks again at the files that kept their name.
        entries.retain(|entry| {
            let file = &entry.file.kept;
            (entry.seen || moved(file)) && file.exists()
        });
        Self {
            list,
            staged,
            looks: LOOKS,
            broken: Vec::new(),
            known,
            entries,
        }
    }

    /// Reads the record of a session, which can come from any of these files.
    /// Nothing is a session that the host goes on without.
    pub fn read<T>(
        &mut self,
        files: &[PathBuf],
        read: impl Fn() -> Result<T>,
    ) -> Result<Option<T>> {
        loop {
            let error = match read() {
                Ok(found) => return Ok(Some(found)),
                Err(error) => error,
            };
            if self.looks > 0 && files.iter().any(|file| locked(file)) {
                self.looks -= 1;
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            // Another file of this session got another name before.
            let Some(first) = files.iter().find(|file| file.exists()) else {
                return Ok(None);
            };
            eprintln!("Togle could not read {}. {error:#}", first.display());
            let found: Vec<_> = files.iter().filter(|file| broken(file)).collect();
            if found.is_empty() {
                if !self.staged {
                    self.tell(first.clone(), SESSION);
                } else if !self.known.contains(first) {
                    // The version before this one may understand it, so the
                    // update goes back to that version.
                    return Err(error);
                }
                return Ok(None);
            }
            if self.staged {
                let found = found.into_iter().cloned();
                self.broken.extend(found.map(|file| (file, SESSION)));
                return Ok(None);
            }
            for file in found {
                let Ok(kept) = save::set_aside(file) else {
                    self.tell(file.clone(), SESSION);
                    return Ok(None);
                };
                self.tell(kept, SESSION);
            }
            if files.iter().all(|file| !file.exists()) {
                return Ok(None);
            }
        }
    }

    /// Looks at a file that something else reads next.
    pub fn check(&mut self, file: PathBuf, what: &'static str) {
        if broken(&file) {
            self.broken.push((file, what));
        }
    }

    /// The host may change its files from now on.
    pub fn settle(&mut self) {
        self.staged = false;
        for (file, what) in std::mem::take(&mut self.broken) {
            let kept = save::set_aside(&file).unwrap_or(file);
            self.tell(kept, what);
        }
    }

    /// Files that already have another name.
    pub fn add(&mut self, files: Vec<DamagedFile>) {
        if !files.is_empty() {
            let new = files.into_iter().map(|file| Entry { file, seen: false });
            self.entries.extend(new);
            let _ = self.save();
        }
    }

    /// What came before this start. Each of them counts once.
    pub fn also(&mut self, files: Vec<DamagedFile>) {
        for file in files {
            self.tell(file.kept, &file.what);
        }
    }

    fn tell(&mut self, kept: PathBuf, what: &str) {
        if self.entries.iter().all(|entry| entry.file.kept != kept) {
            let what = what.to_owned();
            self.add(vec![DamagedFile { what, kept }]);
        }
    }

    /// What nobody has read about yet.
    pub fn news(&self) -> Vec<DamagedFile> {
        let news = self.entries.iter().filter(|entry| !entry.seen);
        news.map(|entry| entry.file.clone()).collect()
    }

    pub fn seen(&mut self) -> Result<()> {
        for entry in &mut self.entries {
            entry.seen = true;
        }
        self.save()
    }

    fn save(&self) -> Result<()> {
        save::bytes(&self.list, serde_json::to_vec(&self.entries)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    fn number(file: &Path) -> Result<u32> {
        serde_json::from_slice(&fs::read(file)?).context("Not a number")
    }

    fn kept(damage: &Damage) -> Vec<PathBuf> {
        damage.news().into_iter().map(|file| file.kept).collect()
    }

    #[test]
    fn a_damaged_record_moves_aside_and_an_earlier_one_takes_its_place() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (new, old) = (root.path().join("new/7.json"), root.path().join("7.json"));
        fs::create_dir(root.path().join("new"))?;
        fs::write(&new, [0; 40])?;
        fs::write(&old, "7")?;
        let files = [new.clone(), old.clone()];
        let read = || number(files.iter().find(|file| file.exists()).context("Gone")?);
        let mut damage = Damage::open(root.path(), false);
        assert_eq!(damage.read(&files, read)?, Some(7));
        let aside = root.path().join("new/7.json.damaged");
        assert_eq!(kept(&damage), std::slice::from_ref(&aside));
        assert_eq!(fs::read(&aside)?, [0; 40]);

        fs::write(&old, "")?;
        assert_eq!(damage.read(&files, read)?, None);
        assert!(!old.exists() && kept(&damage).len() == 2);
        // The next start says so again, until someone has seen it.
        let mut damage = Damage::open(root.path(), false);
        assert_eq!(kept(&damage).len(), 2);
        damage.seen()?;
        assert!(damage.news().is_empty());
        assert!(Damage::open(root.path(), false).news().is_empty());
        Ok(())
    }

    #[test]
    fn a_whole_record_of_another_version_keeps_its_name() -> Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("7.json");
        fs::write(&file, r#"{"later":true}"#)?;
        let files = [file.clone()];
        // An update goes back to the version that may understand it.
        let staged = || Damage::open(root.path(), true).read(&files, || number(&file));
        assert!(staged().is_err());
        assert!(!root.path().join(LIST).exists());

        let mut damage = Damage::open(root.path(), false);
        assert_eq!(damage.read(&files, || number(&file))?, None);
        assert_eq!(kept(&damage), files);
        damage.seen()?;
        // The person hears about it once, and not at every start.
        let mut damage = Damage::open(root.path(), false);
        assert_eq!(damage.read(&files, || number(&file))?, None);
        assert!(damage.news().is_empty() && file.exists());
        // The version before this one did not understand it either.
        assert_eq!(staged()?, None);
        Ok(())
    }

    #[test]
    fn a_host_that_an_update_checks_changes_no_file() -> Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("7.json");
        fs::write(&file, "{")?;
        let mut damage = Damage::open(root.path(), true);
        assert_eq!(
            damage.read(std::slice::from_ref(&file), || number(&file))?,
            None
        );
        assert!(damage.news().is_empty());
        assert_eq!(fs::read_dir(root.path())?.count(), 1);
        damage.settle();
        assert_eq!(kept(&damage), [root.path().join("7.json.damaged")]);
        assert!(!file.exists());
        Ok(())
    }
}
