use super::{Host, Phone};
use crate::reach_setup::Peer;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::Path;
use togle_session::{DeviceGeniRequest, DeviceGeniResult as Reply, checks::CheckCommand};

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
            .context("Invalid To-do checks request.")?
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
            "The To-do checks request expired."
        );
        if matches!(command, CheckCommand::Save { .. }) {
            let id = note["n"].as_str().context("Missing request ID")?;
            ensure!(
                self.reach_setup
                    .access
                    .reserve_reply(peer.pass, id, at, peer.now)?,
                "The To-do checks request was already received."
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
        Ok(Reply::Checks { data })
    }
}
