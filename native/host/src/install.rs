use anyhow::{Context, Result, anyhow, ensure};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use togle_session::{InstalledAgent, ManagedAgentVersion, Provider};

mod download;
mod pins;
#[cfg(test)]
mod upgrades;
use download::{Progress, download};
use pins::{Catalog, catalog};

struct Pending {
    result: Receiver<Result<()>>,
    progress: Arc<Progress>,
}

#[derive(Deserialize)]
struct Release {
    version: String,
    sha512: BTreeMap<String, String>,
}

struct Package {
    version: String,
    url: String,
    digest: String,
    binary: PathBuf,
}

#[derive(Default)]
pub struct Installer {
    pending: BTreeMap<Provider, Pending>,
    errors: BTreeMap<Provider, String>,
}

impl Installer {
    pub fn busy(&mut self) -> bool {
        for provider in self.pending.keys().copied().collect::<Vec<_>>() {
            self.finish(provider);
        }
        !self.pending.is_empty()
    }

    pub fn start(&mut self, provider: Provider) -> Result<()> {
        ensure!(
            catalog(provider).is_some(),
            "This platform has no managed installer for that agent"
        );
        self.finish(provider);
        ensure!(
            !self.pending.contains_key(&provider),
            "This agent is already being installed"
        );
        let (executable, managed) = crate::local::programs::agent(provider);
        if !needs_install(executable.as_deref(), managed.as_ref()) {
            return Ok(());
        }
        let (finished, receiver) = std::sync::mpsc::sync_channel(1);
        self.errors.remove(&provider);
        let progress = Arc::new(Progress::default());
        self.pending.insert(
            provider,
            Pending {
                result: receiver,
                progress: Arc::clone(&progress),
            },
        );
        std::thread::spawn(move || {
            let _ = finished.send(install(provider, &progress));
        });
        Ok(())
    }

    pub fn status(&mut self, agent: &mut InstalledAgent) {
        let provider = agent.provider;
        if self.finish(provider) {
            // The worker may have published the new version since setup
            // resolved the executable. Respect overrides on this lookup too.
            (agent.executable, agent.managed) = crate::local::programs::agent(provider);
        }
        agent.can_install = catalog(provider).is_some()
            && needs_install(agent.executable.as_deref(), agent.managed.as_ref());
        agent.installing = self.pending.contains_key(&provider);
        agent.install_progress = self
            .pending
            .get(&provider)
            .map(|pending| pending.progress.snapshot());
        if !agent.can_install {
            // A previously failed install no longer describes the selected
            // program after an external CLI or an up-to-date copy takes over.
            self.errors.remove(&provider);
        }
        agent.install_error = self.errors.get(&provider).cloned();
    }

    fn finish(&mut self, provider: Provider) -> bool {
        let Some(pending) = self.pending.get(&provider) else {
            return false;
        };
        let result = match pending.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(anyhow!("The installer stopped")),
        };
        self.pending.remove(&provider);
        if let Err(error) = result {
            self.errors.insert(provider, error.to_string());
            return false;
        }
        true
    }
}

fn needs_install(executable: Option<&Path>, managed: Option<&ManagedAgentVersion>) -> bool {
    executable.is_none() || managed.is_some_and(|version| version.available.is_some())
}

pub fn installed(provider: Provider) -> Option<(PathBuf, &'static ManagedAgentVersion)> {
    catalog(provider)?.active(&install_root().ok()?)
}

fn install_root() -> Result<PathBuf> {
    Ok(crate::codex::dev_home()?.join("agent-programs"))
}

fn contained_binary(root: &Path, relative: &Path) -> Option<(PathBuf, fs::Metadata)> {
    let candidate = root.join(relative);
    let metadata = candidate.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() == 0 || !root.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    // Require the exact expected file. A link in a version directory must
    // not redirect us to an external binary or another managed version.
    let canonical = candidate.canonicalize().ok()?;
    (canonical.strip_prefix(root.canonicalize().ok()?).ok()? == relative)
        .then_some((candidate, metadata))
}

fn install(provider: Provider, progress: &Progress) -> Result<()> {
    install_at(provider, &install_root()?, progress).map(|_| ())
}

fn install_at(provider: Provider, root: &Path, progress: &Progress) -> Result<PathBuf> {
    let releases = catalog(provider).context("No verified package is available")?;
    publish(releases, root, |stage| {
        let archive = stage.join("package.tgz");
        download(&releases.target, &archive, progress)?;
        unpack(&archive, stage)
    })
}

fn publish(
    releases: &Catalog,
    root: &Path,
    extract: impl FnOnce(&Path) -> Result<()>,
) -> Result<PathBuf> {
    if let Some((path, version)) = releases.active(root)
        && version.available.is_none()
    {
        return Ok(path);
    }
    fs::create_dir_all(root)?;
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "Invalid managed package folder"
    );
    let destination = root.join(&releases.destination);
    let vacant = || -> Result<()> {
        ensure!(
            destination
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
            "This managed package directory already exists or is inaccessible"
        );
        Ok(())
    };
    vacant()?;
    let stage = tempfile::Builder::new()
        .prefix(".download-")
        .tempdir_in(root)?;
    extract(stage.path())?;
    let unpacked = stage.path().join("package");
    let (binary, _) = contained_binary(&unpacked, &releases.target.binary)
        .context("The verified archive has no agent executable")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(binary, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    let _ = binary;
    // The old directory is never changed or removed. Running terminals can
    // continue using the executable and its siblings for their entire lifetime.
    vacant()?;
    fs::rename(unpacked, &destination)?;
    Ok(destination.join(&releases.target.binary))
}

fn unpack(archive: &Path, into: &Path) -> Result<()> {
    #[cfg(windows)]
    let windows =
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
    #[cfg(windows)]
    let program = windows.join("System32/tar.exe");
    #[cfg(unix)]
    let program = PathBuf::from("/usr/bin/tar");
    let mut tar = Command::new(&program);
    tar.env_clear().arg("-xzf").arg(archive).arg("-C").arg(into);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        tar.env("SystemRoot", windows).creation_flags(0x08000000);
    }
    let output = tar
        .output()
        .context("Could not run the system archive extractor")?;
    ensure!(
        output.status.success(),
        "Could not extract the verified agent package"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "downloads the pinned Codex archive into a disposable test directory"]
    fn downloads_and_opens_the_pinned_codex_binary() {
        check_install(Provider::Codex);
    }

    #[test]
    #[ignore = "downloads the pinned Claude Code archive into a disposable test directory"]
    fn downloads_and_opens_the_pinned_claude_binary() {
        check_install(Provider::Claude);
    }

    fn check_install(provider: Provider) {
        let directory = tempfile::tempdir().unwrap();
        let program = install_at(provider, directory.path(), &Progress::default()).unwrap();
        let release = &catalog(provider).unwrap().target;
        let mut command = Command::new(program);
        for name in crate::local::ambient_credentials() {
            command.env_remove(name);
        }
        command.env(provider.home_variable().unwrap(), directory.path());
        let output = command.arg("--version").output().unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains(&release.version));
    }
}
