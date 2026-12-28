//! Accounts the person already uses with local agents. A
//! note in Togle's own data points to the folder that the agent uses, so the
//! same sign-in, settings and conversations appear here. Togle reads such a
//! folder. Only the agent itself writes to it.
use super::{Saved, note, read_saved, write_saved};
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use togle_session::{AgentProfile, Provider};

/// Accounts of one agent. The person can have more folders than this only
/// when something copies them.
const LIMIT: usize = 400;

/// The app and the worker of this computer set it. A test leaves it out, so
/// it never sees the accounts of the person who runs it.
pub(crate) fn enabled() -> bool {
    match std::env::var_os("TOGLE_NATIVE_FIND_AGENTS") {
        Some(value) => value == "1",
        None => !cfg!(debug_assertions),
    }
}

/// Packaged Dev can be opened without the development shell. In that
/// case offer the installed interactive CLIs without scanning other accounts
/// or importing conversations started outside Togle.
pub(crate) fn interactive_enabled() -> bool {
    enabled()
        || (!cfg!(test)
            && option_env!("TOGLE_NATIVE_PACKAGED_DEV_SERVICES").is_some()
            && std::env::var_os("TOGLE_NATIVE_FIND_AGENTS").is_none())
}

/// A rename and a new search must not choose the same name.
pub(super) static CHANGES: Mutex<()> = Mutex::new(());

/// The folders in which this person's programs keep their data.
#[derive(Clone, Debug, Default)]
struct Person {
    home: PathBuf,
    /// Outside the home folder on Windows.
    hermes: PathBuf,
    /// Data of the original Togle app, which keeps more accounts of its own.
    togle: Vec<PathBuf>,
    /// Folders that this computer's environment names.
    named: Vec<(Provider, PathBuf)>,
}

#[derive(Debug, PartialEq, Eq)]
struct Place {
    provider: Provider,
    folder: PathBuf,
    kind: Kind,
}

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    /// The one an agent uses when nobody chose another.
    Ordinary,
    Named(String),
    /// An account of the original app. Its name is not readable from here.
    Togle(String),
    Other,
}

impl Person {
    fn here() -> Option<Self> {
        let folder = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        #[cfg(windows)]
        let (home, hermes, data) = {
            let home = folder("USERPROFILE")?;
            let local = folder("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData\\Local"));
            let roaming = folder("APPDATA").unwrap_or_else(|| home.join("AppData\\Roaming"));
            (home, local.join("hermes"), roaming)
        };
        #[cfg(target_os = "macos")]
        let (home, hermes, data) = {
            let home = folder("HOME")?;
            let data = home.join("Library/Application Support");
            (home.clone(), home.join(".hermes"), data)
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        let (home, hermes, data) = {
            let home = folder("HOME")?;
            let data = folder("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
            (home.clone(), home.join(".hermes"), data)
        };
        Some(Self {
            home,
            hermes,
            togle: ["Togle", "togle-beta", "togle-dev"]
                .map(|name| data.join(name))
                .into(),
            named: Provider::ALL
                .into_iter()
                .filter_map(|provider| Some((provider, folder(provider.home_variable()?)?)))
                .collect(),
        })
    }

    fn ordinary(&self, provider: Provider) -> PathBuf {
        match provider {
            Provider::Claude => self.home.join(".claude"),
            Provider::Codex => self.home.join(".codex"),
            Provider::Hermes => self.hermes.clone(),
            Provider::Grok => self.home.join(".grok"),
            Provider::Antigravity => self.home.join(".gemini/antigravity-cli"),
        }
    }

    /// Every folder that holds an account, the ordinary ones first.
    fn places(&self, installed: impl Fn(Provider) -> bool) -> Vec<Place> {
        let mut places = Vec::new();
        for provider in Provider::ALL {
            let folder = self.ordinary(provider);
            // A new Claude Code asks for a sign-in and makes the folder.
            if holds(provider, &folder) || installed(provider) {
                places.push(Place {
                    provider,
                    folder,
                    kind: Kind::Ordinary,
                });
            }
        }
        for (name, folder) in folders_in(&self.home) {
            for provider in [Provider::Claude, Provider::Codex] {
                if let Some(label) = label(&name, provider)
                    && holds(provider, &folder)
                {
                    places.push(Place {
                        provider,
                        folder: folder.clone(),
                        kind: Kind::Named(label),
                    });
                }
            }
        }
        for (name, folder) in folders_in(&self.hermes.join("profiles")) {
            if holds(Provider::Hermes, &folder) {
                places.push(Place {
                    provider: Provider::Hermes,
                    folder,
                    kind: Kind::Named(name),
                });
            }
        }
        for (id, folder) in self.togle.iter().flat_map(|data| {
            // One look per folder: both names can lead to the same one.
            folders_in(&data.join("profiles"))
        }) {
            let folder = folder.join("config");
            if let Some(provider) = original(&id)
                && holds(provider, &folder)
            {
                places.push(Place {
                    provider,
                    folder,
                    kind: Kind::Togle(id),
                });
            }
        }
        for (provider, folder) in &self.named {
            if holds(*provider, folder) {
                places.push(Place {
                    provider: *provider,
                    folder: folder.clone(),
                    kind: Kind::Other,
                });
            }
        }
        places
    }
}

/// An agent with a sign-in, settings or conversations in this folder.
fn holds(provider: Provider, folder: &Path) -> bool {
    let names: &[&str] = match provider {
        Provider::Claude => &[".credentials.json", ".claude.json", "projects"],
        Provider::Codex => &["auth.json", "config.toml", "sessions"],
        Provider::Hermes => &["auth.json", "config.yaml", "state.db"],
        Provider::Grok => &["auth.json", "config.toml", "sessions"],
        Provider::Antigravity => &["settings.json", "conversations"],
    };
    folder.is_dir() && names.iter().any(|name| folder.join(name).exists())
}

/// The folders in one, by name. A link to a folder counts.
fn folders_in(parent: &Path) -> Vec<(String, PathBuf)> {
    let mut folders: Vec<_> = fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let path = entry.path();
            path.is_dir().then_some((name, path))
        })
        .collect();
    folders.sort();
    folders
}

