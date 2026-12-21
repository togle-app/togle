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

const MAX: usize = 256 * 1024;

pub struct Vault {
    root: PathBuf,
    device_key: String,
}

#[derive(Clone, Copy)]
pub enum Record {
    Account,
    GroupDraft,
    Membership,
    ChatGrants,
    ProjectTaskGrants,
    ReplyReceipts,
    PairedChatDrafts,
    PairedConversationKey,
    ServerRegistration,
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
            Self::ReplyReceipts => "reply-receipts",
            Self::PairedChatDrafts => "paired-chat-drafts",
            Self::PairedConversationKey => "paired-conversation-key",
            Self::ServerRegistration => "server-registration",
            #[cfg(all(target_os = "linux", feature = "geni-api"))]
            Self::GeniConnection => "geni-connection",
        }
    }
}

impl Vault {
    pub fn new(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let scope = root
            .to_str()
            .context("Choose a Unicode Native Dev data path")?;
        let device_key = format!("{:x}", Sha256::digest(scope.as_bytes()));
        Ok(Self { root, device_key })
    }

    pub fn paired_conversation_id(&self, material: &[u8]) -> Result<String> {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        use hmac::Mac;

        let key = match self.read(Record::PairedConversationKey)? {
            Some(encoded) => Zeroizing::new(URL_SAFE_NO_PAD.decode(encoded.as_bytes())?),
            None => {
                let mut key = Zeroizing::new(vec![0; 32]);
                getrandom::fill(&mut key)
                    .map_err(|_| anyhow!("Could not identify paired conversations"))?;
                self.save(
                    Record::PairedConversationKey,
                    &Zeroizing::new(URL_SAFE_NO_PAD.encode(&*key)),
                )?;
                key
            }
        };
        ensure!(key.len() == 32, "The paired conversation key is invalid");
        let mut tag = <hmac::Hmac<Sha256> as Mac>::new_from_slice(&key)
            .map_err(|_| anyhow!("The paired conversation key is invalid"))?;
        tag.update(b"togle-native-paired-chat-id-v1\0");
        tag.update(material);
        Ok(format!("{:x}", tag.finalize().into_bytes()))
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
                    aad: record.name().as_bytes(),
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
                    aad: record.name().as_bytes(),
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

    pub fn clear(&self, record: Record) -> Result<()> {
        match std::fs::remove_file(self.path(record)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn path(&self, record: Record) -> PathBuf {
        self.root.join(format!("reach-{}.sealed", record.name()))
    }

    fn key(&self, create: bool) -> Result<Zeroizing<[u8; 32]>> {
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
        for record in [
            Record::Account,
            Record::GroupDraft,
            Record::Membership,
            Record::ChatGrants,
            Record::ProjectTaskGrants,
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
