//! A device that another device added shares that device's access. It chats
//! wherever the other one does, until someone turns that off for it by name.
//! Terminal and YOLO always need a grant of their own.
use super::{Access, Grant, Scope, binding};
use anyhow::Result;
use togle_native_reach::{DeviceKind, Pass, Roster};

/// An older Togle reads this owner as an expired grant, so the device stays off.
fn off(owner: &str) -> String {
    format!("off:{owner}")
}

pub(super) fn turned_off(roster: &Roster, pass: &Pass, scope: Option<Scope>) -> Grant {
    Grant {
        owner: off(&roster.owner().device),
        ..binding(roster, pass, scope)
    }
}

pub(super) fn is_off(grant: &Grant, roster: &Roster, pass: &Pass) -> bool {
    grant.owner == off(&roster.owner().device) && grant.membership == pass.membership()
}

impl Access {
    /// The grant that lets a device chat, its own or the one it shares.
    pub(super) fn chat(&mut self, roster: &Roster, pass: &Pass) -> Result<Option<Grant>> {
        if let Some(grant) = self.current(roster, pass)? {
            return Ok(Some(grant.clone()));
        }
        let mut device = pass;
        while let Some(parent) = roster.added_by(device) {
            let off = self
                .grants()?
                .get(&device.keys.device)
                .is_some_and(|grant| is_off(grant, roster, device));
            if off || device.role == DeviceKind::Server {
                break;
            }
            let scope = self.scope_for(roster, pass);
            if let Some(grant) = self.current(roster, parent)?
                && grant.scope == scope
            {
                return Ok(Some(Grant {
                    chat_epoch: grant.chat_epoch.clone(),
                    control_epoch: grant.control_epoch.clone(),
                    ..binding(roster, pass, grant.scope.clone())
                }));
            }
            device = parent;
        }
        Ok(None)
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use crate::reach_setup::access::{Access, Permission};
    use crate::vault::Vault;
    use anyhow::{Context, Result};
    use togle_native_reach::{Candidate, DeviceKind, GroupDraft, Identity};

    const NOW: u64 = 1_797_811_200_000;

    #[test]
    fn a_device_shares_the_chat_access_of_the_phone_that_added_it() -> Result<()> {
        let root = tempfile::tempdir()?;
        let vault = Vault::new(root.path())?;
        let result = (|| -> Result<()> {
            let draft = GroupDraft::new("dev-scope", "fixture-account", "Desk")?;
            let (manager, mut book) = draft.preview(NOW)?;
            let device = |name: &str| -> Result<_> {
                Ok(Candidate {
                    keys: Identity::generate()?.public_keys(),
                    kind: DeviceKind::Phone,
                    name: name.into(),
                    presence: None,
                })
            };
            let (phone, tablet) = (device("Phone")?, device("Tablet")?);
            let (parent, child) = (phone.keys.device.clone(), tablet.keys.device.clone());
            book.roster.add_approved(&manager, phone, NOW)?;
            book.admit_invited(&manager, &parent, tablet, NOW)?;
            let roster = book.roster;
            let member = |id: &str| roster.trusted(id, NOW).context("Missing member");
            let (phone, tablet) = (member(&parent)?, member(&child)?);
            let mut access = Access::new(root.path());
            assert!(!access.allowed(&roster, tablet)?);
            for permission in [Permission::Chat, Permission::Terminal, Permission::Yolo] {
                access.set(&roster, &parent, true, permission, NOW)?;
            }
            assert!(access.yolo(&roster, phone)?);
            assert!(access.allowed(&roster, tablet)?);
            assert!(!access.terminal(&roster, tablet)? && !access.yolo(&roster, tablet)?);

            // Turning it off by name holds after a restart.
            access.set(&roster, &child, false, Permission::Chat, NOW)?;
            let mut access = Access::new(root.path());
            assert!(!access.allowed(&roster, tablet)? && access.allowed(&roster, phone)?);
            access.set(&roster, &child, true, Permission::Chat, NOW)?;
            access.set(&roster, &parent, false, Permission::Chat, NOW)?;
            assert!(access.allowed(&roster, tablet)? && !access.allowed(&roster, phone)?);

            // Terminal turns shared access into a grant of its own.
            access.set(&roster, &parent, true, Permission::Chat, NOW)?;
            let mut access = Access::new(root.path());
            access.set(&roster, &child, true, Permission::Terminal, NOW)?;
            assert!(access.terminal(&roster, tablet)? && !access.terminal(&roster, phone)?);
            Ok(())
        })();
        let cleanup = vault.remove_test_key();
        result.and(cleanup)
    }

    #[test]
    fn terminal_for_a_device_with_shared_access_needs_no_second_switch() -> Result<()> {
        let root = tempfile::tempdir()?;
        let vault = Vault::new(root.path())?;
        let result = (|| -> Result<()> {
            let draft = GroupDraft::new("dev-scope", "fixture-account", "Desk")?;
            let (manager, mut book) = draft.preview(NOW)?;
            let mut ids = Vec::new();
            for name in ["Phone", "Tablet"] {
                let device = Candidate {
                    keys: Identity::generate()?.public_keys(),
                    kind: DeviceKind::Phone,
                    name: name.into(),
                    presence: None,
                };
                ids.push(device.keys.device.clone());
                match ids.first() {
                    Some(parent) if ids.len() > 1 => {
                        book.admit_invited(&manager, parent, device, NOW)?;
                    }
                    _ => {
                        book.roster.add_approved(&manager, device, NOW)?;
                    }
                }
            }
            let mut access = Access::new(root.path());
            let child = book.roster.trusted(&ids[1], NOW).context("No tablet")?;
            let denied = access.set(&book.roster, &ids[1], true, Permission::Terminal, NOW);
            assert!(denied.is_err());
            access.set(&book.roster, &ids[0], true, Permission::Chat, NOW)?;
            access.set(&book.roster, &ids[1], true, Permission::Terminal, NOW)?;
            assert!(access.terminal(&book.roster, child)?);
            Ok(())
        })();
        let cleanup = vault.remove_test_key();
        result.and(cleanup)
    }
}
