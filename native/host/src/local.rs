use crate::codex::dev_home;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::Read;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use togle_session::{AgentProfile, InstalledAgent, LocalSetup, Provider};

pub fn claim_data() -> io::Result<File> {
    let directory = dev_home().map_err(io::Error::other)?;
    claim_data_at(&directory)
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

pub fn home(provider: Provider, id: &str) -> Result<PathBuf> {
    ensure!(
        !id.is_empty()
            && id.len() <= 40
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "Use letters, digits and hyphens in a Native Dev profile ID"
    );
    Ok(dev_home()?
        .join(provider.key())
        .join(id.to_ascii_lowercase()))
}

pub fn setup() -> Result<LocalSetup> {
    let mut agents = Vec::new();
    let mut profiles = Vec::new();
    for provider in Provider::ALL {
        agents.push(InstalledAgent {
            provider,
            executable: executable(provider),
            can_install: false,
            installing: false,
            install_error: None,
            profile_chat: acp_profile_program(provider).is_some(),
        });
        profiles.extend(read_profiles(provider)?);
    }
    Ok(LocalSetup { agents, profiles })
}

pub fn profile(provider: Provider, id: &str) -> Result<AgentProfile> {
    let dir = home(provider, id)?;
    let file = File::open(dir.join("togle-profile.json")).context("Unknown Native Dev profile")?;
    let profile: AgentProfile = serde_json::from_reader(file)?;
    ensure!(
        profile.provider == provider && profile.id == id,
        "Native Dev profile metadata does not match its directory"
    );
    Ok(profile)
}

pub fn scheduled_profile(key: &str) -> Result<AgentProfile> {
    let (provider, id) = match key.split_once(':') {
        None => (Provider::Codex, key),
        Some(("claude", id)) => (Provider::Claude, id),
        Some(("hermes", id)) => (Provider::Hermes, id),
        _ => anyhow::bail!("Choose a supported agent profile"),
    };
    profile(provider, id)
}

pub fn save(provider: Provider, id: Option<String>, name: &str) -> Result<AgentProfile> {
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 60 && !name.chars().any(char::is_control),
        "Enter a profile name of 1 to 60 characters"
    );
    let normalized = name.to_lowercase();
    ensure!(
        !read_profiles(provider)?.iter().any(|profile| {
            id.as_ref() != Some(&profile.id) && profile.name.to_lowercase() == normalized
        }),
        "Choose a different name for this profile"
    );
    let id = if let Some(id) = id {
        profile(provider, &id)?;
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
    let dir = home(provider, &id)?;
    let profile = AgentProfile {
        provider,
        id,
        name: name.into(),
    };
    write_profile(&dir, &profile, true)?;
    Ok(profile)
}

fn write_profile(directory: &Path, profile: &AgentProfile, replace: bool) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(file.as_file_mut(), profile)?;
    file.as_file().sync_all()?;
    let metadata = directory.join("togle-profile.json");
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
                    && !home(profile.provider, &profile.id)?.try_exists()?,
                "An imported profile conflicts with an existing Native Dev profile"
            );
            result.new.push(profile);
        }
    }
    if apply {
        for profile in &result.new {
            let directory = home(profile.provider, &profile.id)?;
            fs::create_dir_all(
                directory
                    .parent()
                    .context("Invalid imported profile directory")?,
            )?;
            fs::create_dir(&directory)?;
            if let Err(error) = write_profile(&directory, profile, false) {
                let _ = fs::remove_dir(&directory);
                return Err(error);
            }
        }
    }
    Ok(result)
}

fn read_profiles(provider: Provider) -> Result<Vec<AgentProfile>> {
    let path = dev_home()?.join(provider.key());
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut profiles = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() || !entry.path().join("togle-profile.json").is_file() {
            continue;
        }
        if let Ok(id) = entry.file_name().into_string() {
            profiles.push(profile(provider, &id)?);
        }
    }
    profiles.sort_by(|left, right| left.name.cmp(&right.name).then(left.id.cmp(&right.id)));
    Ok(profiles)
}

pub fn executable(provider: Provider) -> Option<PathBuf> {
    let variable = format!("TOGLE_NATIVE_{}", provider.key().to_ascii_uppercase());
    if let Some(configured) = std::env::var_os(variable) {
        let configured = PathBuf::from(configured);
        if is_executable(&configured) {
            return Some(configured);
        }
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    #[cfg(windows)]
    let name = format!("{}.exe", provider.key());
    #[cfg(windows)]
    let name = name.as_str();
    #[cfg(unix)]
    let name = provider.key();
    let external = std::env::split_paths(&path)
        .chain(common_bin_paths())
        .find_map(|dir| {
            let path = dir.join(name);
            if is_executable(&path) {
                return Some(path);
            }
            #[cfg(windows)]
            if let Some(path) = npm_executable(provider, &dir) {
                return Some(path);
            }
            None
        });
    #[cfg(feature = "agent-install")]
    {
        external.or_else(|| crate::install::installed(provider))
    }
    #[cfg(not(feature = "agent-install"))]
    external
}

pub fn acp_profile_program(provider: Provider) -> Option<PathBuf> {
    match provider {
        Provider::Codex => None,
        Provider::Hermes => executable(provider),
        Provider::Claude => {
            let configured = std::env::var_os("TOGLE_NATIVE_CLAUDE_ACP").map(PathBuf::from);
            let suffix = if cfg!(windows) { ".cmd" } else { "" };
            configured
                .into_iter()
                .chain(
                    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                        .map(|folder| folder.join(format!("claude-agent-acp{suffix}"))),
                )
                .find(|program| {
                    is_executable(program)
                        || cfg!(windows)
                            && program.is_absolute()
                            && program.is_file()
                            && program
                                .extension()
                                .is_some_and(|suffix| suffix.eq_ignore_ascii_case("cmd"))
                })
        }
    }
}

#[cfg(windows)]
fn npm_executable(provider: Provider, root: &Path) -> Option<PathBuf> {
    let modules = root.join("node_modules");
    let path = match provider {
        Provider::Codex => {
            let (package, triple) = match std::env::consts::ARCH {
                "x86_64" => ("codex-win32-x64", "x86_64-pc-windows-msvc"),
                "aarch64" => ("codex-win32-arm64", "aarch64-pc-windows-msvc"),
                _ => return None,
            };
            let relative = PathBuf::from("@openai")
                .join(package)
                .join("vendor")
                .join(triple)
                .join("bin/codex.exe");
            let nested = modules.join("@openai/codex/node_modules").join(&relative);
            if is_executable(&nested) {
                return Some(nested);
            }
            modules.join(relative)
        }
        Provider::Claude => modules.join("@anthropic-ai/claude-code/bin/claude.exe"),
        Provider::Hermes => return None,
    };
    is_executable(&path).then_some(path)
}

fn common_bin_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(windows)]
    {
        if let Some(user) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            paths.push(user.join(".local/bin"));
        }
        if let Some(appdata) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            paths.push(appdata.join("Microsoft/WinGet/Links"));
        }
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            paths.push(appdata.join("npm"));
        }
    }
    #[cfg(unix)]
    if let Some(user) = std::env::var_os("HOME").map(PathBuf::from) {
        paths.push(user.join(".local/bin"));
    }
    paths
}

fn is_executable(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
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
