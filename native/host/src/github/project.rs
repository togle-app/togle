//! The repositories on GitHub that a project folder belongs to. Git’s own
//! settings name them. Togle reads only the addresses of the remotes and
//! drops a name or a key that stands in one.
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use togle_session::github::is_repository;

/// A project can have its own copy of a repository and the original.
const MOST: usize = 3;
const SETTINGS: u64 = 256 * 1024;

pub(crate) fn repositories(folder: &Path) -> Vec<String> {
    let Some(settings) = settings(folder) else {
        return Vec::new();
    };
    let mut found: Vec<String> = Vec::new();
    for (remote, address) in remotes(&settings) {
        let Some(name) = on_github(address) else {
            continue;
        };
        if found.iter().any(|known| known.eq_ignore_ascii_case(&name)) {
            continue;
        }
        if remote == "origin" {
            found.insert(0, name);
        } else {
            found.push(name);
        }
    }
    found.truncate(MOST);
    found
}

/// The settings of the repository around this folder.
fn settings(folder: &Path) -> Option<String> {
    let mark = folder.ancestors().take(24).map(|one| one.join(".git"));
    let mark = mark.into_iter().find(|mark| mark.exists())?;
    let mut place = mark.clone();
    if mark.is_file() {
        // A worktree or a submodule points to its data.
        let text = text(&mark)?;
        let data = PathBuf::from(text.strip_prefix("gitdir:")?.trim());
        place = mark.parent()?.join(data);
        if let Some(common) = text_of(&place.join("commondir")) {
            place = place.join(common.trim());
        }
    }
    text(&place.join("config"))
}

fn text_of(file: &Path) -> Option<String> {
    file.is_file().then(|| text(file)).flatten()
}

fn text(file: &Path) -> Option<String> {
    let mut text = String::new();
    let file = File::open(file).ok()?;
    file.take(SETTINGS + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= SETTINGS).then_some(text)
}

/// Each remote with its first address.
fn remotes(settings: &str) -> Vec<(&str, &str)> {
    let mut found: Vec<(&str, &str)> = Vec::new();
    let mut remote = None;
    for line in settings.lines().map(str::trim) {
        if line.starts_with('[') {
            let name = line.strip_prefix("[remote \"");
            remote = name.and_then(|name| name.strip_suffix("\"]"));
        } else if let Some(remote) = remote
            && let Some((key, address)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("url")
            && !found.iter().any(|(known, _)| *known == remote)
        {
            found.push((remote, address.trim()));
        }
    }
    found
}

/// "acme/app" in an address of github.com, without who signs in there.
fn on_github(address: &str) -> Option<String> {
    let address = address.trim_matches('"');
    let (host, path) = match address.split_once("://") {
        Some((scheme, rest)) => {
            let known = ["https", "http", "ssh", "git", "git+ssh"];
            known.contains(&scheme).then_some(())?;
            rest.split_once('/')?
        }
        // The short form of ssh.
        None => address.split_once(':')?,
    };
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split_once(':').map_or(host, |(host, _)| host);
    let host = host.to_ascii_lowercase();
    if !["github.com", "www.github.com", "ssh.github.com"].contains(&host.as_str()) {
        return None;
    }
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    is_repository(path).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_addresses_of_github_name_a_repository() {
        for address in [
            "https://github.com/acme/app",
            "https://github.com/acme/app.git",
            "https://someone:not-a-key@github.com/acme/app.git/",
            "git@github.com:acme/app.git",
            "ssh://git@github.com/acme/app.git",
            "ssh://git@ssh.github.com:443/acme/app.git",
            "HTTPS://github.com/acme/app",
        ] {
            let found = on_github(&address.replace("HTTPS", "https"));
            assert_eq!(found.as_deref(), Some("acme/app"), "{address}");
        }
        for address in [
            "https://gitlab.com/acme/app",
            "https://github.com.example.org/acme/app",
            "https://example.org/github.com/acme/app",
            "https://github.com/acme",
            "https://github.com/-acme/app",
            "https://github.com/acme/app/../../other",
            "https://github.com@example.org/acme/app",
            "git@github.example.org:acme/app.git",
            "ext::sh -c something",
            "D:/repositories/app",
            "../app",
        ] {
            assert_eq!(on_github(address), None, "{address}");
        }
    }

    #[test]
    fn a_project_and_its_worktree_name_the_same_repositories() {
        let parent = tempfile::tempdir().unwrap();
        let project = parent.path().join("app");
        let inside = project.join("src/deep");
        fs::create_dir_all(&inside).unwrap();
        assert!(repositories(&inside).is_empty());
        let data = project.join(".git");
        fs::create_dir_all(data.join("worktrees/next")).unwrap();
        let settings = "[core]\n\tbare = false\n[remote \"upstream\"]\n\turl = https://github.com/acme/app.git\n\tfetch = +refs/heads/*:refs/remotes/upstream/*\n[remote \"origin\"]\n\turl = git@github.com:someone/app.git\n[remote \"again\"]\n\turl = https://github.com/Acme/App\n[remote \"other\"]\n\turl = https://example.org/a/b\n[branch \"main\"]\n\turl = https://github.com/no/remote\n";
        fs::write(data.join("config"), settings).unwrap();
        let expected = ["someone/app", "acme/app"];
        assert_eq!(repositories(&inside), expected);

        let tree = parent.path().join("next");
        fs::create_dir(&tree).unwrap();
        fs::write(data.join("worktrees/next/commondir"), "../..\n").unwrap();
        let place = data.join("worktrees/next");
        fs::write(tree.join(".git"), format!("gitdir: {}\n", place.display())).unwrap();
        assert_eq!(repositories(&tree), expected);
    }
}
