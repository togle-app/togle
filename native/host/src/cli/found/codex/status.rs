//! Only the writer owns a terminal. These events tell a reader which turn
//! it is looking at, even if a long turn already pushed its start offscreen.
use super::{Record, millis, open::Open};
use crate::cli::transcript::codex_ends;
use serde_json::Value;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
};
use togle_session::Outside;

/// Some older writers and platforms do not advertise a lock. A recent,
/// explicit turn event can inhibit Continue briefly, never grant control.
const RECENT: u64 = 60_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Turn {
    Working,
    Waiting,
    Ended,
    /// A completion belongs to a previous action. It cannot start a turn.
    ToolFinished,
}

fn message(item: &Value) -> Option<Turn> {
    if item["questions"]
        .as_array()
        .is_some_and(|questions| !questions.is_empty())
    {
        return Some(Turn::Waiting);
    }
    match item["phase"].as_str() {
        Some("commentary" | "progress") => Some(Turn::Working),
        Some("final_answer" | "finalAnswer" | "final") => Some(Turn::Ended),
        _ => None,
    }
}

fn event(row: &Value, thread: &str) -> Option<Turn> {
    let p = &row["payload"];
    if !p["thread_id"].is_null() && p["thread_id"] != thread {
        return None;
    }
    if row["type"] == "response_item" {
        return match p["type"].as_str()? {
            "function_call" | "custom_tool_call" => match p["name"].as_str()? {
                "request_user_input" | "request_permissions" => Some(Turn::Waiting),
                _ => Some(Turn::Working),
            },
            "function_call_output" | "custom_tool_call_output" => Some(Turn::ToolFinished),
            "message" if p["role"] == "assistant" => message(p),
            _ => None,
        };
    }
    if row["type"] != "event_msg" {
        return None;
    }
    if let Some(ended) = codex_ends(row) {
        return Some(if ended { Turn::Ended } else { Turn::Working });
    }
    match p["type"].as_str()? {
        "turn_cancelled" | "task_aborted" | "shutdown_complete" | "error" => Some(Turn::Ended),
        "exec_approval_request"
        | "apply_patch_approval_request"
        | "request_permissions"
        | "request_user_input"
        | "elicitation_request" => Some(Turn::Waiting),
        "agent_message" => message(p),
        "item_completed" | "item_started" => match p["item"]["type"].as_str()? {
            "AgentMessage" | "agentMessage" => message(&p["item"]),
            "CommandExecution" | "commandExecution" | "FileChange" | "fileChange"
            | "McpToolCall" | "mcpToolCall" | "WebSearch" | "webSearch" | "DynamicToolCall"
            | "dynamicToolCall" => Some(if p["type"] == "item_completed" {
                Turn::ToolFinished
            } else {
                Turn::Working
            }),
            _ => None,
        },
        "exec_command_begin"
        | "patch_apply_begin"
        | "web_search_begin"
        | "mcp_tool_call_begin"
        | "dynamic_tool_call_begin" => Some(Turn::Working),
        "exec_command_end"
        | "patch_apply_end"
        | "web_search_end"
        | "mcp_tool_call_end"
        | "dynamic_tool_call_end" => Some(Turn::ToolFinished),
        _ => None,
    }
}

fn latest(record: &Record) -> Option<(Turn, Option<u64>)> {
    let mut file = File::open(&record.path).ok()?;
    let mut bytes = Vec::new();
    // Read the usual small tail first. A single tool result or screenshot
    // can be larger, so use one bounded retry. Ignore unfinished JSONL.
    for span in [64 * 1024, 4 * 1024 * 1024] {
        let from = record.stamp.size.saturating_sub(span);
        file.seek(SeekFrom::Start(from)).ok()?;
        bytes.clear();
        (&mut file)
            .take(record.stamp.size - from)
            .read_to_end(&mut bytes)
            .ok()?;
        let mut lines = bytes.split(|b| *b == b'\n');
        if from > 0 {
            lines.next();
        }
        lines.next_back();
        let mut completed = None;
        for line in lines
            .rev()
            .filter(|line| !line.is_empty() && line.len() <= 256 * 1024)
        {
            let Ok(row) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            let Some(turn) = event(&row, &record.thread) else {
                continue;
            };
            let at = row["timestamp"]
                .as_str()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .and_then(|time| u64::try_from(time.timestamp_millis()).ok());
            // A late command result can arrive after cancellation, even
            // while the CLI still holds its lock. Only resume an open turn.
            if turn == Turn::ToolFinished {
                completed.get_or_insert(at);
                continue;
            }
            if turn != Turn::Ended
                && let Some(finished_at) = completed
            {
                return Some((Turn::Working, finished_at.or(at)));
            }
            return Some((turn, at));
        }
        if from == 0 {
            break;
        }
    }
    None
}

