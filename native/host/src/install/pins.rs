use super::{Package, Release, contained_binary};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use togle_session::{ManagedAgentVersion, Provider};

// Keep the platforms on which each pin shipped when updating agent-packages.json.
// Only the current manifest can authorize a download. These entries let a host
// keep launching earlier verified installs until the person chooses to update.
const PLATFORMS: &[&str] = &[
    "win32-x64",
    "win32-arm64",
    "linux-x64",
    "linux-arm64",
    "darwin-x64",
    "darwin-arm64",
];
const HISTORY: &[(Provider, &str, &[&str])] = &[
    (Provider::Codex, "0.179.0", PLATFORMS),
    (Provider::Claude, "2.1.352", PLATFORMS),
];

pub(super) struct Catalog {
    pub target: Package,
    pub destination: String,
    paths: Vec<(PathBuf, ManagedAgentVersion)>,
}

pub(super) fn catalog(provider: Provider) -> Option<&'static Catalog> {
    static CODEX: LazyLock<Option<Catalog>> = LazyLock::new(|| load(Provider::Codex));
    static CLAUDE: LazyLock<Option<Catalog>> = LazyLock::new(|| load(Provider::Claude));
    match provider {
        Provider::Codex => CODEX.as_ref(),
        Provider::Claude => CLAUDE.as_ref(),
        Provider::Hermes | Provider::Grok | Provider::Antigravity => None,
    }
}

fn load(provider: Provider) -> Option<Catalog> {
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
    let releases: BTreeMap<String, Release> =
        serde_json::from_str(include_str!("../../agent-packages.json")).ok()?;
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
    let target = Package {
        version,
        url,
        digest,
        binary,
    };
    let history = HISTORY.iter().filter_map(|&(agent, pin, platforms)| {
        (provider == agent && platforms.contains(&platform.as_str())).then_some(pin)
    });
    Catalog::new(provider, target, history)
}

// Managed releases use stable major.minor.patch pins. Unknown formats are
// ineligible, so a textual comparison can never offer a downgrade.
fn number(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.');
    let mut key = [0; 3];
    for component in &mut key {
        let part = parts.next()?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *component = part.parse().ok()?;
    }
    parts.next().is_none().then_some(key)
}

impl Catalog {
    pub(super) fn new(
        provider: Provider,
        target: Package,
        history: impl IntoIterator<Item = &'static str>,
    ) -> Option<Self> {
        let mut pins = BTreeMap::new();
        for version in history {
            pins.insert(number(version)?, version.to_owned());
        }
        let current = number(&target.version)?;
        pins.insert(current, target.version.clone());
        let directory = |version: &str| format!("{}-{version}", provider.key());
        let paths = pins
            .into_iter()
            .rev()
            .map(|(key, installed)| {
                let relative = PathBuf::from(directory(&installed)).join(&target.binary);
                let available = (key < current).then(|| target.version.clone());
                (
                    relative,
                    ManagedAgentVersion {
                        installed,
                        available,
                    },
                )
            })
            .collect();
        Some(Self {
            destination: directory(&target.version),
            target,
            paths,
        })
    }

    pub(super) fn active(&self, root: &Path) -> Option<(PathBuf, &ManagedAgentVersion)> {
        // Probe exact paths newest first. Never discover runnable files from
        // arbitrary directory names, staging folders or a writable manifest.
        self.paths.iter().find_map(|(relative, version)| {
            let (path, metadata) = contained_binary(root, relative)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if metadata.permissions().mode() & 0o111 == 0 {
                    return None;
                }
            }
            #[cfg(windows)]
            let _ = metadata;
            Some((path, version))
        })
    }
}
