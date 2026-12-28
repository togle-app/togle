//! Project visibility is local to this computer. A device-specific choice
//! belongs to one membership, never to a display name or a relay connection.
use super::{Setup, access::Access, broker};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::RwLock,
};
use togle_native_reach::{DeviceKind, Pass, Roster};
use togle_session::ProjectSharing;

const FILE: &str = "device-sharing.json";
// Only a missing preference may inherit the launcher settings.
static LOCAL: RwLock<Option<Choices>> = RwLock::new(None);

#[derive(Clone, Default, Serialize, Deserialize)]
struct Choices {
    default: ProjectSharing,
    devices: BTreeMap<String, Selection>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Selection {
    owner: String,
    membership: u64,
    sharing: ProjectSharing,
}

/// Older hosts only understand the two top-level fields. They must see Off
/// if there are exceptions, even if the default is to show every project.
#[derive(Serialize, Deserialize)]
struct Saved {
    #[serde(flatten)]
    legacy: ProjectSharing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choices: Option<Choices>,
}

impl Choices {
    fn bytes(&self) -> Result<Vec<u8>> {
        let saved = if self.devices.is_empty() {
            Saved {
                legacy: self.default.clone(),
                choices: None,
            }
        } else {
            Saved {
                legacy: ProjectSharing::default(),
                choices: Some(self.clone()),
            }
        };
        Ok(serde_json::to_vec(&saved)?)
    }

    fn selected(&self, book: &Roster, pass: &Pass) -> Option<ProjectSharing> {
        let choice = self.devices.get(&pass.keys.device)?;
        Some(
            if choice.owner == book.owner().device && choice.membership == pass.membership() {
                choice.sharing.clone()
            } else {
                ProjectSharing::default()
            },
        )
    }
}

/// Keep the scope together with the starting folder all the way through
/// request handling. Two callers can have the same start and different limits.
#[derive(Clone, Debug, Eq, PartialEq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct SharedFolder {
    pub(super) folder: PathBuf,
    pub(crate) everything: bool,
}

impl std::ops::Deref for SharedFolder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.folder
    }
}

impl SharedFolder {
    pub(super) fn now() -> Option<Self> {
        Some(Self {
            folder: broker::shared_folder()?,
            everything: broker::shares_everything(),
        })
    }

    pub(super) fn from_choice(choice: ProjectSharing) -> Option<Self> {
        let folder = choice.folder?;
        (folder.is_dir() && folder.canonicalize().ok().as_ref() == Some(&folder)).then_some(Self {
            folder,
            everything: choice.all_projects,
        })
    }

    pub(crate) fn for_peer(book: &Roster, pass: &Pass) -> Option<Self> {
        match selected(book, pass) {
            Some(choice) => Self::from_choice(choice),
            None => Self::now(),
        }
    }

    pub(super) fn for_device(book: &Roster, device: &str, at: u64) -> Option<Self> {
        book.trusted(device, at)
            .and_then(|pass| Self::for_peer(book, pass))
    }

    pub(super) fn choice(&self) -> ProjectSharing {
        ProjectSharing {
            folder: Some(self.folder.clone()),
            all_projects: self.everything,
        }
    }

    #[cfg(test)]
    pub(crate) fn test(path: &Path) -> Self {
        Self {
            folder: path.into(),
            everything: broker::shares_everything(),
        }
    }
}

fn validate(mut choice: ProjectSharing) -> Result<ProjectSharing> {
    if let Some(folder) = &choice.folder {
        ensure!(
            folder.is_absolute() && folder.is_dir(),
            "Choose an existing folder on this computer."
        );
        choice.folder = Some(folder.canonicalize()?);
    } else {
        ensure!(!choice.all_projects, "Choose a starting folder first.");
    }
    Ok(choice)
}

fn read(root: &Path) -> Option<Choices> {
    let bytes = match std::fs::read(root.join(FILE)) {
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        Err(_) => return Some(Choices::default()),
        Ok(bytes) => bytes,
    };
    let Ok(saved) = serde_json::from_slice::<Saved>(&bytes) else {
        return Some(Choices::default());
    };
    let mut choices = saved.choices.unwrap_or_else(|| Choices {
        default: saved.legacy,
        ..Default::default()
    });
    // A missing or redirected folder never falls back to a wider default.
    for choice in std::iter::once(&mut choices.default)
        .chain(choices.devices.values_mut().map(|v| &mut v.sharing))
    {
        if validate(choice.clone()).ok().as_ref() != Some(choice) {
            *choice = ProjectSharing::default();
        }
    }
    Some(choices)
}

pub(crate) fn load(root: &Path) {
    if std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none() {
        *LOCAL.write().unwrap() = read(root);
    }
}

pub(super) fn local() -> Option<ProjectSharing> {
    LOCAL.read().unwrap().as_ref().map(|s| s.default.clone())
}

