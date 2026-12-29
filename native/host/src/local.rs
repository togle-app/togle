use crate::codex::dev_home;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::Read;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use togle_session::{AgentProfile, InstalledAgent, LocalSetup, Provider, TaskAccount};

pub(crate) mod accounts;
pub(crate) mod directory;
mod environment;
mod labels;
pub(crate) mod offers;
pub(crate) mod programs;
pub(crate) use accounts::same as same_folder;
pub(crate) use environment::for_program as environment;
pub use programs::executable;

/// The data directory of the earlier Dev desktop, never the production profile.
pub(crate) fn earlier_dev() -> Option<PathBuf> {
    let dir = |key: &str| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    #[cfg(windows)]
    let config = dir("APPDATA")?;
    #[cfg(target_os = "macos")]
    let config = dir("HOME")?.join("Library/Application Support");
    #[cfg(not(any(windows, target_os = "macos")))]
    let config = dir("XDG_CONFIG_HOME").or_else(|| Some(dir("HOME")?.join(".config")))?;
    Some(config.join("togle-dev"))
}

#[cfg(unix)]
pub(crate) type ProjectId = (u64, u64);
#[cfg(not(unix))]
pub(crate) type ProjectId = std::time::SystemTime;

/// A review expires if a different folder replaces the one at this path.
pub(crate) fn project_id(path: &Path) -> Result<ProjectId> {
    let meta = path.metadata()?;
    ensure!(
        meta.is_dir() && path.canonicalize()? == path,
        "Choose an existing project folder."
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    Ok(meta.created()?)
}

pub fn claim_data() -> io::Result<File> {
    let directory = dev_home().map_err(io::Error::other)?;
    let lock = claim_data_at(&directory)?;
    let staged = crate::server::staged();
    crate::earlier_data::keep(&directory, staged).map_err(io::Error::other)?;
    Ok(lock)
}

pub(crate) fn claim_data_at(directory: &Path) -> io::Result<File> {
    let path = directory.join("host.lock");
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
        crate::server::check_directory(&path, false)?;
    }
    #[cfg(windows)]
    fs::create_dir_all(directory)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    lock.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => io::Error::new(
            ErrorKind::WouldBlock,
            "The Native Dev data directory is already in use",
        ),
        fs::TryLockError::Error(error) => error,
    })?;
    Ok(lock)
}

/// One sign-in of an agent, with the settings and conversations beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Account {
    pub provider: Provider,
    pub id: String,
    /// The folder that the agent uses.
    pub home: PathBuf,
    /// The folder with Togle's notes about it. An account made in Togle has
    /// one folder for both.
    pub notes: PathBuf,
}

impl Account {
    #[cfg(test)]
    pub fn own(provider: Provider, home: &Path) -> Self {
        Self {
            provider,
            id: "test".into(),
            home: home.to_owned(),
            notes: home.to_owned(),
        }
    }

    /// Notes a made-up account of a person in a made-up data folder.
    #[cfg(test)]
    pub fn note_for_test(root: &Path, provider: Provider, id: &str, home: &Path) -> AgentProfile {
        let profile = AgentProfile {
            provider,
            id: id.into(),
            name: "Default".into(),
        };
        let notes = root.join(provider.key()).join(id);
        fs::create_dir_all(&notes).unwrap();
        let saved = Saved {
            deleted: false,
            profile: profile.clone(),
            home: Some(home.to_owned()),
        };
        write_saved(&notes, &saved, true).unwrap();
        profile
    }

    /// The person's own folder. Togle reads it, and only the agent writes.
    pub fn found(&self) -> bool {
        self.home != self.notes
    }

    /// Makes a folder for an account of Togle's own, never for another one.
    pub fn prepare(&self) -> Result<()> {
        if !self.found() {
            fs::create_dir_all(&self.home)?;
        } else {
            ensure!(
                self.home.is_dir() || accounts::ordinary(self.provider, &self.home),
                "The folder of this {} account is no longer on this computer.",
                self.provider.label()
            );
        }
        Ok(())
    }
}

pub(crate) fn account(provider: Provider, id: &str) -> Result<Account> {
    account_in(&dev_home()?, provider, id)
}

