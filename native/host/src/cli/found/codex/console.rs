//! One Codex TUI holds a lock for its conversation and for its subagents.
//! A second independent root, a missing child record or an unrecognized
//! worker on the same process must not be treated as the selected screen.
use super::{FAR, main_thread, open, records};
use crate::cli::transcript::{codex_writer, codex_writer_since};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

/// A program and when it began.
type Owner = (u32, u64);

/// How long a terminal counts as proven while the same files stay locked.
/// Then it is proven again, and nobody waits for that.
const STANDS: Duration = Duration::from_secs(10);

/// The proven terminal of a conversation that a person looks at. Its viewer
/// asks every two seconds and before it types, and each proof asks Windows
/// about every lock.
#[derive(Clone)]
struct Terminal {
    owner: Owner,
    /// The locks at that time, and which of them belong to its workers.
    locked: HashSet<String>,
    workers: HashSet<String>,
    /// When the proof began, and how long it took.
    proven: Instant,
    took: Duration,
    /// Another proof is on its way.
    renews: bool,
}

type Terminals = HashMap<(PathBuf, String), Terminal>;
static TERMINALS: LazyLock<Mutex<Terminals>> = LazyLock::new(Mutex::default);

impl Terminal {
    fn prove(home: &Path, file: &Path, root: &str) -> Option<Self> {
        let proven = Instant::now();
        let locked = open::codex(home);
        let workers = console_children(home, file, root)?;
        Some(Self {
            owner: codex_writer(home, root, &workers)?,
            locked,
            workers,
            proven,
            took: proven.elapsed(),
            renews: false,
        })
    }

    /// A proof takes at most a tenth of the time.
    fn lasts(&self) -> Duration {
        STANDS.max(self.took * 10)
    }

    /// Without a new proof in time, this one ends.
    fn stands(&self) -> bool {
        self.proven.elapsed() < self.lasts() * 3
    }
}

/// The only terminal that shows this conversation. The first answer is a
/// full proof. While somebody keeps asking, a new proof is made on a thread
/// of its own. In between the program has to run, its lock has to stay, and
/// Windows is asked about each file that is newly locked.
pub(in crate::cli::found) fn console_owner(home: &Path, file: &Path, root: &str) -> Option<Owner> {
    let key = (home.to_owned(), root.to_owned());
    let known = TERMINALS.lock().unwrap().get(&key).cloned();
    if let Some(mut known) = known.filter(Terminal::stands) {
        let locked = open::codex(home);
        if known.locked != locked {
            known.workers = console_children(home, file, root)?;
            known.locked = locked;
        }
        if codex_writer_since(home, root, &known.workers, Some(known.proven)) == Some(known.owner) {
            let owner = known.owner;
            renew(key, known, file);
            return Some(owner);
        }
    }
    let terminal = Terminal::prove(home, file, root);
    let mut terminals = TERMINALS.lock().unwrap();
    terminals.retain(|_, known| known.stands());
    let Some(terminal) = terminal else {
        terminals.remove(&key);
        return None;
    };
    let owner = terminal.owner;
    terminals.insert(key, terminal);
    Some(owner)
}

/// Keeps what the last look found, and starts the next proof when it is time.
fn renew(key: (PathBuf, String), known: Terminal, file: &Path) {
    let mut terminals = TERMINALS.lock().unwrap();
    // A later proof says more, and so does one that found nothing.
    let Some(kept) = terminals.get_mut(&key).filter(|t| t.proven == known.proven) else {
        return;
    };
    let due = !kept.renews && known.proven.elapsed() >= known.lasts();
    *kept = Terminal {
        renews: kept.renews || due,
        ..known
    };
    if !due {
        return;
    }
    let file = file.to_owned();
    let task = std::thread::Builder::new().name("togle-cli-history".into());
    let _ = task.spawn(move || {
        let next = Terminal::prove(&key.0, &file, &key.1);
        let mut terminals = TERMINALS.lock().unwrap();
        if terminals.get(&key).is_some_and(|kept| kept.renews) {
            match next {
                Some(next) => terminals.insert(key, next),
                None => terminals.remove(&key),
            };
        }
    });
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

fn console_children(home: &Path, file: &Path, root: &str) -> Option<HashSet<String>> {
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
    fn a_terminal_that_somebody_looks_at_is_proven_once_and_then_now_and_again()
    -> anyhow::Result<()> {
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
        let (mut agent, mut other) = (Agent::new(&folder)?, Agent::new(&folder)?);
        agent.act("lock", 1)?;
        agent.act("lock", 2)?;
        other.act("lock", 3)?;
        let owner = || console_owner(home, &path, &id(1)).map(|(pid, _)| pid);
        let own = Some(agent.child.id());
        assert_eq!((owner(), questions(&folder)), (own, 2));
        for _ in 0..10 {
            assert_eq!((owner(), questions(&folder)), (own, 0), "nothing changed");
        }
        other.act("lock", 4)?;
        assert_eq!((owner(), questions(&folder)), (own, 1), "one new lock");
        // Nobody sees how the terminal gets a second conversation. The next
        // proof finds it, and whoever asks meanwhile doesn't wait.
        other.act("free", 3)?;
        agent.act("lock", 3)?;
        let key = (home.to_owned(), id(1));
        let later = |by: Duration| {
            let mut terminals = TERMINALS.lock().unwrap();
            let known = terminals.get_mut(&key).unwrap();
            known.proven = known.proven.checked_sub(by).unwrap();
            known.lasts()
        };
        let lasts = later(Duration::ZERO);
        later(lasts);
        assert_eq!(owner(), own);
        let start = Instant::now();
        while TERMINALS.lock().unwrap().contains_key(&key) {
            assert!(start.elapsed() < Duration::from_secs(30), "no new proof");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(owner(), None);
        agent.act("free", 3)?;
        assert_eq!(owner(), own);
        // Nobody asked for a long time.
        questions(&folder);
        let lasts = later(Duration::ZERO);
        later(lasts * 4);
        assert_eq!((owner(), questions(&folder)), (own, 2));
        agent.act("free", 1)?;
        assert_eq!(owner(), None);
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
