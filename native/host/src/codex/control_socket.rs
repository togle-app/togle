//! A control socket belongs to the profile server for its entire lifetime.
//! Long workspace paths may not fit in sockaddr_un even with a short suffix.
//! Only the socket moves. CODEX_HOME, account state and CLI history stay put.
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

pub(super) struct ControlSocket {
    pub path: PathBuf,
    pub address: String,
    _directory: Option<tempfile::TempDir>,
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
))]
const CAPACITY: usize = 104;
#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
)))]
const CAPACITY: usize = 108;

fn fits(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().len() < CAPACITY
}

impl ControlSocket {
    pub fn for_home(home: &Path) -> Result<Self> {
        let path = home.join("app-server-control/app-server-control.sock");
        if fits(&path) {
            return Ok(Self {
                path,
                address: "unix://".into(),
                _directory: None,
            });
        }
        let path = home.join(".t/s");
        if fits(&path) {
            return Self::named(path, None);
        }
        Self::temporary()
    }

    /// Short-lived account helpers must never claim the profile's usual
    /// socket. On some platforms a killed helper leaves a socket entry.
    pub(super) fn temporary() -> Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix("togle-").rand_bytes(12);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        for root in roots() {
            if !root.is_absolute() || !fits(&root.join("togle-000000000000/.t/s")) {
                continue;
            }
            let Ok(directory) = builder.tempdir_in(root) else {
                continue;
            };
            // Codex creates the immediate parent itself and applies its
            // private ACL. The outer random directory owns its lifetime.
            let path = directory.path().join(".t/s");
            if fits(&path) && path.to_str().is_some() {
                return Self::named(path, Some(directory));
            }
        }
        bail!(
            "Could not create a short private socket for the Codex profile. Check the local temporary folder."
        )
    }

    fn named(path: PathBuf, directory: Option<tempfile::TempDir>) -> Result<Self> {
        let name = path
            .to_str()
            .context("Choose a Unicode path for Native Dev data")?;
        let address = format!("unix://{name}");
        Ok(Self {
            path,
            address,
            _directory: directory,
        })
    }
}

#[cfg(windows)]
fn roots() -> Vec<PathBuf> {
    // TEMP can point into a long build tree. Keep the socket inside the
    // account's private directories, even when the Dev workspace is shared.
    let mut dirs = Vec::new();
    if let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        dirs.push(base.join("Temp"));
        dirs.push(base);
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        dirs.push(PathBuf::from(home));
    }
    dirs
}

#[cfg(unix)]
fn roots() -> Vec<PathBuf> {
    vec![std::env::temp_dir(), PathBuf::from("/tmp")]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_standard_and_compact_profile_addresses() -> Result<()> {
        let home = Path::new("tiny");
        let normal = ControlSocket::for_home(home)?;
        assert_eq!(normal.address, "unix://");
        assert_eq!(
            normal.path,
            home.join("app-server-control/app-server-control.sock")
        );
        let home = PathBuf::from("a".repeat(CAPACITY - 12));
        let compact = ControlSocket::for_home(&home)?;
        assert_eq!(compact.path, home.join(".t/s"));
        assert_eq!(
            compact.address,
            format!("unix://{}", compact.path.display())
        );
        Ok(())
    }
    #[test]
    fn two_long_unicode_profile_paths_get_independent_short_lived_sockets() -> Result<()> {
        let home = PathBuf::from("사".repeat(55));
        let first = ControlSocket::for_home(&home)?;
        let second = ControlSocket::for_home(&home.join("another"))?;
        let dir = first.path.parent().unwrap().parent().unwrap().to_owned();
        assert!(!first.path.parent().unwrap().exists());
        assert!(dir.is_dir() && fits(&first.path) && fits(&second.path));
        assert_ne!(first.path, second.path);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(dir.metadata()?.permissions().mode() & 0o777, 0o700);
        }
        drop(first);
        assert!(!dir.exists() && second.path.parent().unwrap().parent().unwrap().is_dir());
        Ok(())
    }
}
