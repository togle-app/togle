use super::{Host, Phone};
use crate::reach_setup::Peer;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::Path;
use togle_session::{
    DeviceGeniRequest, DeviceGeniResult as Reply, WorkspaceView, checks::CheckCommand,
};

impl Host {
    pub(in crate::server) fn device_checks(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
        note: &Value,
    ) -> Result<Reply> {
        let DeviceGeniRequest::Checks {
            scope,
            grant,
            command,
        } = serde_json::from_value(note["request"].clone())
            .context("Invalid automatic tasks request.")?
        else {
            return Ok(Reply::Denied);
        };
        let device = &peer.pass.keys.device;
        if self.reach_setup.geni_epoch(folder, peer)?.as_ref() != Some(&scope.grant)
            || self.reach_setup.current_checks(folder, device)?.as_ref() != Some(&grant)
        {
            return Ok(Reply::Denied);
        }
        let at = note["at"].as_u64().context("Missing request time")?;
        ensure!(
            peer.now.saturating_sub(at) <= 35_000 && at <= peer.now.saturating_add(10_000),
            "The request for automatic tasks expired."
        );
        if matches!(
            command,
            CheckCommand::Save { .. }
                | CheckCommand::Work { .. }
                | CheckCommand::WorkPersonal
                | CheckCommand::StopWork { .. }
        ) {
            let id = note["n"].as_str().context("Missing request ID")?;
            ensure!(
                self.reach_setup
                    .access
                    .reserve_reply(peer.pass, id, at, peer.now)?,
                "The request for automatic tasks was already received."
            );
        }
        let owner = Phone {
            device: device.clone(),
            grant,
        };
        let data = self.task_checks(
            &scope.connection,
            Some(folder.to_owned()),
            Some(owner),
            command,
        )?;
        let data = match self.shares_usage(folder, peer) {
            true => data,
            false => data.without_usage(),
        };
        Ok(Reply::Checks { data })
    }

    /// The other device may see how much of their plans the agents of this
    /// project have left. Only the computer applies the reserve.
    pub(in crate::server) fn shares_usage(&mut self, folder: &Path, peer: &Peer<'_>) -> bool {
        let access = &mut self.reach_setup.access;
        access
            .project(peer.book, peer.pass, folder, WorkspaceView::AgentUsage)
            .unwrap_or(false)
    }
}
