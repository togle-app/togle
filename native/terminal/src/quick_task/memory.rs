//! The agent and the folder of the last task that started here. The box
//! opens with them again.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use togle_session::Provider;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Memory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<(Provider, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
}

impl Memory {
    pub fn file() -> Option<PathBuf> {
        let home = togle_native_host::dev_home().ok()?;
        Some(home.join("desktop-quick-task"))
    }

    pub fn load(path: &Path) -> Self {
        let text = std::fs::read(path).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string(self)?;
        togle_native_terminal::theme::save_desktop_setting(path, &text)
    }

    /// The folder, unless someone moved or deleted it since.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref().filter(|path| path.is_dir())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_agent_and_folder_are_there_after_a_restart() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("desktop-quick-task");
        assert_eq!(Memory::load(&path), Memory::default());
        let memory = Memory {
            agent: Some((Provider::Codex, "work".into())),
            folder: Some(home.path().join("Projekt ä")),
        };
        memory.save(&path).unwrap();
        let again = Memory::load(&path);
        assert_eq!(again, memory);
        assert_eq!(again.folder(), None, "the folder is not there");
        std::fs::create_dir(home.path().join("Projekt ä")).unwrap();
        assert_eq!(again.folder(), memory.folder.as_deref());
        std::fs::write(&path, "not a setting").unwrap();
        assert_eq!(Memory::load(&path), Memory::default());
    }
}
