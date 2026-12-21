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
use togle_native_reach::{AccountSession, JoinedDevice};
use zeroize::Zeroizing;

const MAX: usize = 256 * 1024;
const EXPO_BETA_BUNDLE: &str = "app.togle.mobile";
// Expo Beta pins both services in mobile/scripts/configure.mjs.
const EXPO_BETA_SCOPE: &str =
    "native-beta|https://ipqnsfzjepjhdbbpwjfu.supabase.co|wss://togle-courier.togle.app/v1";

#[derive(Clone, Copy)]
pub enum Record {
    Account,
    Membership,
    Drafts,
    PictureDrafts,
}

impl Record {
    fn name(self) -> &'static str {
        match self {
            Self::Account => "studio-account",
            Self::Membership => "paired-membership",
            Self::Drafts => "chat-drafts",
            Self::PictureDrafts => "chat-picture-drafts",
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::PictureDrafts => 12 * 1024 * 1024,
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
        ensure!(
            (28..=limit + 28).contains(&data.len()),
            "Invalid device record"
        );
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
            .map_err(|_| anyhow!("Could not verify this device record"))?;
        Ok(Some(Zeroizing::new(String::from_utf8(plain)?)))
    }

    pub fn save(&self, record: Record, value: &str) -> Result<()> {
        self.write(record, value)?
            .persist(self.0.join(record.name()))?;
        Ok(())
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
            Err(keyring::Error::NoEntry)
                if create
                    && !self.0.join(Record::Account.name()).try_exists()?
                    && !self.0.join(Record::Drafts.name()).try_exists()?
                    && !self.0.join(Record::PictureDrafts.name()).try_exists()?
                    && !self.0.join(Record::Membership.name()).try_exists()? =>
            {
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

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_reach::{Account, DeviceKeys};

    #[test]
    #[ignore = "requires the separate Expo Keychain writer in a disposable iPhone simulator"]
    fn recovers_expo_beta_pairing() -> Result<()> {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../reach/tests/legacy-phone-fixture.json"
        ))?;
        let at = fixture["now"].as_u64().context("Missing fixture time")?;
        let user = fixture["account"]
            .as_str()
            .context("Missing fixture user")?;
        let expected: DeviceKeys = serde_json::from_value(fixture["identity"].clone())?;
        let expected_origin = "https://ipqnsfzjepjhdbbpwjfu.supabase.co";
        let account = Account::new(expected_origin, "sb_publishable_fixture_only")?;
        let restore_session = |user: &str| {
            // This test uses a local session shape. The normal UI requires successful OTP.
            account.restore(
                &serde_json::json!({
                    "access": "fixture", "refresh": "fixture", "email": "test@example.invalid",
                    "user": user, "origin": expected_origin, "expires_at": at + 600_000,
                })
                .to_string(),
            )
        };
        let session = restore_session(user)?;
        let root = tempfile::tempdir()?;
        let vault = Vault::new(root.path().into());
        let record = Record::Membership;
        vault.recover_expo_pairing(&restore_session("different-user")?, EXPO_BETA_SCOPE, at)?;
        vault.recover_expo_pairing(&session, "native-production", at)?;
        ensure!(
            vault.read(record)?.is_none(),
            "Recovered another scope or account"
        );
        vault.recover_expo_pairing(&session, EXPO_BETA_SCOPE, at)?;
        let saved = vault.read(record)?.context("The pairing was not saved")?;
        let (identity, joined) = JoinedDevice::restore(&saved, EXPO_BETA_SCOPE, at)?;
        assert_eq!(identity.public_keys(), expected);
        assert_eq!(joined.relay_pass.account_id(), user);
        let path = root.path().join(record.name());
        let encrypted = fs::read(&path)?;
        vault.recover_expo_pairing(&session, EXPO_BETA_SCOPE, at)?;
        assert_eq!(
            fs::read(&path)?,
            encrypted,
            "Rewrote the saved Native pairing"
        );
        for (record, field) in [("reach-identity", "identity"), ("reach-book", "membership")] {
            let legacy = read_expo_record(user, record, MAX)?.context("Removed the Expo record")?;
            let parsed: serde_json::Value = serde_json::from_slice(&legacy)?;
            assert_eq!(parsed, fixture[field]);
        }
        Ok(())
    }
}
