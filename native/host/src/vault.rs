//! Device-key protected records shared by pairing and the local assistant.
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Context, Result, anyhow, ensure};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

#[cfg(feature = "geni-api")]
mod rows;
#[cfg(feature = "reach-setup")]
mod services;

const MAX: usize = 256 * 1024;

// Two requests may initialize the same empty workspace. Serialize the
// Windows credential lookup and first write so both use the same key.
// Keep file I/O for the encrypted records outside this critical section.
#[cfg(windows)]
static DEVICE_KEYS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// It is full, as Windows gets with some 600 credentials.
    NewKeys,
    /// It is locked, or the person said no.
    AllKeys,
}

pub struct Vault {
    root: PathBuf,
    device_key: String,
    /// Stands in the names of the records of one Togle service, when they are
    /// not the first ones here.
    mark: Option<String>,
    #[cfg(test)]
    system: bool,
}

#[derive(Clone, Copy)]
pub enum Record {
    Account,
    GroupDraft,
    Membership,
    ChatGrants,
    ProjectTaskGrants,
    GeniGrants,
    ReplyReceipts,
    PairedChatDrafts,
    PairedConversationKey,
    ServerRegistration,
    #[cfg(feature = "geni-api")]
    GeniHistory(sha2::digest::Output<Sha256>),
    #[cfg(feature = "geni-api")]
    GeniWork(sha2::digest::Output<Sha256>),
    #[cfg(all(target_os = "linux", feature = "geni-api"))]
    GeniConnection,
}

impl Record {
    fn name(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::GroupDraft => "group-draft",
            Self::Membership => "membership",
            Self::ChatGrants => "chat-grants",
            Self::ProjectTaskGrants => "project-task-grants",
            Self::GeniGrants => "geni-grants",
            Self::ReplyReceipts => "reply-receipts",
            Self::PairedChatDrafts => "paired-chat-drafts",
            Self::PairedConversationKey => "paired-conversation-key",
            Self::ServerRegistration => "server-registration",
            #[cfg(feature = "geni-api")]
            Self::GeniHistory(_) => "geni-history",
            #[cfg(feature = "geni-api")]
            Self::GeniWork(_) => "geni-work",
            #[cfg(all(target_os = "linux", feature = "geni-api"))]
            Self::GeniConnection => "geni-connection",
        }
    }

    /// Whether every Togle service has one of its own. The others belong to
    /// this computer.
    fn of_a_service(self) -> bool {
        matches!(
            self,
            Self::Account
                | Self::GroupDraft
                | Self::Membership
                | Self::ChatGrants
                | Self::ProjectTaskGrants
                | Self::GeniGrants
                | Self::ReplyReceipts
                | Self::PairedChatDrafts
                | Self::ServerRegistration
        )
    }
}

/// The device key, read once for records that have files of their own.
#[cfg(feature = "geni-api")]
#[derive(Clone)]
pub struct Sealer(Zeroizing<[u8; 32]>);

#[cfg(feature = "geni-api")]
impl Sealer {
    /// The text of a sealed file. Its name is part of the seal, so that one record can never stand in for another.
    pub fn read(
        &self,
        path: &Path,
        name: &str,
        limit: usize,
    ) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut nonce = [0; 12];
        file.read_exact(&mut nonce)?;
        let mut body = Vec::new();
        file.take((limit + 17) as u64).read_to_end(&mut body)?;
        ensure!(body.len() <= limit + 16, "The saved record is too large");
        let text = Aes256Gcm::new((&*self.0).into())
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &body,
                    aad: name.as_bytes(),
                },
            )
            .map_err(|_| anyhow!("Could not verify the saved record"))?;
        Ok(Some(Zeroizing::new(text)))
    }

    /// Replaces the file only once the new one is complete.
    pub fn write(&self, path: &Path, name: &str, value: &[u8]) -> Result<()> {
        let folder = path.parent().context("Missing record folder")?;
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce).map_err(|_| anyhow!("Could not protect the record"))?;
        let sealed = Aes256Gcm::new((&*self.0).into())
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: value,
                    aad: name.as_bytes(),
                },
            )
            .map_err(|_| anyhow!("Could not protect the record"))?;
        std::fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        file.write_all(&nonce)?;
        file.write_all(&sealed)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    #[cfg(test)]
    pub fn fixture() -> Self {
        Self(Zeroizing::new([7; 32]))
    }
}

