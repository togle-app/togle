//! AGY keeps a per-conversation SQLite trajectory. Read only the human and
//! public reply fields of completed steps. Tool payloads, private reasoning,
//! metadata about the workspace and model input never become chat cards.
use super::{Message, Read, ResumeRecord, database, jsonl};
use crate::cli::{
    legacy_claude::valid_thread,
    resume::within,
    status::{Event, Report},
};
use anyhow::{Result, ensure};
use prost::Message as _;
use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};

pub(in crate::cli) fn file(home: &Path, folder: &Path, thread: &str) -> Result<PathBuf> {
    ensure!(valid_thread(thread), "Invalid Antigravity conversation ID");
    let index = within(home, Path::new("conversation_summaries.db"))?;
    let index = database(&index)?;
    let uris: String = index.query_row(
        "SELECT workspace_uris FROM conversation_summaries
         WHERE conversation_id=?1 AND length(workspace_uris)<65536
         AND coalesce(parent_conversation_id,'')='' AND coalesce(non_top_level,0)=0",
        [thread],
        |r| r.get(0),
    )?;
    let workspaces: Vec<String> = serde_json::from_str(&uris)?;
    ensure!(
        workspaces.iter().any(|uri| {
            url::Url::parse(uri)
                .ok()
                .and_then(|url| url.to_file_path().ok())
                .and_then(|dir| dir.canonicalize().ok())
                .as_deref()
                == Some(folder)
        }),
        "The Antigravity workspace changed"
    );
    let path = within(
        home,
        &Path::new("conversations").join(format!("{thread}.db")),
    )?;
    verify(&database(&path)?, thread)?;
    Ok(path)
}

fn verify(db: &Connection, thread: &str) -> Result<()> {
    let known: bool = db.query_row(
        "SELECT count(*)=1 AND min(cascade_id)=?1 FROM trajectory_meta",
        [thread],
        |r| r.get(0),
    )?;
    ensure!(known, "The Antigravity conversation changed");
    Ok(())
}

// These are intentionally projections. Unknown fields are skipped by the
// decoder, including all prompts added by the system or by a tool.
#[derive(prost::Message)]
struct Step {
    #[prost(int32, tag = "1")]
    kind: i32,
    #[prost(int32, tag = "4")]
    status: i32,
    #[prost(message, optional, tag = "5")]
    meta: Option<Metadata>,
    #[prost(message, optional, tag = "19")]
    user: Option<User>,
    #[prost(message, optional, tag = "20")]
    reply: Option<Reply>,
}
#[derive(prost::Message)]
struct Metadata {
    #[prost(message, optional, tag = "1")]
    created: Option<Created>,
}
#[derive(prost::Message)]
struct Created {
    #[prost(uint64, tag = "1")]
    seconds: u64,
    #[prost(uint32, tag = "2")]
    nanos: u32,
}
#[derive(prost::Message)]
struct User {
    #[prost(string, tag = "2")]
    text: String,
}
#[derive(prost::Message)]
struct Reply {
    #[prost(string, tag = "1")]
    text: String,
    #[prost(string, tag = "8")]
    rendered: String,
}

#[derive(prost::Message)]
struct StepUsage {
    #[prost(uint64, tag = "2")]
    input: u64,
    #[prost(uint64, tag = "3")]
    output: u64,
    #[prost(uint64, tag = "5")]
    cached: u64,
}
#[derive(prost::Message)]
struct StepMeta {
    #[prost(message, optional, tag = "1")]
    created: Option<Created>,
    #[prost(message, optional, tag = "9")]
    usage: Option<StepUsage>,
}
#[derive(prost::Message)]
struct GenMetadata {
    #[prost(message, optional, tag = "1")]
    request: Option<GenRequest>,
    #[prost(message, optional, tag = "3")]
    config: Option<GenConfig>,
}
#[derive(prost::Message)]
struct GenRequest {
    #[prost(string, tag = "19")]
    model: String,
}
#[derive(prost::Message)]
struct GenConfig {
    #[prost(uint64, tag = "6")]
    context_window: u64,
    #[prost(string, tag = "28")]
    variant: String,
}