/// The name for a folder like `.claude-work`: "Work".
fn label(folder: &str, provider: Provider) -> Option<String> {
    let start = provider.key().len() + 1;
    let (own, rest) = folder.split_at_checked(start)?;
    if !own.strip_prefix('.')?.eq_ignore_ascii_case(provider.key()) {
        return None;
    }
    let mut letters = rest.chars();
    let separator = |c: char| matches!(c, '-' | '_' | '.');
    if !letters.next().is_some_and(separator)
        || !letters.next().is_some_and(char::is_alphanumeric)
        || !letters.all(|c| c.is_alphanumeric() || separator(c))
    {
        return None;
    }
    let words = rest
        .split(separator)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if words.chars().all(|c| c.is_ascii_digit() || c == ' ') {
        return Some(format!("Account {words}"));
    }
    let mut letters = words.chars();
    let first = letters.next()?;
    Some(first.to_uppercase().chain(letters).collect())
}

/// The agent of an account that the original app made.
pub(super) fn original(id: &str) -> Option<Provider> {
    let (key, rest) = id.split_once("-p-")?;
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    if rest.len() != 20 || !rest.bytes().all(hex) {
        return None;
    }
    match key {
        "claude" => Some(Provider::Claude),
        "codex" => Some(Provider::Codex),
        _ => None,
    }
}

/// Whether an agent finds this account without being told where it is.
pub(super) fn ordinary(provider: Provider, home: &Path) -> bool {
    Person::here().is_some_and(|person| same(&person.ordinary(provider), home))
}

pub(crate) fn same(first: &Path, second: &Path) -> bool {
    first == second
        || matches!(
            (first.canonicalize(), second.canonicalize()),
            (Ok(first), Ok(second)) if first == second
        )
}

/// Notes the accounts that appeared since the last look.
pub(crate) fn refresh(root: &Path) -> Result<()> {
    if !interactive_enabled() {
        return Ok(());
    }
    let Some(person) = Person::here() else {
        return Ok(());
    };
    let installed = |provider| super::executable(provider).is_some();
    let places = if enabled() {
        person.places(installed)
    } else {
        Provider::ALL
            .into_iter()
            .filter(|p| p.interactive_only() && installed(*p))
            .map(|provider| Place {
                provider,
                folder: person.ordinary(provider),
                kind: Kind::Ordinary,
            })
            .collect()
    };
    register(root, &places)
}

