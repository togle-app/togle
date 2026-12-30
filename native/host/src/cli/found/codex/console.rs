//! One Codex TUI holds a lock for its conversation and for its subagents.
//! A second independent root, a missing child record or an unrecognized
//! worker on the same process must not be treated as the selected screen.
use super::{FAR, listed, main_thread, open, stamp};
use crate::cli::transcript::codex_writer;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
    time::{Duration, Instant},
};

/// A program and when it began.
type Owner = (u32, u64);

/// Whoever holds the first lock can have changed when the last question took
/// longer than this.
const SLOW: Duration = Duration::from_secs(10);

/// The only terminal that writes to this conversation. Somebody types into
/// it, so each call proves it from the start and nothing is kept for the
/// next one. A slow, unclear or failed proof gives none.
pub(in crate::cli::found) fn console_for_input(
    home: &Path,
    file: &Path,
    root: &str,
    on_host: bool,
) -> Option<Owner> {
    prove(home, file, root, on_host, SLOW)
}

fn prove(home: &Path, file: &Path, root: &str, on_host: bool, slow: Duration) -> Option<Owner> {
    let start = Instant::now();
    let workers = console_children(home, file, root, on_host)?;
    let owner = codex_writer(home, root, &workers)?;
    // After a TUI fork even a single, exclusive writer may still belong
    // to a managed session. Never attach a second keyboard to that job.
    if on_host && crate::process::agents::has(owner.0) != Some(false) {
        return None;
    }
    (start.elapsed() < slow).then_some(owner)
}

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

