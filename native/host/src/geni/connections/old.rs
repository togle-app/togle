//! The single OpenAI key of earlier versions. The sealed connections take a copy. The key stays where it is until the
//! person removes or replaces it, so that an earlier version still works when an update is rolled back. Each start looks
//! at it once, because such a version can save another key.
use super::{Entry, FIRST};
use crate::geni::account::digest;
use crate::geni::api::Credential;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, PoisonError},
};
use togle_session::{SecretText, geni_connections::Service};
use zeroize::Zeroizing;

#[derive(Deserialize)]
struct Saved {
    model: String,
    key: SecretText,
    #[serde(default = "initial")]
    context: String,
}

fn initial() -> String {
    "default-api".into()
}

/// Folders whose old key was looked at since the start.
static SEEN: LazyLock<Mutex<BTreeSet<PathBuf>>> = LazyLock::new(Mutex::default);

fn seen() -> std::sync::MutexGuard<'static, BTreeSet<PathBuf>> {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The key with a mark of what was saved, unless it is the one that was taken over before.
pub(super) fn load(root: &Path, taken: Option<&str>) -> Result<Option<(Entry, String)>> {
    if seen().contains(root) {
        return Ok(None);
    }
    let Some(text) = store::read(root)? else {
        seen().insert(root.to_owned());
        return Ok(None);
    };
    let mark = digest(text.as_str())?;
    if taken == Some(mark.as_str()) {
        seen().insert(root.to_owned());
        return Ok(None);
    }
    let Saved {
        model,
        key,
        context,
    } = serde_json::from_str(&text)
        .ok()
        .context("Reconnect the AI model in Settings")?;
    let entry = Entry {
        id: FIRST.into(),
        name: Service::OpenAi.label().into(),
        credential: Credential {
            service: Service::OpenAi,
            address: super::address(Service::OpenAi, "")?,
            model,
            key,
            context,
        },
    };
    Ok(Some((entry, mark)))
}

/// The person removed or replaced this key. It also goes from the place of the earlier versions.
pub(super) fn forget(root: &Path) -> Result<()> {
    store::remove(root).context("Couldn’t remove the key from the system keychain. Try again.")
}

/// The next start looks again.
pub(super) fn skip(root: &Path) {
    seen().insert(root.to_owned());
}

#[cfg(test)]
pub(super) fn restart(root: &Path) {
    seen().remove(root);
}

#[cfg(not(test))]
mod store {
    use super::*;
    use anyhow::anyhow;

    fn entry(root: &Path) -> Result<keyring::Entry> {
        let canonical = root.canonicalize()?;
        let name = canonical
            .to_str()
            .context("Choose a Unicode Native Dev data directory")?;
        keyring::Entry::new("app.togle.native.dev.geni", name)
            .map_err(|_| anyhow!("Could not open the system credential store"))
    }

    #[cfg(all(target_os = "linux", feature = "reach-setup"))]
    fn headless() -> bool {
        std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some()
    }

    pub fn read(root: &Path) -> Result<Option<Zeroizing<String>>> {
        #[cfg(all(target_os = "linux", feature = "reach-setup"))]
        if headless() {
            use crate::vault::{Record, Vault};
            return Vault::new(root)?.read(Record::GeniConnection);
        }
        match entry(root)?.get_password() {
            Ok(value) => Ok(Some(Zeroizing::new(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(anyhow!("Could not read the system credential store")),
        }
    }

    pub fn remove(root: &Path) -> Result<()> {
        #[cfg(all(target_os = "linux", feature = "reach-setup"))]
        if headless() {
            use crate::vault::{Record, Vault};
            return Vault::new(root)?.clear(Record::GeniConnection);
        }
        match entry(root)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

/// Unit tests never look into the credential store of the person who runs them.
#[cfg(test)]
pub(super) mod store {
    use super::*;

    pub fn path(root: &Path) -> PathBuf {
        root.join("pretend-credential.json")
    }

    pub fn read(root: &Path) -> Result<Option<Zeroizing<String>>> {
        Ok(std::fs::read_to_string(path(root)).ok().map(Zeroizing::new))
    }

    pub fn remove(root: &Path) -> Result<()> {
        let path = path(root);
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }
}
