//! Folders inside the one that this computer shares. Another device gets
//! names relative to it, never where it is on the disk.
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use togle_session::SharedFolders;

const PAGE: usize = 32;
const LONGEST: usize = 2_000;

fn named(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name.len() <= 255
        && !name
            .chars()
            .any(|c| matches!(c, '/' | '\\') || c.is_control())
}

/// The path of a folder as a device names it. The shared folder is "".
fn listed(folder: &str) -> bool {
    folder.len() <= LONGEST && (folder.is_empty() || folder.split('/').all(named))
}

/// Names that Windows keeps for itself or shows differently.
fn usual(name: &str) -> bool {
    if !cfg!(windows) {
        return true;
    }
    let stem = name.split('.').next().unwrap_or_default().to_lowercase();
    let port = |kind: &str| {
        let number = stem.strip_prefix(kind).unwrap_or_default();
        number.chars().count() == 1 && number.starts_with(|c| "123456789¹²³".contains(c))
    };
    !name.contains(['<', '>', ':', '"', '|', '?', '*'])
        && !name.ends_with(['.', ' '])
        && !matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        && !port("com")
        && !port("lpt")
}

/// Where such a folder is. `root` is the shared folder in its full form.
pub(crate) fn resolve(root: &Path, folder: &str) -> Result<PathBuf> {
    ensure!(listed(folder), "Choose a folder shared by the host.");
    let mut place = root.to_owned();
    place.extend(folder.split('/').filter(|part| !part.is_empty()));
    let actual = place.canonicalize().ok().filter(|path| path.is_dir());
    // A link that leads out of the shared folder ends up somewhere else.
    actual
        .filter(|actual| *actual == place)
        .context("That shared folder is unavailable. Choose another folder.")
}

pub(crate) fn list(root: &Path, folder: &str, offset: usize) -> Result<SharedFolders> {
    ensure!(
        offset.is_multiple_of(PAGE),
        "Choose a folder shared by the host."
    );
    let place = resolve(root, folder)?;
    let entries = fs::read_dir(place).context("The host could not read this shared folder.")?;
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| named(name) && folder.len() + name.len() < LONGEST)
        .collect();
    names.sort_by_cached_key(|name| (order(name), name.clone()));
    let end = offset + PAGE;
    Ok(SharedFolders {
        path: folder.to_owned(),
        next: (end < names.len()).then_some(end),
        names: names.into_iter().skip(offset).take(PAGE).collect(),
    })
}

/// Numbers count as numbers: "v2" comes before "v10".
fn order(name: &str) -> String {
    let mut key = String::new();
    let mut number = String::new();
    for letter in name.to_lowercase().chars().chain(['\0']) {
        if letter.is_ascii_digit() {
            number.push(letter);
            continue;
        }
        if !number.is_empty() {
            let digits = number.trim_start_matches('0');
            key.extend(char::from_u32(digits.len() as u32));
            key.push_str(digits);
            number.clear();
        }
        key.push(letter);
    }
    key
}

/// Creates a folder and returns its path as the device names it.
pub(crate) fn create(root: &Path, parent: &str, name: &str) -> Result<String> {
    let folder = if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    };
    ensure!(
        named(name) && usual(name) && !name.trim().is_empty() && listed(&folder),
        "Enter a valid folder name."
    );
    match fs::create_dir(resolve(root, parent)?.join(name)) {
        Ok(()) => {
            resolve(root, &folder)?;
        }
        // It may be there from a request whose answer was lost.
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            resolve(root, &folder)
                .map_err(|_| anyhow!("This name is already in use in that folder."))?;
        }
        Err(_) => bail!("The host could not create a folder here."),
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> (tempfile::TempDir, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("Shared");
        fs::create_dir_all(root.join("web/site")).unwrap();
        fs::create_dir(root.join("Api")).unwrap();
        fs::write(root.join("notes.txt"), "x").unwrap();
        fs::create_dir(home.path().join("Private")).unwrap();
        let root = root.canonicalize().unwrap();
        (home, root)
    }

    #[test]
    fn a_device_sees_folders_by_their_names_and_never_anything_outside() {
        let (_home, root) = shared();
        let top = list(&root, "", 0).unwrap();
        assert_eq!((top.path.as_str(), top.next), ("", None));
        assert_eq!(top.names, ["Api", "web"]);
        assert_eq!(list(&root, "web", 0).unwrap().names, ["site"]);
        assert_eq!(
            resolve(&root, "web/site").unwrap(),
            root.join("web").join("site")
        );
        assert_eq!(resolve(&root, "").unwrap(), root);
        let outside = [
            "..",
            "../Private",
            "web/../../Private",
            "/web",
            "web/",
            "web\\site",
            "C:",
            "gone",
            "notes.txt",
        ];
        for folder in outside {
            assert!(resolve(&root, folder).is_err(), "{folder}");
            assert!(list(&root, folder, 0).is_err(), "{folder}");
            assert!(create(&root, folder, "new").is_err(), "{folder}");
        }
        assert!(list(&root, "", 5).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_out_is_neither_shown_nor_followed() {
        let (home, root) = shared();
        std::os::unix::fs::symlink(home.path().join("Private"), root.join("link")).unwrap();
        assert_eq!(list(&root, "", 0).unwrap().names, ["Api", "web"]);
        assert!(resolve(&root, "link").is_err());
    }

    #[test]
    fn a_long_list_comes_in_pages_with_its_numbers_in_order() {
        let (_home, root) = shared();
        for number in 0..70 {
            fs::create_dir(root.join(format!("web/p{number}"))).unwrap();
        }
        let pages: Vec<_> = [0, 32, 64]
            .map(|offset| list(&root, "web", offset).unwrap())
            .into();
        assert_eq!(pages[0].next, Some(32));
        assert_eq!(pages[2].next, None);
        let all: Vec<_> = pages.into_iter().flat_map(|page| page.names).collect();
        assert_eq!(all.len(), 71);
        assert_eq!((all[0].as_str(), all[70].as_str()), ("p0", "site"));
        assert_eq!([&all[2], &all[10], &all[69]], ["p2", "p10", "p69"]);
    }

    #[test]
    fn a_new_folder_is_made_once_and_only_with_a_plain_name() {
        let (_home, root) = shared();
        for _ in 0..2 {
            assert_eq!(
                create(&root, "web", "Neue Seite").unwrap(),
                "web/Neue Seite"
            );
        }
        assert!(root.join("web").join("Neue Seite").is_dir());
        let error = |name: &str| create(&root, "", name).unwrap_err().to_string();
        assert_eq!(
            error("notes.txt"),
            "This name is already in use in that folder."
        );
        for name in ["", " ", "..", "a/b", "a\\b", "a\nb"] {
            assert_eq!(error(name), "Enter a valid folder name.", "{name:?}");
        }
        if cfg!(windows) {
            for name in ["con", "Nul.txt", "COM1", "lpt9.log", "a?", "end.", "end "] {
                assert_eq!(error(name), "Enter a valid folder name.", "{name}");
            }
            assert!(create(&root, "", "common").is_ok());
        }
    }
}
