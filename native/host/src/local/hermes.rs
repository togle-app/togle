//! Keep a Windows Hermes profile at its existing location. The launcher
//! compares the spelling of its saved Python environment with HERMES_HOME.
//! Switching path forms on an installed profile can trigger an unnecessary
//! dependency repair. New installations need room for deeply nested files.
use anyhow::{Context, Result};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub(super) fn environment_home(home: &Path, own: bool) -> Result<PathBuf> {
    let extended = home
        .canonicalize()
        .context("Could not open the Hermes profile")?;
    if let Ok(installs) = fs::read_dir(home.join("installs")) {
        for install in installs.flatten() {
            if !install.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let path = install.path().join("facts.json");
            let Some(recorded) = recorded_environment(&path) else {
                continue;
            };
            // The file can choose only the spelling, never a new path.
            if recorded.starts_with(home) {
                return Ok(home.to_owned());
            }
            if recorded.starts_with(&extended) {
                return Ok(extended);
            }
        }
    }
    // The person's own terminal has the ordinary spelling.
    Ok(if own { extended } else { home.to_owned() })
}

fn recorded_environment(path: &Path) -> Option<PathBuf> {
    let input = fs::File::open(path).ok()?.take(256 * 1024);
    let record: serde_json::Value = serde_json::from_reader(input).ok()?;
    let path = record.pointer("/packages/venv/environment")?.as_str()?;
    Some(PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_extended_paths_without_redirecting_existing_hermes_profiles() -> Result<()> {
        let parent = tempfile::tempdir()?;
        let dir = parent.path().join("profile with spaces");
        let install = dir.join("installs").join("runtime");
        fs::create_dir_all(&install)?;
        let canonical = dir.canonicalize()?;
        assert_eq!(environment_home(&dir, true)?, canonical);
        assert_eq!(environment_home(&dir, false)?, dir);
        let write = |home: &Path| {
            let record = serde_json::json!({"packages":{"venv":{"environment":home.join("installs/runtime/environments/1/venv")}}});
            fs::write(install.join("facts.json"), record.to_string())
        };
        write(&dir)?;
        assert_eq!(environment_home(&dir, true)?, dir);
        write(&canonical)?;
        assert_eq!(environment_home(&dir, true)?, canonical);
        assert_eq!(environment_home(&dir, false)?, canonical);
        write(&parent.path().join("another profile"))?;
        assert_eq!(environment_home(&dir, true)?, canonical);
        assert_eq!(environment_home(&dir, false)?, dir);
        Ok(())
    }
}