pub(crate) fn account_in(root: &Path, provider: Provider, id: &str) -> Result<Account> {
    let notes = notes_in(root, provider, id)?;
    let id = id.to_ascii_lowercase();
    let home = match read_saved(&notes, provider, &id) {
        Ok(saved) => saved.home,
        // A folder without a note is one that Togle is about to set up.
        Err(_) if !note(&notes).try_exists()? => None,
        Err(error) => return Err(error),
    };
    Ok(Account {
        provider,
        id,
        home: home.unwrap_or_else(|| notes.clone()),
        notes,
    })
}

pub fn home(provider: Provider, id: &str) -> Result<PathBuf> {
    Ok(account(provider, id)?.home)
}

fn notes_in(root: &Path, provider: Provider, id: &str) -> Result<PathBuf> {
    ensure!(
        !id.is_empty()
            && id.len() <= 40
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "Use letters, digits and hyphens in a Native Dev profile ID"
    );
    Ok(root.join(provider.key()).join(id.to_ascii_lowercase()))
}

#[cfg(windows)]
mod hermes;

pub(crate) fn environment_home(provider: Provider, home: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    if provider == Provider::Hermes {
        let own = dev_home().is_ok_and(|root| home.starts_with(root));
        return hermes::environment_home(home, own);
    }
    #[cfg(not(windows))]
    let _ = provider;
    Ok(home.to_owned())
}

pub fn setup() -> Result<LocalSetup> {
    // A folder that cannot be noted now leaves the known accounts in place.
    let _ = accounts::refresh(&dev_home()?);
    let mut agents = Vec::new();
    let mut profiles = Vec::new();
    for provider in Provider::ALL {
        let (executable, managed) = programs::agent(provider);
        let listed = read_profiles(provider)?;
        if provider.interactive_only() && executable.is_none() && listed.is_empty() {
            continue;
        }
        agents.push(InstalledAgent {
            provider,
            executable,
            managed,
            can_install: false,
            installing: false,
            install_progress: None,
            install_error: None,
        });
        profiles.extend(listed);
    }
    let mut setup = LocalSetup {
        agents,
        can_delete_profiles: true,
        profiles,
        ..LocalSetup::default()
    };
    offers::Offers::new(&dev_home()?).arrange(&mut setup);
    Ok(setup)
}

pub fn profile(provider: Provider, id: &str) -> Result<AgentProfile> {
    profile_in(&dev_home()?, provider, id)
}

pub(crate) fn profile_in(root: &Path, provider: Provider, id: &str) -> Result<AgentProfile> {
    let mut saved = read_saved(&notes_in(root, provider, id)?, provider, id)?;
    ensure!(
        !saved.deleted,
        "This profile was permanently removed from Togle."
    );
    if let Some(labels) = labels::Labels::load(root) {
        let ordinary = saved
            .home
            .as_ref()
            .is_some_and(|home| accounts::ordinary(provider, home));
        labels.show(&mut saved, ordinary);
    }
    Ok(saved.profile)
}

/// What Togle keeps about an account. Only the profile leaves the host.
#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    /// Keep the id reserved and remember which account discovery must skip.
    /// The agent owns its home and the history that existing sessions use.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
    #[serde(flatten)]
    profile: AgentProfile,
    /// The agent's own folder, unless Togle made the account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    home: Option<PathBuf>,
}

pub(crate) fn note(notes: &Path) -> PathBuf {
    notes.join("togle-profile.json")
}

fn read_saved(notes: &Path, provider: Provider, id: &str) -> Result<Saved> {
    let file = File::open(note(notes)).context("Unknown Native Dev profile")?;
    let saved: Saved = serde_json::from_reader(io::BufReader::new(file))?;
    ensure!(
        saved.profile.provider == provider
            && saved.profile.id == id
            && saved.home.as_ref().is_none_or(|home| home.is_absolute()),
        "Native Dev profile metadata does not match its directory"
    );
    Ok(saved)
}

pub fn scheduled_profile(key: &str) -> Result<AgentProfile> {
    let (provider, id) = match key.split_once(':') {
        None => (Provider::Codex, key),
        Some(("claude", id)) => (Provider::Claude, id),
        Some(("hermes", id)) => (Provider::Hermes, id),
        Some(("grok", id)) => (Provider::Grok, id),
        Some(("agy", id)) => (Provider::Antigravity, id),
        _ => anyhow::bail!("Choose a supported agent profile"),
    };
    profile(provider, id)
}

/// The account of the tasks that the agent with this schedule key works on.
pub(crate) fn profile_account(key: &str) -> TaskAccount {
    let listed = Provider::ALL
        .into_iter()
        .flat_map(|provider| read_profiles(provider).unwrap_or_default());
    let mut named = listed.filter(|profile| profile.schedule_key() == key);
    named.next().map_or_else(TaskAccount::default, |profile| {
        TaskAccount::named(&profile.name)
    })
}

