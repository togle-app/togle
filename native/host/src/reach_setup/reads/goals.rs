//! Goal reads use the existing authenticated relay and never occupy a
//! desktop's public device tickets. Dropping the viewer drops the receiver.
use super::{PeerBinding, Query, Read, ReadReply, request_id};
use crate::geni::{account::digest, goals::peer};
use crate::reach_setup::Setup;
use anyhow::{Context, Result, ensure};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::{Duration, Instant};
use togle_native_reach::DeviceKind;

const TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Computer {
    pub name: String,
    /// A VPS, which stays on.
    pub server: bool,
    binding: PeerBinding,
    phone: Option<(String, u64)>,
}

impl Setup {
    pub(crate) fn goal_computers(&self, phone: Option<&str>) -> Result<Vec<Computer>> {
        ensure!(
            std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
            "Choose a desktop."
        );
        self.peers_for(phone, false)
    }

    /// A registered VPS can find approved desktops to send them mail.
    /// Neither normal goal reads nor phone routing use this path.
    pub(crate) fn agent_computers(&self) -> Result<Vec<Computer>> {
        self.peers_for(None, true)
    }

    fn peers_for(&self, phone: Option<&str>, mail: bool) -> Result<Vec<Computer>> {
        let (identity, group, at) = self.membership()?;
        let local = identity.public_keys().device;
        let headless = std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some();
        let member = group
            .roster
            .trusted(&local, at)
            .filter(|p| match p.role {
                DeviceKind::Computer => !headless,
                DeviceKind::Server => mail && headless,
                _ => false,
            })
            .context("The desktop is no longer paired.")?;
        let viewer = if let Some(id) = phone {
            let pass = group
                .roster
                .trusted(id, at)
                .filter(|p| p.role == DeviceKind::Phone)
                .context("The phone is no longer paired.")?;
            Some((id.to_owned(), pass.membership()))
        } else {
            None
        };
        Ok(group
            .roster
            .devices(at)
            .filter(|p| {
                p.keys.device != local
                    && (p.role == DeviceKind::Computer
                        || (!headless && p.role == DeviceKind::Server))
            })
            .map(|p| Computer {
                name: p.name.clone(),
                server: p.role == DeviceKind::Server,
                phone: viewer.clone(),
                binding: PeerBinding {
                    account: group.relay_pass.account_id().into(),
                    owner: group.roster.owner().device.clone(),
                    local: local.clone(),
                    local_membership: member.membership(),
                    remote: p.keys.device.clone(),
                    remote_membership: p.membership(),
                },
            })
            .collect())
    }
}

impl Computer {
    pub fn id(&self) -> &str {
        &self.binding.remote
    }

    /// When it joined.
    pub fn joined(&self) -> u64 {
        self.binding.remote_membership
    }

    /// This computer, as the other one knows it.
    pub fn local(&self) -> &str {
        &self.binding.local
    }

    pub fn start(&self, setup: &Setup, operation: peer::Query) -> Result<GoalRead> {
        let (reply, wait) = sync_channel(1);
        let requested = Instant::now();
        let request = peer::Request {
            binding: digest(("shared-goal", &self.binding))?,
            phone: self.phone.as_ref().map(|(id, membership)| peer::Viewer {
                device: id.clone(),
                membership: *membership,
            }),
            query: operation,
        };
        setup
            .reads()
            .send
            .try_send(Read {
                host: self.id().to_owned(),
                binding: Some(self.binding.clone()),
                query: Query::Goal {
                    id: request_id()?,
                    request: Box::new(request),
                },
                reply,
                requested,
                sent: false,
                protocol_checked: false,
            })
            .map_err(|_| anyhow::anyhow!("The device connection is busy."))?;
        Ok(GoalRead { wait, requested })
    }
}

pub(crate) struct GoalRead {
    wait: Receiver<Result<ReadReply>>,
    requested: Instant,
}

impl GoalRead {
    pub fn poll(&self) -> Option<peer::Report> {
        self.answer()
            .map(|report| report.unwrap_or(peer::Report::Denied))
    }

    /// `Some(None)` when the computer did not answer at all.
    pub fn answer(&self) -> Option<Option<peer::Report>> {
        match self.wait.try_recv() {
            Ok(Ok(ReadReply::Goal(report))) => Some(Some(report)),
            Err(TryRecvError::Empty) if self.requested.elapsed() < TIMEOUT => None,
            _ => Some(None),
        }
    }
}

pub(super) fn expired(at: Instant) -> bool {
    at.elapsed() >= TIMEOUT
}