/// Decodes `(model, effort, context_window)` from an AGY `gen_metadata.data`
/// protobuf blob. Unknown fields are skipped.
pub(crate) fn gen_metadata_info(data: &[u8]) -> (Option<String>, Option<String>, u64) {
    let Ok(meta) = GenMetadata::decode(data) else {
        return (None, None, 0);
    };
    let capacity = meta
        .config
        .as_ref()
        .map_or(0, |config| config.context_window);
    let variant = meta
        .config
        .as_ref()
        .map(|config| config.variant.as_str())
        .filter(|variant| !variant.is_empty());
    let mut effort = None;
    let mut variant_model = None;
    if let Some(variant) = variant {
        if let Some((base, suffix)) = variant.rsplit_once('-')
            && matches!(suffix, "xhigh" | "high" | "medium" | "low")
        {
            effort = Some(suffix.to_owned());
            if !base.is_empty() {
                variant_model = Some(base.to_owned());
            }
        } else {
            variant_model = Some(variant.to_owned());
        }
    }
    let model = meta
        .request
        .map(|req| req.model)
        .filter(|model| !model.is_empty())
        .or(variant_model);
    (model, effort, capacity)
}

/// Decodes timestamp (ms) and `(total_tokens, context_tokens)` from an AGY
/// `steps.metadata` protobuf blob. Unknown fields are skipped.
pub(crate) fn step_usage(metadata: &[u8]) -> Option<(Option<i64>, u64, u64)> {
    let meta = StepMeta::decode(metadata).ok()?;
    let usage = meta.usage?;
    let context = usage.input.checked_add(usage.cached)?;
    let total = context.checked_add(usage.output)?;
    let at = meta.created.and_then(|created| {
        let secs = i64::try_from(created.seconds).ok()?;
        let ms = i64::from(created.nanos / 1_000_000);
        secs.checked_mul(1000)?.checked_add(ms)
    });
    Some((at, total, context))
}

fn read_usage(tx: &Connection, figures: &mut crate::cli::found::usage::Figures) {
    let mut total = 0u64;
    let mut context = None;
    if let Ok(mut query) = tx.prepare(
        "SELECT metadata FROM steps WHERE step_type=15 AND status=3
         AND metadata IS NOT NULL AND length(metadata)<=65536 ORDER BY idx",
    ) && let Ok(rows) = query.query_map([], |row| row.get::<_, Vec<u8>>(0))
    {
        for meta in rows.flatten() {
            if let Some((_, step_total, step_context)) = step_usage(&meta) {
                total = total.saturating_add(step_total);
                if step_context > 0 {
                    context = Some(step_context);
                }
            }
        }
    }
    let mut model = None;
    let mut effort = None;
    let mut capacity = 0u64;
    if let Ok(mut query) = tx.prepare(
        "SELECT data FROM gen_metadata WHERE data IS NOT NULL
         AND length(data)<=262144 ORDER BY idx DESC LIMIT 8",
    ) && let Ok(rows) = query.query_map([], |row| row.get::<_, Vec<u8>>(0))
    {
        for data in rows.flatten() {
            let (row_model, row_effort, row_capacity) = gen_metadata_info(&data);
            if model.is_none() {
                model = row_model;
            }
            if effort.is_none() {
                effort = row_effort;
            }
            if capacity == 0 && row_capacity > 0 {
                capacity = row_capacity;
            }
            if model.is_some() && effort.is_some() && capacity > 0 {
                break;
            }
        }
    }
    figures.agy(total, context, capacity, model, effort);
}

fn decode(kind: i32, bytes: &[u8], position: u64) -> Option<Message> {
    let step = Step::decode(bytes).ok()?;
    if step.kind != kind || step.status != 3 {
        return None;
    }
    let text = match (kind, step.user, step.reply) {
        (14, Some(user), None) => user.text,
        (15, None, Some(reply)) => {
            if reply.rendered.is_empty() {
                reply.text
            } else {
                reply.rendered
            }
        }
        _ => return None,
    };
    let mut message = Message::new(kind == 14, text, 0)?;
    if let Some(at) = step.meta.and_then(|meta| meta.created) {
        message.at = at
            .seconds
            .checked_mul(1000)?
            .checked_add(u64::from(at.nanos / 1_000_000))?;
    }
    message.position = position;
    Some(message)
}