fn console_children(
    home: &Path,
    file: &Path,
    root: &str,
    on_host: bool,
) -> Option<HashSet<String>> {
    let meta = header(home, &home.join(file), root)?;
    // An updating desktop cannot inspect the running host's agent job.
    if meta["source"] != "cli"
        || !main_thread(&meta, false)
        || !(meta["session_id"].is_null() || meta["session_id"] == root)
        || (!on_host && !meta["forked_from_id"].is_null())
    {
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
    // Somebody waits to type, and a home can hold thousands of files. Only
    // the ones of a locked conversation are opened.
    listed(home, |_, path, id| {
        if !locked.contains(&id) || stamp(&path).is_none() {
            return;
        }
        if !seen.insert(id.clone()) {
            parents.remove(&id);
            return;
        }
        let Some(child) = header(home, &path, &id) else {
            return;
        };
        if child["session_id"] == root {
            if crate::cli::resume::is_guardian_review(&child) {
                workers.insert(id);
            } else if let Some(parent) =
                child["source"]["subagent"]["thread_spawn"]["parent_thread_id"].as_str()
            {
                parents.insert(id, parent.to_owned());
            }
        }
    });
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
    fn external_readonly_fork_follows_only_an_independent_verified_writer() -> anyhow::Result<()> {
        use crate::cli::transcript::pretend::{Agent, id};
        use std::os::windows::io::AsRawHandle;
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let folder = home.join("thread-writer-locks");
        fs::create_dir(&folder)?;
        let sessions = home.join("sessions/2026/10/30");
        fs::create_dir_all(&sessions)?;
        let file = sessions.join(format!("rollout-today-{}.jsonl", id(2)));
        let meta = json!({"type":"session_meta","payload":{"source":"cli","thread_source":"user",
            "id":id(2), "session_id":id(2), "forked_from_id":id(1)}});
        fs::write(&file, meta.to_string())?;
        let mut managed = Agent::new(&folder)?;
        crate::process::agents::enter(managed.child.as_raw_handle())?;
        let target = || console_for_input(home, &file, &id(2), true).map(|pair| pair.0);
        managed.act("lock", 1)?;
        managed.act("lock", 2)?;
        assert_eq!(target(), None);
        managed.act("free", 1)?;
        assert_eq!(target(), None, "managed writer switched to the fork");
        managed.act("free", 2)?;
        managed.act("lock", 1)?;
        let mut independent = Agent::new(&folder)?;
        independent.act("lock", 2)?;
        assert_eq!(target(), Some(independent.child.id()));
        assert_eq!(console_for_input(home, &file, &id(2), false), None);
        independent.act("free", 2)?;
        assert_eq!(target(), None, "never fall back to the parent");
        Ok(())
    }

    #[test]
    fn keys_never_go_by_an_earlier_answer() -> anyhow::Result<()> {
        use crate::cli::transcript::{
            pretend::{Agent, id},
            questions,
        };
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let sessions = home.join("sessions/2026/10/30");
        let folder = home.join("thread-writer-locks");
        fs::create_dir_all(&sessions)?;
        fs::create_dir(&folder)?;
        let put = |number: u32, source: Value| {
            let path = sessions.join(format!("rollout-today-{}.jsonl", id(number)));
            let meta = json!({"type":"session_meta","payload":{"source":source,
                "id":id(number), "session_id":id(1)}});
            fs::write(&path, meta.to_string()).map(|()| path)
        };
        let path = put(1, json!("cli"))?;
        put(
            2,
            json!({"subagent":{"thread_spawn":{"parent_thread_id":id(1)}}}),
        )?;
        let (mut first, mut second) = (Agent::new(&folder)?, Agent::new(&folder)?);
        let (p, q) = (Some(first.child.id()), Some(second.child.id()));
        let target = || console_for_input(home, &path, &id(1), true).map(|(pid, _)| pid);
        first.act("lock", 1)?;
        first.act("lock", 2)?;
        second.act("lock", 3)?;
        assert_eq!((target(), questions(&folder)), (p, 2), "not its worker");
        assert_eq!((target(), questions(&folder)), (p, 2), "asked again");
        assert_eq!(
            prove(home, &path, &id(1), true, Duration::ZERO),
            None,
            "too slow"
        );
        // Both go on, and nobody looks while a lock is free. The second
        // conversation of the one that is watched comes from the other.
        second.act("free", 3)?;
        first.act("lock", 3)?;
        assert_eq!(target(), None);
        first.act("free", 3)?;
        assert_eq!(target(), p);
        // The watched conversation itself goes to the other.
        first.act("free", 1)?;
        second.act("lock", 1)?;
        assert_eq!(target(), q);
        second.act("lock", 3)?;
        assert_eq!(target(), None);
        second.act("free", 1)?;
        assert_eq!(target(), None);
        Ok(())
    }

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
        let path = put(root, root, json!("cli"));
        put(child, root, sub(root));
        put(nested, root, sub(child));
        put(other, other, sub(root));
        // Nobody has these open, so nobody asks about them.
        for number in 4..9 {
            let id = format!("{number}1234567-89ab-cdef-0123-456789abcdef");
            put(&id, root, sub(root));
        }
        let check = || console_children(home, &path, root, true).unwrap();
        let workers: HashSet<_> = [child.to_owned(), nested.to_owned()].into();
        let before = crate::cli::found::ASKED.get();
        assert_eq!(check(), workers);
        assert_eq!(crate::cli::found::ASKED.get() - before, 3);
        // Two files of one conversation make it unclear. A folder is no file.
        let again = sessions.join(format!("rollout-again-{child}.jsonl"));
        fs::copy(
            sessions.join(format!("rollout-today-{child}.jsonl")),
            &again,
        )
        .unwrap();
        assert!(check().is_empty());
        fs::remove_file(&again).unwrap();
        fs::create_dir(&again).unwrap();
        assert_eq!(check(), workers);
        put(child, root, sub(nested));
        assert!(check().is_empty());
        put(child, root, json!("cli"));
        assert!(check().is_empty());
        put(root, root, json!("vscode"));
        assert!(console_children(home, &path, root, true).is_none());
        put(root, root, json!("exec"));
        assert!(console_children(home, &path, root, true).is_none());
        drop(keep);
    }
}
