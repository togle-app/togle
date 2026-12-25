//! Only the writer owns a terminal. These events tell a reader which turn
//! it is looking at, even if a long turn already pushed its start offscreen.
use super::{Record, millis, open::Open};
use crate::cli::status::{self, Event};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{LazyLock, Mutex},
    time::Instant,
};
use togle_session::{
    Outside,
    codex_questions::{self, Questions},
};

/// Some older writers and platforms do not advertise a lock. A recent,
/// explicit turn event can inhibit Continue briefly, never grant control.
const RECENT: u64 = 60_000;

// The desktop and the discovery scan can look at the same long-running
// turn several times between appends. Retain only its display status.
// Check both size and time because an open Windows writer may append
// without changing the file time. Ownership is always checked separately.
struct Seen {
    stamp: crate::cli::found::Stamp,
    thread: String,
    at: Instant,
    state: (Event, Option<u64>),
}

fn observed(record: &Record) -> Option<(Event, Option<u64>)> {
    static TAILS: LazyLock<Mutex<HashMap<PathBuf, Seen>>> = LazyLock::new(Default::default);
    if let Ok(tails) = TAILS.lock()
        && let Some(cached) = tails.get(&record.path)
        && cached.stamp == record.stamp
        && cached.thread == record.thread
        && cached.at.elapsed().as_secs() < 10
    {
        return Some(cached.state);
    }
    // No lock during file access or JSON decoding. In particular the list
    // must never queue behind another account's discovery scan.
    let state = latest(record)?;
    if let Ok(mut tails) = TAILS.lock() {
        if tails.len() >= 128 {
            tails.retain(|_, seen| seen.at.elapsed().as_secs() < 10);
        }
        if tails.len() < 128 {
            tails.insert(
                record.path.clone(),
                Seen {
                    stamp: record.stamp,
                    thread: record.thread.clone(),
                    at: Instant::now(),
                    state,
                },
            );
        }
    }
    Some(state)
}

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
        let mut work = None;
        for line in lines
            .clone()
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
            if turn.ended() {
                return Some((turn, at));
            }
            work = Some(completed.flatten().or(at));
            break;
        }
        if let Some(at) = work {
            // A writer can continue working while its question waits. Only
            // examine the already-read tail of an active turn. No card or
            // ability to reply is granted for someone else's terminal.
            let mut questions = Questions::default();
            let mut boundary = false;
            for line in lines.filter(|line| codex_questions::relevant(line)) {
                let Ok(row) = serde_json::from_slice::<Value>(line) else {
                    continue;
                };
                let payload = &row["payload"];
                if row["type"] == "event_msg"
                    && (payload["thread_id"].is_null() || payload["thread_id"] == record.thread)
                    && status::codex_turn(payload).is_some()
                {
                    boundary = true;
                }
                questions.record(&row, &record.thread);
            }
            if from == 0 || boundary || span == 4 * 1024 * 1024 {
                // A public card at the end can be a replay of an earlier
                // answered call just outside the first, small tail.
                let event = if questions.pending().is_empty() {
                    Event::Work
                } else {
                    Event::Question(None)
                };
                return Some((event, at));
            }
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
    let (turn, at) = observed(record).unwrap_or((Event::Interrupted, None));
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
    fn unchanged_codex_status_still_checks_ownership_and_replaced_records() -> anyhow::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let write = |file: &mut tempfile::NamedTempFile, event: &str| -> anyhow::Result<()> {
            use std::io::Seek;
            file.rewind()?;
            let row = json!({"type":"event_msg","payload":{"type":event}}).to_string();
            writeln!(file, "{row:<128}")?;
            Ok(())
        };
        write(&mut file, "turn_started")?;
        let mut record = Record {
            path: file.path().to_owned(),
            thread: "main".into(),
            stamp: Stamp {
                size: file.as_file().metadata()?.len(),
                changed: SystemTime::UNIX_EPOCH,
            },
        };
        assert!(read(&record, false, true, 100_000).0.unwrap().working);
        assert!(read(&record, false, false, 100_000).0.is_none());
        write(&mut file, "turn_complete")?;
        assert_eq!(file.as_file().metadata()?.len(), record.stamp.size);
        record.stamp.changed += Duration::from_secs(1);
        assert!(!read(&record, false, true, 100_000).0.unwrap().working);
        Ok(())
    }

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
    fn a_discovered_async_question_waits_across_activity_without_offering_control()
    -> anyhow::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let path = file.path().to_owned();
        let observed = || -> anyhow::Result<Open> {
            let record = Record {
                path: path.clone(),
                thread: "main".into(),
                stamp: Stamp {
                    size: path.metadata()?.len(),
                    changed: SystemTime::UNIX_EPOCH,
                },
            };
            Ok(read(&record, false, true, 100_000).0.unwrap())
        };
        let row = |payload: Value| json!({"type":"response_item","payload":payload});
        let ask = row(
            json!({"type":"function_call","name":"request_user_input_async",
            "call_id":"call_1", "arguments":r#"{"questions":[{"title":"Which device?"}]}"#}),
        );
        writeln!(file, "{ask}")?;
        let public = json!({"type":"event_msg","payload":{"type":"item_completed",
            "thread_id":"main","item":{"type":"AgentMessage","id":"call_1",
            "phase":"final_answer","delivery":"async","questions":[{"title":"Which device?"}]}}});
        writeln!(file, "{public}")?;
        assert!(observed()?.waiting);
        writeln!(
            file,
            "{}",
            row(json!({"type":"function_call_output","call_id":"call_1",
            "output":r#"{"accepted":true}"#}))
        )?;
        writeln!(
            file,
            "{}",
            row(json!({"type":"function_call_output","call_id":"other",
            "output":"x".repeat(120_000)}))
        )?;
        writeln!(
            file,
            "{}",
            json!({"type":"event_msg","payload":{"type":"exec_command_begin"}})
        )?;
        let active = observed()?;
        assert_eq!(active.status(), AgentStatus::Waiting);
        assert_eq!(
            (active.how, active.pid, active.job),
            (Outside::Terminal, 0, None)
        );
        let mut tracker = Questions::default();
        tracker.record(&ask, "main");
        let answer = tracker.pending()[0].reply("Phone");
        let user = row(json!({"type":"message","role":"user","content":[
            {"type":"input_text","text":answer}
        ]}));
        write!(file, "{user}")?;
        assert!(observed()?.waiting);
        writeln!(file)?;
        assert!(observed()?.working);
        writeln!(file, "{public}")?;
        assert!(observed()?.working);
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