fn limit(until: Option<u64>) -> i64 {
    until
        .and_then(|end| end.try_into().ok())
        .unwrap_or(i64::MAX)
}

pub(super) fn back(source: &ResumeRecord, until: Option<u64>, count: i64) -> Result<u64> {
    let db = database(&source.file()?)?;
    use rusqlite::OptionalExtension;
    let position: Option<i64> = db
        .query_row(
            "SELECT idx+1 FROM steps WHERE idx+1<?1 AND step_type IN (14,15)
         ORDER BY idx DESC LIMIT 1 OFFSET ?2",
            params![limit(until), count],
            |row| row.get(0),
        )
        .optional()?;
    Ok(u64::try_from(position.unwrap_or_default())?)
}

/// Indices start at zero and a generating step can change in place.
/// Keep the cursor immediately before it until the CLI finalizes the row.
pub(super) fn read(input: &mut Read) -> Result<()> {
    read_steps(input, database(&input.source.file()?)?)
}

fn read_steps(input: &mut Read, mut db: Connection) -> Result<()> {
    let tx = db.transaction()?;
    verify(&tx, &input.source.thread)?;
    read_usage(&tx, &mut input.cursor.usage);
    let mut query = tx.prepare(
        "SELECT idx+1, step_type, status, CASE WHEN step_type IN (14,15)
           AND step_format=0 AND length(step_payload)<=?3 THEN step_payload END
         FROM steps WHERE idx>=?1 AND idx+1<?2 ORDER BY idx LIMIT 257",
    )?;
    let mut rows = query.query(params![
        i64::try_from(input.cursor.offset)?,
        limit(input.until),
        jsonl::RECORD as i64
    ])?;
    let mut left = 256;
    let mut bytes = 0;
    while let Some(row) = rows.next()? {
        if left == 0 || bytes >= jsonl::RECORD {
            input.more = true;
            break;
        }
        left -= 1;
        let position = u64::try_from(row.get::<_, i64>(0)?)?;
        let kind = row.get::<_, i32>(1)?;
        let status = row.get::<_, i32>(2)?;
        if status < 3 {
            Report::record(&mut input.cursor.report, Event::Work, 0, position);
            break;
        }
        input.cursor.offset = position;
        if status != 3 {
            continue;
        }
        let Some(payload) = row.get::<_, Option<Vec<u8>>>(3)? else {
            continue;
        };
        bytes += payload.len();
        if let Some(message) = decode(kind, &payload, position) {
            let event = if message.user {
                Event::Work
            } else {
                Event::Answer
            };
            Report::record(&mut input.cursor.report, event, message.at, position);
            input.messages.push(message);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::transcript::{
        Provider,
        tests::{ID, OTHER, input},
    };
    use std::fs;

    #[test]
    fn only_public_completed_steps_from_the_active_workspace_are_read() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().canonicalize()?;
        let mut read = input(&home, Provider::Antigravity, ID)?;
        let index = Connection::open(home.join("conversation_summaries.db"))?;
        index.execute_batch("CREATE TABLE conversation_summaries(
            conversation_id TEXT, workspace_uris TEXT, parent_conversation_id TEXT, non_top_level INTEGER)")?;
        let uri = url::Url::from_directory_path(&home).unwrap();
        index.execute(
            "INSERT INTO conversation_summaries VALUES (?1,?2,NULL,0)",
            params![ID, serde_json::to_string(&[uri.as_str()])?],
        )?;
        let folder = home.join("conversations");
        fs::create_dir(&folder)?;
        let db = Connection::open(folder.join(format!("{ID}.db")))?;
        db.execute_batch("CREATE TABLE trajectory_meta(cascade_id TEXT);
            CREATE TABLE steps(idx INTEGER PRIMARY KEY,step_type INTEGER,status INTEGER,step_format INTEGER,step_payload BLOB)")?;
        db.execute("INSERT INTO trajectory_meta VALUES (?1)", [ID])?;
        let path = file(&home, &home, ID)?;
        assert!(file(&home, &folder, ID).is_err());
        let user = Step {
            kind: 14,
            status: 3,
            user: Some(User {
                text: "question".into(),
            }),
            ..Default::default()
        };
        let answer = Step {
            kind: 15,
            status: 3,
            reply: Some(Reply {
                text: "unrendered".into(),
                rendered: "public answer".into(),
            }),
            ..Default::default()
        };
        let mut payload = answer.encode_to_vec();
        // An unknown length-delimited field must not get into the Chat card.
        payload.extend_from_slice(b"\xfa\x01\x06hidden");
        db.execute(
            "INSERT INTO steps VALUES (0,14,3,0,?1),(1,27,3,0,?2),(2,15,2,0,?2)",
            params![user.encode_to_vec(), payload],
        )?;
        read_steps(&mut read, database(&path)?)?;
        assert_eq!(read.cursor.offset, 2);
        assert_eq!(read.messages.len(), 1);
        assert!(read.messages[0].user);
        assert_eq!(read.messages[0].text, "question");
        db.execute("UPDATE steps SET status=3 WHERE idx=2", [])?;
        read_steps(&mut read, database(&path)?)?;
        read_steps(&mut read, database(&path)?)?;
        assert_eq!(read.messages.len(), 2);
        assert!(!read.messages[1].user);
        assert_eq!(read.messages[1].text, "public answer");
        assert_eq!(read.messages[1].position, 3);
        index.execute(
            "UPDATE conversation_summaries SET parent_conversation_id=?1",
            [OTHER],
        )?;
        assert!(file(&home, &home, ID).is_err());
        db.execute("UPDATE trajectory_meta SET cascade_id=?1", [OTHER])?;
        assert!(read_steps(&mut read, database(&path)?).is_err());
        Ok(())
    }

    #[test]
    fn decodes_step_metadata_token_usage_and_context() {
        let meta = StepMeta {
            created: Some(Created {
                seconds: 1_798_481_610,
                nanos: 250_000_000,
            }),
            usage: Some(StepUsage {
                input: 3_849,
                output: 1_516,
                cached: 170_086,
            }),
        };
        let (at, total, context) = step_usage(&meta.encode_to_vec()).unwrap();
        assert_eq!(at, Some(1_798_481_610_250));
        assert_eq!(context, 173_935);
        assert_eq!(total, 175_451);
        assert!(step_usage(&[]).is_none());
    }

    #[test]
    fn reads_model_effort_and_context_capacity_from_gen_metadata() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().canonicalize()?;
        let mut read = input(&home, Provider::Antigravity, ID)?;
        let folder = home.join("conversations");
        fs::create_dir(&folder)?;
        let path = folder.join(format!("{ID}.db"));
        let db = Connection::open(&path)?;
        db.execute_batch(
            "CREATE TABLE trajectory_meta(cascade_id TEXT);
             CREATE TABLE steps(idx INTEGER PRIMARY KEY,step_type INTEGER,status INTEGER,step_format INTEGER,step_payload BLOB,metadata BLOB);
             CREATE TABLE gen_metadata(idx INTEGER PRIMARY KEY,data BLOB);",
        )?;
        db.execute("INSERT INTO trajectory_meta VALUES (?1)", [ID])?;
        let meta = StepMeta {
            created: Some(Created {
                seconds: 1_798_481_610,
                nanos: 0,
            }),
            usage: Some(StepUsage {
                input: 10_000,
                output: 500,
                cached: 20_000,
            }),
        };
        let gen_meta = GenMetadata {
            request: Some(GenRequest {
                model: "gemini-4-neon".into(),
            }),
            config: Some(GenConfig {
                context_window: 262_144,
                variant: "gemini-4-neon-high".into(),
            }),
        };
        db.execute(
            "INSERT INTO steps VALUES (0,15,3,0,NULL,?1)",
            [meta.encode_to_vec()],
        )?;
        db.execute(
            "INSERT INTO gen_metadata VALUES (0,?1)",
            [gen_meta.encode_to_vec()],
        )?;
        read_steps(&mut read, database(&path)?)?;
        let usage = read.cursor.usage.snapshot();
        assert_eq!(usage.session_tokens, Some(30_500));
        let context = usage.context.unwrap();
        assert_eq!(context.used, 30_000);
        assert_eq!(context.capacity, 262_144);
        let model = usage.model.unwrap();
        assert_eq!(model.model, "gemini-4-neon");
        assert_eq!(model.effort.as_deref(), Some("high"));
        assert!(!model.fast);
        Ok(())
    }
}
