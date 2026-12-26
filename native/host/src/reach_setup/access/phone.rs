//! Every right of one phone on this computer, for the page that shows them.
use super::Access;
use crate::reach_setup::schedule_creation_available;
use anyhow::Result;
use std::path::Path;
use togle_native_reach::{Pass, Roster};
use togle_session::{PairedPhone, WorkspaceView};

impl Access {
    /// `host` is this computer in the group. Without it nobody can give the
    /// rights that belong to its agents, so they stay unknown.
    pub fn phone(
        &mut self,
        roster: &Roster,
        host: Option<&Pass>,
        phone: &Pass,
        folder: &Path,
    ) -> Result<PairedPhone> {
        use WorkspaceView::*;
        let (geni, history, checks) = match host {
            Some(host) => {
                let epoch = self.geni_epoch(roster, host, phone, folder)?;
                let history = match &epoch {
                    Some(epoch) => Some(self.history_allowed(&phone.keys.device, epoch)?),
                    None => None,
                };
                let checks = self.checks_epoch(roster, host, phone, folder)?;
                (Some(epoch.is_some()), history, Some(checks.is_some()))
            }
            None => (None, None, None),
        };
        let (chat, terminal) = (self.allowed(roster, phone)?, self.terminal(roster, phone)?);
        let yolo = self.yolo(roster, phone)?;
        let mut shared = |view| self.project(roster, phone, folder, view);
        Ok(PairedPhone {
            device: phone.keys.device.clone(),
            name: phone.name.clone(),
            online: None,
            chat,
            terminal,
            yolo,
            project_tasks: shared(Tasks)?,
            task_changes: shared(TaskChanges)?,
            task_creation: cfg!(feature = "geni-api")
                .then(|| shared(TaskCreation))
                .transpose()?,
            schedule_control: Some(shared(ScheduleControl)?),
            schedule_creation: schedule_creation_available()
                .then(|| shared(ScheduleCreation))
                .transpose()?,
            inbox: shared(Inbox)?,
            inbox_chat: Some(shared(InboxChat)?),
            inbox_agents: host.map(|_| shared(InboxAgents)).transpose()?,
            github_agents: host.map(|_| shared(GithubAgents)).transpose()?,
            calendar: shared(Calendar)?,
            calendar_agents: host.map(|_| shared(CalendarAgents)).transpose()?,
            calendar_changes: Some(shared(CalendarChanges)?),
            brief_requests: Some(shared(BriefRequests)?),
            agent_usage: Some(shared(AgentUsage)?),
            can_start_here: shared(AgentSetup)?,
            geni,
            assistant_history: history,
            task_checks: checks,
        })
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use crate::{
        reach_setup::access::{Access, Permission},
        vault::Vault,
    };
    use anyhow::{Context, Result};
    use togle_native_reach::{Candidate, DeviceKind, GroupDraft, Identity};
    use togle_session::WorkspaceView;

    const NOW: u64 = 1_797_811_200_000;

    /// A phone reads its own rights as they are at that moment, and never
    /// those of another phone.
    #[test]
    fn a_phone_learns_its_own_rights_and_when_they_end() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path().to_path_buf();
        let vault = Vault::new(root.path())?;
        let result = (|| -> Result<()> {
            let draft = GroupDraft::new("dev-scope", "fixture-account", "Desk")?;
            let (manager, mut book) = draft.preview(NOW)?;
            let mut join = |name: &str| -> Result<String> {
                let keys = Identity::generate()?.public_keys();
                let device = keys.device.clone();
                let (kind, name) = (DeviceKind::Phone, name.into());
                let phone = Candidate {
                    keys,
                    kind,
                    name,
                    presence: None,
                };
                book.roster.add_approved(&manager, phone, NOW)?;
                Ok(device)
            };
            let (phone, other) = (join("Phone")?, join("Tablet")?);
            let roster = book.roster;
            let member = |id: &str| roster.trusted(id, NOW).context("Missing member");
            let host = member(&roster.owner().device)?;
            let mut access = Access::new(root.path());
            let bare = access.phone(&roster, Some(host), member(&phone)?, &folder)?;
            assert!(!bare.chat && !bare.terminal && !bare.inbox && !bare.can_start_here);
            assert_eq!((bare.geni, bare.assistant_history), (Some(false), None));

            for permission in [Permission::Chat, Permission::Terminal] {
                access.set(&roster, &phone, true, permission, NOW)?;
            }
            let inbox = WorkspaceView::Inbox;
            access.set_project(&roster, &phone, folder.clone(), inbox, true, NOW)?;
            access.set_geni(&roster, host, &phone, &folder, true, NOW)?;
            let own = access.phone(&roster, Some(host), member(&phone)?, &folder)?;
            assert_eq!(own.device, phone);
            assert!(own.chat && own.terminal && own.inbox && !own.yolo && !own.calendar);
            assert_eq!((own.geni, own.assistant_history), (Some(true), Some(false)));
            // Another folder is another project.
            let elsewhere = folder.join("another-project");
            let own = access.phone(&roster, Some(host), member(&phone)?, &elsewhere)?;
            assert!(!own.inbox && own.geni == Some(false));
            let tablet = access.phone(&roster, Some(host), member(&other)?, &folder)?;
            assert!(!tablet.chat && !tablet.inbox && tablet.geni == Some(false));

            access.set(&roster, &phone, false, Permission::Chat, NOW)?;
            access.set_project(&roster, &phone, folder.clone(), inbox, false, NOW)?;
            let own = access.phone(&roster, None, member(&phone)?, &folder)?;
            assert!(!own.chat && !own.terminal && !own.inbox);
            assert_eq!((own.geni, own.task_checks), (None, None));
            Ok(())
        })();
        result.and(vault.remove_test_key())
    }
}
