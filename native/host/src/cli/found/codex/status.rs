//! Only the writer owns a terminal. These events tell a reader which turn
//! it is looking at, even if a long turn already pushed its start offscreen.
use super::{Record, millis, open::Open};
use crate::cli::status::{self, Event};
use serde_json::Value;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
};
use togle_session::Outside;

/// Some older writers and platforms do not advertise a lock. A recent,
/// explicit turn event can inhibit Continue briefly, never grant control.
const RECENT: u64 = 60_000;

fn latest(record: &Record) -> Option<(Event, Option<u64>)> {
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
        let mut replies = Vec::new();
        for line in lines
            .rev()
            .filter(|line| !line.is_empty() && line.len() <= 256 * 1024)
        {
            let Ok(row) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            let Some(turn) = status::codex(&row, &record.thread) else {
                continue;
            };
            let at = row["timestamp"]
                .as_str()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .and_then(|time| u64::try_from(time.timestamp_millis()).ok());
            // A late command result can arrive after cancellation, even
            // while the CLI still holds its lock. Only resume an open turn.
            if matches!(turn, Event::Reply(_)) && replies.len() < 64 {
                replies.push(turn);
            }
            if matches!(turn, Event::ToolFinished | Event::Reply(_)) {
                completed.get_or_insert(at);
                continue;
            }
            if turn.waiting() && !replies.iter().any(|reply| turn.answered_by(*reply)) {
                return Some((turn, at));
            }
            if !turn.ended()
                && let Some(finished_at) = completed
            {
                return Some((Event::Work, finished_at.or(at)));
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
    let (turn, at) = latest(record).unwrap_or((Event::Interrupted, None));
    // Windows may retain the old modified time until the writer closes.
    let updated = changed.max(at.unwrap_or_default().min(now));
    if !writer && (turn.ended() || !recent(at.unwrap_or(changed))) {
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
            working: turn == Event::Work,
            waiting: turn.waiting(),
            reported: Some(turn.status()),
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
    use togle_session::AgentStatus;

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
            let expected = match end {
                "task_complete" => AgentStatus::Ready,
                "turn_failed" => AgentStatus::Failed,
                _ => AgentStatus::Idle,
            };
            assert_eq!(stopped.status(), expected);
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
        let ask = json!({"type":"function_call","name":"request_user_input","call_id":"one"});
        let reply = |id| json!({"type":"function_call_output","call_id":id});
        assert!(state("response_item", ask)?.waiting);
        assert!(state("event_msg", json!({"type":"exec_command_end"}))?.waiting);
        assert!(state("response_item", reply("two"))?.waiting);
        assert!(state("response_item", reply("one"))?.working);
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
