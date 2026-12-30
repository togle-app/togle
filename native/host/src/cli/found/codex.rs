//! Codex keeps one file per conversation, by the day it began. Its first line
//! says who started it. Names that people or Codex gave are in one index.
use super::{
    Head, Heads, Record, Row,
    files::{Files, Names},
    heads, millis, number, open, stamp, title,
};
#[cfg(windows)]
mod console;
mod status;
use crate::cli::{legacy_claude, transcript::codex_request};
#[cfg(windows)]
pub(super) use console::console_for_input;
use serde_json::Value;
use std::{
    collections::HashSet,
    fs::{DirEntry, File},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};
use togle_session::{AgentProfile, Provider};

/// How far into a file the first request can be.
const FAR: u64 = 16 * 1024 * 1024;

/// Every conversation file, as its folder lists it. This opens none of them.
fn listed(home: &Path, mut found: impl FnMut(DirEntry, PathBuf, String)) {
    let mut folders = vec![(home.join("sessions"), 0)];
    while let Some((folder, depth)) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if depth < 3 {
                if name.len() == if depth == 0 { 4 } else { 2 }
                    && name.bytes().all(|digit| digit.is_ascii_digit())
                {
                    folders.push((path, depth + 1));
                }
                continue;
            }
            if let Some(thread) = thread(name).map(str::to_owned) {
                found(entry, path, thread);
            }
        }
    }
}

fn records(home: &Path, held: &HashSet<String>, files: &mut Files) -> Vec<Record> {
    let mut found = Vec::new();
    listed(home, |entry, path, thread| {
        if let Some(stamp) = files.stamp(&entry, &path, held.contains(&thread)) {
            found.push(Record {
                path,
                thread,
                stamp,
            });
        }
    });
    found
}

/// `rollout-<time>-<thread>.jsonl`
fn thread(name: &str) -> Option<&str> {
    let name = name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
    let thread = name.get(name.len().checked_sub(36)?..)?;
    legacy_claude::valid_thread(thread).then_some(thread)
}

/// The last name of each conversation, and whether the index was read to its
/// end. Another program can keep it to itself for a moment.
fn names(index: &Path) -> (Names, bool) {
    let mut names = Names::new();
    let Ok(file) = File::open(index) else {
        return (names, false);
    };
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else {
            return (names, false);
        };
        let row: Value = serde_json::from_str(&line).unwrap_or_default();
        if let (Some(id), Some(name)) = (row["id"].as_str(), row["thread_name"].as_str())
            && !name.trim().is_empty()
        {
            names.insert(id.to_owned(), name.trim().to_owned());
        }
    }
    (names, true)
}

pub(super) fn rows(
    home: &Path,
    profile: &AgentProfile,
    persons: bool,
    before: &Heads,
    kept: &mut Heads,
    files: &mut Files,
) -> Vec<Row> {
    let mut names = files.names(&home.join("session_index.jsonl"), names);
    let held = open::codex(home);
    let now = millis(std::time::SystemTime::now());
    let mut rows: Vec<_> = heads(records(home, &held, files), before, kept, |record| {
        head(record, persons)
    })
    .into_iter()
    .map(|(record, head)| {
        let writer = held.contains(&record.thread);
        let (open, updated) = status::read(&record, head.window, writer, now);
        Row {
            codex_fork: head.codex_fork,
            id: number(Provider::Codex, &profile.id, &record.thread),
            profile: profile.clone(),
            title: if head.codex_fork {
                // The index can carry the parent's name after the fork diverges.
                title(&format!("Fork · {}", head.title))
            } else {
                names
                    .remove(&record.thread)
                    .map_or(head.title, |name| title(&name))
            },
            home: home.to_owned(),
            file: record.path.strip_prefix(home).ok().map(Path::to_owned),
            thread: record.thread,
            folder: head.folder,
            created: head.created,
            updated,
            continues: head.continues,
            result: None,
            open,
        }
    })
    .collect();
    let unnamed = |row: &Row| row.codex_fork && row.title == "Fork · Codex";
    if rows.iter().filter(|row| unnamed(row)).take(2).count() > 1 {
        for row in rows.iter_mut().filter(|row| unnamed(row)) {
            row.title
                .push_str(&format!(" ({})", &row.thread[row.thread.len() - 6..]));
        }
    }
    rows
}

