//! Hermes keeps every conversation in one database, the ones that a schedule
//! or a helper had too. Only what a person sees on a screen is listed.
use super::{MOST, Row, number, open, title};
use crate::cli::{
    hermes::valid_thread,
    status,
    transcript::{hermes_database, hermes_latest},
};
use anyhow::Result;
use std::{collections::HashSet, path::Path, path::PathBuf};
use togle_session::{AgentProfile, Provider};

const SCREENS: &str = "'local','cli','tui','desktop'";

pub(super) fn rows(home: &Path, profile: &AgentProfile) -> Vec<Row> {
    if !home.join("state.db").is_file() {
        return Vec::new();
    }
    read(home, profile).unwrap_or_default()
}

fn seconds(value: Option<f64>) -> u64 {
    value
        .filter(|at| at.is_finite() && *at > 0.)
        .map_or(0, |at| (at * 1000.) as u64)
}

fn read(home: &Path, profile: &AgentProfile) -> Result<Vec<Row>> {
    let db = hermes_database(home)?;
    let columns = db
        .prepare("SELECT name FROM pragma_table_info('sessions')")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    // Older versions have fewer columns.
    let column = |name: &str, otherwise: &str| {
        if columns.contains(name) {
            format!("coalesce({name},{otherwise})")
        } else {
            otherwise.to_owned()
        }
    };
    let last = column("last_activity_at", "started_at");
    let mut query = db.prepare(&format!(
        "SELECT id, {title}, coalesce(cwd,''), started_at, {last}, {ended} FROM sessions
         WHERE source IN ({SCREENS}) AND {archived}=0 AND {hidden}=0
         ORDER BY {last} DESC LIMIT {MOST}",
        title = column("title", "''"),
        ended = column("ended_at", "0"),
        archived = column("archived", "0"),
        hidden = column("hidden", "0"),
    ))?;
    let mut first = db.prepare(
        "SELECT substr(coalesce(content,''),1,2000) FROM messages WHERE session_id=?1
         AND role='user' AND active=1 ORDER BY id LIMIT 1",
    )?;
    let mut latest = hermes_latest(&db).ok();
    let mut found = Vec::new();
    let mut listed = query.query([])?;
    while let Some(row) = listed.next()? {
        let thread: String = row.get(0)?;
        if !valid_thread(&thread) {
            continue;
        }
        let asked: Option<String> = first
            .query_map([&thread], |row| row.get(0))?
            .next()
            .transpose()?;
        // Somebody opened Hermes and asked nothing.
        let Some(asked) = asked else { continue };
        let name: String = row.get(1)?;
        let folder = PathBuf::from(row.get::<_, String>(2)?);
        let updated = seconds(row.get(4)?);
        let ended = seconds(row.get(5)?) > 0;
        let mut open = open::hermes(updated, ended);
        if let Some(live) = &mut open
            && let Some(query) = &mut latest
        {
            live.reported = query
                .query_row([&thread], |row| {
                    let reason: String = row.get(2)?;
                    Ok(status::hermes(row.get(0)?, row.get(1)?, &reason).status())
                })
                .ok();
        }
        found.push(Row {
            codex_fork: false,
            id: number(Provider::Hermes, &profile.id, &thread),
            profile: profile.clone(),
            title: title(if name.trim().is_empty() {
                &asked
            } else {
                &name
            }),
            continues: folder.is_absolute() && folder.is_dir(),
            home: home.to_owned(),
            file: None,
            folder,
            created: seconds(row.get(3)?),
            open,
            result: None,
            updated,
            thread,
        });
    }
    Ok(found)
}
