//! The name people know this computer by. Geni shows it next to answers and
//! actions, including before the computer is paired. A person can give it
//! another name than the one of the system.
#[cfg(any(feature = "reach-setup", test))]
use anyhow::{Context, Result};
#[cfg(any(feature = "reach-setup", test))]
use std::io::Write;
use std::{
    path::Path,
    sync::{Mutex, OnceLock},
};

/// The file with the name that someone chose.
const CHOSEN: &str = "computer-name";

/// Absent when the system reports nothing that can be shown.
pub(crate) fn name() -> Option<String> {
    static SYSTEM: OnceLock<Option<String>> = OnceLock::new();
    let system = || SYSTEM.get_or_init(|| shown(&reported()?)).clone();
    let mut chosen = cache().lock().unwrap_or_else(|lock| lock.into_inner());
    let chosen = chosen.get_or_insert_with(|| {
        let home = crate::codex::dev_home().ok()?;
        read(&home)
    });
    chosen.clone().or_else(system)
}

/// The chosen name, once it is read. A newer one replaces it.
fn cache() -> &'static Mutex<Option<Option<String>>> {
    static NAME: Mutex<Option<Option<String>>> = Mutex::new(None);
    &NAME
}

fn read(home: &Path) -> Option<String> {
    shown(&std::fs::read_to_string(home.join(CHOSEN)).ok()?)
}

/// Keeps the name in `home`, so it holds after a restart.
#[cfg(any(feature = "reach-setup", test))]
fn keep(home: &Path, name: &str) -> Result<()> {
    let save = || -> Result<()> {
        std::fs::create_dir_all(home)?;
        let mut temp = tempfile::NamedTempFile::new_in(home)?;
        temp.write_all(name.trim().as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(home.join(CHOSEN))?;
        Ok(())
    };
    save().context("Could not save this name. Try again.")
}

/// Gives this computer another name. The caller has checked it.
#[cfg(feature = "reach-setup")]
pub(crate) fn rename(name: &str) -> Result<()> {
    keep(&crate::codex::dev_home()?, name)?;
    *cache().lock().unwrap_or_else(|lock| lock.into_inner()) = Some(shown(name));
    Ok(())
}

/// For a sentence or a review, where some name has to stand.
#[cfg(feature = "geni-api")]
pub(crate) fn label() -> String {
    name().unwrap_or_else(|| "This computer".into())
}

#[cfg(windows)]
fn reported() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

#[cfg(unix)]
fn reported() -> Option<String> {
    let mut bytes = [0_u8; 256];
    // SAFETY: The buffer outlives the call, and its last byte stays zero.
    let result = unsafe { libc::gethostname(bytes.as_mut_ptr().cast(), bytes.len() - 1) };
    let end = bytes.iter().position(|byte| *byte == 0)?;
    (result == 0).then(|| String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// Bonjour adds `.local` on a Mac. It isn't part of the name.
fn shown(name: &str) -> Option<String> {
    let name = name.trim();
    let name = name.strip_suffix(".local").unwrap_or(name);
    let valid = !name.is_empty() && !name.chars().any(char::is_control);
    valid.then(|| name.chars().take(60).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_name_stays_after_a_restart() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(read(home.path()), None);
        keep(home.path(), " Work laptop ").unwrap();
        assert_eq!(read(home.path()), Some("Work laptop".into()));
        keep(home.path(), "Desk").unwrap();
        assert_eq!(read(home.path()), Some("Desk".into()));
    }

    #[test]
    fn a_system_name_is_shown_without_its_network_suffix() {
        assert_eq!(shown(" Studio-Mac.local "), Some("Studio-Mac".into()));
        assert_eq!(shown("VEGA"), Some("VEGA".into()));
        assert_eq!(shown(".local"), None);
        assert_eq!(shown("two\nlines"), None);
        assert_eq!(shown(&"x".repeat(200)).unwrap().len(), 60);
    }
}
