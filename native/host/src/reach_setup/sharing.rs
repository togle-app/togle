//! One host owns the data directory and serves one project selection. The
//! desktop can change it without changing the environment of its programs.
use super::{
    Setup,
    access::Access,
    broker,
    vault::{self, Record},
};
use anyhow::{Result, ensure};
use std::{io::ErrorKind, path::Path, sync::RwLock};
use togle_session::ProjectSharing;

const FILE: &str = "device-sharing.json";
// None means no local choice yet. An explicit Off overrides launcher defaults.
static LOCAL: RwLock<Option<ProjectSharing>> = RwLock::new(None);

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

fn read(root: &Path) -> Option<ProjectSharing> {
    // Only a missing preference may inherit a launcher setting. Never fall
    // back to every project if a saved path moved or a file was damaged.
    match std::fs::read(root.join(FILE)) {
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Ok(bytes) => Some(
            serde_json::from_slice::<ProjectSharing>(&bytes)
                .ok()
                .filter(|saved| validate(saved.clone()).ok().as_ref() == Some(saved))
                .unwrap_or_default(),
        ),
        Err(_) => Some(ProjectSharing::default()),
    }
}

pub(crate) fn load(root: &Path) {
    if std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none() {
        *LOCAL.write().unwrap() = read(root);
    }
}

pub(super) fn local() -> Option<ProjectSharing> {
    LOCAL.read().unwrap().clone()
}

pub(super) fn all() -> Option<bool> {
    LOCAL.read().unwrap().as_ref().map(|s| s.all_projects)
}

impl Setup {
    pub(crate) fn set_sharing(&mut self, choice: ProjectSharing) -> Result<Vec<String>> {
        let choice = validate(choice)?;
        let status = self.status()?;
        ensure!(
            status.available && !status.headless && status.paired && !status.busy,
            "Choose sharing on the paired computer when setup is complete."
        );
        if status.project_sharing.as_ref() == Some(&choice) {
            return Ok(Vec::new());
        }
        // The broker can be waiting for the host lock held by this request.
        let _serving = self
            .signal
            .0
            .serving
            .try_lock()
            .map_err(|_| anyhow::anyhow!("A device request is in progress. Try again."))?;
        // Never resurrect an old control grant by switching back to a folder.
        let vault = vault::open(&self.root)?;
        for record in [
            Record::ChatGrants,
            Record::ProjectTaskGrants,
            Record::GeniGrants,
        ] {
            vault.save(record, "{}")?;
        }
        let bytes = serde_json::to_vec(&choice)?;
        crate::save::now(|| crate::save::bytes(&self.root.join(FILE), bytes))?;
        *LOCAL.write().unwrap() = Some(choice);
        self.access = Access::new(&self.root);
        self.signal.leave();
        self.notice = Some(
            if broker::shared_folder().is_some() {
                "Project sharing updated. Choose the permissions for each device."
            } else {
                "Project sharing is off."
            }
            .into(),
        );
        Ok(status
            .hosts
            .into_iter()
            .map(|p| p.device)
            .chain(status.phones.into_iter().map(|p| p.device))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_folder_never_falls_back_to_sharing_all_projects() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(FILE);
        assert!(read(root.path()).is_none());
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
            assert_eq!(read(root.path()), Some(choice));
        }
        drop(folder);
        assert_eq!(read(root.path()), Some(off.clone()));
        std::fs::write(&path, "broken").unwrap();
        assert_eq!(read(root.path()), Some(off.clone()));
        std::fs::write(&path, serde_json::to_vec(&off).unwrap()).unwrap();
        assert_eq!(read(root.path()), Some(off));
    }
}
