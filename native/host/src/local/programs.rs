//! Where the agents' programs are looked for. A host keeps the PATH it
//! started with, so it misses a program installed later. A host that a dock
//! or a service manager started has only the system's short PATH. This adds
//! the folders the person's own terminal would have, and the programs that
//! start afterwards get the same PATH.
use super::accounts;
use std::{
    collections::HashSet,
    ffi::OsString,
    path::{Path, PathBuf},
};
use togle_session::{ManagedAgentVersion, Provider};

#[cfg(windows)]
mod registry;
#[cfg(unix)]
mod shell;

pub fn executable(provider: Provider) -> Option<PathBuf> {
    resolve(provider).0
}

pub(crate) fn agent(provider: Provider) -> (Option<PathBuf>, Option<ManagedAgentVersion>) {
    let (path, managed) = resolve(provider);
    (path, managed.cloned())
}

// Keep the source of the winning path. An override is still an override
// even if it names a file inside the host's managed directory.
fn resolve(provider: Provider) -> (Option<PathBuf>, Option<&'static ManagedAgentVersion>) {
    let program = external(provider);
    #[cfg(feature = "agent-install")]
    if program.is_none()
        && let Some((path, version)) = crate::install::installed(provider)
    {
        return (Some(path), Some(version));
    }
    (program, None)
}

fn external(provider: Provider) -> Option<PathBuf> {
    let variable = format!("TOGLE_NATIVE_{}", provider.key().to_ascii_uppercase());
    if let Some(configured) = std::env::var_os(variable) {
        let configured = PathBuf::from(configured);
        if is_executable(&configured) {
            return Some(configured);
        }
    }
    installed(provider, &usual_folders())
        .or_else(|| installed(provider, &super::directory::folders_of(provider.key())))
        .or_else(|| {
            accounts::enabled()
                .then(|| installed(provider, &terminal_folders()))
                .flatten()
        })
}

fn installed(provider: Provider, folders: &[PathBuf]) -> Option<PathBuf> {
    folders.iter().find_map(|folder| {
        if let Some(path) = program_in(folder, provider.key()) {
            return Some(path);
        }
        #[cfg(windows)]
        if let Some(path) = npm_executable(provider, folder) {
            return Some(path);
        }
        None
    })
}

/// Where a program that the person names is on this computer. `more` holds
/// folders that only this program uses.
pub(crate) fn find(name: &str, more: &[PathBuf]) -> Option<PathBuf> {
    let path = Path::new(name);
    if path.is_absolute() {
        return path.is_file().then(|| path.to_owned());
    }
    if name.is_empty() || path.components().count() != 1 {
        return None;
    }
    let mut folders = merged(usual_folders(), more.to_vec());
    if accounts::enabled() {
        folders = merged(folders, terminal_folders());
    }
    find_in(name, &folders)
}

fn find_in(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let at = |file: &str| {
        folders
            .iter()
            .map(|folder| folder.join(file))
            .find(|path| path.is_absolute() && path.is_file())
    };
    #[cfg(windows)]
    {
        const KINDS: [&str; 4] = ["exe", "com", "cmd", "bat"];
        let named = Path::new(name)
            .extension()
            .is_some_and(|kind| KINDS.iter().any(|known| kind.eq_ignore_ascii_case(known)));
        if named {
            return at(name);
        }
        // An installed program comes before a file that npm made.
        KINDS.iter().find_map(|kind| at(&format!("{name}.{kind}")))
    }
    #[cfg(unix)]
    at(name).filter(|path| is_executable(path))
}

/// The person's own folder.
pub(super) fn person() -> Option<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn program_in(folder: &Path, name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    let path = folder.join(format!("{name}.exe"));
    #[cfg(unix)]
    let path = folder.join(name);
    is_executable(&path).then_some(path)
}

/// The PATH for a program this host starts. Nothing when this process has
/// every folder already.
pub(super) fn search_path() -> Option<OsString> {
    if !accounts::enabled() {
        return None;
    }
    let own = own_folders();
    let known = own.len();
    let merged = merged(own, terminal_folders());
    (merged.len() > known)
        .then(|| std::env::join_paths(merged).ok())
        .flatten()
}

fn own_folders() -> Vec<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect()
}

fn usual_folders() -> Vec<PathBuf> {
    merged(own_folders(), common_folders())
}

/// The folders a new terminal of this person would have.
fn terminal_folders() -> Vec<PathBuf> {
    #[cfg(windows)]
    let saved = registry::folders();
    #[cfg(unix)]
    let saved = shell::folders();
    merged(saved, common_folders())
}

/// Reads the login shell's PATH before the first agent is looked for.
pub(crate) fn prepare() {
    #[cfg(unix)]
    if accounts::enabled() {
        shell::ask();
    }
}

/// `first`, then each folder of `more` it does not have yet, in order.
fn merged(first: Vec<PathBuf>, more: Vec<PathBuf>) -> Vec<PathBuf> {
    fn key(folder: &Path) -> OsString {
        #[cfg(windows)]
        {
            let text = folder.to_string_lossy();
            text.trim_end_matches(['\\', '/']).to_lowercase().into()
        }
        #[cfg(unix)]
        folder.components().as_path().as_os_str().to_owned()
    }
    let mut seen: HashSet<_> = first.iter().map(|folder| key(folder)).collect();
    let mut folders = first;
    for folder in more {
        if !folder.as_os_str().is_empty() && seen.insert(key(&folder)) {
            folders.push(folder);
        }
    }
    folders
}

