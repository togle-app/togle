//! What Geni keeps between two starts: one file per kind and account, sealed with the device key. Earlier versions
//! wrote the same records as plain JSON. Those are read once, sealed, and removed when the sealed copy reads back.
use crate::vault::{Sealer, Vault};
use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

mod takeover;
pub(super) use takeover::{Kept, Takeover};

pub(super) const LOCKED: &str =
    "Couldn’t open Geni’s encrypted storage. Check the system keychain and restart Togle.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Name,
    Model,
    Memory,
    Skills,
    Goal,
    Checks,
    Connections,
    /// Agent sessions that lead others.
    Teams,
    /// What one of them asked and sent.
    Talk,
    /// Which sessions work together.
    Rights,
    /// Immutable, sealed pages of completed team requests.
    TeamHistory,
    /// What they wrote to each other.
    Letters,
}

/// What a kind is called in its file, in a sentence and in earlier versions, and how large it may get.
struct Shape {
    file: &'static str,
    words: &'static str,
    plain: Option<&'static str>,
    limit: usize,
}

impl Kind {
    const fn shape(self) -> Shape {
        const KB: usize = 1024;
        let (file, words, plain, limit) = match self {
            Self::Connections => {
                return Shape {
                    file: "connections",
                    words: "the AI connections",
                    plain: None,
                    limit: 128 * KB,
                };
            }
            Self::Teams => {
                return Shape {
                    file: "sessions",
                    words: "the Geni sessions",
                    plain: None,
                    limit: 32 * 1024 * KB,
                };
            }
            Self::Talk => {
                return Shape {
                    file: "talk",
                    words: "the messages of this Geni session",
                    plain: None,
                    limit: 4096 * KB,
                };
            }
            Self::Rights => {
                return Shape {
                    file: "partners",
                    words: "the rights between sessions",
                    plain: None,
                    limit: 1024 * KB,
                };
            }
            Self::TeamHistory => {
                return Shape {
                    file: "team-history",
                    words: "team history",
                    plain: None,
                    limit: 16 * 1024 * KB,
                };
            }
            Self::Letters => {
                return Shape {
                    file: "letters",
                    words: "the messages between sessions",
                    plain: None,
                    limit: 8192 * KB,
                };
            }
            Self::Name => ("name", "the assistant name", "geni-assistants/", 2 * KB),
            Self::Model => (
                "model",
                "the chat model setting",
                "geni-chat-models/",
                2 * KB,
            ),
            Self::Memory => ("memory", "the assistant memory", "geni-memory/", 128 * KB),
            Self::Skills => ("skills", "the skill library", "geni-skills", 1024 * KB),
            Self::Goal => ("goal", "the saved goal", "geni-goal-", 256 * KB),
            Self::Checks => (
                "checks",
                "the saved automatic tasks",
                "geni-checks-",
                64 * KB,
            ),
        };
        Shape {
            file,
            words,
            plain: Some(plain),
            limit,
        }
    }
}

/// One saved record. An account's record carries the digest of that account in its name.
#[derive(Clone, Debug)]
pub(super) struct Record {
    root: PathBuf,
    kind: Kind,
    owner: String,
}

/// The key of a folder, or since when the system refuses one.
type Key = Result<Sealer, Instant>;

/// One lookup per folder. The system's store can be slow and Geni reads its records several times a second.
static KEYS: LazyLock<Mutex<BTreeMap<PathBuf, Key>>> = LazyLock::new(Mutex::default);
const AGAIN: Duration = Duration::from_secs(20);

pub(super) fn sealer(root: &Path, create: bool) -> Result<Sealer> {
    let mut keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    match keys.get(root) {
        Some(Ok(key)) => return Ok(key.clone()),
        Some(Err(refused)) if refused.elapsed() < AGAIN => anyhow::bail!(LOCKED),
        _ => {}
    }
    let key = Vault::new(root)?.sealer(create).context(LOCKED);
    match &key {
        Ok(key) => {
            keys.insert(root.to_owned(), Ok(key.clone()));
        }
        // A read never makes a key, so its failure says nothing about the next save.
        Err(_) if create => {
            keys.insert(root.to_owned(), Err(Instant::now()));
        }
        Err(_) => {}
    }
    key
}

