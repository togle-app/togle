//! Grok Build keeps each conversation in `sessions/<bucket>/<uuid>/` with
//! `summary.json` and `updates.jsonl`. This only reads those files.
use super::{Head, Heads, Record, Row, files::Files, heads, millis, number, open, title};
use crate::cli::legacy_claude::valid_thread;
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};
use togle_session::{AgentProfile, Provider};

const SUMMARY_LIMIT: u64 = 256 * 1024;
const UPDATES_SCAN: u64 = 64 * 1024;
const BUCKET_LIMIT: usize = 4096;

fn records(home: &Path, running: &HashMap<String, open::Open>, files: &mut Files) -> Vec<Record> {
    let sessions = home.join("sessions");
    let Ok(buckets) = fs::read_dir(&sessions) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for bucket in buckets.flatten().take(BUCKET_LIMIT) {
        if !bucket.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(entries) = fs::read_dir(bucket.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let thread = entry.file_name().to_string_lossy().into_owned();
            if !valid_thread(&thread) {
                continue;
            }
            let dir = entry.path();
            if !dir.join("summary.json").is_file() {
                continue;
            }
            let path = dir.join("updates.jsonl");
            let Some(stamp) = files.stamp(&entry, &path, running.contains_key(&thread)) else {
                continue;
            };
            if stamp.size == 0 {
                continue;
            }
            found.push(Record {
                path,
                thread,
                stamp,
            });
        }
    }
    found
}

fn read_json(path: &Path) -> Option<Value> {
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > SUMMARY_LIMIT {
        return None;
    }
    serde_json::from_reader(file.take(SUMMARY_LIMIT)).ok()
}

fn parse_rfc3339(text: &str) -> Option<u64> {
    let dt = chrono::DateTime::parse_from_rfc3339(text).ok()?;
    u64::try_from(dt.timestamp_millis()).ok()
}

fn first_user_message(path: &Path, thread: &str) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file.take(UPDATES_SCAN));
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let Ok(row) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if !matches!(
            row["method"].as_str(),
            Some("session/update" | "_x.ai/session/update")
        ) {
            continue;
        }
        let params = &row["params"];
        if params["sessionId"] != thread {
            continue;
        }
        let update = &params["update"];
        if update["sessionUpdate"] == "user_message_chunk"
            && update["content"]["type"] == "text"
            && let Some(text) = update["content"]["text"].as_str()
            && !text.trim().is_empty()
        {
            return Some(text.to_owned());
        }
    }
}

fn head(record: &Record) -> Option<Head> {
    let dir = record.path.parent()?;
    let summary = read_json(&dir.join("summary.json"))?;
    let info = &summary["info"];
    if info["id"] != record.thread {
        return None;
    }
    if summary["session_kind"] == "headless" {
        return None;
    }
    let cwd = info["cwd"].as_str()?;
    let folder = PathBuf::from(cwd);
    if !folder.is_absolute() {
        return None;
    }
    let has_messages = summary["num_messages"].as_u64().unwrap_or(0) > 0
        || summary["num_chat_messages"].as_u64().unwrap_or(0) > 0;
    let first = if has_messages {
        None
    } else {
        first_user_message(&record.path, &record.thread)
    };
    if !has_messages && first.is_none() {
        return None;
    }
    let raw_title = ["generated_title", "session_summary"]
        .into_iter()
        .find_map(|key| {
            summary[key]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .or(first)
        .or_else(|| first_user_message(&record.path, &record.thread))?;
    let title = title(&raw_title);
    if title.is_empty() {
        return None;
    }
    let created = summary["created_at"]
        .as_str()
        .and_then(parse_rfc3339)
        .unwrap_or_else(|| millis(record.stamp.changed));
    let continues = folder.is_absolute() && folder.is_dir();
    Some(Head {
        title,
        folder,
        created,
        continues,
        window: false,
        codex_fork: false,
        result: None,
    })
}

fn updated_at(record: &Record) -> u64 {
    if let Some(dir) = record.path.parent()
        && let Some(summary) = read_json(&dir.join("summary.json"))
        && let Some(at) = ["updated_at", "last_active_at"]
            .into_iter()
            .find_map(|key| summary[key].as_str().and_then(parse_rfc3339))
    {
        return at;
    }
    millis(record.stamp.changed)
}

pub(super) fn rows(
    home: &Path,
    profile: &AgentProfile,
    before: &Heads,
    kept: &mut Heads,
    files: &mut Files,
) -> Vec<Row> {
    let running = open::grok(home);
    heads(records(home, &running, files), before, kept, head)
        .into_iter()
        .map(|(record, head)| {
            let updated = updated_at(&record);
            Row {
                codex_fork: false,
                id: number(Provider::Grok, &profile.id, &record.thread),
                profile: profile.clone(),
                open: running.get(&record.thread).cloned(),
                result: None,
                home: home.to_owned(),
                file: record.path.strip_prefix(home).ok().map(Path::to_owned),
                thread: record.thread,
                folder: head.folder,
                title: head.title,
                created: head.created,
                updated,
                continues: head.continues,
            }
        })
        .collect()
}
