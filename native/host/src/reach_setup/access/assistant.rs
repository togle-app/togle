//! Local VPS setup over the managing desktop's private SSH channel.
//! No phone or assistant tool can issue these requests. A profile choice
//! authorizes no phone. A phone choice never creates a model connection.
use super::super::Setup;
use super::{
    Access, GeniGrant, new_grant_epoch,
    sharing::{LIFETIME, ServerPair, recipient},
};
use crate::geni::{Geni, account::digest};
use anyhow::{Context, Result, ensure};
use std::time::Instant;
use togle_native_reach::{DeviceKind, Pass};
use togle_session::{
    AgentProfile, Provider,
    server_setup::assistant::{
        Access as Permission, Action, Connection, MAX_PROFILES, Request, Review,
    },
};

#[derive(PartialEq, Eq)]
struct Profile {
    id: String,
    name: String,
    binding: String,
}

#[derive(PartialEq, Eq)]
struct Account {
    connection: Connection,
    generation: Option<String>,
    profiles: Vec<Profile>,
}

impl Account {
    fn current(geni: &Geni, allow_setup: bool) -> Result<Self> {
        let choice = geni.connection()?;
        let mut current = Self {
            connection: Connection::Empty,
            generation: None,
            profiles: Vec::new(),
        };
        if let Some(id) = &choice.profile {
            let account = crate::local::account(Provider::Codex, id)?;
            let (binding, _) = crate::cli::worker_binding(&account)?;
            current.connection = Connection::Codex;
            current.generation = Some(digest((choice, binding))?);
        } else if choice.model.is_some() {
            current.connection = Connection::Api;
            current.generation = Some(digest(choice)?);
        } else if allow_setup && crate::local::executable(Provider::Codex).is_some() {
            let profiles = crate::local::read_profiles(Provider::Codex)?;
            let mut names = std::collections::BTreeMap::new();
            for item in &profiles {
                *names.entry(item.name.to_lowercase()).or_insert(0usize) += 1;
            }
            for item in profiles {
                if !AgentProfile::valid_shared_name(&item.name)
                    || item.name.len() > 64
                    || names[&item.name.to_lowercase()] != 1
                {
                    continue;
                }
                let account = crate::local::account(Provider::Codex, &item.id)?;
                let Ok((binding, Some(_))) = crate::cli::worker_binding(&account) else {
                    continue;
                };
                current.profiles.push(Profile {
                    id: item.id,
                    name: item.name,
                    binding: digest(binding)?,
                });
                if current.profiles.len() == MAX_PROFILES {
                    break;
                }
            }
        }
        Ok(current)
    }
    fn unavailable() -> Self {
        Self {
            connection: Connection::Unavailable,
            generation: None,
            profiles: vec![],
        }
    }
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    scope: String,
    recipient: String,
    folder: std::path::PathBuf,
    identity: crate::local::ProjectId,
    grant: Option<GeniGrant>,
    account: Account,
}

pub(super) struct Pending {
    opened: Instant,
    state: Snapshot,
    review: Review,
}

impl Setup {
    pub(crate) fn server_assistant(
        &mut self,
        request: Request,
        geni: &Geni,
    ) -> Result<(Review, Option<String>)> {
        let pair = self.server_pair(&request.scope)?;
        self.access.review_assistant(&pair, request, geni)
    }
}

impl Access {
    fn prepare_assistant(
        &mut self,
        pair: &ServerPair,
        host: &Pass,
        phone: &Pass,
        request: &Request,
        geni: &Geni,
    ) -> Result<Pending> {
        let grants = self.geni_grants()?;
        let grant = grants.get(&phone.keys.device).cloned();
        let access = match grant
            .as_ref()
            .filter(|g| g.matches(&pair.roster, host, phone, &pair.folder))
        {
            Some(g) if g.history => Permission::History,
            Some(_) => Permission::Ask,
            None => Permission::Off,
        };
        // A first connection could also make a dormant phone grant usable.
        // Require the owner to remove existing grants on the VPS first.
        let account =
            Account::current(geni, grants.is_empty()).unwrap_or_else(|_| Account::unavailable());
        let review = Review {
            review: new_grant_epoch()?,
            connection: account.connection,
            access,
            profiles: account
                .profiles
                .iter()
                .map(|item| item.name.clone())
                .collect(),
        };
        ensure!(review.valid(), "Check Ask Geni settings on the VPS");
        let state = Snapshot {
            scope: request.scope.clone(),
            recipient: request.recipient.clone(),
            folder: pair.folder.clone(),
            identity: crate::local::project_id(&pair.folder)?,
            grant,
            account,
        };
        Ok(Pending {
            opened: Instant::now(),
            state,
            review,
        })
    }

    fn review_assistant(
        &mut self,
        pair: &ServerPair,
        request: Request,
        geni: &Geni,
    ) -> Result<(Review, Option<String>)> {
        let previous = self.assistant_review.take();
        let host = pair
            .roster
            .trusted(&pair.server, pair.at)
            .filter(|p| p.role == DeviceKind::Server)
            .context("Check the VPS pairing")?;
        let phone = pair
            .roster
            .devices(pair.at)
            .find(|p| {
                p.role == DeviceKind::Phone
                    && recipient(&pair.roster, p).is_some_and(|r| r.binding == request.recipient)
            })
            .context("Choose a paired phone")?;
        let device = &phone.keys.device;
        let mut next = self.prepare_assistant(pair, host, phone, &request, geni)?;
        let mut reset = None;
        if let Some(change) = &request.change {
            let old = previous.context("Review Ask Geni access first")?;
            ensure!(
                old.opened.elapsed() < LIFETIME
                    && old.state == next.state
                    && change.review == old.review.review
                    && old.review.allows(change.action)
                    && next.review.allows(change.action),
                "Review Ask Geni access again"
            );
            match change.action {
                Action::Connect { index } => {
                    let item = &next.state.account.profiles[index as usize];
                    geni.use_profile(item.id.clone())?;
                }
                Action::Allow {} | Action::Revoke {} => {
                    self.set_geni(
                        &pair.roster,
                        host,
                        device,
                        &pair.folder,
                        matches!(change.action, Action::Allow {}),
                        pair.at,
                    )?;
                    reset = Some(device.clone());
                }
                Action::ShareHistory {} | Action::HideHistory {} => {
                    self.set_history(
                        &pair.roster,
                        host,
                        phone,
                        &pair.folder,
                        matches!(change.action, Action::ShareHistory {}),
                    )?;
                    reset = Some(device.clone());
                }
            }
            next = self.prepare_assistant(pair, host, phone, &request, geni)?;
            ensure!(
                old.review.confirmed(change.action, &next.review),
                "Check the current Ask Geni settings"
            );
        }
        let review = next.review.clone();
        self.assistant_review = Some(next);
        Ok((review, reset))
    }
}