impl Record {
    pub fn new(root: &Path, kind: Kind, owner: &str) -> Self {
        Self {
            root: root.to_owned(),
            kind,
            owner: owner.to_owned(),
        }
    }

    /// The file's name is part of its seal, so one account's record can never stand in for another's.
    fn name(&self) -> String {
        let dash = if self.owner.is_empty() { "" } else { "-" };
        format!("geni-{}{dash}{}", self.kind.shape().file, self.owner)
    }

    pub fn path(&self) -> PathBuf {
        self.root.join(format!("{}.sealed", self.name()))
    }

    fn plain_path(&self) -> Option<PathBuf> {
        let start = self.kind.shape().plain?;
        Some(self.root.join(format!("{start}{}.json", self.owner)))
    }

    fn unreadable(&self) -> String {
        format!("Could not read {}.", self.kind.shape().words)
    }

    /// The reason never quotes what the record holds.
    fn parse<T: DeserializeOwned>(
        &self,
        text: &[u8],
        check: impl Fn(&T) -> Result<()>,
    ) -> Result<T> {
        serde_json::from_slice(text)
            .map_err(|_| anyhow::anyhow!("Damaged"))
            .and_then(|value| check(&value).map(|()| value))
            .with_context(|| self.unreadable())
    }

    pub fn read<T: DeserializeOwned>(&self, check: impl Fn(&T) -> Result<()>) -> Result<Option<T>> {
        let text = self.sealed()?;
        text.map(|text| self.parse(&text, check)).transpose()
    }

    /// Reads a record that earlier versions kept as plain JSON. That file is sealed and then removed.
    ///
    /// An earlier version can run once more after that. It starts from nothing and writes a new plain file. `join` adds
    /// this to the sealed record, and adding it twice changes nothing. It returns false when there is no room for
    /// both. Then both files stay as they are.
    pub fn adopt<T: Serialize + DeserializeOwned>(
        &self,
        check: impl Fn(&T) -> Result<()>,
        join: impl FnOnce(&mut T, T) -> bool,
    ) -> Result<Option<T>> {
        let Some(text) = self.sealed()? else {
            let plain = self.plain().with_context(|| self.unreadable());
            let Some(text) = plain.inspect_err(|_| self.keeps_plain(Kept::Unreadable))? else {
                return Ok(None);
            };
            let value = self.parse(&text, check);
            let value = value.inspect_err(|_| self.keeps_plain(Kept::Unreadable))?;
            // Without a device key the record keeps working from its old file.
            if self.sealed_as(&text) {
                self.remove_plain(&text);
            } else {
                self.keeps_plain(Kept::NotSealed);
            }
            return Ok(Some(value));
        };
        match self.plain() {
            Ok(None) => {}
            // The last start ended between the two steps.
            Ok(Some(later)) if *later == *text => {
                let value = self.parse(&text, check)?;
                self.remove_plain(&later);
                return Ok(Some(value));
            }
            Err(_) => self.keeps_plain(Kept::Unreadable),
            Ok(Some(plain)) => match self.parse(&plain, &check) {
                Err(_) => self.keeps_plain(Kept::Unreadable),
                Ok(later) => {
                    let mut value = self.parse(&text, &check)?;
                    let fits = join(&mut value, later) && check(&value).is_ok();
                    let joined = Zeroizing::new(serde_json::to_vec(&value)?);
                    if !fits || joined.len() > self.kind.shape().limit {
                        self.keeps_plain(Kept::NoRoom);
                    } else if self.sealed_as(&joined) {
                        self.remove_plain(&plain);
                        return Ok(Some(value));
                    } else {
                        self.keeps_plain(Kept::NotSealed);
                    }
                }
            },
        }
        self.parse(&text, check).map(Some)
    }

