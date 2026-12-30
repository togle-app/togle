//! Antigravity CLI keeps an index in `conversation_summaries.db` and one
//! trajectory database per conversation under `conversations/<uuid>.db`.
use super::{MOST, Row, millis, number, open, title};
use crate::cli::{legacy_claude::valid_thread, transcript::database};
use anyhow::Result;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use togle_session::{AgentProfile, Provider};

const MAX_URIS_LEN: usize = 65_536;

pub(super) fn parse_time(raw: &str) -> u64 {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let normalized = match trimmed.find(' ') {
        Some(idx) if !trimmed.contains('T') => {
            let mut s = trimmed.to_owned();
            s.replace_range(idx..=idx, "T");
            s
        }
        _ => trimmed.to_owned(),
    };
    chrono::DateTime::parse_from_rfc3339(&normalized)
        .ok()
        .and_then(|dt| u64::try_from(dt.timestamp_millis()).ok())
        .unwrap_or(0)
}

fn first_workspace(uris_json: &str) -> Option<PathBuf> {
    if uris_json.len() >= MAX_URIS_LEN {
        return None;
    }
    let uris: Vec<String> = serde_json::from_str(uris_json).ok()?;
    uris.into_iter().find_map(|uri| {
        url::Url::parse(&uri)
            .ok()
            .and_then(|url| url.to_file_path().ok())
    })
}

pub(super) fn rows(home: &Path, profile: &AgentProfile) -> Vec<Row> {
    if !home.join("conversation_summaries.db").is_file() {
        return Vec::new();
    }
    read(home, profile).unwrap_or_default()
}

fn read(home: &Path, profile: &AgentProfile) -> Result<Vec<Row>> {
    let db = database(&home.join("conversation_summaries.db"))?;
    let columns = db
        .prepare("SELECT name FROM pragma_table_info('conversation_summaries')")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    let column = |name: &str, otherwise: &str| {
        if columns.contains(name) {
            format!("coalesce({name},{otherwise})")
        } else {
            otherwise.to_owned()
        }
    };
    let mut query = db.prepare(&format!(
        "SELECT conversation_id, {title}, {preview}, coalesce(workspace_uris,''),
                {modified}, {status}, {busy}, {waiting}
         FROM conversation_summaries
         WHERE {parent}='' AND {non_top}=0 AND {killed}=0 AND {steps}>0
         ORDER BY {modified} DESC LIMIT {MOST}",
        title = column("title", "''"),
        preview = column("preview", "''"),
        modified = column("last_modified_time", "''"),
        status = column("status", "''"),
        busy = column("not_fully_idle", "0"),
        waiting = column("has_waiting_steps", "0"),
        parent = column("parent_conversation_id", "''"),
        non_top = column("non_top_level", "0"),
        killed = column("killed", "0"),
        steps = column("step_count", "0"),
    ))?;
    let mut found = Vec::new();
    let mut listed = query.query([])?;
    while let Some(row) = listed.next()? {
        let thread: String = row.get(0)?;
        if !valid_thread(&thread) {
            continue;
        }
        let relative = PathBuf::from("conversations").join(format!("{thread}.db"));
        let db_file = home.join(&relative);
        if !db_file.is_file() {
            continue;
        }
        let uris: String = row.get(3)?;
        let Some(folder) = first_workspace(&uris) else {
            continue;
        };
        let raw_name: String = row.get(1)?;
        let preview: String = row.get(2)?;
        let raw_title = if !raw_name.trim().is_empty() {
            raw_name
        } else {
            preview
        };
        let title = title(&raw_title);
        if title.is_empty() {
            continue;
        }
        let modified: String = row.get(4)?;
        let updated = match parse_time(&modified) {
            0 => db_file
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .map_or(0, millis),
            at => at,
        };
        let status: String = row.get(5)?;
        let not_fully_idle: i64 = row.get(6)?;
        let has_waiting_steps: i64 = row.get(7)?;
        let open = open::agy(
            home,
            &thread,
            &status,
            not_fully_idle != 0,
            has_waiting_steps != 0,
            updated,
        );
        found.push(Row {
            codex_fork: false,
            id: number(Provider::Antigravity, &profile.id, &thread),
            profile: profile.clone(),
            thread,
            continues: folder.is_absolute() && folder.is_dir(),
            home: home.to_owned(),
            file: Some(relative),
            folder,
            title,
            created: updated,
            updated,
            open,
            result: None,
        });
    }
    Ok(found)
}