fn common_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    #[cfg(windows)]
    {
        if let Some(user) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            folders.push(user.join(".local").join("bin"));
        }
        if let Some(data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            folders.push(data.join("Microsoft").join("WinGet").join("Links"));
        }
        if let Some(data) = std::env::var_os("APPDATA").map(PathBuf::from) {
            folders.push(data.join("npm"));
        }
    }
    #[cfg(unix)]
    {
        if let Some(user) = std::env::var_os("HOME").map(PathBuf::from) {
            folders.push(user.join(".local/bin"));
        }
        if accounts::enabled() {
            #[cfg(target_os = "macos")]
            folders.push("/opt/homebrew/bin".into());
            folders.push("/usr/local/bin".into());
        }
    }
    folders
}

#[cfg(windows)]
fn npm_executable(provider: Provider, root: &Path) -> Option<PathBuf> {
    let modules = root.join("node_modules");
    let path = match provider {
        Provider::Codex => {
            let (package, triple) = match std::env::consts::ARCH {
                "x86_64" => ("codex-win32-x64", "x86_64-pc-windows-msvc"),
                "aarch64" => ("codex-win32-arm64", "aarch64-pc-windows-msvc"),
                _ => return None,
            };
            let relative = PathBuf::from("@openai")
                .join(package)
                .join("vendor")
                .join(triple)
                .join("bin/codex.exe");
            let nested = modules.join("@openai/codex/node_modules").join(&relative);
            if is_executable(&nested) {
                return Some(nested);
            }
            modules.join(relative)
        }
        Provider::Claude => {
            let scope = modules.join("@anthropic-ai");
            if !scope.is_dir() {
                return None;
            }
            let cli = scope.join("claude-code");
            let direct = cli.join("bin/claude.exe");
            if is_executable(&direct) {
                return Some(direct);
            }
            // npm can nest the platform package or hoist it beside the CLI.
            // Resolve its native executable without running a command shim.
            let package = match std::env::consts::ARCH {
                "x86_64" => "claude-code-win32-x64/claude.exe",
                "aarch64" => "claude-code-win32-arm64/claude.exe",
                _ => return None,
            };
            let nested = cli.join("node_modules/@anthropic-ai").join(package);
            if is_executable(&nested) {
                return Some(nested);
            }
            scope.join(package)
        }
        Provider::Hermes | Provider::Grok | Provider::Antigravity => return None,
    };
    is_executable(&path).then_some(path)
}

fn is_executable(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_adds_only_the_folders_this_host_misses() {
        let folders = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        #[cfg(windows)]
        assert_eq!(
            merged(
                folders(&[r"C:\Windows", r"C:\Tools\"]),
                folders(&[r"c:\tools", r"D:\New programs", "", r"C:\WINDOWS\"]),
            ),
            folders(&[r"C:\Windows", r"C:\Tools\", r"D:\New programs"])
        );
        #[cfg(unix)]
        assert_eq!(
            merged(
                folders(&["/usr/bin", "/opt/tools/"]),
                folders(&["/opt/tools", "/home/me/bin", "", "/OPT/tools"]),
            ),
            folders(&["/usr/bin", "/opt/tools/", "/home/me/bin", "/OPT/tools"])
        );
    }

    #[cfg(windows)]
    #[test]
    fn an_installed_program_comes_before_a_file_of_npm() {
        let parent = tempfile::tempdir().unwrap();
        let [first, second] = ["first", "second"].map(|name| {
            let folder = parent.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            folder
        });
        std::fs::write(first.join("gemini.cmd"), "").unwrap();
        let folders = [first.clone(), second.clone()];
        assert_eq!(find_in("gemini", &folders), Some(first.join("gemini.cmd")));
        std::fs::write(second.join("gemini.exe"), "").unwrap();
        assert_eq!(find_in("gemini", &folders), Some(second.join("gemini.exe")));
        assert_eq!(
            find_in("gemini.cmd", &folders),
            Some(first.join("gemini.cmd"))
        );
        assert_eq!(find_in("goose", &folders), None);
        assert_eq!(find(r"tools\gemini", &[]), None);
    }

    #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
    #[test]
    fn claude_finds_the_native_npm_package_for_this_machine_before_managed_fallback() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let scope = root.join("node_modules/@anthropic-ai");
        let cli = scope.join("claude-code");
        let (arch, other) = if cfg!(target_arch = "x86_64") {
            ("x64", "arm64")
        } else {
            ("arm64", "x64")
        };
        let package = |arch| format!("claude-code-win32-{arch}/claude.exe");
        let folders = [root.to_owned()];
        let found = || installed(Provider::Claude, &folders);
        let place = |path: PathBuf| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"fixture").unwrap();
            path
        };
        place(root.join("claude.cmd"));
        place(scope.join(package(other)));
        assert_eq!(found(), None);
        let hoisted = place(scope.join(package(arch)));
        assert_eq!(found(), Some(hoisted));
        let nested = place(cli.join("node_modules/@anthropic-ai").join(package(arch)));
        assert_eq!(found(), Some(nested));
        let direct = place(cli.join("bin/claude.exe"));
        assert_eq!(found(), Some(direct));
        let standalone = place(root.join("claude.exe"));
        assert_eq!(found(), Some(standalone));
    }

    #[test]
    fn a_program_is_found_by_its_name_in_the_first_folder_that_has_it() {
        let parent = tempfile::tempdir().unwrap();
        let [empty, first, second] = ["empty", "first", "second"].map(|name| {
            let folder = parent.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            folder
        });
        let name = if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        };
        for folder in [&first, &second] {
            std::fs::write(folder.join(name), b"program").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::Permissions::from_mode(0o700);
                std::fs::set_permissions(folder.join(name), mode).unwrap();
            }
        }
        let folders = [empty, first.clone(), second];
        assert_eq!(
            installed(Provider::Claude, &folders),
            Some(first.join(name))
        );
        assert_eq!(installed(Provider::Codex, &folders), None);
    }
}