    /// Whether the sealed copy holds these words and can be read again.
    fn sealed_as(&self, text: &[u8]) -> bool {
        self.seal(text).is_ok()
            && self
                .sealed()
                .is_ok_and(|kept| kept.is_some_and(|kept| *kept == *text))
    }

    pub fn write(&self, value: &impl Serialize) -> Result<()> {
        let text = Zeroizing::new(serde_json::to_vec(value)?);
        let Shape { words, limit, .. } = self.kind.shape();
        ensure!(
            text.len() <= limit,
            "Could not save {words}. It is too large."
        );
        // Only adopt() knows which older bytes it has verified. An edit must
        // never delete a file that arrived after the record was opened.
        if !self.path().try_exists()? {
            ensure!(self.plain()?.is_none(), LOCKED);
        }
        self.seal(&text)
    }

    fn sealed(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let path = self.path();
        if !path.try_exists()? {
            return Ok(None);
        }
        sealer(&self.root, false)?
            .read(&path, &self.name(), self.kind.shape().limit)
            .with_context(|| self.unreadable())
    }

    fn seal(&self, text: &[u8]) -> Result<()> {
        sealer(&self.root, true)?
            .write(&self.path(), &self.name(), text)
            .with_context(|| format!("Could not save {}.", self.kind.shape().words))
    }

    fn plain(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let Some(path) = self.plain_path() else {
            return Ok(None);
        };
        let data = match path.symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            data => data?,
        };
        let folder = path
            .parent()
            .context("Missing folder")?
            .symlink_metadata()?;
        ensure!(
            data.is_file() && folder.is_dir(),
            "Not a file of Geni's own"
        );
        ensure!(data.len() <= self.kind.shape().limit as u64, "Too large");
        Ok(Some(Zeroizing::new(std::fs::read(path)?)))
    }

    fn remove_plain(&self, adopted: &[u8]) {
        let Some(path) = self.plain_path() else {
            return;
        };
        // Another version can write to this same folder during migration.
        // If it did, leave its latest bytes for the next merge.
        match self.plain() {
            Ok(None) => return self.settled(),
            Ok(Some(now)) if now.as_slice() == adopted => {}
            Ok(Some(_)) => return self.keeps_plain(Kept::Changed),
            Err(_) => return self.keeps_plain(Kept::Unreadable),
        }
        if std::fs::remove_file(&path).is_err() {
            return self.keeps_plain(Kept::NotRemoved);
        }
        if let Some(folder) = path.parent().filter(|folder| **folder != self.root) {
            // Only an empty folder goes.
            let _ = std::fs::remove_dir(folder);
        }
        self.settled();
    }

    pub fn keeps_plain(&self, reason: Kept) {
        takeover::kept(self, reason);
    }

    pub fn settled(&self) {
        takeover::settled(self);
    }
}

/// An earlier version gave the same account another owner. Its plain files go to the right one and never replace any.
pub(super) fn hand_over(root: &Path, from: &str, to: &str) {
    for kind in [
        Kind::Name,
        Kind::Model,
        Kind::Memory,
        Kind::Goal,
        Kind::Checks,
    ] {
        let [from, to] = [from, to].map(|owner| Record::new(root, kind, owner).plain_path());
        if let (Some(from), Some(to)) = (from, to)
            && !to.exists()
        {
            let _ = std::fs::rename(from, to);
        }
    }
}

/// The accounts with a record of this kind, also in a file of an earlier version.
pub(super) fn owners(root: &Path, kind: Kind) -> BTreeSet<String> {
    let sealed = format!("geni-{}-", kind.shape().file);
    let mut owners = owners_in(root, &sealed, ".sealed");
    owners.extend(plain_owners(root, kind));
    owners
}