impl Vault {
    /// The longest text of a record.
    pub const LIMIT: usize = MAX;

    /// Reading alone never creates the key.
    #[cfg(feature = "geni-api")]
    pub fn sealer(&self, create: bool) -> Result<Sealer> {
        Ok(Sealer(self.key(create)?))
    }

    pub fn new(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let scope = root
            .to_str()
            .context("Choose a Unicode Native Dev data path")?;
        let device_key = format!("{:x}", Sha256::digest(scope.as_bytes()));
        Ok(Self {
            root,
            device_key,
            mark: None,
            #[cfg(test)]
            system: false,
        })
    }

    /// The one test of the system's own store. All others keep their keys in memory.
    #[cfg(all(test, windows))]
    fn with_system_key(root: &Path) -> Result<Self> {
        Ok(Self {
            system: true,
            ..Self::new(root)?
        })
    }

    #[cfg(test)]
    pub(super) fn remove_test_key(&self) -> Result<()> {
        if !self.system {
            tests::keys().remove(&self.device_key);
            return Ok(());
        }
        #[cfg(windows)]
        let _guard = DEVICE_KEYS.lock().unwrap_or_else(|err| err.into_inner());
        let entry = keyring::Entry::new("app.togle.native.dev.reach", &self.device_key)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// What the pretend store of the unit tests refuses for this folder from now on.
    #[cfg(test)]
    pub(super) fn refuse_test_keys(&self, what: Option<Refused>) {
        let mut names = tests::refused();
        match what {
            Some(what) => names.insert(self.device_key.clone(), what),
            None => names.remove(&self.device_key),
        };
    }

    pub fn read(&self, record: Record) -> Result<Option<Zeroizing<String>>> {
        let mut file = match File::open(self.path(record)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut nonce = [0; 12];
        file.read_exact(&mut nonce)?;
        let mut body = Vec::new();
        file.take((MAX + 17) as u64).read_to_end(&mut body)?;
        ensure!(
            body.len() <= MAX + 16,
            "The saved pairing record is too large"
        );
        let key = self.key(false)?;
        let text = Aes256Gcm::new((&*key).into())
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &body,
                    aad: self.label(record).as_bytes(),
                },
            )
            .map_err(|_| anyhow!("Could not verify the saved pairing record"))?;
        Ok(Some(Zeroizing::new(String::from_utf8(text)?)))
    }