fn register(root: &Path, places: &[Place]) -> Result<()> {
    let _changes = CHANGES.lock().unwrap();
    for provider in Provider::ALL {
        let mut known = saved(root, provider)?;
        for place in places.iter().filter(|place| place.provider == provider) {
            let folder = place.folder.canonicalize().ok();
            // Togle's own accounts are in the list already.
            if folder.as_ref().is_some_and(|folder| {
                root.canonicalize()
                    .is_ok_and(|root| folder.starts_with(root))
            }) || known.iter().any(|row| {
                row.home
                    .as_ref()
                    .is_some_and(|home| same(home, &place.folder))
            }) {
                continue;
            }
            // Not every file system name is a string that a note can hold.
            if place.folder.to_str().is_none() {
                continue;
            }
            if place.kind == Kind::Ordinary
                && let Some(moved) = known.iter_mut().find(|row| {
                    row.profile.id == provider.key()
                        && row.home.as_ref().is_some_and(|home| !home.is_dir())
                })
            {
                // The notes came along to another computer or user name.
                moved.home = Some(place.folder.clone());
                write_saved(&root.join(provider.key()).join(provider.key()), moved, true)?;
                continue;
            }
            if known.iter().filter(|row| row.home.is_some()).count() >= LIMIT {
                break;
            }
            let free = |id: &str| {
                !known.iter().any(|row| row.profile.id == id)
                    && !root.join(provider.key()).join(id).exists()
            };
            let id = match &place.kind {
                Kind::Ordinary if free(provider.key()) => provider.key().to_owned(),
                Kind::Togle(id) if free(id) => id.clone(),
                _ => {
                    let path = folder.as_deref().unwrap_or(&place.folder);
                    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
                    let mut id = format!("{}-f-", provider.key());
                    for byte in &digest[..10] {
                        id.push_str(&format!("{byte:02x}"));
                    }
                    if !free(&id) {
                        continue;
                    }
                    id
                }
            };
            let names: BTreeSet<_> = known
                .iter()
                .map(|row| row.profile.name.to_lowercase())
                .collect();
            let account = Saved {
                deleted: false,
                profile: AgentProfile {
                    provider,
                    name: name(&place.kind, &names),
                    id,
                },
                home: Some(place.folder.clone()),
            };
            let notes = root.join(provider.key()).join(&account.profile.id);
            fs::create_dir_all(&notes)?;
            write_saved(&notes, &account, false)?;
            known.push(account);
        }
    }
    Ok(())
}

/// A name that no other account of this agent has.
fn name(kind: &Kind, taken: &BTreeSet<String>) -> String {
    let free = |name: &String| !taken.contains(&name.to_lowercase());
    let wanted = match kind {
        Kind::Ordinary => Some("Default".to_owned()),
        Kind::Named(name) if AgentProfile::valid_shared_name(name) => Some(name.clone()),
        _ => None,
    };
    match wanted {
        Some(name) if free(&name) => name,
        Some(name) => (2..)
            .map(|number| format!("{name} {number}"))
            .find(free)
            .unwrap_or_default(),
        None => (2..)
            .map(|number| format!("Account {number}"))
            .find(free)
            .unwrap_or_default(),
    }
}