/// The accounts whose record of this kind still is a plain file.
fn plain_owners(root: &Path, kind: Kind) -> BTreeSet<String> {
    let Some(plain) = kind.shape().plain else {
        return BTreeSet::new();
    };
    match plain.rsplit_once('/') {
        Some((folder, start)) => owners_in(&root.join(folder), start, ".json"),
        None => owners_in(root, plain, ".json"),
    }
}

fn owners_in(folder: &Path, start: &str, end: &str) -> BTreeSet<String> {
    let own = folder.symlink_metadata().is_ok_and(|data| data.is_dir());
    let entries = own.then(|| std::fs::read_dir(folder).ok()).flatten();
    entries
        .into_iter()
        .flat_map(|entries| entries.flatten())
        .filter_map(|entry| {
            let name = entry.file_name();
            let owner = name.to_str()?.strip_prefix(start)?.strip_suffix(end)?;
            // The skills belong to no account.
            (owner.is_empty() || owner.len() == 64 && owner.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| owner.to_owned())
        })
        .collect()
}

/// What a record holds, for tests that look for words which must not be there.
#[cfg(test)]
pub(super) fn words(record: &Record) -> String {
    let saved = record.sealed().unwrap().unwrap_or_default();
    String::from_utf8(saved.to_vec()).unwrap()
}

#[cfg(test)]
pub(super) fn forget_key(root: &Path) -> Result<()> {
    restart(root);
    Vault::new(root)?.remove_test_key()
}

/// The next read asks the system for the key again, as after a start.
#[cfg(test)]
fn restart(root: &Path) {
    KEYS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(root);
}

/// What the system's store refuses from the next start on.
#[cfg(test)]
pub(super) fn refuse(root: &Path, what: Option<crate::vault::Refused>) -> Result<()> {
    restart(root);
    Vault::new(root)?.refuse_test_keys(what);
    Ok(())
}

