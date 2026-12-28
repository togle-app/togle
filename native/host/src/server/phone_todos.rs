//! A phone adds a to-do here. It needs the right to add tasks with a new
//! agent, which is more than this does: no agent starts.
use super::Host;
use crate::reach_setup::{Peer, project_request_id};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::path::Path;
use togle_native_reach::DeviceKind;
use togle_session::{ProjectTaskAdd, ProjectTaskAddResult as Outcome, ProjectTaskOffer};

impl Host {
    /// The offer in the task list of a phone. None without the right.
    pub(super) fn phone_task_offer(
        &mut self,
        folder: &Path,
        peer: &Peer<'_>,
    ) -> Result<Option<ProjectTaskOffer>> {
        if peer.pass.role != DeviceKind::Phone {
            return Ok(None);
        }
        let access = &mut self.reach_setup.access;
        let right = access.task_access(peer.book, peer.pass, folder, false)?;
        Ok(right.map(|right| ProjectTaskOffer {
            grant: right.creation().to_owned(),
        }))
    }

    pub(super) fn add_phone_task(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Value> {
        let id = project_request_id(request, peer.now)?;
        let response = self
            .task_from_phone(folder, peer, request, id)
            .unwrap_or(Outcome::Unavailable);
        Ok(json!({"kind": "native-add-task-report", "n": id, "response": response}))
    }

    fn task_from_phone(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: &Value,
        id: &str,
    ) -> Result<Outcome> {
        let asked = serde_json::from_value::<ProjectTaskAdd>(request["request"].clone());
        let Some(add) = asked.ok().filter(ProjectTaskAdd::valid) else {
            return Ok(Outcome::Invalid);
        };
        let Some(offer) = self.phone_task_offer(folder, peer)? else {
            return Ok(Outcome::Denied);
        };
        if offer.grant != add.grant {
            return Ok(Outcome::Changed);
        }
        // A suggestion also needs the message to still be shared with this phone.
        if let Some(source) = &add.source {
            let access = &mut self.reach_setup.access;
            let epoch = access.inbox_epoch(peer.book, peer.pass, folder)?;
            let shared = epoch.as_deref() == Some(source.grant.as_str())
                && source.target.update.is_some()
                && self.workspace.shared_inbox_target(folder, source.target);
            if !shared {
                return Ok(Outcome::Denied);
            }
        }
        let device = &peer.pass.keys.device;
        if let Some(id) = self.workspace.phone_task(device, &add.key) {
            return Ok(Outcome::Added { id });
        }
        let Some(place) = folder.to_str() else {
            return Ok(Outcome::Unavailable);
        };
        if self.shutting_down {
            return Ok(Outcome::Unavailable);
        }
        let at = request["at"].as_u64().unwrap_or_default();
        ensure!(
            self.reach_setup
                .access
                .reserve_reply(peer.pass, id, at, peer.now)?,
            "Already handled this request"
        );
        let letter = add.source.as_ref().map(|source| source.target);
        let task = self.workspace.add_phone_task(place, device, &add, letter)?;
        Ok(match task {
            Some(id) => Outcome::Added { id },
            None => Outcome::AlreadyAdded,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{reach_setup::Permission, workspace::Workspace};
    use std::fs;
    use togle_native_reach::{BookData, Roster};
    use togle_session::{InboxAccess, InboxTarget, TaskAccount, WorkspaceView};

    #[test]
    fn a_phone_adds_a_to_do_only_with_the_right_to_add_tasks() -> Result<()> {
        let home = tempfile::tempdir()?;
        let root = home.path().join("data");
        fs::create_dir(&root)?;
        fs::create_dir(home.path().join("Shared"))?;
        fs::create_dir(home.path().join("Other"))?;
        let shared = home.path().join("Shared").canonicalize()?;
        let other = home.path().join("Other").canonicalize()?;
        let mut host = Host::new(Workspace::open(&root)?, root)?;

        let fixture = include_str!("../../../reach/tests/legacy-phone-fixture.json");
        let fixture: Value = serde_json::from_str(fixture)?;
        let now = fixture["now"].as_u64().unwrap();
        let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
        let mut members = book.members.iter();
        let owner = members.find(|pass| Some(&pass.keys.device) == book.owner.as_ref());
        let keys = owner.unwrap().keys.clone();
        let book = Roster::open(keys, book, now)?;
        let mut devices = book.devices(now);
        let pass = devices.find(|pass| pass.role == DeviceKind::Phone).unwrap();
        let device = pass.keys.device.as_str();
        let peer = Peer {
            book: &book,
            pass,
            now,
            connection: "test",
        };
        let ask = |host: &mut Host, id: u32, add: &ProjectTaskAdd| {
            let note = json!({"n": format!("{id:0>24}"), "at": now, "request": add});
            let answer = host
                .add_phone_task(
                    &crate::reach_setup::SharedFolder::test(&shared),
                    &peer,
                    &note,
                )
                .unwrap();
            assert_eq!(answer["kind"], "native-add-task-report");
            serde_json::from_value::<Outcome>(answer["response"].clone()).unwrap()
        };
        let share = |host: &mut Host, view| {
            let access = &mut host.reach_setup.access;
            access.set_project(&book, device, shared.clone(), view, true, now)
        };
        let mut add = ProjectTaskAdd {
            grant: "0".repeat(32),
            key: "1a2b3c4d".into(),
            title: "Check the launch copy".into(),
            notes: "Compare it with the draft.".into(),
            account: TaskAccount::Personal,
            source: None,
        };

        // Reading and changing tasks does not let a phone add one.
        share(&mut host, WorkspaceView::Tasks)?;
        share(&mut host, WorkspaceView::TaskChanges)?;
        assert_eq!(host.phone_task_offer(&shared, &peer)?, None);
        assert_eq!(ask(&mut host, 1, &add), Outcome::Denied);

        share(&mut host, WorkspaceView::AgentSetup)?;
        for right in [Permission::Chat, Permission::Terminal] {
            let access = &mut host.reach_setup.access;
            access.set(&book, device, true, right, now)?;
        }
        share(&mut host, WorkspaceView::TaskCreation)?;
        let offer = host.phone_task_offer(&shared, &peer)?.unwrap();
        assert_eq!(ask(&mut host, 2, &add), Outcome::Changed);
        add.grant = offer.grant;

        // A message needs the right to discuss the Inbox.
        let mut message = add.clone();
        message.source = Some(InboxAccess {
            grant: add.grant.clone(),
            target: InboxTarget {
                job: 1,
                version: 1,
                update: None,
            },
        });
        assert_eq!(ask(&mut host, 3, &message), Outcome::Denied);
        assert!(host.workspace.tasks().is_empty());

        let Outcome::Added { id } = ask(&mut host, 4, &add) else {
            panic!("not added")
        };
        // A second request for the same copy adds nothing.
        assert_eq!(ask(&mut host, 5, &add), Outcome::Added { id });
        // One received request acts once.
        let mut second = add.clone();
        second.key = "5e6f7a8b".into();
        assert_eq!(ask(&mut host, 4, &second), Outcome::Unavailable);
        assert_eq!(host.workspace.tasks().len(), 1);

        // Devices see it in the shared folder, though no agent has it.
        let seen = |folder: &Path| {
            let scope = crate::reach_setup::SharedFolder::test(folder);
            let tasks = crate::reach_setup::shared_tasks(&host.workspace, &[], &scope);
            tasks.map(|task| task.id).collect::<Vec<_>>()
        };
        assert_eq!(seen(&shared), [id]);
        assert_eq!(seen(&other), Vec::<u64>::new());

        add.title = "two\nlines".into();
        assert_eq!(ask(&mut host, 6, &add), Outcome::Invalid);
        Ok(())
    }
}
