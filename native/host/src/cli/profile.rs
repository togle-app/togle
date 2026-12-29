use crate::local::Account;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};
use togle_session::Provider;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Binding {
    pub provider: Provider,
    pub id: String,
    home: PathBuf,
    generation: String,
    /// Empty for the person's own account. Its agent renews the sign-in and
    /// changes its settings while Togle is not looking.
    settings: Vec<Option<FileStamp>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileStamp {
    bytes: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
}

fn generation(notes: &Path) -> PathBuf {
    let legacy = notes.join("togle-acp-generation");
    if legacy.exists() {
        legacy
    } else {
        notes.join("togle-cli-generation")
    }
}

/// The files that hold an account's sign-in, then its settings.
fn setup_files(provider: Provider) -> &'static [&'static str] {
    match provider {
        Provider::Claude => &[".credentials.json", "settings.json"],
        Provider::Hermes => &["auth.json", "config.yaml", ".env"],
        Provider::Codex | Provider::Grok => &["auth.json", "config.toml"],
        Provider::Antigravity => &[],
    }
}

impl Binding {
    /// Whether the profile is signed in otherwise than then. False when nobody
    /// can tell.
    pub(super) fn signed_in_otherwise(&self) -> bool {
        let now = self.account().and_then(|account| Self::read(&account));
        now.is_ok_and(|now| {
            now.generation != self.generation || now.settings.first() != self.settings.first()
        })
    }

    /// Codex writes UI preferences on first launch. Verify that its profile
    /// and credentials stayed put, then pin the settings present at exit.
    pub(super) fn codex_at_exit(&self) -> Result<Self> {
        ensure!(self.provider == Provider::Codex, "Expected a Codex profile");
        let current = Self::read(&self.account()?)?;
        ensure!(
            current.home == self.home
                && current.generation == self.generation
                && current.settings.first() == self.settings.first(),
            "The Codex profile changed during this session"
        );
        Ok(current)
    }

    pub(super) fn hermes_at_exit(&self, same_config: impl FnOnce(&Path) -> bool) -> Result<Self> {
        ensure!(
            self.provider == Provider::Hermes,
            "Expected a Hermes profile"
        );
        let account = self.account()?;
        let current = Self::read(&account)?;
        // The second stamp covers config.yaml. Keep the account, generation,
        // auth.json and .env checks even when Hermes updated its consent flag.
        ensure!(
            current.home == self.home
                && current.generation == self.generation
                && current.settings.first() == self.settings.first()
                && current.settings.get(2) == self.settings.get(2)
                && (current.settings.get(1) == self.settings.get(1) || same_config(&account.home)),
            "The Hermes profile changed during this session"
        );
        Ok(current)
    }

    /// The folder of the agent, when it was recorded.
    pub(super) fn home(&self) -> &Path {
        &self.home
    }

    /// The account this belongs to, while Togle still knows it.
    fn account(&self) -> Result<Account> {
        crate::local::profile(self.provider, &self.id)?;
        crate::local::account(self.provider, &self.id)
    }

    pub fn record(account: &Account) -> Result<Self> {
        let marker = generation(&account.notes);
        if !marker.try_exists()? {
            write_generation(&account.notes, false)?;
        }
        Self::read(account)
    }

    /// Old terminal journals name a profile but lack its original stamps.
    /// Never create a missing marker or accept a later sign-in as that launch.
    pub(super) fn existing_codex(id: &str, started: u64) -> Result<Self> {
        let account = crate::local::account(Provider::Codex, id)?;
        let binding = Self::read(&account)?;
        ensure!(account.home.is_dir(), "The original Codex home is missing");
        for path in [
            generation(&account.notes),
            crate::local::note(&account.notes),
        ] {
            let marker = path.symlink_metadata()?;
            ensure!(
                marker.is_file()
                    && marker
                        .modified()?
                        .duration_since(SystemTime::UNIX_EPOCH)?
                        .as_millis()
                        <= u128::from(started),
                "The original Codex profile changed"
            );
        }
        Ok(binding)
    }

    pub fn check(&self) -> Result<()> {
        ensure!(
            Self::read(&self.account()?)? == *self,
            "The original profile setup changed. The saved Chat is still available."
        );
        Ok(())
    }

    fn read(account: &Account) -> Result<Self> {
        let marker = fs::File::open(generation(&account.notes))
            .context("The original profile setup record is unavailable")?;
        let mut generation = String::new();
        marker.take(33).read_to_string(&mut generation)?;
        ensure!(
            generation.len() == 32 && generation.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "This agent profile has an invalid setup record"
        );
        let (home, settings) = if account.found() {
            account.prepare()?;
            (account.home.clone(), Vec::new())
        } else {
            let settings = setup_files(account.provider)
                .iter()
                .map(|name| stamp(&account.home.join(name)))
                .collect::<Result<Vec<_>>>()?;
            (account.home.canonicalize()?, settings)
        };
        Ok(Self {
            provider: account.provider,
            id: account.id.clone(),
            home,
            generation,
            settings,
        })
    }
}

#[cfg(feature = "geni-api")]
pub(crate) fn assistant_generation(account: &Account) -> Result<String> {
    let record = Binding::record(account)?;
    // Settings may change without changing accounts. A new sign-in or
    // replaced credentials start a fresh assistant workspace.
    Ok(serde_json::to_string(&(
        record.generation,
        record.settings.first(),
    ))?)
}

/// Bind a reviewed launch to the exact profile and credential generation.
/// Only a signed-in Codex profile can authenticate a subscription reading.
#[cfg(feature = "geni-api")]
pub(crate) fn worker_binding(account: &Account) -> Result<(impl Serialize + use<>, Option<i64>)> {
    let record = Binding::record(account)?;
    let signed_in = if account.provider == Provider::Codex {
        stamp(&account.home.join(setup_files(account.provider)[0]))?
            .filter(|stamp| stamp.bytes > 0)
            .and_then(|stamp| stamp.modified.duration_since(SystemTime::UNIX_EPOCH).ok())
            .and_then(|at| at.as_millis().try_into().ok())
    } else {
        None
    };
    Ok((record, signed_in))
}

/// Starts a new sign-in of this account. Work from before needs a check.
pub(crate) fn replace_generation(account: &Account) -> Result<()> {
    write_generation(&account.notes, true)
}

fn write_generation(notes: &Path, replace: bool) -> Result<()> {
    let mut random = [0; 16];
    getrandom::fill(&mut random)
        .map_err(|_| anyhow::anyhow!("Could not record the profile setup"))?;
    let mut file = tempfile::NamedTempFile::new_in(notes)?;
    for byte in random {
        write!(file, "{byte:02x}")?;
    }
    file.as_file().sync_all()?;
    let destination = generation(notes);
    if replace {
        file.persist(destination)?;
    } else if let Err(error) = file.persist_noclobber(destination)
        && error.error.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(error.into());
    }
    Ok(())
}

fn stamp(path: &Path) -> Result<Option<FileStamp>> {
    let data = match fs::metadata(path) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Could not inspect the original profile settings"),
    };
    ensure!(data.is_file(), "An agent profile setting is not a file");
    Ok(Some(FileStamp {
        bytes: data.len(),
        modified: data.modified()?,
        created: data.created().ok(),
    }))
}