    pub fn save(&self, record: Record, value: &str) -> Result<()> {
        ensure!(value.len() <= MAX, "The pairing record is too large");
        let key = self.key(true)?;
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce).map_err(|_| anyhow!("Could not protect the pairing record"))?;
        let ciphertext = Aes256Gcm::new((&*key).into())
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: value.as_bytes(),
                    aad: self.label(record).as_bytes(),
                },
            )
            .map_err(|_| anyhow!("Could not protect the pairing record"))?;
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        file.write_all(&nonce)?;
        file.write_all(&ciphertext)?;
        file.as_file().sync_all()?;
        file.persist(self.path(record))?;
        Ok(())
    }

    #[cfg(feature = "reach-setup")]
    pub fn clear(&self, record: Record) -> Result<()> {
        match std::fs::remove_file(self.path(record)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// The name of a record, in its file name and in its seal.
    fn label(&self, record: Record) -> String {
        let name = record.name();
        match &self.mark {
            Some(mark) if record.of_a_service() => format!("{name}-{mark}"),
            _ => name.into(),
        }
    }

    fn path(&self, record: Record) -> PathBuf {
        #[cfg(feature = "geni-api")]
        if let Record::GeniHistory(owner) | Record::GeniWork(owner) = record {
            let name = record.name();
            return self.root.join(format!("{name}-{owner:x}.sealed"));
        }
        let label = self.label(record);
        self.root.join(format!("reach-{label}.sealed"))
    }

    fn key(&self, create: bool) -> Result<Zeroizing<[u8; 32]>> {
        #[cfg(test)]
        if !self.system {
            return tests::key(&self.device_key, || Ok(create && self.empty()?));
        }
        #[cfg(windows)]
        let _guard = DEVICE_KEYS.lock().unwrap_or_else(|err| err.into_inner());
        #[cfg(target_os = "linux")]
        if std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some() {
            let marker = self.root.join("reach-headless-key");
            let uses_file = marker.try_exists()?;
            let allow_create = create && !uses_file && self.empty()?;
            if let Some(key) = headless::key(&self.device_key, allow_create)? {
                if !uses_file {
                    match File::create_new(&marker) {
                        Ok(file) => {
                            file.sync_all()?;
                            File::open(&self.root)?.sync_all()?;
                        }
                        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error.into()),
                    }
                }
                return Ok(key);
            }
            if uses_file {
                return bail_missing_key();
            }
        }
        let entry = keyring::Entry::new("app.togle.native.dev.reach", &self.device_key)
            .map_err(|_| anyhow!("Could not open the device key in the system credential store"))?;
        match entry.get_secret() {
            Ok(secret) => {
                let secret = Zeroizing::new(secret);
                Ok(Zeroizing::new(
                    secret
                        .as_slice()
                        .try_into()
                        .map_err(|_| anyhow!("The device key is invalid"))?,
                ))
            }
            Err(keyring::Error::NoEntry) if create && self.empty()? => {
                let mut fresh = Zeroizing::new([0; 32]);
                getrandom::fill(fresh.as_mut())
                    .map_err(|_| anyhow!("Could not create the device key"))?;
                entry
                    .set_secret(fresh.as_ref())
                    .map_err(|_| anyhow!("Could not save the device key"))?;
                Ok(fresh)
            }
            Err(_) => bail_missing_key(),
        }
    }

    fn empty(&self) -> Result<bool> {
        // A pairing-only build must also preserve the existing key when the
        // workspace contains only a saved conversation.
        for entry in std::fs::read_dir(&self.root)? {
            let name = entry?.file_name();
            let name = name.to_string_lossy();
            let kept = name.starts_with("geni-") || name.starts_with("reach-");
            if kept && name.ends_with(".sealed") {
                return Ok(false);
            }
            if name == "calendars.sealed"
                || name == "calls" && sealed_inside(&self.root.join("calls"))
            {
                return Ok(false);
            }
        }
        for record in [
            Record::Account,
            Record::GroupDraft,
            Record::Membership,
            Record::ChatGrants,
            Record::ProjectTaskGrants,
            Record::GeniGrants,
            Record::ReplyReceipts,
            Record::PairedChatDrafts,
            Record::PairedConversationKey,
            Record::ServerRegistration,
            #[cfg(all(target_os = "linux", feature = "geni-api"))]
            Record::GeniConnection,
        ] {
            if self.path(record).try_exists()? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn sealed_inside(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".sealed"))
    })
}

#[cfg(all(windows, test))]
#[test]
fn concurrent_first_grants_reopen_in_the_same_workspace() -> Result<()> {
    use std::{sync::Barrier, thread};
    let folder = tempfile::tempdir()?;
    let vault = Vault::with_system_key(folder.path())?;
    let records = [
        Record::ProjectTaskGrants,
        Record::ChatGrants,
        Record::GeniGrants,
    ];
    let begin = Barrier::new(records.len());
    let result = thread::scope(|scope| -> Result<()> {
        let jobs = records.map(|record| {
            let begin = &begin;
            let vault = &vault;
            scope.spawn(move || {
                begin.wait();
                vault.save(record, record.name())
            })
        });
        for job in jobs {
            job.join().map_err(|_| anyhow!("Access writer stopped"))??;
        }
        let reopened = Vault::with_system_key(folder.path())?;
        for record in records {
            let value = reopened.read(record)?.context("Missing grant")?;
            ensure!(value.as_str() == record.name(), "Wrong grant");
        }
        Ok(())
    });
    result.and(vault.remove_test_key())
}

fn bail_missing_key<T>() -> Result<T> {
    Err(anyhow!(
        "Could not open the device key. Restore it to use the saved pairing."
    ))
}

