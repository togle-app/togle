//! Project Tasks only shares linked items. Letting Geni show unassigned
//! tasks and start work from a phone always needs a separate approval.
use super::{Access, new_grant_epoch};
use anyhow::{Context, Result, ensure};
use std::path::Path;
use togle_native_reach::{Pass, Roster};
use togle_session::WorkspaceView;

impl Access {
    fn checks_available(&mut self, roster: &Roster, phone: &Pass, folder: &Path) -> Result<bool> {
        Ok(self.allowed(roster, phone)?
            && self.project(roster, phone, folder, WorkspaceView::Tasks)?
            && self.project(roster, phone, folder, WorkspaceView::AgentSetup)?)
    }

    pub(in crate::reach_setup) fn checks_epoch(
        &mut self,
        roster: &Roster,
        host: &Pass,
        phone: &Pass,
        folder: &Path,
    ) -> Result<Option<String>> {
        let epoch = self
            .geni_grants()?
            .get(&phone.keys.device)
            .filter(|grant| grant.matches(roster, host, phone, folder))
            .and_then(|grant| grant.checks.clone());
        if epoch.is_some() && self.checks_available(roster, phone, folder)? {
            Ok(epoch)
        } else {
            Ok(None)
        }
    }

    pub(in crate::reach_setup) fn allow_checks(
        &mut self,
        roster: &Roster,
        host: &Pass,
        phone: &Pass,
        folder: &Path,
    ) -> Result<()> {
        ensure!(
            self.checks_available(roster, phone, folder)?,
            "Allow control, project Tasks and agent setup first."
        );
        let mut grants = self.geni_grants()?.clone();
        let grant = grants
            .get_mut(&phone.keys.device)
            .filter(|grant| grant.matches(roster, host, phone, folder))
            .context("Allow Ask Geni on this phone first.")?;
        if grant.checks.is_none() {
            grant.checks = Some(new_grant_epoch()?);
            self.save_geni(grants)?;
        }
        Ok(())
    }

    pub(in crate::reach_setup) fn revoke_checks(&mut self, device: &str) -> Result<()> {
        let mut grants = self.geni_grants()?.clone();
        if grants
            .get_mut(device)
            .and_then(|grant| grant.checks.take())
            .is_some()
        {
            self.save_geni(grants)?;
        }
        Ok(())
    }
}