pub fn save(provider: Provider, id: Option<String>, name: &str) -> Result<AgentProfile> {
    ensure!(
        id.is_some() || provider.home_variable().is_some(),
        "Antigravity CLI uses the account signed in on this computer"
    );
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 60 && !name.chars().any(char::is_control),
        "Enter a profile name of 1 to 60 characters"
    );
    let _changes = accounts::CHANGES.lock().unwrap();
    let normalized = name.to_lowercase();
    ensure!(
        !read_profiles(provider)?.iter().any(|profile| {
            id.as_ref() != Some(&profile.id) && profile.name.to_lowercase() == normalized
        }),
        "Choose a different name for this profile"
    );
    let mut found = None;
    let id = if let Some(id) = id {
        let saved = read_saved(&notes_in(&dev_home()?, provider, &id)?, provider, &id)?;
        ensure!(
            !saved.deleted,
            "This profile was permanently removed from Togle."
        );
        found = saved.home;
        id
    } else {
        let parent = dev_home()?.join(provider.key());
        fs::create_dir_all(&parent)?;
        let mut selected = None;
        for index in 1..=512 {
            let id = format!("profile-{index}");
            match fs::create_dir(parent.join(&id)) {
                Ok(()) => {
                    selected = Some(id);
                    break;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        selected.context("The device has too many profiles")?
    };
    let notes = notes_in(&dev_home()?, provider, &id)?;
    let saved = Saved {
        deleted: false,
        profile: AgentProfile {
            provider,
            id,
            name: name.into(),
        },
        home: found,
    };
    write_saved(&notes, &saved, true)?;
    Ok(saved.profile)
}

pub(crate) fn delete_profile(root: &Path, profile: &AgentProfile) -> Result<()> {
    let _changes = accounts::CHANGES.lock().unwrap();
    let (provider, id) = (profile.provider, &profile.id);
    ensure!(
        profile_in(root, provider, id)? == *profile && offers::Offers::new(root).hides(profile),
        "This profile changed. Remove it from the launcher and review it again."
    );
    let notes = notes_in(root, provider, id)?;
    let mut saved = read_saved(&notes, provider, id)?;
    saved.profile.name.clear();
    saved.deleted = true;
    write_saved(&notes, &saved, true)
}

fn write_saved(notes: &Path, saved: &Saved, replace: bool) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(notes)?;
    serde_json::to_writer(file.as_file_mut(), saved)?;
    file.as_file().sync_all()?;
    let metadata = note(notes);
    if replace {
        file.persist(metadata)?;
    } else {
        file.persist_noclobber(metadata)?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyProfiles {
    profiles: Vec<LegacyProfile>,
    #[serde(default)]
    default_names: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct LegacyProfile {
    id: String,
    agent: Provider,
    name: String,
}

#[derive(Serialize)]
pub struct ProfileImport {
    new: Vec<AgentProfile>,
    existing: Vec<AgentProfile>,
    applied: bool,
}

pub fn import_profiles(source: &Path, apply: bool) -> Result<ProfileImport> {
    const LIMIT: u64 = 128 * 1024;
    ensure!(
        source.is_absolute(),
        "Use an absolute path to a copied agent profile list"
    );
    let file = File::open(source).context("Could not open the copied agent profile list")?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= LIMIT,
        "The copied profile list is too large"
    );
    let copied: LegacyProfiles = serde_json::from_reader(file.take(LIMIT))
        .context("Could not read the copied agent profiles")?;
    ensure!(
        copied.profiles.len() <= 20,
        "This profile list exceeds the original installation's limit"
    );
    let mut profiles = Vec::new();
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for original in copied.profiles {
        let suffix = original
            .id
            .strip_prefix(original.agent.key())
            .and_then(|id| id.strip_prefix("-p-"));
        ensure!(
            matches!(original.agent, Provider::Codex | Provider::Claude)
                && suffix.is_some_and(|id| id.len() == 20
                    && id
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))),
            "An imported profile has an invalid ID"
        );
        profiles.push(AgentProfile {
            id: original.id,
            provider: original.agent,
            name: original.name,
        });
    }
    for (agent, name) in copied.default_names {
        let provider = match agent.as_str() {
            "codex" => Provider::Codex,
            "claude" => Provider::Claude,
            _ => anyhow::bail!("This installation has an unknown default agent"),
        };
        profiles.push(AgentProfile {
            id: agent,
            provider,
            name,
        });
    }
    let mut current = read_profiles(Provider::Codex)?;
    current.extend(read_profiles(Provider::Claude)?);
    let mut result = ProfileImport {
        new: Vec::new(),
        existing: Vec::new(),
        applied: apply,
    };
    for mut profile in profiles {
        profile.name = profile.name.trim().to_owned();
        ensure!(
            !profile.name.is_empty()
                && profile.name.chars().count() <= 60
                && !profile.name.chars().any(char::is_control)
                && ids.insert((profile.provider, profile.id.clone()))
                && names.insert((profile.provider, profile.name.to_lowercase())),
            "The copied profile list contains an invalid or duplicate profile"
        );
        if current.iter().any(|row| {
            row.provider == profile.provider && row.id == profile.id && row.name == profile.name
        }) {
            result.existing.push(profile);
        } else {
            ensure!(
                !current.iter().any(|row| row.provider == profile.provider
                    && row.name.to_lowercase() == profile.name.to_lowercase())
                    && !notes_in(&dev_home()?, profile.provider, &profile.id)?.try_exists()?,
                "An imported profile conflicts with an existing Native Dev profile"
            );
            result.new.push(profile);
        }
    }
    if apply {
        for profile in &result.new {
            let directory = notes_in(&dev_home()?, profile.provider, &profile.id)?;
            fs::create_dir_all(
                directory
                    .parent()
                    .context("Invalid imported profile directory")?,
            )?;
            fs::create_dir(&directory)?;
            let saved = Saved {
                deleted: false,
                profile: profile.clone(),
                home: None,
            };
            if let Err(error) = write_saved(&directory, &saved, false) {
                let _ = fs::remove_dir(&directory);
                return Err(error);
            }
        }
    }
    Ok(result)
}

/// The accounts that can be used now. The person's ordinary one comes first.
pub(crate) fn read_profiles(provider: Provider) -> Result<Vec<AgentProfile>> {
    profiles_in(&dev_home()?, provider)
}

pub(crate) fn profiles_in(root: &Path, provider: Provider) -> Result<Vec<AgentProfile>> {
    let path = root.join(provider.key());
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let labels = labels::Labels::load(root);
    let mut profiles = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() || !note(&entry.path()).is_file() {
            continue;
        }
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        let mut saved = read_saved(&entry.path(), provider, &id)?;
        if saved.deleted {
            continue;
        }
        let ordinary = saved
            .home
            .as_ref()
            .is_some_and(|home| accounts::ordinary(provider, home));
        if ordinary || saved.home.as_ref().is_none_or(|home| home.is_dir()) {
            if let Some(labels) = &labels {
                labels.show(&mut saved, ordinary);
            }
            profiles.push((!ordinary, saved.profile));
        }
    }
    profiles.sort_by(|(left_last, left), (right_last, right)| {
        (left_last, &left.name, &left.id).cmp(&(right_last, &right.name, &right.id))
    });
    Ok(profiles.into_iter().map(|(_, profile)| profile).collect())
}

