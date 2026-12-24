//! Hermes records its conversations in a per-profile SQLite store.
//! This is a read-only snapshot with no provider invocation or database migration.
use super::{Message, Provider, Read, ResumeRecord, jsonl, turn::Phase};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub(in crate::cli) fn database(home: &Path) -> Result<Connection> {
    let home = home.canonicalize()?;
    for name in [
        "state.db",
        "state.db-wal",
        "state.db-shm",
        "state.db-journal",
    ] {
        let path = home.join(name);
        match path.symlink_metadata() {
            Ok(meta) => ensure!(
                meta.is_file() && path.canonicalize()?.parent() == Some(&home),
                "Unexpected Hermes history location"
            ),
            Err(e) if name != "state.db" && e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let db = Connection::open_with_flags(
        home.join("state.db"),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(30))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    Ok(db)
}

fn resolve(db: &Connection, folder: &Path, selector: Selector<'_>) -> Result<String> {
    let (condition, value, started) = match selector {
        Selector::Title(title, started) => ("title=?1", title, started),
        Selector::Id(id) if id.starts_with("local-") && id.len() == 22 => {
            ("substr(id,1,22)=?1", id, 0)
        }
        Selector::Id(id) => ("id=?1", id, 0),
    };
    let mut query = db.prepare(&format!(
        "SELECT id,source,cwd,started_at FROM sessions WHERE {condition} LIMIT 2"
    ))?;
    let mut rows = query.query([value])?;
    let row = rows.next()?.context("No saved Hermes conversation")?;
    let id = row.get::<_, String>(0)?;
    let source = row.get::<_, String>(1)?;
    let cwd = PathBuf::from(row.get::<_, String>(2)?);
    let at = row.get::<_, f64>(3)?;
    ensure!(
        rows.next()?.is_none()
            && super::super::hermes::valid_thread(&id)
            && matches!(source.as_str(), "local" | "cli" | "tui")
            && cwd.is_absolute()
            && cwd.canonicalize()? == folder
            && at.is_finite()
            && at * 1000.0 + 2000.0 >= started as f64,
        "Could not verify the Hermes conversation"
    );
    Ok(id)
}

enum Selector<'a> {
    Title(&'a str, u64),
    Id(&'a str),
}

pub(in crate::cli) fn identify(
    home: &Path,
    folder: &Path,
    title: &str,
    started: u64,
) -> Result<String> {
    resolve(&database(home)?, folder, Selector::Title(title, started))
}

fn home(record: &ResumeRecord) -> Result<PathBuf> {
    if record.found {
        return Ok(record.binding.home().to_owned());
    }
    crate::local::home(Provider::Hermes, &record.binding.id)
}

/// Once a full thread is bound to an agent, never let a missing record
/// or ambiguous short name launch a replacement conversation.
pub(super) fn verify(record: &ResumeRecord, cursor: &super::Cursor) -> Result<String> {
    let root = home(record)?;
    // Versions with only a signed-in CLI and an explicit exit handoff
    // have no SQLite history. Never downgrade a verified record to that path.
    if cursor.key.is_empty() && cursor.hermes_id.is_none() && !root.join("state.db").try_exists()? {
        return Ok(record.thread.clone());
    }
    saved(&database(&root)?, record, cursor)
}

fn saved(db: &Connection, record: &ResumeRecord, cursor: &super::Cursor) -> Result<String> {
    if !record.found {
        return original(db, &record.folder, &record.thread, cursor);
    }
    let mut query = db.prepare("SELECT id FROM sessions WHERE id=?1")?;
    query
        .query_row([&record.thread], |row| row.get(0))
        .context("Hermes no longer has this conversation")
}

/// Where the newest rows before `until` begin.
pub(super) fn back(record: &ResumeRecord, until: Option<u64>, rows: i64) -> Result<u64> {
    let db = database(&home(record)?)?;
    let mut query = db.prepare(
        "SELECT id FROM messages WHERE session_id=?1 AND id<?2 AND role IN ('user','assistant')
         AND active=1 ORDER BY id DESC LIMIT 1 OFFSET ?3",
    )?;
    let mut found = query.query(rusqlite::params![record.thread, bound(until), rows])?;
    let Some(row) = found.next()? else {
        return Ok(0);
    };
    Ok(u64::try_from(row.get::<_, i64>(0)?)?)
}

fn bound(until: Option<u64>) -> i64 {
    until
        .and_then(|until| i64::try_from(until).ok())
        .unwrap_or(i64::MAX)
}

pub(super) fn original(
    db: &Connection,
    folder: &Path,
    thread: &str,
    cursor: &super::Cursor,
) -> Result<String> {
    let id = resolve(db, folder, Selector::Id(thread))?;
    ensure!(
        cursor.hermes_id.as_ref().is_none_or(|saved| &id == saved),
        "The saved Hermes conversation changed"
    );
    Ok(id)
}

pub(super) fn read(input: &mut Read) -> Result<()> {
    let mut db = database(&home(&input.source)?)?;
    let tx = db.transaction()?;
    let id = saved(&tx, &input.source, &input.cursor)?;
    input.cursor.hermes_id = Some(id.clone());
    rows(&tx, &id, input)?;
    tx.commit()?;
    Ok(())
}

struct Columns {
    visibility: &'static str,
    calls: &'static str,
    count_calls: &'static str,
    finish: &'static str,
    reason: &'static str,
    summary: &'static str,
}

fn columns(db: &Connection) -> Result<Columns> {
    // Skip tool output and internal notes. Older profiles may predate
    // the display_kind and tool_calls columns.
    let mut schema = db.prepare("SELECT name FROM pragma_table_info('messages')")?;
    let columns = schema
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
    let visibility = if columns.contains("display_kind") {
        "AND COALESCE(display_kind,'') <> 'hidden'"
    } else {
        ""
    };
    // Count calls in SQLite. Only the number is returned to the app.
    // An older alternative encoding can mark progress without a count.
    let calls = if columns.contains("tool_calls") {
        "COALESCE(trim(tool_calls),'') NOT IN ('','[]','null','{}')"
    } else {
        "0"
    };
    let count_calls = if columns.contains("tool_calls") {
        "CASE WHEN length(CAST(tool_calls AS blob)) <= 2097152 AND json_valid(tool_calls)
         THEN min(json_array_length(tool_calls), 65535) ELSE 0 END"
    } else {
        "0"
    };
    let reason = if columns.contains("finish_reason") {
        "COALESCE(finish_reason,'') IN ('tool_calls','function_call','progress')"
    } else {
        "0"
    };
    let finish = if columns.contains("finish_reason") {
        "CASE WHEN typeof(finish_reason)='text' THEN substr(finish_reason,1,32) ELSE '' END"
    } else {
        "''"
    };
    let summary = if columns.contains("_compressed_summary") {
        "AND COALESCE(_compressed_summary,0)=0"
    } else {
        ""
    };
    Ok(Columns {
        visibility,
        calls,
        count_calls,
        finish,
        reason,
        summary,
    })
}

/// For a recent external session read just the role and completion flags
/// from the latest visible row. Never load any messages or tool data here.
pub(in crate::cli) fn latest(db: &Connection) -> Result<rusqlite::Statement<'_>> {
    let Columns {
        visibility,
        calls,
        finish,
        reason,
        summary,
        ..
    } = columns(db)?;
    Ok(db.prepare(&format!(
        "SELECT role='user', ({calls} OR {reason}), {finish} FROM messages
         WHERE session_id=?1 AND role IN ('user','assistant') AND active=1
         {summary} {visibility} ORDER BY id DESC LIMIT 1"
    ))?)
}

pub(super) fn rows(db: &Connection, id: &str, input: &mut Read) -> Result<()> {
    let Columns {
        visibility,
        calls,
        count_calls,
        finish,
        reason,
        summary,
    } = columns(db)?;
    let mut query = db.prepare(&format!(
        "SELECT id, role, coalesce(content,''), timestamp,({calls} OR {reason}),({count_calls}),{finish} FROM messages WHERE session_id=?1 AND id>?2 AND id<?3
         AND role IN ('user','assistant') AND active=1 {summary}
         AND (content IS NULL OR length(CAST(content AS blob))<=2097152) {visibility} ORDER BY id LIMIT 256"
    ))?;
    let from = i64::try_from(input.cursor.offset)?;
    let mut rows = query.query(rusqlite::params![id, from, bound(input.until)])?;
    let mut count = 0;
    let mut bytes = 0;
    while let Some(row) = rows.next()? {
        let position = u64::try_from(row.get::<_, i64>(0)?)?;
        let user = row.get::<_, String>(1)? == "user";
        let content = row.get::<_, String>(2)?;
        input.cursor.offset = position;
        count += 1;
        let working = !user && row.get::<_, bool>(4)?;
        let calls = if working { row.get::<_, u16>(5)? } else { 0 };
        let at = row
            .get::<_, Option<f64>>(3)?
            .map_or(0, |at| (at * 1000.0) as u64);
        let finish = row.get::<_, String>(6)?;
        let event = crate::cli::status::hermes(user, working, &finish);
        if let Some(mut message) =
            entry(user, &content).or_else(|| working.then(|| Message::marker(Phase::Progress)))
        {
            input.cursor.report = Some(crate::cli::status::Report {
                event,
                at,
                position,
            });
            message.at = at;
            if working {
                super::activity::hermes(&mut message, calls);
            }
            message.position = position;
            bytes += message.text.len();
            input.messages.push(message);
        } else if event.ended() && !user {
            input.cursor.report = Some(crate::cli::status::Report {
                event,
                at,
                position,
            });
        }
        if bytes >= 2 * 1024 * 1024 {
            break;
        }
    }
    input.more = count == 256 || bytes >= 2 * 1024 * 1024;
    Ok(())
}

fn entry(user: bool, raw: &str) -> Option<Message> {
    let mut text = raw.trim().to_owned();
    if text.starts_with('[')
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
        && value
            .as_array()?
            .iter()
            .any(|item| item["type"].is_string())
    {
        text = jsonl::visible_text(&value);
    }
    if user {
        if let Some(steered) = text.strip_prefix("[OUT-OF-BAND USER MESSAGE") {
            text = steered
                .split_once(']')?
                .1
                .trim()
                .strip_suffix("[/OUT-OF-BAND USER MESSAGE]")?
                .trim()
                .into();
        }
        if text.starts_with("[System:") {
            return None;
        }
    }
    Message::new(user, text, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hermes_only_reads_public_text_from_formatted_content_blocks() {
        let raw = r#"[
            {"type":"reasoning","text":"private"},
            {"type":"tool_call","arguments":"private"},
            {"type":"text","text":"Ready"},
            {"other":"private"}
        ]"#;
        assert_eq!(entry(false, raw).unwrap().text, "Ready");
        assert!(entry(false, r#"[ {"type":"reasoning","text":"private"} ]"#).is_none());
        assert_eq!(entry(true, "[1, 2]").unwrap().text, "[1, 2]");
    }
}
