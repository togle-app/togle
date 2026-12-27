use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Context, Result, anyhow, ensure};
use objc2_foundation::NSBundle;
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::PathBuf,
};
use togle_native_reach::{AccountSession, JoinedDevice, service_folders};
use zeroize::Zeroizing;

const MAX: usize = 256 * 1024;
const EXPO_BETA_BUNDLE: &str = "app.togle.mobile";
use super::EXPO_BETA_SCOPE;

#[derive(Clone, Copy)]
pub enum Record {
    Account,
    Membership,
    Drafts,
    PictureDrafts,
    PersonalTasks,
    GeniDesktop,
}

impl Record {
    /// The ones that the device key seals for good.
    const KEPT: [Self; 6] = [
        Self::Account,
        Self::Drafts,
        Self::PictureDrafts,
        Self::PersonalTasks,
        Self::GeniDesktop,
        Self::Membership,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Account => "studio-account",
            Self::Membership => "paired-membership",
            Self::Drafts => "chat-drafts",
            Self::PictureDrafts => "chat-picture-drafts",
            Self::PersonalTasks => "personal-tasks",
            Self::GeniDesktop => "geni-desktop",
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::PictureDrafts => 12 * 1024 * 1024,
            // Up to 32 drafts plus 32 pending replies, including escaped
            // Unicode and a separately bounded excerpt per message. The
            // replies to letters have a bound of their own.
            Self::Drafts => 3 * 1024 * 1024,
            _ => MAX,
        }
    }
}

pub struct Vault(PathBuf);

impl Vault {
    pub fn new(root: PathBuf) -> Self {
        Self(root)
    }

    pub fn read(&self, record: Record) -> Result<Option<Zeroizing<String>>> {
        let file = match fs::File::open(self.0.join(record.name())) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut data = Vec::new();
        let limit = record.limit();
        file.take((limit + 29) as u64).read_to_end(&mut data)?;
        ensure!((28..=limit + 28).contains(&data.len()), damaged());
        let nonce: [u8; 12] = data[..12].try_into()?;
        let key = self.key(false)?;
        let plain = Aes256Gcm::new((&*key).into())
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &data[12..],
                    aad: record.name().as_bytes(),
                },
            )
            .map_err(|_| damaged())?;
        Ok(Some(Zeroizing::new(String::from_utf8(plain)?)))
    }

    pub fn save(&self, record: Record, value: &str) -> Result<()> {
        self.write(record, value)?
            .persist(self.0.join(record.name()))?;
        Ok(())
    }

    /// Keeps a record that nobody can read under another name, so a new one
    /// does not replace it.
    pub(super) fn set_aside(&self, record: Record) {
        let file = self.file(record);
        let _ = fs::rename(&file, file.with_extension("unread"));
    }

    pub(super) fn file(&self, record: Record) -> PathBuf {
        self.0.join(record.name())
    }

    pub fn forget_account(&self) -> Result<()> {
        match fs::remove_file(self.0.join(Record::Account.name())) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).context("Could not clear the saved Togle sign-in"),
        }
    }

    pub(super) fn expo_personal_tasks(
        scope: &str,
        user: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>> {
        if scope != EXPO_BETA_SCOPE
            || !NSBundle::mainBundle()
                .bundleIdentifier()
                .is_some_and(|bundle| bundle.to_string() == EXPO_BETA_BUNDLE)
        {
            return Ok(None);
        }
        read_expo_record(user, "personal-todos-v1", MAX)
    }

    pub(super) fn recover_expo_pairing(
        &self,
        account: &AccountSession,
        scope: &str,
        at: u64,
    ) -> Result<()> {
        let record = Record::Membership;
        let path = self.0.join(record.name());
        if scope != EXPO_BETA_SCOPE
            || !NSBundle::mainBundle()
                .bundleIdentifier()
                .is_some_and(|bundle| bundle.to_string() == EXPO_BETA_BUNDLE)
            || path.try_exists()?
        {
            return Ok(());
        }
        ensure!(account.access(at).is_some(), "Sign in to Togle again");
        let user = account.user();
        let identity = read_expo_record(user, "reach-identity", 1024)?;
        let book = read_expo_record(user, "reach-book", MAX)?;
        let (identity, book) = match (identity, book) {
            (Some(identity), Some(book)) => (identity, book),
            (None, None) => return Ok(()),
            _ => return Err(anyhow!("The saved pairing is incomplete")),
        };
        let pairing = JoinedDevice::migrate_legacy_phone(
            std::str::from_utf8(&identity)?,
            std::str::from_utf8(&book)?,
            user,
            EXPO_BETA_SCOPE,
            scope,
            at,
        )?;
        match self.write(record, &pairing)?.persist_noclobber(path) {
            Ok(_) => Ok(()),
            Err(error) if error.error.kind() == ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn write(&self, record: Record, value: &str) -> Result<tempfile::NamedTempFile> {
        ensure!(value.len() <= record.limit(), "Device record is too large");
        let key = self.key(true)?;
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce).map_err(|_| anyhow!("Could not protect this device record"))?;
        let data = Aes256Gcm::new((&*key).into())
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: value.as_bytes(),
                    aad: record.name().as_bytes(),
                },
            )
            .map_err(|_| anyhow!("Could not protect this device record"))?;
        fs::create_dir_all(&self.0)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(&nonce)?;
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        Ok(file)
    }

    fn key(&self, create: bool) -> Result<Zeroizing<[u8; 32]>> {
        let service = match super::device_channel() {
            "beta" => "app.togle.native.beta.ios.devices",
            "production" => "app.togle.native.production.ios.devices",
            _ => "app.togle.native.dev.ios.devices",
        };
        let entry = keyring::Entry::new(service, "v1")
            .context("Could not open the Togle key in Keychain")?;
        match entry.get_secret() {
            Ok(key) => {
                let key = Zeroizing::new(key);
                Ok(Zeroizing::new(
                    key.as_slice()
                        .try_into()
                        .map_err(|_| anyhow!("This Keychain entry is invalid"))?,
                ))
            }
            Err(keyring::Error::NoEntry) if create && self.empty()? => {
                let mut key = Zeroizing::new([0; 32]);
                getrandom::fill(key.as_mut())
                    .map_err(|_| anyhow!("Could not create a device key"))?;
                entry
                    .set_secret(key.as_ref())
                    .context("Could not save the Togle key in Keychain")?;
                Ok(key)
            }
            Err(_) => Err(anyhow!("The Togle key in Keychain could not be opened")),
        }
    }

    /// The records of every Togle service need the same key, so none of them
    /// may lose it to a new one.
    fn empty(&self) -> Result<bool> {
        for folder in service_folders(&self.0)? {
            for record in Record::KEPT {
                if folder.join(record.name()).try_exists()? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

/// The record is there and the key too, and they do not fit.
fn damaged() -> std::io::Error {
    std::io::Error::new(
        ErrorKind::InvalidData,
        "Could not verify this device record",
    )
}

fn read_expo_record(user: &str, record: &str, limit: usize) -> Result<Option<Zeroizing<Vec<u8>>>> {
    // Expo's iOS generic password entry uses this service and the account name Togle.
    let entry = keyring::Entry::new(
        &format!("app.togle.mobile.v1:account:{user}:{record}"),
        "Togle",
    )
    .context("Could not open the saved pairing in Keychain")?;
    match entry.get_secret() {
        Ok(data) => {
            let data = Zeroizing::new(data);
            ensure!(data.len() <= limit, "The saved pairing record is too large");
            Ok(Some(data))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err(anyhow!("The saved pairing in Keychain could not be read")),
    }
}
