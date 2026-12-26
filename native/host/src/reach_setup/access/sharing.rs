//! Local administrator review on the selected VPS. Neither the mobile
//! relay nor the model has a route to issue or confirm these requests.
use super::super::{Setup, broker, drafts::PeerBinding};
use super::{Access, ProjectGrant, new_grant_epoch};
use anyhow::{Context, Result, ensure};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use togle_native_reach::{DeviceKind, Pass, Roster};
use togle_session::{
    WorkspaceView,
    server_setup::sharing::{Recipient, Request, Review, Right, Rights},
};

pub(super) const LIFETIME: Duration = Duration::from_secs(180);

pub(super) struct Pending {
    opened: Instant,
    scope: String,
    recipient: String,
    folder: std::path::PathBuf,
    identity: crate::local::ProjectId,
    grant: Option<ProjectGrant>,
    review: Review,
}

pub(in crate::reach_setup) fn recipient(roster: &Roster, pass: &Pass) -> Option<Recipient> {
    let phone = pass.role == DeviceKind::Phone;
    if !phone && (pass.role != DeviceKind::Computer || pass.keys.device != roster.owner().device) {
        return None;
    }
    Some(Recipient {
        device: pass.keys.device.clone(),
        name: pass.name.clone(),
        phone,
        binding: {
            use sha2::{Digest, Sha256};
            let fields = serde_json::to_vec(&(
                "server-sharing-recipient",
                &roster.owner().device,
                &pass.keys.device,
                pass.membership(),
                &pass.name,
                phone,
            ))
            .ok()?;
            format!("{:x}", Sha256::digest(fields))
        },
    })
}

pub(super) struct ServerPair {
    pub(super) roster: Roster,
    pub(super) at: u64,
    pub(super) folder: std::path::PathBuf,
    #[cfg(feature = "geni-api")]
    pub(super) server: String,
}
impl Setup {
    pub(super) fn server_pair(&mut self, scope: &str) -> Result<ServerPair> {
        ensure!(
            std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some() && !self.busy(),
            "VPS unavailable"
        );
        let (identity, joined, at) = self.membership()?;
        let roster = &joined.roster;
        let server = roster
            .trusted(&identity.public_keys().device, at)
            .filter(|pass| pass.role == DeviceKind::Server)
            .context("Check the VPS pairing")?;
        let manager = roster
            .trusted(&roster.owner().device, at)
            .filter(|pass| pass.role == DeviceKind::Computer)
            .context("Check the managing computer")?;
        let binding = PeerBinding {
            account: joined.relay_pass.account_id().into(),
            owner: roster.owner().device.clone(),
            local: manager.keys.device.clone(),
            local_membership: manager.membership(),
            remote: server.keys.device.clone(),
            remote_membership: server.membership(),
        };
        ensure!(
            binding.project_tasks_scope()? == scope,
            "Check the VPS and managing computer"
        );
        let folder = broker::shared_folder().context("This VPS has no shared project")?;
        Ok(ServerPair {
            #[cfg(feature = "geni-api")]
            server: server.keys.device.clone(),
            roster: joined.roster,
            at,
            folder,
        })
    }
    pub(crate) fn server_sharing(
        &mut self,
        request: Request,
    ) -> Result<(Review, String, Vec<WorkspaceView>)> {
        let pair = self.server_pair(&request.scope)?;
        self.access
            .review_project(&pair.roster, pair.at, &pair.folder, request)
    }
}

impl Access {
    fn rights(&mut self, roster: &Roster, pass: &Pass, folder: &Path) -> Result<Rights> {
        let mut rights = Rights::new();
        for right in Right::ALL {
            if self.project(roster, pass, folder, right.view())? {
                rights.insert(right);
            }
        }
        Ok(rights)
    }

