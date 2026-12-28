//! Follow Grok Build's public session updates. The host chooses the UUID at
//! launch. Both the project summary and every update must agree with it.
use super::{Cursor, Message, ResumeRecord, jsonl, turn::Phase};
use crate::cli::{
    legacy_claude::valid_thread,
    resume::within,
    status::{Event, Report},
};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    fs,
    io::Read as _,
    path::{Path, PathBuf},
};

fn metadata(dir: &Path, name: &str) -> Result<Value> {
    let file = fs::File::open(within(dir, Path::new(name))?)?;
    ensure!(
        file.metadata()?.len() <= jsonl::RECORD as u64,
        "Oversized Grok session metadata"
    );
    Ok(serde_json::from_reader(file.take(jsonl::RECORD as u64))?)
}

pub(in crate::cli) fn file(home: &Path, folder: &Path, thread: &str) -> Result<PathBuf> {
    ensure!(valid_thread(thread), "Invalid Grok session ID");
    // Short paths use the encoded workspace name. Long paths and platforms
    // can use another bucket. Only look for our exact UUID at one depth.
    let sessions = home.join("sessions");
    ensure!(
        sessions.symlink_metadata()?.is_dir(),
        "Invalid Grok history folder"
    );
    let mut encoded = String::new();
    for b in folder.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            encoded.push(char::from(b));
        } else {
            use std::fmt::Write;
            write!(&mut encoded, "%{b:02X}")?;
        }
    }
    let mut relative = Path::new("sessions").join(encoded).join(thread);
    if !home.join(&relative).is_dir() {
        let mut found = None;
        for entry in fs::read_dir(&sessions)?.take(4096) {
            let entry = entry?;
            if entry.file_type()?.is_dir() && entry.path().join(thread).is_dir() {
                ensure!(found.is_none(), "Ambiguous Grok session");
                found = Some(Path::new("sessions").join(entry.file_name()).join(thread));
            }
        }
        relative =
            found.ok_or_else(|| anyhow::anyhow!("Grok has not saved this conversation yet"))?;
    }
    let path = within(home, &relative.join("updates.jsonl"))?;
    let info = &metadata(&home.join(relative), "summary.json")?["info"];
    ensure!(
        info["id"] == thread
            && info["cwd"]
                .as_str()
                .and_then(|dir| Path::new(dir).canonicalize().ok())
                .as_deref()
                == Some(folder),
        "The Grok conversation or project changed"
    );
    Ok(path)
}

pub(super) fn usage(path: &Path, cursor: &mut Cursor) {
    if let Some(dir) = path.parent()
        && let Ok(summary) = metadata(dir, "summary.json")
    {
        let signals = metadata(dir, "signals.json").unwrap_or_default();
        let usage = metadata(dir, "usage.json").unwrap_or_default();
        cursor.usage.grok(&summary, &signals, &usage);
    }
}

pub(super) fn record(
    row: &Value,
    source: &ResumeRecord,
    position: u64,
    cursor: &mut Cursor,
) -> Result<Option<Message>> {
    if !matches!(
        row["method"].as_str(),
        Some("session/update" | "_x.ai/session/update")
    ) {
        return Ok(None);
    }
    let params = &row["params"];
    ensure!(
        params["sessionId"] == source.thread,
        "Unexpected Grok session"
    );
    let update = &params["update"];
    let at = params["_meta"]["agentTimestampMs"]
        .as_u64()
        .or_else(|| row["timestamp_us"].as_u64().map(|us| us / 1000))
        .or_else(|| row["timestamp"].as_u64()?.checked_mul(1000))
        .unwrap_or(0);
    let content = &update["content"];
    let text = || {
        (content["type"] == "text")
            .then(|| content["text"].as_str())
            .flatten()
    };
    let (event, mut message) = match update["sessionUpdate"].as_str() {
        Some("user_message_chunk") => {
            cursor.grok_reply.clear();
            (
                Event::Work,
                text().and_then(|words| Message::new(true, words.into(), 0)),
            )
        }
        Some("agent_message_chunk") => {
            if let Some(words) = text()
                && cursor.grok_reply.len() + words.len() <= jsonl::RECORD
            {
                cursor.grok_reply.push_str(words);
            }
            // One transient update per read. It is replaced by the complete
            // answer after turn_completed, even across reads or a restart.
            (Event::Work, None)
        }
        Some("tool_call") => {
            let words = std::mem::take(&mut cursor.grok_reply);
            (
                Event::Work,
                Message::new(false, words, 0).map(|m| m.phase(Phase::Progress)),
            )
        }
        Some("turn_completed") => {
            let result = match update["stop_reason"].as_str() {
                Some("cancelled" | "canceled" | "interrupted") => Event::Interrupted,
                Some("error" | "failed" | "refusal") => Event::Failed,
                _ => Event::Answer,
            };
            let words = std::mem::take(&mut cursor.grok_reply);
            (
                result,
                Some(
                    Message::new(false, words, 0).unwrap_or_else(|| Message::marker(Phase::Final)),
                ),
            )
        }
        // No thought chunks, tool arguments, system messages or raw outputs.
        _ => return Ok(None),
    };
    Report::record(&mut cursor.report, event, at, position);
    if let Some(message) = &mut message {
        message.at = at;
    }
    Ok(message)
}
