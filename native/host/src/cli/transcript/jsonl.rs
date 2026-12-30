//! Read public messages and aggregate completed actions by category.
//! Tool input, output and internal instructions never become Chat text.
use super::{Cursor, Message, Provider, Read, ResumeRecord, activity, claude, turn::Phase};
use crate::cli::found::pictures;
use crate::cli::status::{self, Event, Report};
use anyhow::{Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read as _, Seek, SeekFrom},
};
use togle_session::codex_questions;

const SCAN: u64 = 12 * 1024 * 1024;
pub(super) const RECORD: usize = 2 * 1024 * 1024;
const ANCHOR: u64 = 128;

pub(super) fn anchor(file: &mut File, offset: u64) -> Result<String> {
    let start = offset.saturating_sub(ANCHOR);
    let mut tail = [0u8; ANCHOR as usize];
    let bytes = &mut tail[..(offset - start) as usize];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(bytes)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

pub(super) fn read(input: &mut Read) -> Result<()> {
    let path = input.source.file()?;
    if input.source.binding.provider == Provider::Grok {
        super::grok::usage(&path, &mut input.cursor);
    }
    let mut file = File::open(path)?;
    append(input, &mut file)
}

/// The first record that begins at this place or after it.
pub(super) fn record_from(file: &mut File, at: u64) -> Result<u64> {
    if at == 0 {
        return Ok(0);
    }
    file.seek(SeekFrom::Start(at - 1))?;
    Ok(at - 1 + BufReader::new(file).skip_until(b'\n')? as u64)
}

/// Codex says in its first record how the others are written.
pub(super) fn begin(input: &mut Read, file: &mut File) -> Result<()> {
    if input.source.binding.provider != Provider::Codex {
        return Ok(());
    }
    let mut line = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    BufReader::new(file.take(RECORD as u64)).read_until(b'\n', &mut line)?;
    codex(
        &serde_json::from_slice(&line)?,
        &input.source,
        0,
        &mut input.cursor,
    )?;
    Ok(())
}

pub(super) fn append(input: &mut Read, file: &mut File) -> Result<()> {
    let source = &input.source;
    let size = file.metadata()?.len();
    let cursor = &mut input.cursor;
    cursor.usage.begin(cursor.offset);
    ensure!(size >= cursor.offset, "The conversation file was shortened");
    if cursor.offset > 0 {
        ensure!(
            anchor(file, cursor.offset)? == cursor.anchor,
            "The conversation file changed"
        );
    }
    if cursor.offset == size {
        return Ok(());
    }
    file.seek(SeekFrom::Start(cursor.offset))?;
    let mut rows = BufReader::new((&mut *file).take((size - cursor.offset).min(SCAN)));
    let mut line = Vec::new();
    let mut words = 0;
    let end = input.until.unwrap_or(u64::MAX);
    while cursor.offset < end {
        line.clear();
        let n = rows.read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        let limit = if n >= RECORD
            && source.found
            && source.binding.provider == Provider::Codex
            && pictures::user_record(&line)
        {
            pictures::MAX_RECORD
        } else {
            RECORD
        };
        if line.last() != Some(&b'\n') {
            // A writer can be halfway through a record. Come back for
            // the whole row, or skip an oversized non-display payload.
            if n >= limit || cursor.skip {
                cursor.offset += n as u64;
                cursor.skip = true;
            }
            break;
        }
        let position = cursor.offset;
        cursor.offset += n as u64;
        if std::mem::take(&mut cursor.skip) || n > limit {
            continue;
        }
        if source.binding.provider == Provider::Codex
            && position != 0
            && !line.windows(9).any(|w| w == b"event_msg")
            && !line[..line.len().min(400)]
                .windows(12)
                .any(|w| w == b"turn_context")
            && !line[..line.len().min(400)].windows(6).any(|w| {
                w == b"_call\""
                    || w == b"phase\""
                    || w == b"_call_" && cursor.report.is_some_and(|r| r.event.waiting())
            })
            && !codex_questions::may_contain_reply(&line)
        {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let next = match source.binding.provider {
            Provider::Codex => codex(&row, source, position, cursor)?,
            Provider::Claude => claude::record(&row, source)?,
            Provider::Grok => super::grok::record(&row, source, position, cursor)?,
            Provider::Hermes | Provider::Antigravity => unreachable!(),
        };
        let provider = source.binding.provider;
        cursor.usage.record(provider, &source.thread, &row);
        let timestamp = row["timestamp"].as_str().and_then(|raw| {
            let stamp = chrono::DateTime::parse_from_rfc3339(raw).ok()?;
            Some((
                u64::try_from(stamp.timestamp_millis()).ok()?,
                !raw.contains('.'),
            ))
        });
        // Only the verified main thread can publish a status. A progress
        // row or a tool can start work, never finish it.
        let event = match provider {
            Provider::Codex => status::codex(&row, &source.thread),
            Provider::Claude if row["sessionId"] == source.thread => status::claude(&row),
            _ => None,
        };
        let work = next.as_ref().filter(|message| {
            provider == Provider::Claude
                && row["sessionId"] == source.thread
                && (matches!(message.phase, Phase::Progress | Phase::Pending)
                    || (message.phase == Phase::Final && message.user))
        });
        if let Some(event) = event.or_else(|| work.map(|_| Event::Work)) {
            let at = timestamp.map_or(0, |(at, _)| at);
            Report::record(&mut cursor.report, event, at, position);
        }
        if let Some(mut message) = next {
            if provider == Provider::Codex
                && row["type"] == "event_msg"
                && message.user
                && message.images == 0
                && let Some(key) = codex_questions::reply_key(&message.text)
                && !cursor.first_reply(&key)
            {
                continue;
            }
            if let Some((at, whole)) = timestamp {
                message.at = at;
                message.whole_seconds = whole;
            }
            message.position = position;
            if source.original_header.is_some() && message.user {
                message.source_id = row["payload"]["item"]["id"]
                    .as_str()
                    .filter(|id| !id.is_empty() && id.len() <= 256)
                    .map(str::to_owned);
            }
            words += message.text.len();
            input.messages.push(message);
            if input.messages.len() >= 256 || words >= 2 * 1024 * 1024 {
                break;
            }
        }
    }
    drop(rows);
    if source.binding.provider == Provider::Grok
        && let Some(message) = Message::new(false, cursor.grok_reply.clone(), 0)
    {
        input.messages.push(message.phase(Phase::Progress));
    }
    input.more = cursor.offset < size.min(end)
        && (cursor.skip
            || cursor.offset + (RECORD as u64) < size
            || input.messages.len() >= 256
            || words >= 2 * 1024 * 1024);
    cursor.anchor = anchor(file, cursor.offset)?;
    Ok(())
}

impl Cursor {
    fn first_reply(&mut self, key: &str) -> bool {
        let digest = Sha256::digest(key.as_bytes());
        let fingerprint = u64::from_le_bytes(digest[..8].try_into().unwrap());
        if self.codex_replies.contains(&fingerprint) {
            return false;
        }
        if self.codex_replies.len() >= 32 {
            self.codex_replies.remove(0);
        }
        self.codex_replies.push(fingerprint);
        true
    }
}

fn codex(
    row: &Value,
    source: &ResumeRecord,
    position: u64,
    cursor: &mut Cursor,
) -> Result<Option<Message>> {
    let p = &row["payload"];
    let thread = source.thread.as_str();
    if position == 0 && source.found {
        ensure!(
            row["type"] == "session_meta" && p["id"] == thread,
            "This is not the original Codex session"
        );
        cursor.paginated = p["history_mode"] == "paginated";
        return Ok(None);
    }
    if position == 0 {
        ensure!(
            row["type"] == "session_meta"
                && crate::cli::resume::CodexRoot::terminal(source.private_server)
                    .matches(p, thread)
                && p["id"] == thread
                && (p["session_id"].is_null() || p["session_id"] == thread)
                && p["forked_from_id"].is_null()
                && (p["thread_source"].is_null() || p["thread_source"] == "user"),
            "This is not the original CLI session"
        );
        cursor.paginated = p["history_mode"] == "paginated";
        return Ok(None);
    }
    if row["type"] == "response_item" && (p["thread_id"].is_null() || p["thread_id"] == thread) {
        if let Some((text, key)) = codex_questions::response_reply(row, thread) {
            return Ok(if cursor.first_reply(&key) {
                Message::new(true, text.to_owned(), 0)
            } else {
                None
            });
        }
        return Ok(activity::codex_call(p));
    }
    if row["type"] != "event_msg" {
        return Ok(None);
    }
    if !p["thread_id"].is_null() && p["thread_id"] != thread {
        // A helper's work can stand in the record of the one that asked it.
        ensure!(source.found, "A different Codex thread was found");
        return Ok(None);
    }
    #[cfg(feature = "geni-api")]
    cursor.record_end(p);
    if source.found
        && let Some(user) = pictures::user(p, thread, cursor.paginated)
    {
        let attachments = user.attachments(thread, position);
        let mut message = Message::new(true, user.words, attachments.len());
        if let Some(message) = &mut message {
            message.attachments = attachments;
        }
        return Ok(message);
    }
    let result = match p["type"].as_str() {
        Some("item_started") if p["thread_id"] == thread && cursor.paginated => p["item"]["type"]
            .as_str()
            .and_then(|kind| activity::codex_item(kind, true)),
        Some("item_completed") if p["thread_id"] == thread && cursor.paginated => {
            let item = &p["item"];
            match item["type"].as_str() {
                Some("AgentMessage" | "agentMessage") => {
                    codex_answer(item, visible_text(&item["content"]), 0)
                }
                Some("UserMessage" | "userMessage") => {
                    let images = item["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|part| {
                            matches!(
                                part["type"].as_str(),
                                Some("local_image" | "image" | "localImage")
                            )
                        })
                        .count();
                    let text = visible_text(&item["content"]);
                    let mut body = text.trim();
                    for index in 1..=images {
                        if let Some(after) = body.strip_prefix(&format!("[Image #{index}]")) {
                            body = after.trim_start();
                        }
                    }
                    Message::new(true, body.to_owned(), images)
                }
                Some(kind) => activity::codex_item(kind, false),
                None => None,
            }
        }
        Some("agent_message" | "user_message") if !cursor.paginated => {
            let user = p["type"] == "user_message";
            let images = ["images", "local_images"]
                .into_iter()
                .filter_map(|k| p[k].as_array())
                .map(Vec::len)
                .sum();
            let text = p["message"].as_str().unwrap_or_default().to_owned();
            if user {
                Message::new(true, text, images)
            } else {
                codex_answer(p, text, images)
            }
        }
        Some(
            "turn_aborted" | "turn_failed" | "task_failed" | "task_complete" | "turn_complete",
        ) => Some(Message::marker(Phase::Final)),
        Some(kind) if !cursor.paginated => activity::codex_event(kind),
        _ => None,
    };
    Ok(result)
}

/// What a person asked with this record, for the title of a conversation.
pub(in crate::cli) fn codex_request(row: &Value) -> Option<String> {
    let p = &row["payload"];
    if row["type"] != "event_msg" {
        return None;
    }
    let text = match p["type"].as_str()? {
        "user_message" => p["message"].as_str()?.to_owned(),
        "item_completed"
            if matches!(
                p["item"]["type"].as_str(),
                Some("UserMessage" | "userMessage")
            ) =>
        {
            visible_text(&p["item"]["content"])
        }
        _ => return None,
    };
    (!text.trim().is_empty()).then_some(text)
}

fn codex_answer(item: &Value, words: String, images: usize) -> Option<Message> {
    // Earlier CLI versions omit the phase. Only public phases can reach
    // either the typing indicator or the conversation.
    let phase = match item["phase"].as_str() {
        None if item["phase"].is_null() => Phase::Final,
        Some("final_answer" | "finalAnswer" | "final") => Phase::Final,
        Some("progress" | "commentary") => {
            if item["questions"].as_array().is_none_or(Vec::is_empty) {
                Phase::Progress
            } else {
                Phase::Final
            }
        }
        _ => return None,
    };
    Message::new(false, words, images).map(|message| message.phase(phase))
}

pub(super) fn visible_text(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| {
            matches!(
                part["type"].as_str(),
                Some("text" | "Text" | "input_text" | "output_text")
            )
        })
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
