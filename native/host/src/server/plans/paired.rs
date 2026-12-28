//! Plans for a paired device. It sees the ones in the folder that this
//! computer shares with it, and changes them with the right to start work.
use super::{GONE, Host, Starter};
use crate::reach_setup::{Peer, folders, project_request_id, redacted, shares};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::Path;
use togle_session::{
    AgentProfile, WorkspaceView,
    plans::{Answer, Command, Held, Mark, Plan, Plans, REPORT, Role},
};

/// The most letters of a device's name in a plan.
const NAME: usize = 80;

impl Host {
    pub(in crate::server) fn paired_plans(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Value> {
        let id = project_request_id(request, peer.now)?;
        let response = self
            .answer_plans(folder, peer, request, id)
            .unwrap_or_else(|error| Answer::Refused {
                text: redacted(&error.to_string(), 240),
            });
        Ok(json!({"kind": "native-plans-report", "n": id, "response": response}))
    }

    fn answer_plans(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: &Value,
        id: &str,
    ) -> Result<Answer> {
        let view = WorkspaceView::Tasks;
        if !self
            .reach_setup
            .access
            .project(peer.book, peer.pass, folder, view)?
        {
            return Ok(Answer::Denied);
        }
        let mut command: Command = serde_json::from_value(request["request"].clone())
            .context("Update Togle on both computers to use this.")?;
        if let Command::Earlier { before } = &command {
            let plans = self.earlier_shared_plans(folder, peer, before.as_ref())?;
            return Ok(Answer::Plans(plans));
        }
        let mut by = Starter::Owner;
        if command.writes() {
            let Some(starter) = self.starter(folder, peer)? else {
                return Ok(Answer::Denied);
            };
            by = starter;
            match &mut command {
                Command::List | Command::Earlier { .. } => {}
                Command::Start { plan } => {
                    let place = folders::resolve(folder, &plan.folder)?;
                    plan.folder = place
                        .to_str()
                        .context("That shared folder is unavailable. Choose another folder.")?
                        .to_owned();
                }
                Command::Pause { id }
                | Command::Resume { id }
                | Command::Stop { id }
                | Command::Finish { id } => {
                    let kept = self.plans.store.get(id).context(GONE)?;
                    ensure!(shares(folder, Path::new(&kept.plan.folder)), GONE);
                }
            }
            let at = request["at"].as_u64().unwrap_or_default();
            ensure!(
                self.reach_setup
                    .access
                    .reserve_reply(peer.pass, id, at, peer.now)?,
                "The request was already received. Check the plan before trying again."
            );
        }
        self.plans_of(by, command)?;
        Ok(Answer::Plans(self.shared_plans(folder, peer)?))
    }

    /// Whether the device may start and change plans here. It is the right to
    /// start an agent with a task.
    pub(in crate::server) fn may_plan(&mut self, folder: &Path, peer: &Peer<'_>) -> Result<bool> {
        Ok(self.starter(folder, peer)?.is_some())
    }

    /// This device with the right to start work that it has now.
    pub(super) fn starter(&mut self, folder: &Path, peer: &Peer<'_>) -> Result<Option<Starter>> {
        let access = &mut self.reach_setup.access;
        let right = access.task_access(peer.book, peer.pass, folder, false)?;
        let Some(right) = right else {
            return Ok(None);
        };
        Ok(Some(Starter::Device {
            from: peer.sender(),
            name: redacted(&peer.pass.name, NAME),
            right: right.mark()?,
        }))
    }

    /// The plans in the shared folder. What the agents were told and what they
    /// said belongs to the terminals.
    pub(in crate::server) fn shared_plans(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
    ) -> Result<Plans> {
        let terminal = self.reach_setup.access.terminal(peer.book, peer.pass)?;
        let mut known = self.known_plans();
        known.earlier = known.earlier && self.shares_earlier_plans(folder);
        known
            .plans
            .retain(|plan| shares(folder, Path::new(&plan.folder)));
        for plan in &mut known.plans {
            share(plan, folder, terminal);
        }
        known.plans.retain(Plan::valid);
        Ok(known)
    }

    /// A part of the finished plans that the list has no more, with the same
    /// limits as the list.
    fn earlier_shared_plans(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        before: Option<&Mark>,
    ) -> Result<Plans> {
        let terminal = self.reach_setup.access.terminal(peer.book, peer.pass)?;
        let (plans, earlier) = self.plans.store.earlier(before, |mut plan| {
            if !shares(folder, Path::new(&plan.folder)) {
                return None;
            }
            share(&mut plan, folder, terminal);
            plan.valid().then_some(plan)
        })?;
        Ok(Plans {
            plans,
            earlier,
            read_only: self.workers_read_only(),
        })
    }

    /// Every list says it, so the disk is read once.
    fn shares_earlier_plans(&mut self, folder: &crate::reach_setup::SharedFolder) -> bool {
        if let Some(known) = self.plans.shared.get(folder) {
            return *known;
        }
        let shared = self.plans.store.earlier(None, |plan| {
            shares(folder, Path::new(&plan.folder)).then_some(plan)
        });
        let some = shared.is_ok_and(|(plans, _)| !plans.is_empty());
        self.plans.shared.insert(folder.to_owned(), some);
        some
    }
}

/// Leaves out where the folder is on this disk, and what the device may not
/// read.
fn share(plan: &mut Plan, folder: &Path, terminal: bool) {
    let place = Path::new(&plan.folder).strip_prefix(folder);
    plan.folder = place
        .into_iter()
        .flat_map(Path::iter)
        .map(|name| name.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    if let Some(Held::NotStarted { text, .. }) = &mut plan.held {
        *text = redacted(text, 240);
    }
    for role in Role::BOTH {
        let step = plan.step_mut(role);
        step.account = step
            .account
            .take()
            .filter(|name| AgentProfile::valid_shared_name(name));
        step.report = step
            .report
            .take()
            .filter(|_| terminal)
            .map(|text| redacted(&text, REPORT));
        if !terminal {
            step.worker.instruction.clear();
            step.worker.profile.clear();
            step.session = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::kept, *};
    use crate::{reach_setup::Permission, workspace::Workspace};
    use std::fs;
    use togle_native_reach::{BookData, DeviceKind, Roster};
    use togle_session::{
        Provider,
        plans::{Draft, LISTED, Phase, Worker},
    };

    /// Made-up devices of one account, and the time at which they are paired.
    fn roster() -> Result<(Roster, u64)> {
        let fixture = include_str!("../../../../reach/tests/legacy-phone-fixture.json");
        let fixture: Value = serde_json::from_str(fixture)?;
        let now = fixture["now"].as_u64().unwrap();
        let book: BookData = serde_json::from_value(fixture["membership"]["book"].clone())?;
        let mut members = book.members.iter();
        let owner = members.find(|pass| Some(&pass.keys.device) == book.owner.as_ref());
        let keys = owner.unwrap().keys.clone();
        Ok((Roster::open(keys, book, now)?, now))
    }

    #[test]
    fn a_device_changes_plans_only_with_the_right_to_start_work() -> Result<()> {
        let home = tempfile::tempdir()?;
        let root = home.path().join("data");
        fs::create_dir(&root)?;
        fs::create_dir_all(home.path().join("Shared/web"))?;
        fs::create_dir(home.path().join("Private"))?;
        let shared = home.path().join("Shared").canonicalize()?;
        let mut host = Host::new(Workspace::open(&root)?, root)?;
        for (id, folder) in [("shared-plan", "Shared/web"), ("private-plan", "Private")] {
            let mut kept = kept(id);
            let folder = home.path().join(folder).canonicalize()?;
            kept.plan.folder = folder.to_str().unwrap().into();
            kept.plan.implement.report = Some("The form checks each field.".into());
            host.plans.store.add(kept)?;
        }

        let (book, now) = roster()?;
        let mut devices = book.devices(now);
        let pass = devices.find(|pass| pass.role == DeviceKind::Phone).unwrap();
        let device = pass.keys.device.as_str();
        let peer = Peer {
            book: &book,
            pass,
            now,
            connection: "test",
        };
        let ask = |host: &mut Host, id: u32, command: &Command| {
            let note = json!({"n": format!("{id:0>24}"), "at": now, "request": command});
            let answer = host
                .paired_plans(
                    &crate::reach_setup::SharedFolder::test(&shared),
                    &peer,
                    &note,
                )
                .unwrap();
            assert_eq!(answer["kind"], "native-plans-report");
            let answer: Answer = serde_json::from_value(answer["response"].clone()).unwrap();
            assert!(answer.valid());
            answer
        };
        let pause = |id: &str| Command::Pause { id: id.into() };
        assert_eq!(ask(&mut host, 1, &Command::List), Answer::Denied);

        let share = |host: &mut Host, view| {
            let access = &mut host.reach_setup.access;
            access.set_project(&book, device, shared.clone(), view, true, now)
        };
        share(&mut host, WorkspaceView::Tasks)?;
        let Answer::Plans(seen) = ask(&mut host, 2, &Command::List) else {
            panic!("no plans")
        };
        let [plan] = seen.plans.as_slice() else {
            panic!("{seen:?}")
        };
        assert_eq!(
            (plan.id.as_str(), plan.folder.as_str()),
            ("shared-plan", "web")
        );
        assert_eq!(plan.implement.report, None);
        assert_eq!(ask(&mut host, 3, &pause("shared-plan")), Answer::Denied);

        share(&mut host, WorkspaceView::AgentSetup)?;
        for right in [Permission::Chat, Permission::Terminal] {
            let access = &mut host.reach_setup.access;
            access.set(&book, device, true, right, now)?;
        }
        assert_eq!(ask(&mut host, 4, &pause("shared-plan")), Answer::Denied);
        share(&mut host, WorkspaceView::TaskCreation)?;
        let Answer::Plans(seen) = ask(&mut host, 5, &pause("shared-plan")) else {
            panic!("not paused")
        };
        assert!(seen.plans[0].paused && seen.plans[0].implement.report.is_some());
        // One press changes a plan once.
        let again = ask(&mut host, 5, &pause("shared-plan"));
        assert!(matches!(again, Answer::Refused { .. }));
        let private = ask(&mut host, 6, &pause("private-plan"));
        assert_eq!(private, Answer::Refused { text: GONE.into() });
        assert!(!host.plans.store.get("private-plan").unwrap().plan.paused);

        for (id, outside) in ["../Private", "web/../../Private", "gone"]
            .iter()
            .enumerate()
        {
            let worker = |provider| Worker {
                provider,
                profile: "personal".into(),
                instruction: "Prepare a change.".into(),
            };
            let plan = Draft {
                id: format!("outside-{id}"),
                title: "Fix the checkout form".into(),
                folder: outside.to_string(),
                implement: worker(Provider::Claude),
                review: worker(Provider::Codex),
            };
            let start = Command::Start {
                plan: Box::new(plan),
            };
            let answer = ask(&mut host, 10 + id as u32, &start);
            assert!(matches!(answer, Answer::Refused { .. }), "{answer:?}");
        }
        assert!(host.cli.is_empty() && host.workspace.tasks().is_empty());
        Ok(())
    }

    #[test]
    fn a_device_reads_earlier_plans_with_the_limits_of_the_list() -> Result<()> {
        let home = tempfile::tempdir()?;
        let root = home.path().join("data");
        fs::create_dir(&root)?;
        fs::create_dir_all(home.path().join("Shared/web"))?;
        fs::create_dir(home.path().join("Private"))?;
        let shared = home.path().join("Shared").canonicalize()?;
        let mut host = Host::new(Workspace::open(&root)?, root)?;
        let plan = |id: &str, folder: &str, started| -> Result<_> {
            let mut kept = kept(id);
            let folder = home.path().join(folder).canonicalize()?;
            kept.plan.folder = folder.to_str().unwrap().into();
            kept.plan.started = started;
            kept.plan.phase = Phase::Done;
            kept.plan.implement.report = Some("The form checks each field.".into());
            Ok(kept)
        };
        host.plans.store.add(plan("old-shared", "Shared/web", 1)?)?;
        host.plans.store.add(plan("old-private", "Private", 2)?)?;
        for at in 0..LISTED {
            let started = 10 + i64::try_from(at)?;
            host.plans
                .store
                .add(plan(&format!("plan-{at:04}"), "Private", started)?)?;
        }

        let (book, now) = roster()?;
        let mut devices = book.devices(now);
        let pass = devices.find(|pass| pass.role == DeviceKind::Phone).unwrap();
        let peer = Peer {
            book: &book,
            pass,
            now,
            connection: "test",
        };
        let ask = |host: &mut Host, id: u32, command: &Command| -> Answer {
            let note = json!({"n": format!("{id:0>24}"), "at": now, "request": command});
            let answer = host
                .paired_plans(
                    &crate::reach_setup::SharedFolder::test(&shared),
                    &peer,
                    &note,
                )
                .unwrap();
            serde_json::from_value(answer["response"].clone()).unwrap()
        };
        let earlier = Command::Earlier { before: None };
        assert_eq!(ask(&mut host, 1, &earlier), Answer::Denied);

        let access = &mut host.reach_setup.access;
        let device = pass.keys.device.as_str();
        access.set_project(
            &book,
            device,
            shared.clone(),
            WorkspaceView::Tasks,
            true,
            now,
        )?;
        let Answer::Plans(list) = ask(&mut host, 2, &Command::List) else {
            panic!("no plans")
        };
        assert!(list.plans.is_empty() && list.earlier);
        let Answer::Plans(seen) = ask(&mut host, 3, &earlier) else {
            panic!("no earlier plans")
        };
        let [plan] = seen.plans.as_slice() else {
            panic!("{seen:?}")
        };
        assert_eq!(
            (plan.id.as_str(), plan.folder.as_str()),
            ("old-shared", "web")
        );
        assert!(!seen.earlier && plan.implement.report.is_none());
        assert!(plan.implement.worker.instruction.is_empty());
        let last = Command::Earlier {
            before: Some(Mark {
                started: plan.started,
                id: plan.id.clone(),
            }),
        };
        let Answer::Plans(seen) = ask(&mut host, 4, &last) else {
            panic!("no answer")
        };
        assert!(seen.plans.is_empty() && !seen.earlier);
        Ok(())
    }

    #[test]
    fn another_device_never_learns_where_the_folder_is() {
        let root = std::env::temp_dir().join("shared");
        let mut plan = kept("first-plan").plan;
        plan.folder = root.join("web").join("shop").to_string_lossy().into();
        plan.implement.session = Some(4);
        plan.implement.report = Some("The form checks each field.".into());
        plan.implement.account = Some("person@example.com".into());
        let mut open = plan.clone();
        share(&mut open, &root, true);
        assert_eq!(open.folder, "web/shop");
        assert_eq!(open.implement.account, None);
        assert_eq!(open.implement.session, Some(4));
        assert!(open.implement.report.is_some() && open.valid());
        share(&mut plan, &root, false);
        assert_eq!(plan.implement.session, None);
        assert_eq!(plan.implement.report, None);
        assert!(plan.implement.worker.instruction.is_empty() && plan.valid());
        assert_eq!(plan.implement.agent(), "Claude Code");
    }
}
