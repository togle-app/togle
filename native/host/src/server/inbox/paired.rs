//! An Inbox summary grant alone never carries a private conversation.
//! Recheck the peer, shared folder and grant on every read and change.
use crate::reach_setup::Peer;
use crate::server::Host;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::Path;
use togle_session::{DeviceInboxRequest, DeviceInboxResult, InboxCommand, InboxDiscussion};

impl Host {
    pub(in crate::server) fn paired_inbox(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
        note: &Value,
    ) -> Result<Value> {
        let id = note["n"]
            .as_str()
            .filter(|n| n.len() == 24 && n.bytes().all(|b| b.is_ascii_hexdigit()))
            .context("Invalid Inbox request")?;
        let result = self
            .inbox_request(folder, peer, note, id)
            .unwrap_or(DeviceInboxResult::Unavailable);
        Ok(json!({"kind":"native-inbox-report","n":id,"response":result}))
    }

    fn inbox_request(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
        note: &Value,
        id: &str,
    ) -> Result<DeviceInboxResult> {
        let Some(grant) = self
            .reach_setup
            .access
            .inbox_epoch(peer.book, peer.pass, folder)?
        else {
            return Ok(DeviceInboxResult::Denied);
        };
        let at = note["at"].as_u64().context("Missing Inbox request time")?;
        ensure!(
            peer.now.saturating_sub(at) <= 60_000 && at <= peer.now.saturating_add(10_000),
            "Expired Inbox request"
        );
        let DeviceInboxRequest { access, command } =
            serde_json::from_value(note["request"].clone())?;
        let target = access.target;
        if grant != access.grant
            || !self.workspace.shared_inbox_target(folder, target)
            || matches!(command, InboxCommand::CreateTask { .. })
        {
            return Ok(DeviceInboxResult::Denied);
        }
        if !matches!(command, InboxCommand::Read) {
            ensure!(
                self.reach_setup
                    .access
                    .reserve_reply(peer.pass, id, at, peer.now)?,
                "Already handled this request"
            );
        }
        let discussion =
            self.inbox
                .handle(&mut self.workspace, &mut self.profiles, target, command)?;
        Ok(DeviceInboxResult::Discussion(for_phone(discussion)?))
    }
}

pub(crate) fn for_phone(mut view: InboxDiscussion) -> Result<InboxDiscussion> {
    view.task = None;
    let mut remaining = 96 * 1024;
    let mut count = 0;
    for turn in view.turns.iter_mut().rev() {
        turn.text = crate::reach_setup::redacted(&turn.text, 16_000);
        let bytes = serde_json::to_vec(turn)?.len() + 1;
        if bytes > remaining {
            break;
        }
        remaining -= bytes;
        count += 1;
    }
    view.turns.drain(..view.turns.len() - count);
    Ok(view)
}