#[cfg(test)]
mod older;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn any(_: &Vec<String>) -> Result<()> {
        Ok(())
    }

    /// There is room for two entries.
    fn join(kept: &mut Vec<String>, later: Vec<String>) -> bool {
        kept.extend(later);
        kept.len() <= 2
    }

    fn files(root: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_record_is_sealed_for_its_own_account_and_kind() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (one, two) = ("a".repeat(64), "b".repeat(64));
        let record = Record::new(root.path(), Kind::Memory, &one);
        assert!(record.read(any)?.is_none());
        assert!(files(root.path()).is_empty(), "a read creates nothing");
        record.write(&["PRIVATE words"])?;
        assert_eq!(record.read(any)?, Some(vec!["PRIVATE words".to_owned()]));
        let bytes = fs::read(record.path())?;
        assert!(!String::from_utf8_lossy(&bytes).contains("PRIVATE"));
        let other_computer = Sealer::fixture();
        let limit = Kind::Memory.shape().limit;
        assert!(
            other_computer
                .read(&record.path(), &record.name(), limit)
                .is_err()
        );
        // Another account or kind refuses the same bytes.
        for other in [
            Record::new(root.path(), Kind::Memory, &two),
            Record::new(root.path(), Kind::Goal, &one),
        ] {
            fs::write(other.path(), &bytes)?;
            let error = other.read(any).unwrap_err().to_string();
            assert!(error.starts_with("Could not read"), "{error}");
        }
        assert_eq!(owners(root.path(), Kind::Memory), [one, two].into());
        assert!(record.write(&["x".repeat(128 * 1024)]).is_err());
        assert_eq!(record.read(any)?.unwrap().len(), 1);
        Ok(())
    }

    #[test]
    fn a_plain_record_is_sealed_once_and_a_refused_one_stays() -> Result<()> {
        let root = tempfile::tempdir()?;
        let owner = "c".repeat(64);
        let folder = root.path().join("geni-memory");
        fs::create_dir(&folder)?;
        let plain = folder.join(format!("{owner}.json"));
        let record = Record::new(root.path(), Kind::Memory, &owner);
        fs::write(&plain, br#"["PRIVATE", 1]"#)?;
        let error = format!("{:#}", record.adopt(any, join).unwrap_err());
        assert!(error.contains("assistant memory") && !error.contains("PRIVATE"));
        assert!(plain.is_file() && !record.path().exists());

        fs::write(&plain, br#"["Prefer short answers"]"#)?;
        assert_eq!(owners(root.path(), Kind::Memory), [owner].into());
        let refused = record.adopt(|_: &Vec<String>| anyhow::bail!("No"), join);
        assert!(refused.is_err() && plain.is_file());
        assert_eq!(record.adopt(any, join)?.unwrap(), ["Prefer short answers"]);
        assert!(!folder.exists() && record.path().is_file());

        // A start that ended between the two steps leaves the same words twice.
        fs::create_dir(&folder)?;
        fs::write(&plain, br#"["Prefer short answers"]"#)?;
        assert_eq!(record.adopt(any, join)?.unwrap().len(), 1);
        assert!(!folder.exists());

        // An older version ran once more. Its words come along when there is room.
        fs::create_dir(&folder)?;
        fs::write(&plain, br#"["Use lists"]"#)?;
        let both = ["Prefer short answers", "Use lists"];
        assert_eq!(record.adopt(any, join)?.unwrap(), both);
        assert!(!folder.exists());
        assert_eq!(record.read(any)?.unwrap(), both);
        fs::create_dir(&folder)?;
        for kept in [&br#"["A third"]"#[..], b"unreadable"] {
            fs::write(&plain, kept)?;
            assert_eq!(record.adopt(any, join)?.unwrap(), both);
            assert_eq!(fs::read(&plain)?, kept);
        }
        Ok(())
    }

    #[test]
    fn an_edit_during_adoption_keeps_the_newer_file_for_the_next_read() -> Result<()> {
        let root = tempfile::tempdir()?;
        let record = Record::new(root.path(), Kind::Skills, "");
        let plain = record.plain_path().unwrap();
        fs::write(&plain, br#"["First"]"#)?;
        assert!(record.write(&["unrelated edit"]).is_err());
        assert!(!record.path().exists());
        let changed = br#"["Second"]"#;
        let first = record.adopt(
            |words: &Vec<String>| {
                any(words)?;
                fs::write(&plain, changed)?;
                Ok(())
            },
            join,
        )?;
        assert_eq!(first.unwrap(), ["First"]);
        assert_eq!(fs::read(&plain)?, changed);
        assert_eq!(record.read(any)?.unwrap(), ["First"]);
        assert_eq!(record.adopt(any, join)?.unwrap(), ["First", "Second"]);
        assert!(!plain.exists());
        restart(root.path());
        assert_eq!(record.adopt(any, join)?.unwrap(), ["First", "Second"]);
        Ok(())
    }

    #[test]
    fn a_lost_key_never_replaces_what_it_sealed() -> Result<()> {
        let root = tempfile::tempdir()?;
        let record = Record::new(root.path(), Kind::Skills, "");
        fs::write(root.path().join("geni-skills.json"), br#"["Report"]"#)?;
        assert_eq!(record.adopt(any, join)?.unwrap(), ["Report"]);
        assert_eq!(files(root.path()), ["geni-skills.sealed"]);
        let bytes = fs::read(record.path())?;
        forget_key(root.path())?;
        assert_eq!(record.read(any).unwrap_err().to_string(), LOCKED);
        assert_eq!(record.write(&["New"]).unwrap_err().to_string(), LOCKED);
        assert_eq!(fs::read(record.path())?, bytes);
        // Plain records keep working until the key is back.
        let goal = Record::new(root.path(), Kind::Goal, "d");
        fs::write(root.path().join("geni-goal-d.json"), br#"["Release"]"#)?;
        assert_eq!(goal.adopt(any, join)?.unwrap(), ["Release"]);
        assert!(root.path().join("geni-goal-d.json").is_file());
        Ok(())
    }
}
