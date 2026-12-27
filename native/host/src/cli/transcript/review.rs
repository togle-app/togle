//! A chat bubble and a quiet terminal do not prove that the first checked
//! task completed. Only a successful end record on the original CLI can.
use super::{super::Journal, Cursor};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum End {
    Completed,
    Interrupted,
}

impl Cursor {
    pub(super) fn record_end(&mut self, event: &Value) {
        use End::*;
        if self.end == Some(Interrupted) {
            return;
        }
        match event["type"].as_str() {
            Some("error" | "turn_aborted" | "turn_failed" | "task_failed") => {
                self.end = Some(Interrupted);
            }
            Some("task_started" | "turn_started") if self.end.is_some() => {
                // A later turn must not stand in for the reviewed one.
                self.end = Some(Interrupted);
            }
            Some("task_complete" | "turn_complete") => {
                let success = event["error"].is_null()
                    && (event["status"].is_null()
                        || matches!(event["status"].as_str(), Some("completed" | "success")));
                self.end = Some(if success { Completed } else { Interrupted });
            }
            _ => {}
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    Reading,
    Waiting,
    Completed,
}

impl Journal {
    /// Call just after reading Chat, which drives the off-thread follower.
    pub(crate) fn checked_turn(&self) -> Result<Turn> {
        let state = self.state.lock().unwrap();
        let cursor = &state.archive.progress.cursor;
        ensure!(
            cursor.end != Some(End::Interrupted),
            "Review the interrupted agent task."
        );
        let revision = self.port.activity().0;
        // Without a confirmed conversation the next look can be a while off,
        // and it has nothing to catch up on.
        let known = state.archive.resume.is_some();
        if state.follow.pending.is_some()
            || state.follow.last.is_none_or(|(at, seen)| {
                known && (at.elapsed() > Duration::from_secs(4) || seen != revision)
            })
        {
            return Ok(Turn::Reading);
        }
        if cursor.end != Some(End::Completed) {
            return Ok(Turn::Waiting);
        }
        ensure!(state.follow.verified, "Review the agent transcript.");
        let record = state
            .archive
            .resume
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No verified transcript."))?;
        // A later abort or manual turn may already be on disk. Wait for the
        // follower to cover the entire file, including partially written rows.
        let len = std::fs::metadata(record.file()?)?.len();
        ensure!(len >= cursor.offset, "The conversation changed.");
        Ok(if len == cursor.offset && !cursor.skip {
            Turn::Completed
        } else {
            Turn::Reading
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn later_success_cannot_mask_an_interruption_or_a_second_turn() {
        for interrupted in [
            json!({"type":"turn_aborted"}),
            json!({"type":"error"}),
            json!({"type":"task_complete","status":"failed"}),
            json!({"type":"turn_complete","error":"interrupted"}),
            json!({"type":"task_started"}),
        ] {
            let mut cursor = Cursor::default();
            cursor.record_end(&json!({"type":"agent_message","message":"partial"}));
            assert!(cursor.end.is_none());
            cursor.record_end(&json!({"type":"task_complete"}));
            assert_eq!(cursor.end, Some(End::Completed));
            cursor.record_end(&interrupted);
            cursor.record_end(&json!({"type":"turn_complete"}));
            assert_eq!(cursor.end, Some(End::Interrupted));
        }
    }
}
