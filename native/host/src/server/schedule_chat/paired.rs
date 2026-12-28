//! A Geni grant never implies permission to schedule on the computer.
use super::{Actor, Host, Offer, Request, Scope};
use crate::reach_setup::Peer;
use anyhow::{Context, Result, ensure};
use togle_session::{
    Schedule,
    schedules::{Create, chat::Reply},
};

#[derive(PartialEq, Eq)]
pub(super) struct Permission {
    channel: String,
    assistant: String,
    scheduling: String,
}

impl Host {
    pub(in crate::server) fn device_schedule_chat(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        grant: Option<String>,
        account: String,
        command: Request,
    ) -> Result<Reply> {
        // The original question was reserved before the AI request.
        // Collecting an answer consumes the ticket on that exact channel.
        let assistant = self
            .reach_setup
            .geni_epoch(folder, peer)?
            .context("Access changed.")?;
        ensure!(
            self.geni.connection()?.context.as_ref() == Some(&account),
            "Account changed."
        );
        let offer = self
            .schedule_offer(folder, peer)?
            .context("To let this phone create schedules, turn on Schedule new tasks for it under Settings → Devices & access.")?;
        let grant = grant.context("Check scheduling permission and ask again.")?;
        ensure!(
            offer.setup.grant == grant,
            "The scheduling permission changed. Review again."
        );
        let scope = Scope {
            actor: Actor::Phone(peer.pass.keys.device.clone()),
            account: Some(account),
            folder: folder.to_path_buf(),
            phone: Some(Permission {
                channel: peer.connection.to_owned(),
                assistant,
                scheduling: grant,
            }),
        };
        self.schedule_chat(scope, offer, command, (peer.now / 1000) as i64)
    }

    pub(super) fn apply_phone_review(
        &mut self,
        device: &str,
        offer: &Offer,
        worker: String,
        row: Schedule,
        target: Option<(u64, u64)>,
        now: i64,
    ) -> Result<()> {
        let create = Create {
            grant: offer.setup.grant.clone(),
            worker,
            title: row.title,
            instructions: row.instructions,
            timezone: row.timezone,
            repeat: row.repeat,
            first_day: row.first_day,
            time: row.time,
        };
        let (owner, schedule) =
            offer
                .schedule(device, &row.folder, create, now)
                .map_err(|problem| {
                    anyhow::anyhow!(problem.check().err().unwrap_or("Reopen this schedule."))
                })?;
        if let Some((id, version)) = target {
            self.workspace
                .revise_phone_job(id, version, owner, schedule, now)?;
        } else {
            self.workspace.save_phone_job(owner, schedule, now)?;
        }
        Ok(())
    }
}