#[cfg(target_os = "linux")]
mod headless {
    use super::*;
    use std::fs::{DirBuilder, OpenOptions};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

    type Key = Zeroizing<[u8; 32]>;

    pub fn key(device_key: &str, create: bool) -> Result<Option<Key>> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .map(|home| home.join(".config"))
            })
            .context("The headless host needs an absolute user configuration directory")?;
        key_at(&config, device_key, create)
    }

    fn key_at(config: &Path, device_key: &str, create: bool) -> Result<Option<Key>> {
        let directory = config.join("togle-native-dev-keys");
        let file = directory.join(device_key);
        match crate::server::check_directory(&file, false) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound && !create => return Ok(None),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                DirBuilder::new()
                    .mode(0o700)
                    .recursive(true)
                    .create(config)?;
                crate::server::check_directory(&file, true)
                    .context("The headless device key directory must be private")?;
                File::open(config)?.sync_all()?;
            }
            Err(error) => {
                return Err(error).context("The headless device key directory must be private");
            }
        }
        let stored = read(&file)?;
        if stored.is_some() || !create {
            return Ok(stored);
        }
        let mut fresh = Key::new([0; 32]);
        getrandom::fill(fresh.as_mut()).map_err(|_| anyhow!("Could not create the device key"))?;
        let mut pending = tempfile::NamedTempFile::new_in(&directory)?;
        pending.write_all(fresh.as_ref())?;
        pending.as_file().sync_all()?;
        match pending.persist_noclobber(&file) {
            Ok(_) => {
                File::open(directory)?.sync_all()?;
                Ok(Some(fresh))
            }
            Err(error) if error.error.kind() == ErrorKind::AlreadyExists => read(&file),
            Err(error) => Err(error.into()),
        }
    }

    fn read(path: &Path) -> Result<Option<Key>> {
        let mut file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).context("Could not open the headless device key"),
        };
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file()
                && metadata.nlink() == 1
                && metadata.uid() == unsafe { libc::geteuid() }
                && metadata.mode() & 0o077 == 0
                && metadata.len() == 32,
            "The headless device key must be a private file owned by the host user"
        );
        let mut key = Key::new([0; 32]);
        file.read_exact(key.as_mut())?;
        Ok(Some(key))
    }

    #[cfg(test)]
    #[test]
    fn reopens_the_headless_key_and_refuses_shared_files() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir()?;
        assert!(key_at(root.path(), "fixture", false)?.is_none());
        let key = key_at(root.path(), "fixture", true)?.context("Created key")?;
        let opened = key_at(root.path(), "fixture", false)?.context("Reopened key")?;
        assert!(key.as_ref() == opened.as_ref());
        let file = root.path().join("togle-native-dev-keys/fixture");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644))?;
        assert!(key_at(root.path(), "fixture", true).is_err());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

    type Key = Zeroizing<[u8; 32]>;

    /// Unit tests never write into the credential store of the person who runs them.
    pub fn keys() -> MutexGuard<'static, BTreeMap<String, Key>> {
        static KEYS: LazyLock<Mutex<BTreeMap<String, Key>>> = LazyLock::new(Mutex::default);
        KEYS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn refused() -> MutexGuard<'static, BTreeMap<String, Refused>> {
        static REFUSED: LazyLock<Mutex<BTreeMap<String, Refused>>> = LazyLock::new(Mutex::default);
        REFUSED.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn key(name: &str, create: impl FnOnce() -> Result<bool>) -> Result<Key> {
        let refused = refused().get(name).copied();
        ensure!(
            refused != Some(Refused::AllKeys),
            "Could not open the device key in the system credential store"
        );
        let mut keys = keys();
        if let Some(key) = keys.get(name) {
            return Ok(key.clone());
        }
        if !create()? {
            return bail_missing_key();
        }
        ensure!(refused.is_none(), "Could not save the device key");
        let mut fresh = Key::new([0; 32]);
        getrandom::fill(fresh.as_mut()).map_err(|_| anyhow!("Could not create the device key"))?;
        keys.insert(name.into(), fresh.clone());
        Ok(fresh)
    }
}