pub(super) fn read(record: &Record, window: bool, writer: bool, now: u64) -> (Option<Open>, u64) {
    let changed = millis(record.stamp.changed);
    let recent = |time| time <= now.saturating_add(2_000) && now.saturating_sub(time) < RECENT;
    if !writer && !recent(changed) {
        return (None, changed);
    }
    let (turn, at) = latest(record).unwrap_or((Turn::Ended, None));
    // Windows may retain the old modified time until the writer closes.
    let updated = changed.max(at.unwrap_or_default().min(now));
    if !writer && (turn == Turn::Ended || !recent(at.unwrap_or(changed))) {
        return (None, updated);
    }
    (
        Some(Open {
            how: if window {
                Outside::Window
            } else {
                Outside::Terminal
            },
            pid: 0,
            working: turn == Turn::Working,
            waiting: turn == Turn::Waiting,
            #[cfg(feature = "reach-setup")]
            commands: false,
            job: None,
        }),
        updated,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::found::Stamp;
    use serde_json::json;
    use std::{
        io::Write,
        time::{Duration, SystemTime},
    };

    #[test]
    fn a_long_running_codex_turn_tracks_approvals_and_never_takes_the_keyboard()
    -> anyhow::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let mut record = Record {
            path: file.path().into(),
            thread: "main".into(),
            stamp: Stamp {
                size: 0,
                changed: SystemTime::UNIX_EPOCH,
            },
        };
        let mut state = |event: Value| -> anyhow::Result<Open> {
            writeln!(file, "{}", json!({"type":"event_msg","payload":event}))?;
            record.stamp.size = file.as_file().metadata()?.len();
            Ok(read(&record, false, true, 100_000).0.unwrap())
        };
        assert!(state(json!({"type":"turn_started"}))?.working);
        let work = state(json!({"type":"token_count","ignored":"x".repeat(300_000)}))?;
        assert!(work.working && !work.waiting);
        assert_eq!((work.how, work.pid, work.job), (Outside::Terminal, 0, None));
        let approval = state(json!({"type":"exec_approval_request"}))?;
        assert!(approval.waiting && !approval.working);
        assert!(state(json!({"type":"turn_complete","thread_id":"other"}))?.waiting);
        assert!(state(json!({"type":"exec_command_begin"}))?.working);
        let question = state(json!({"type":"item_completed", "thread_id":"main",
            "item":{"type":"AgentMessage","phase":"commentary","questions":[{}]}}))?;
        assert!(question.waiting && !question.working);
        for end in [
            "turn_aborted",
            "turn_failed",
            "task_complete",
            "shutdown_complete",
        ] {
            assert!(state(json!({"type":"task_started"}))?.working);
            let stopped = state(json!({"type":end}))?;
            assert!(!stopped.working && !stopped.waiting);
        }
        Ok(())
    }

    #[test]
    fn late_outputs_cannot_reopen_a_cancelled_turn() -> anyhow::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let mut record = Record {
            path: file.path().into(),
            thread: "main".into(),
            stamp: Stamp {
                size: 0,
                changed: SystemTime::UNIX_EPOCH,
            },
        };
        let mut state = |kind: &str, event: Value| -> anyhow::Result<Open> {
            writeln!(file, "{}", json!({"type": kind, "payload": event}))?;
            record.stamp.size = file.as_file().metadata()?.len();
            Ok(read(&record, false, true, 100_000).0.unwrap())
        };
        let output = json!({"type":"function_call_output"});
        assert!(state("event_msg", json!({"type":"turn_started"}))?.working);
        assert!(state("event_msg", json!({"type":"request_user_input"}))?.waiting);
        assert!(state("response_item", output.clone())?.working);
        assert!(!state("event_msg", json!({"type":"turn_aborted"}))?.working);
        for (kind, event) in [
            ("response_item", output),
            ("event_msg", json!({"type":"exec_command_end"})),
            (
                "event_msg",
                json!({"type":"item_completed", "item":{"type":"FileChange"}}),
            ),
        ] {
            let after = state(kind, event)?;
            assert!(!after.working && !after.waiting);
        }
        assert!(state("event_msg", json!({"type":"task_started"}))?.working);
        Ok(())
    }

    #[test]
    fn an_unlocked_rollout_needs_a_recent_unfinished_turn() -> anyhow::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let row = json!({"type":"event_msg","timestamp":"1970-01-01T00:01:50Z",
            "payload":{"type":"agent_message","phase":"commentary","message":"Reviewing"}});
        writeln!(file, "{row}")?;
        file.write_all(br#"{"type":"event_msg","payload":{"type":"turn_aborted"}}"#)?;
        let mut record = Record {
            path: file.path().into(),
            thread: "main".into(),
            stamp: Stamp {
                size: file.as_file().metadata()?.len(),
                changed: SystemTime::UNIX_EPOCH + Duration::from_secs(100),
            },
        };
        let (active, updated) = read(&record, true, false, 120_000);
        let active = active.unwrap();
        assert_eq!(
            (updated, active.working, active.how),
            (110_000, true, Outside::Window)
        );
        assert!(read(&record, true, false, 180_000).0.is_none());
        // Copying an abandoned transcript is not live activity.
        record.stamp.changed = SystemTime::UNIX_EPOCH + Duration::from_secs(180);
        assert!(read(&record, true, false, 180_000).0.is_none());
        writeln!(file)?;
        record.stamp.size += 1;
        assert!(read(&record, true, false, 180_000).0.is_none());
        Ok(())
    }
}