pub fn ambient_credentials() -> impl Iterator<Item = OsString> {
    std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| is_credential(name))
}

fn is_credential(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_uppercase();
    [
        "OPENAI_",
        "ANTHROPIC_",
        "CODEX_",
        "CLAUDE_CODE_OAUTH",
        "CLAUDE_CODE_USE_",
        "CLAUDE_CODE_AUTH",
        "CLAUDE_CONFIG_DIR",
        "HERMES_",
        "GROK_",
        "XAI_",
        "OPENROUTER_",
        "NOUS_",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
        || name.ends_with("_API_KEY")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_profiles_ignore_ambient_provider_keys_and_overrides() {
        for name in [
            "CODEX_HOME",
            "ANTHROPIC_API_KEY",
            "openrouter_api_key",
            "HERMES_MODEL_API_KEY",
            "HERMES_YOLO_MODE",
            "GROK_HOME",
            "XAI_TOKEN",
            "FIREWORKS_API_KEY",
            "NOUS_PORTAL_TOKEN",
        ] {
            assert!(is_credential(OsStr::new(name)));
        }
        for name in ["PATH", "LANG", "SYSTEMROOT", "HTTP_PROXY", "SSH_AUTH_SOCK"] {
            assert!(!is_credential(OsStr::new(name)));
        }
    }
}
