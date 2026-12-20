use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use sha2::{Digest, Sha512};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;
use togle_session::{InstalledAgent, Provider};

const MAX_DOWNLOAD: usize = 320 * 1024 * 1024;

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
    pending: BTreeMap<Provider, Receiver<Result<()>>>,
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
            package(provider).is_some(),
            "This platform has no managed installer for that agent"
        );
        self.finish(provider);
        ensure!(
            !self.pending.contains_key(&provider),
            "This agent is already being installed"
        );
        if crate::local::executable(provider).is_some() {
            return Ok(());
        }
        let (finished, receiver) = std::sync::mpsc::sync_channel(1);
        self.errors.remove(&provider);
        self.pending.insert(provider, receiver);
        std::thread::spawn(move || {
            let _ = finished.send(install(provider));
        });
        Ok(())
    }

    pub fn status(&mut self, agent: &mut InstalledAgent) {
        let provider = agent.provider;
        self.finish(provider);
        agent.can_install = package(provider).is_some();
        agent.installing = self.pending.contains_key(&provider);
        agent.install_error = self.errors.get(&provider).cloned();
        if agent.executable.is_none() && !agent.installing && agent.install_error.is_none() {
            agent.executable = installed(provider);
        }
    }

    fn finish(&mut self, provider: Provider) {
        let Some(receiver) = self.pending.get(&provider) else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow!("The installer stopped")),
        };
        self.pending.remove(&provider);
        if let Err(error) = result {
            self.errors.insert(provider, error.to_string());
        }
    }
}

fn package(provider: Provider) -> Option<Package> {
    if provider == Provider::Hermes {
        return None;
    }
    let (platform, family) = match std::env::consts::OS {
        "windows" => ("win32", "pc-windows-msvc"),
        "macos" => ("darwin", "apple-darwin"),
        "linux" => ("linux", "unknown-linux-musl"),
        _ => return None,
    };
    let (arch, triple) = match std::env::consts::ARCH {
        "x86_64" => ("x64", "x86_64"),
        "aarch64" => ("arm64", "aarch64"),
        _ => return None,
    };
    let platform = format!("{platform}-{arch}");
    let releases: BTreeMap<String, Release> = serde_json::from_str(include_str!(
        "../../../src/main/runners/agent-packages.json"
    ))
    .ok()?;
    let release = releases.get(provider.key())?;
    let digest = release.sha512.get(&platform)?.clone();
    let version = release.version.clone();
    let suffix = std::env::consts::EXE_SUFFIX;
    let (url, binary) = if provider == Provider::Codex {
        (
            format!("https://registry.npmjs.org/@openai/codex/-/codex-{version}-{platform}.tgz"),
            PathBuf::from(format!("vendor/{triple}-{family}/bin/codex{suffix}")),
        )
    } else {
        let name = format!("claude-code-{platform}");
        (
            format!("https://registry.npmjs.org/@anthropic-ai/{name}/-/{name}-{version}.tgz"),
            PathBuf::from(format!("claude{suffix}")),
        )
    };
    Some(Package {
        version,
        url,
        digest,
        binary,
    })
}

pub fn installed(provider: Provider) -> Option<PathBuf> {
    let package = package(provider)?;
    let directory = install_root()
        .ok()?
        .join(format!("{}-{}", provider.key(), package.version));
    contained_binary(&directory, &package.binary)
}

fn install_root() -> Result<PathBuf> {
    Ok(crate::codex::dev_home()?.join("agent-programs"))
}

fn contained_binary(root: &Path, relative: &Path) -> Option<PathBuf> {
    if !root.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let candidate = root.join(relative);
    if !candidate.symlink_metadata().ok()?.is_file() {
        return None;
    }
    candidate
        .canonicalize()
        .ok()?
        .starts_with(root.canonicalize().ok()?)
        .then_some(candidate)
}

fn install(provider: Provider) -> Result<()> {
    install_at(provider, &install_root()?).map(|_| ())
}

fn install_at(provider: Provider, root: &Path) -> Result<PathBuf> {
    let package = package(provider).context("No verified package is available")?;
    fs::create_dir_all(root)?;
    let stage = tempfile::Builder::new()
        .prefix(".download-")
        .tempdir_in(root)?;
    let archive = stage.path().join("package.tgz");
    download(&package, &archive)?;
    unpack(&archive, stage.path())?;
    let unpacked = stage.path().join("package");
    let binary = contained_binary(&unpacked, &package.binary)
        .context("The verified archive has no agent executable")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(binary, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    let _ = binary;
    let destination = root.join(format!("{}-{}", provider.key(), package.version));
    ensure!(
        !destination.exists(),
        "This managed package directory already exists"
    );
    fs::rename(unpacked, &destination)?;
    contained_binary(&destination, &package.binary)
        .context("The installed agent executable is unavailable")
}

fn download(package: &Package, archive: &Path) -> Result<()> {
    let mut response = crate::network::agent(Duration::from_secs(600))
        .get(&package.url)
        .call()
        .map_err(|_| anyhow!("Could not download the verified agent package"))?;
    let mut body = response.body_mut().as_reader();
    let mut file = File::options().write(true).create_new(true).open(archive)?;
    let mut digest = Sha512::new();
    let mut total = 0;
    let mut buffer = [0; 32 * 1024];
    loop {
        let count = body
            .read(&mut buffer)
            .context("The agent download stopped before it finished")?;
        if count == 0 {
            break;
        }
        total += count;
        ensure!(
            total <= MAX_DOWNLOAD,
            "The agent archive exceeds the package size limit"
        );
        digest.update(&buffer[..count]);
        file.write_all(&buffer[..count])?;
    }
    ensure!(
        STANDARD.encode(digest.finalize()) == package.digest,
        "The agent package did not pass verification"
    );
    file.sync_all()?;
    Ok(())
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
        let program = install_at(provider, directory.path()).unwrap();
        let release = package(provider).unwrap();
        let mut command = Command::new(program);
        for name in crate::local::ambient_credentials() {
            command.env_remove(name);
        }
        command.env(provider.home_variable(), directory.path());
        let output = command.arg("--version").output().unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains(&release.version));
    }
}
