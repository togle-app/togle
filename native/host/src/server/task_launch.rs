//! The phone reviews an opaque profile offer. At launch the same host
//! resolves the worker and reserves the request before opening one PTY.
use super::{Host, quick_task::paired::Origin};
use crate::{
    geni::account::digest,
    reach_setup::{Peer, project_request_id, redacted},
};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use togle_session::{
    AgentProfile, Reply,
    task_launch::{MAX_PROFILES, Offer, Outcome, Profile, Start},
};

struct Choices {
    offer: Offer,
    targets: Vec<(String, AgentProfile, PathBuf)>,
}

impl Host {
    fn task_profiles(&mut self, folder: &Path, peer: &Peer<'_>) -> Result<Option<Choices>> {
        if peer.pass.role != togle_native_reach::DeviceKind::Phone {
            return Ok(None);
        }
        let Some(access) = self
            .reach_setup
            .access
            .task_access(peer.book, peer.pass, folder, false)?
        else {
            return Ok(None);
        };
        let grant = digest((&peer.pass.keys.device, &access))?;
        let mut choices = self.check_workers(folder, None)?.choices;
        // This permission does not disclose the usage meter or order by it.
        choices.sort_by(|a, b| {
            a.worker
                .name
                .cmp(&b.worker.name)
                .then(a.worker.key.cmp(&b.worker.key))
        });
        let mut workers = Vec::new();
        let mut targets = Vec::new();
        for row in choices
            .into_iter()
            .filter(|c| !c.busy && AgentProfile::valid_shared_name(&c.profile.name))
            .take(MAX_PROFILES)
        {
            targets.push((row.worker.key.clone(), row.profile, row.program));
            workers.push(row.worker);
        }
        super::checks::label_workers(&mut workers);
        let agents = targets.iter().map(|(_, profile, _)| profile.provider.key());
        let profiles = workers
            .into_iter()
            .zip(agents)
            .map(|(w, agent)| Profile {
                key: w.key,
                name: w.name,
                agent: agent.into(),
            })
            .collect();
        let offer = Offer {
            personal: true,
            grant,
            profiles,
            folder: redacted(
                folder
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Shared project"),
                64,
            ),
        };
        Ok(offer.valid().then_some(Choices { offer, targets }))
    }

    pub(super) fn include_task_profiles(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
        report: &mut Value,
    ) {
        if let Ok(Some(choices)) = self.task_profiles(folder, peer) {
            report["task_start"] = json!(choices.offer);
        }
    }

    pub(super) fn start_phone_task(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Value> {
        let id = project_request_id(request, peer.now)?;
        let mut start = || -> Result<Outcome> {
            let Ok(want) = serde_json::from_value::<Start>(request["request"].clone()) else {
                return Ok(Outcome::Denied);
            };
            let Some(choices) = self.task_profiles(folder, peer)? else {
                return Ok(Outcome::Denied);
            };
            if self.shutting_down || !want.current(&choices.offer) {
                return Ok(Outcome::Changed);
            }
            let Some((_, profile, program)) = choices
                .targets
                .into_iter()
                .find(|row| row.0 == want.profile)
            else {
                return Ok(Outcome::Changed);
            };
            if !self.reach_setup.access.reserve_reply(
                peer.pass,
                id,
                request["at"].as_u64().unwrap_or_default(),
                peer.now,
            )? {
                return Ok(Outcome::Changed);
            }
            let Reply::Started(row) = self.launch_cli(profile, program, folder.to_path_buf())?
            else {
                return Ok(Outcome::Unavailable);
            };
            if !row.agent_item() || row.cli.is_none() || row.folder != folder {
                return Ok(Outcome::Unavailable);
            }
            let origin = if want.personal {
                Origin::Personal
            } else {
                Origin::Project
            };
            self.remember_start(folder, peer, &row, origin);
            Ok(Outcome::Started(row.id.to_string()))
        };
        let response = start().unwrap_or(Outcome::Unavailable);
        Ok(json!({"kind":"native-start-task-report","n":id,"response":response}))
    }
}