pub(super) fn all() -> Option<bool> {
    LOCAL
        .read()
        .unwrap()
        .as_ref()
        .map(|s| s.default.all_projects)
}

/// Reject an unshared project before opening the account vault. This is
/// only a fast negative check. The live membership must still match.
pub(super) fn may_share(device: &str, folder: &Path) -> bool {
    if let Some(choices) = LOCAL.read().unwrap().as_ref() {
        let choice = choices
            .devices
            .get(device)
            .map(|entry| &entry.sharing)
            .unwrap_or(&choices.default);
        return choice.folder.as_deref() == Some(folder);
    }
    broker::shared_folder().as_deref() == Some(folder)
}

pub(super) fn selected(book: &Roster, pass: &Pass) -> Option<ProjectSharing> {
    LOCAL.read().unwrap().as_ref()?.selected(book, pass)
}

pub(super) fn all_for(book: &Roster, pass: &Pass) -> bool {
    selected(book, pass).map_or_else(broker::shares_everything, |s| s.all_projects)
}

impl Setup {
    pub(crate) fn set_sharing(
        &mut self,
        device: Option<&str>,
        choice: ProjectSharing,
    ) -> Result<Vec<String>> {
        let choice = validate(choice)?;
        let status = self.status()?;
        ensure!(
            status.available && !status.headless && status.paired && !status.busy,
            "Choose sharing on the paired computer when setup is complete."
        );
        let (identity, joined, at) = self.membership()?;
        let book = &joined.roster;
        let mut choices = LOCAL.read().unwrap().clone().unwrap_or_else(|| Choices {
            default: status.project_sharing.clone().unwrap_or_default(),
            ..Default::default()
        });
        let affected = if let Some(id) = device {
            let pass = book
                .trusted(id, at)
                .filter(|p| {
                    matches!(p.role, DeviceKind::Computer | DeviceKind::Phone)
                        && p.keys.device != identity.public_keys().device
                })
                .context("Choose a paired computer or phone.")?;
            if choices
                .selected(book, pass)
                .as_ref()
                .unwrap_or(&choices.default)
                == &choice
            {
                return Ok(Vec::new());
            }
            choices.devices.insert(
                id.into(),
                Selection {
                    owner: book.owner().device.clone(),
                    membership: pass.membership(),
                    sharing: choice.clone(),
                },
            );
            vec![id.to_string()]
        } else {
            if choices.devices.is_empty() && choices.default == choice {
                return Ok(Vec::new());
            }
            choices.devices.clear();
            choices.default = choice.clone();
            status
                .hosts
                .into_iter()
                .map(|p| p.device)
                .chain(status.phones.into_iter().map(|p| p.device))
                .collect()
        };
        // Never wait for the broker while holding its host lock. Reconnect
        // after saving to drop in-flight answers and old terminal views.
        let _serving = self
            .signal
            .0
            .serving
            .try_lock()
            .map_err(|_| anyhow::anyhow!("A device request is in progress. Try again."))?;
        let bytes = choices.bytes()?;
        self.access.clear_sharing(book, device, at)?;
        crate::save::now(|| crate::save::bytes(&self.root.join(FILE), bytes))?;
        *LOCAL.write().unwrap() = Some(choices);
        self.access = Access::new(&self.root);
        self.signal.leave();
        self.notice = Some(
            match (device, choice.folder.is_some()) {
                (Some(_), true) => {
                    "Project sharing updated for this device. Choose its permissions below."
                }
                (Some(_), false) => "Project sharing is off for this device.",
                (None, true) => "Project sharing updated. Choose the permissions for each device.",
                (None, false) => "Project sharing is off.",
            }
            .into(),
        );
        Ok(affected)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_folder_never_falls_back_to_sharing_all_projects() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(FILE);
        assert!(read(root.path()).map(|s| s.default).is_none());
        let off = ProjectSharing::default();
        assert!(
            validate(ProjectSharing {
                folder: None,
                all_projects: true
            })
            .is_err()
        );
        assert!(
            validate(ProjectSharing {
                folder: Some("relative".into()),
                all_projects: false
            })
            .is_err()
        );
        let folder = tempfile::tempdir().unwrap();
        for all_projects in [false, true] {
            let choice = validate(ProjectSharing {
                folder: Some(folder.path().into()),
                all_projects,
            })
            .unwrap();
            std::fs::write(&path, serde_json::to_vec(&choice).unwrap()).unwrap();
            assert_eq!(read(root.path()).map(|s| s.default), Some(choice));
        }
        drop(folder);
        assert_eq!(read(root.path()).map(|s| s.default), Some(off.clone()));
        std::fs::write(&path, "broken").unwrap();
        assert_eq!(read(root.path()).map(|s| s.default), Some(off.clone()));
        std::fs::write(&path, serde_json::to_vec(&off).unwrap()).unwrap();
        assert_eq!(read(root.path()).map(|s| s.default), Some(off));
    }
}