/// What a conversation that was open does now, and when it was written to.
/// The last look can be a few seconds old.
pub(super) fn again(row: &Row, open: &open::Open) -> (Option<open::Open>, u64) {
    let path = row.file.as_ref().map(|file| row.home.join(file));
    let Some((path, stamp)) = path.and_then(|path| stamp(&path).map(|stamp| (path, stamp))) else {
        return (Some(open.clone()), row.updated);
    };
    let record = Record {
        path,
        thread: row.thread.clone(),
        stamp,
    };
    let writer = open::codex_writes(&row.home, &row.thread);
    let window = open.how == togle_session::Outside::Window;
    status::read(
        &record,
        window,
        writer,
        millis(std::time::SystemTime::now()),
    )
}

fn fork(meta: &Value) -> bool {
    meta["forked_from_id"]
        .as_str()
        .is_some_and(|parent| legacy_claude::valid_thread(parent) && meta["id"] != parent)
}

/// Helpers and side chats belong to another conversation. In an account that
/// Togle made, runs without a person are its own scheduled work.
fn main_thread(meta: &Value, persons: bool) -> bool {
    let source = meta["source"].as_str().unwrap_or_default();
    (matches!(source, "cli" | "vscode")
        || persons && matches!(source, "exec" | "mcp" | "appServer" | "app_server"))
        && (meta["thread_source"].is_null() || meta["thread_source"] == "user")
        && (meta["session_id"].is_null() || meta["session_id"] == meta["id"] || fork(meta))
}

fn head(record: &Record, persons: bool) -> Option<Head> {
    let file = File::open(&record.path).ok()?;
    let mut lines = BufReader::new(file.take(FAR));
    let mut line = Vec::new();
    lines.read_until(b'\n', &mut line).ok()?;
    let row: Value = serde_json::from_slice(&line).ok()?;
    let meta = &row["payload"];
    if row["type"] != "session_meta"
        || meta["id"] != record.thread.as_str()
        || !main_thread(meta, persons)
    {
        return None;
    }
    let folder = PathBuf::from(meta["cwd"].as_str()?);
    let codex_fork = fork(meta);
    let mut unnamed = false;
    let first = loop {
        line.clear();
        if lines.read_until(b'\n', &mut line).ok()? == 0 {
            if unnamed {
                break "Codex".to_owned();
            }
            // Nobody asked anything yet.
            return None;
        }
        if let Ok(row) = serde_json::from_slice::<Value>(&line) {
            let owner = &row["payload"]["thread_id"];
            if !owner.is_null() && *owner != record.thread {
                continue;
            }
            if row["type"] != "event_msg" {
                continue;
            }
            let request = super::pictures::user(
                &row["payload"],
                &record.thread,
                meta["history_mode"] == "paginated",
            )
            .map(|user| {
                if user.words.trim().is_empty() {
                    "Image".into()
                } else {
                    user.words
                }
            })
            .or_else(|| codex_request(&row));
            if let Some(words) = request {
                // Older forks can copy the parent's untagged opening request.
                if codex_fork
                    && (owner.is_null() || words == togle_session::collab::LEGACY_REMINDER)
                {
                    unnamed = true;
                    continue;
                }
                break words;
            }
        }
    };
    Some(Head {
        title: title(&first),
        continues: folder.is_dir(),
        folder,
        created: meta["timestamp"]
            .as_str()
            .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
            .and_then(|time| u64::try_from(time.timestamp_millis()).ok())
            .unwrap_or_default(),
        window: meta["source"] != "cli",
        codex_fork,
        result: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn helpers_side_chats_and_scheduled_runs_are_not_conversations() {
        let row = |source: Value, of: Value| json!({"source": source, "thread_source": of});
        assert!(main_thread(&row("cli".into(), Value::Null), false));
        assert!(main_thread(&row("vscode".into(), "user".into()), false));
        assert!(main_thread(&row("exec".into(), Value::Null), true));
        assert!(!main_thread(&row("exec".into(), Value::Null), false));
        assert!(!main_thread(
            &row("cli".into(), "tui_side_chat".into()),
            true
        ));
        let helper = json!({"subagent": {"other": "review"}});
        assert!(!main_thread(&row(helper, "subagent".into()), true));
    }

    #[test]
    fn the_file_name_ends_with_the_conversation() {
        let id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        let name = format!("rollout-2026-12-20T10-11-12-{id}.jsonl");
        assert_eq!(thread(&name), Some(id));
        assert_eq!(thread("rollout-short.jsonl"), None);
        assert_eq!(thread(&format!("{id}.jsonl")), None);
    }
}