    fn review_project(
        &mut self,
        roster: &Roster,
        at: u64,
        folder: &Path,
        request: Request,
    ) -> Result<(Review, String, Vec<WorkspaceView>)> {
        let previous = self.server_review.take();
        let pass = roster
            .devices(at)
            .find(|pass| recipient(roster, pass).is_some_and(|r| r.binding == request.recipient))
            .context("Check that this device still belongs to the group")?;
        let id = &pass.keys.device;
        let identity = crate::local::project_id(folder)?;
        let grant = self.project_grants()?.get(id).cloned();
        ensure!(
            grant
                .as_ref()
                .is_none_or(|g| g.owner != roster.owner().device
                    || g.membership != pass.membership()
                    || g.folder == folder),
            "Check this device's earlier project on the VPS"
        );
        let mut revoked = Vec::new();
        let mut allow = self.rights(roster, pass, folder)?;
        let project = if broker::shares_everything() {
            "All projects".into()
        } else {
            let name = folder.file_name().and_then(|name| name.to_str());
            crate::credentials::redacted(name.unwrap_or("Project"), 64)
        };
        let mut review = Review {
            review: new_grant_epoch()?,
            project,
            automation: cfg!(feature = "geni-api"),
            allow: allow.clone(),
        };
        ensure!(review.valid(), "Check the shared project");
        if let Some(change) = request.change {
            let pending = previous.context("Review access first")?;
            ensure!(
                pending.opened.elapsed() < LIFETIME
                    && pending.scope == request.scope
                    && pending.recipient == request.recipient
                    && pending.folder == folder
                    && pending.identity == identity
                    && pending.grant == grant
                    && pending.review.allow == allow
                    && pending.review.accepts(&change),
                "The permission review changed or expired"
            );
            let mut changes = Vec::new();
            for right in Right::ALL {
                let enabled = change.allow.contains(&right);
                if enabled != allow.contains(&right) {
                    changes.push((right.view(), enabled));
                    if !enabled {
                        revoked.push(right.view());
                    }
                }
            }
            self.set_projects(roster, id, folder.to_owned(), &changes, at)?;
            allow = self.rights(roster, pass, folder)?;
            ensure!(allow == change.allow, "Check the saved permissions");
            review.allow = allow;
        }
        let grant = self.project_grants()?.get(id).cloned();
        self.server_review = Some(Pending {
            opened: Instant::now(),
            scope: request.scope,
            recipient: request.recipient,
            folder: folder.to_owned(),
            identity,
            grant,
            review: review.clone(),
        });
        Ok((review, id.clone(), revoked))
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use crate::reach_setup::vault::Vault;
    use togle_native_reach::BookData;
    use togle_session::server_setup::sharing::Change;

    #[test]
    fn sharing_needs_a_current_review_of_the_exact_device_and_one_atomic_change() -> Result<()> {
        let root = tempfile::tempdir()?;
        let vault = Vault::new(root.path())?;
        let check = (|| -> Result<()> {
            let folder = root.path().canonicalize()?;
            let fixture: serde_json::Value = serde_json::from_str(include_str!(
                "../../../../reach/tests/legacy-phone-fixture.json"
            ))?;
            let at = fixture["now"].as_u64().unwrap();
            let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
            let owner = book
                .members
                .iter()
                .find(|p| Some(&p.keys.device) == book.owner.as_ref())
                .unwrap()
                .keys
                .clone();
            let roster = Roster::open(owner, book, at)?;
            let phone = roster
                .devices(at)
                .find(|p| p.role == DeviceKind::Phone)
                .unwrap();
            let target = recipient(&roster, phone).unwrap();
            let manager =
                recipient(&roster, roster.trusted(&roster.owner().device, at).unwrap()).unwrap();
            assert!(!manager.phone && target.phone);
            let request = |change| Request {
                scope: "manager-server".into(),
                recipient: target.binding.clone(),
                change,
            };
            let mut access = Access::new(root.path());
            let review = |access: &mut Access| -> Result<Review> {
                Ok(access
                    .review_project(&roster, at, &folder, request(None))?
                    .0)
            };
            let apply =
                |access: &mut Access, request| access.review_project(&roster, at, &folder, request);
            let ask = |r: &Review| {
                request(Some(Change {
                    review: r.review.clone(),
                    allow: Rights::from([
                        Right::Inbox,
                        Right::Calendar,
                        Right::Tasks,
                        Right::ScheduleControl,
                    ]),
                }))
            };
            let first = review(&mut access)?;
            assert!(first.allow.is_empty());
            let mut wrong = ask(&first);
            wrong.recipient = manager.binding;
            assert!(apply(&mut access, wrong).is_err());
            assert!(apply(&mut access, ask(&first)).is_err());
            let mut stale = ask(&review(&mut access)?);
            stale.recipient = "old membership".into();
            assert!(apply(&mut access, stale).is_err());
            let mut wrong = ask(&review(&mut access)?);
            wrong.scope = "other".into();
            assert!(apply(&mut access, wrong).is_err());
            let late = ask(&review(&mut access)?);
            access.server_review.as_mut().unwrap().opened -= LIFETIME;
            assert!(apply(&mut access, late).is_err());
            let old = ask(&review(&mut access)?);
            access.set_project(
                &roster,
                &target.device,
                folder.clone(),
                WorkspaceView::AgentUsage,
                true,
                at,
            )?;
            assert!(apply(&mut access, old).is_err());
            assert!(
                access
                    .set_projects(
                        &roster,
                        &target.device,
                        folder.clone(),
                        &[
                            (WorkspaceView::Inbox, true),
                            (WorkspaceView::ScheduleCreation, true)
                        ],
                        at
                    )
                    .is_err()
            );
            assert!(review(&mut Access::new(root.path()))?.allow.is_empty());
            let current = review(&mut access)?;
            let (saved, saved_for, revoked) = apply(&mut access, ask(&current))?;
            assert_eq!(saved_for, target.device);
            assert!(revoked.is_empty());
            assert_eq!(review(&mut Access::new(root.path()))?.allow, saved.allow);
            assert!(apply(&mut access, ask(&current)).is_err());
            let current = review(&mut access)?;
            let (paused, _, revoked) = apply(
                &mut access,
                request(Some(Change {
                    review: current.review,
                    allow: Rights::from([Right::Tasks]),
                })),
            )?;
            assert_eq!(paused.allow, Rights::from([Right::Tasks]));
            assert_eq!(
                revoked,
                vec![
                    WorkspaceView::Inbox,
                    WorkspaceView::Calendar,
                    WorkspaceView::ScheduleControl
                ]
            );
            assert!(access.project(&roster, phone, &folder, WorkspaceView::AgentUsage)?);
            assert!(!access.terminal(&roster, phone)?);
            Ok(())
        })();
        check.and(vault.remove_test_key())
    }
}
