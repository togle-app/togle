//! One Codex TUI holds a lock for its conversation and for its subagents.
//! A second independent root, a missing child record or an unrecognized
//! worker on the same process must not be treated as the selected screen.
use super::{FAR, main_thread, open, records};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
};

fn header(home: &Path, path: &Path, id: &str) -> Option<Value> {
    if !path.symlink_metadata().ok()?.is_file()
        || !path
            .canonicalize()
            .ok()?
            .starts_with(home.canonicalize().ok()?.join("sessions"))
    {
        return None;
    }
    let mut bytes = Vec::new();
    BufReader::new(File::open(path).ok()?.take(FAR))
        .read_until(b'\n', &mut bytes)
        .ok()?;
    let row = serde_json::from_slice::<Value>(&bytes).ok()?;
    let meta = &row["payload"];
    (row["type"] == "session_meta" && meta["id"] == id).then(|| meta.clone())
}

pub(in crate::cli::found) fn console_children(
    home: &Path,
    file: &Path,
    root: &str,
) -> Option<HashSet<String>> {
    let meta = header(home, &home.join(file), root)?;
    if !main_thread(&meta, false) || !(meta["session_id"].is_null() || meta["session_id"] == root) {
        return None;
    }
    let mut locked = open::codex(home);
    if !locked.remove(root) {
        return None;
    }
    let mut workers = HashSet::new();
    if locked.is_empty() {
        return Some(workers);
    }
    let mut parents = HashMap::new();
    let mut seen = HashSet::new();
    for record in records(home) {
        let id = record.thread;
        if !locked.contains(&id) {
            continue;
        }
        if !seen.insert(id.clone()) {
            parents.remove(&id);
            continue;
        }
        let Some(child) = header(home, &record.path, &id) else {
            continue;
        };
        if child["session_id"] == root
            && let Some(parent) =
                child["source"]["subagent"]["thread_spawn"]["parent_thread_id"].as_str()
        {
            parents.insert(id, parent.to_owned());
        }
    }
    // A complete chain to this root is required, including nested workers.
    loop {
        let before = workers.len();
        for (id, parent) in &parents {
            if parent == root || workers.contains(parent) {
                workers.insert(id.clone());
            }
        }
        if workers.len() == before {
            return Some(workers);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, os::windows::fs::OpenOptionsExt};

    #[test]
    fn only_workers_with_a_proven_chain_to_the_open_interactive_root_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let sessions = home.join("sessions/2026/10/30");
        let locks = home.join("thread-writer-locks");
        fs::create_dir_all(&sessions).unwrap();
        fs::create_dir(&locks).unwrap();
        let root = "01234567-89ab-cdef-0123-456789abcdef";
        let child = "11234567-89ab-cdef-0123-456789abcdef";
        let nested = "21234567-89ab-cdef-0123-456789abcdef";
        let other = "31234567-89ab-cdef-0123-456789abcdef";
        let keep: Vec<_> = [root, child, nested, other]
            .map(|id| {
                fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .share_mode(0)
                    .open(locks.join(format!("{id}.lock")))
                    .unwrap()
            })
            .into();
        let put = |id: &str, owner: &str, source: Value| {
            let path = sessions.join(format!("rollout-today-{id}.jsonl"));
            let meta = json!({"type":"session_meta","payload":{"source":source, "id":id, "session_id":owner}});
            fs::write(&path, meta.to_string()).unwrap();
            path
        };
        let sub = |parent: &str| json!({"subagent":{"thread_spawn":{"parent_thread_id":parent}}});
        let path = put(root, root, json!("vscode"));
        put(child, root, sub(root));
        put(nested, root, sub(child));
        put(other, other, sub(root));
        let check = || console_children(home, &path, root).unwrap();
        assert_eq!(check(), [child.to_owned(), nested.to_owned()].into());
        put(child, root, sub(nested));
        assert!(check().is_empty());
        put(child, root, json!("cli"));
        assert!(check().is_empty());
        put(root, root, json!("exec"));
        assert!(console_children(home, &path, root).is_none());
        drop(keep);
    }
}
