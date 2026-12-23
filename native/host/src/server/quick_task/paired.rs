//! Only the device that launched a fresh CLI may make its first Quick
//! Task into a checklist entry. This short-lived authority is never persisted.
use super::{Host, task_title};
use crate::reach_setup::{Peer, TaskAccess, in_scope, read_id};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};
use togle_session::Session;

#[derive(Default)]
pub(in crate::server) struct Starts(BTreeMap<u64, Start>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::server) enum Origin {
    Project,
    Group,
    Personal,
}

struct Start {
    device: String,
    pid: u32,
    access: TaskAccess,
    origin: Origin,
    since: Instant,
}

impl Start {
    fn current(&self) -> bool {
        self.since.elapsed() < Duration::from_secs(180)
    }
}

pub(in crate::server) struct PendingTask {
    row: Session,
    title: String,
    origin: Origin,
}

impl Host {
    pub(in crate::server) fn remember_start(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
        row: &Session,
        origin: Origin,
    ) {
        self.task_starts.0.retain(|_, start| start.current());
        if let Ok(Some(access)) = self.reach_setup.access.task_access(
            peer.book,
            peer.pass,
            folder,
            origin == Origin::Group,
        ) {
            self.task_starts.0.insert(
                row.id,
                Start {
                    device: peer.pass.keys.device.clone(),
                    pid: row.pid,
                    access,
                    origin,
                    since: Instant::now(),
                },
            );
        }
    }

    pub(in crate::server) fn paired_task_request(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Option<PendingTask>> {
        if request["kind"] != "act" || request.get("linkTask").is_none() {
            return Ok(None);
        }
        let act = &request["act"];
        ensure!(
            request["linkTask"] == true
                && act["what"] == "send-message"
                && act["quote"].is_null()
                && act["conversation"].is_string(),
            "Invalid task request"
        );
        let id = read_id(act, "task").context("Missing task session")?;
        let start = self.task_starts.0.get(&id).context("Start expired")?;
        ensure!(
            start.current()
                && start.device == peer.pass.keys.device
                && self
                    .reach_setup
                    .access
                    .task_access(peer.book, peer.pass, folder, start.origin == Origin::Group)?
                    .as_ref()
                    == Some(&start.access),
            "Task permission changed"
        );
        let row = self.new_task_master(id, start.pid)?;
        ensure!(in_scope(&row, folder), "Project changed");
        // dispatch validates the conversation, request ID, image and message
        // before accepting any input. The title comes from this same request.
        let text = act["text"].as_str().context("Missing first message")?;
        ensure!(
            togle_session::quote::fits_reply(text)
                && (peer.pass.role != togle_native_reach::DeviceKind::Phone
                    || togle_session::task_launch::valid_prompt(text)),
            "Invalid first message"
        );
        Ok(Some(PendingTask {
            row,
            title: task_title(text),
            origin: start.origin,
        }))
    }

    pub(in crate::server) fn finish_paired_task(
        &mut self,
        pending: Option<PendingTask>,
        reply: &mut Option<Value>,
    ) {
        if let Some(PendingTask { row, title, origin }) = pending
            && let Some(reply) = reply
            && reply["ok"] == true
            && togle_session::confirms_delivery(reply["delivery"].as_str())
        {
            self.task_starts.0.remove(&row.id);
            if origin == Origin::Personal {
                // The phone owns the original checklist entry. Acknowledge
                // only the verified master, never create a shared copy.
                reply["linkedPersonal"] = json!(row.id.to_string());
            } else if let Ok(task) = self.link_new_task(row, title) {
                reply["linkedTask"] = json!(task.id);
            }
        }
    }
}