fn saved(root: &Path, provider: Provider) -> Result<Vec<Saved>> {
    let mut rows = Vec::new();
    for (id, folder) in folders_in(&root.join(provider.key())) {
        if note(&folder).is_file() {
            rows.push(read_saved(&folder, provider, &id)?);
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"{}").unwrap();
    }

    fn person(parent: &Path) -> Person {
        let home = parent.join("person");
        Person {
            hermes: home.join("hermes"),
            togle: vec![parent.join("togle-dev")],
            named: Vec::new(),
            home,
        }
    }

    fn rows(root: &Path, provider: Provider) -> Vec<(String, String, PathBuf)> {
        saved(root, provider)
            .unwrap()
            .into_iter()
            .map(|row| {
                (
                    row.profile.id,
                    row.profile.name,
                    row.home.unwrap_or_default(),
                )
            })
            .collect()
    }

    #[test]
    fn folder_names_become_account_names() {
        for (folder, name) in [
            (".claude-work", Some("Work")),
            (".claude_side.project-2", Some("Side project 2")),
            (".Claude-2", Some("Account 2")),
            (".claude-été", Some("Été")),
            (".claude", None),
            (".claude-", None),
            (".claude--work", None),
            (".claude work", None),
            (".claudette-work", None),
            (".codex-work", None),
            ("claude-work", None),
        ] {
            assert_eq!(label(folder, Provider::Claude).as_deref(), name, "{folder}");
        }
        assert_eq!(label(".codex-Tso", Provider::Codex).as_deref(), Some("Tso"));
    }

    #[test]
    fn finds_every_account_folder_and_no_other() {
        let parent = tempfile::tempdir().unwrap();
        let person = person(parent.path());
        let home = &person.home;
        write(home.join(".claude/projects/-work/one.jsonl"));
        write(home.join(".claude-roman/.credentials.json"));
        write(home.join(".claude-notes/readme.txt"));
        write(home.join(".claude.json"));
        write(home.join(".codex-side/auth.json"));
        write(home.join("hermes/config.yaml"));
        write(home.join("hermes/profiles/coder/state.db"));
        let id = "codex-p-0123456789abcdef0123";
        write(
            parent
                .path()
                .join("togle-dev/profiles")
                .join(id)
                .join("config/auth.json"),
        );
        write(
            parent
                .path()
                .join("togle-dev/profiles/codex-p-1/config/auth.json"),
        );
        let found = person.places(|_| false);
        let row = |provider, folder: PathBuf, kind| Place {
            provider,
            folder,
            kind,
        };
        let ordinary = |provider, folder| row(provider, folder, Kind::Ordinary);
        let named = |provider, folder, name: &str| row(provider, folder, Kind::Named(name.into()));
        assert_eq!(
            found,
            [
                ordinary(Provider::Claude, home.join(".claude")),
                ordinary(Provider::Hermes, home.join("hermes")),
                named(Provider::Claude, home.join(".claude-roman"), "Roman"),
                named(Provider::Codex, home.join(".codex-side"), "Side"),
                named(
                    Provider::Hermes,
                    home.join("hermes/profiles/coder"),
                    "coder"
                ),
                row(
                    Provider::Codex,
                    parent
                        .path()
                        .join("togle-dev/profiles")
                        .join(id)
                        .join("config"),
                    Kind::Togle(id.into())
                ),
            ]
        );
        // An agent that never ran is offered with its ordinary folder.
        assert!(
            person
                .places(|provider| provider == Provider::Codex)
                .contains(&ordinary(Provider::Codex, home.join(".codex")))
        );
    }

    #[test]
    fn notes_each_account_once_and_never_writes_into_its_folder() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("togle-native");
        let mut person = person(parent.path());
        write(person.home.join(".claude/.credentials.json"));
        write(person.home.join(".claude-roman/.credentials.json"));
        person.named = vec![
            (Provider::Claude, person.home.join(".claude-roman")),
            (Provider::Claude, parent.path().join("elsewhere")),
        ];
        write(parent.path().join("elsewhere/.claude.json"));
        // An account made in Togle keeps its ID and its name.
        write_own(&root, "claude", "Default");
        for _ in 0..2 {
            register(&root, &person.places(|_| false)).unwrap();
        }
        let rows = rows(&root, Provider::Claude);
        let homes: BTreeSet<_> = rows
            .iter()
            .map(|(_, name, home)| (name.as_str(), home.clone()))
            .collect();
        assert_eq!(
            homes,
            BTreeSet::from([
                ("Default", PathBuf::new()),
                ("Default 2", person.home.join(".claude")),
                ("Roman", person.home.join(".claude-roman")),
                ("Account 2", parent.path().join("elsewhere")),
            ])
        );
        assert!(
            rows.iter()
                .filter(|(id, ..)| id != "claude")
                .all(|(id, ..)| id.starts_with("claude-f-") && id.len() == 29)
        );
        for folder in [".claude", ".claude-roman"] {
            let names: Vec<_> = fs::read_dir(person.home.join(folder))
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(names, [".credentials.json"]);
        }
    }

    fn write_own(root: &Path, id: &str, name: &str) {
        let notes = root.join("claude").join(id);
        fs::create_dir_all(&notes).unwrap();
        let account = Saved {
            deleted: false,
            profile: AgentProfile {
                provider: Provider::Claude,
                id: id.into(),
                name: name.into(),
            },
            home: None,
        };
        write_saved(&notes, &account, false).unwrap();
    }

    #[test]
    fn only_a_removed_profile_can_be_deleted_and_discovery_leaves_it_deleted() {
        use crate::local::{delete_profile, offers::Offers, profile_in, profiles_in};
        use togle_session::launch::ProfileChoice;

        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("togle-native");
        let person = person(parent.path());
        let auth = person.home.join(".codex/auth.json");
        write(auth.clone());
        let places = person.places(|_| false);
        register(&root, &places).unwrap();
        let profile = profile_in(&root, Provider::Codex, "codex").unwrap();
        let offers = Offers::new(&root);
        assert!(delete_profile(&root, &profile).is_err());
        offers.choose(&profile, ProfileChoice::Hide).unwrap();
        let mut stale = profile.clone();
        stale.name.push('!');
        assert!(delete_profile(&root, &stale).is_err());
        offers.choose(&profile, ProfileChoice::Offer).unwrap();
        assert!(delete_profile(&root, &profile).is_err());
        offers.choose(&profile, ProfileChoice::Hide).unwrap();
        delete_profile(&root, &profile).unwrap();
        register(&root, &places).unwrap();
        assert!(profiles_in(&root, Provider::Codex).unwrap().is_empty());
        assert!(profile_in(&root, Provider::Codex, "codex").is_err());
        assert_eq!(fs::read(auth).unwrap(), b"{}");
    }

    #[test]
    fn the_ordinary_account_follows_a_renamed_home_folder() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("togle-native");
        let mut person = person(parent.path());
        write(person.home.join(".codex/auth.json"));
        register(&root, &person.places(|_| false)).unwrap();
        fs::rename(&person.home, parent.path().join("renamed")).unwrap();
        person.home = parent.path().join("renamed");
        person.hermes = person.home.join("hermes");
        register(&root, &person.places(|_| false)).unwrap();
        assert_eq!(
            rows(&root, Provider::Codex),
            [(
                "codex".to_owned(),
                "Default".to_owned(),
                person.home.join(".codex")
            )]
        );
    }
}
