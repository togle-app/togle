//! What happens to the work of a paired device when it loses a right.
use super::Host;
use std::time::Duration;
use togle_session::FromDevice;

/// Another computer can remove a device, and a pass can expire. This host
/// notices it this fast. What goes to an agent is checked at that moment.
pub(super) const CHECK: Duration = Duration::from_secs(5);

impl Host {
    /// The owner removed this device. While the relay is connected the group
    /// still has it for a moment, so the rights between sessions end first.
    pub(super) fn device_removed(&mut self, device: &str) {
        // If this cannot be saved, the next look at the group ends them.
        #[cfg(feature = "geni-api")]
        let _ = self.partner_computer_left(device);
        self.device_access_changed(device);
    }

    /// Every place that changes what a device may do ends here. Without its
    /// right the sign-in of a device ends, its plans and schedules pause and
    /// what it wrote stays here. It looks at what holds now, so nothing of a
    /// device with access changes.
    pub(super) fn device_access_changed(&mut self, device: &str) {
        let standing = self.reach_setup.standing();
        if standing.is_ok_and(|standing| !standing.has(device)) {
            self.device_control.clear(device);
            self.device_terminals.clear(device);
            self.clear_paired_grids(device);
            self.paired_geni.revoke(device);
            #[cfg(feature = "geni-api")]
            self.geni.revoke_goals(device);
        }
        self.check_device_work();
    }

    #[cfg(feature = "reach-setup")]
    pub(super) fn clear_paired_grids(&self, device: &str) {
        let now = std::time::Instant::now();
        for session in self.sessions.values() {
            let others = {
                let mut hold = session.entry.hold();
                hold.remove_paired_grid(device);
                hold.other_sizes_at(now)
            };
            session.process.set_other_sizes(others);
        }
    }

    /// The clock asks this too, because a device also leaves the group
    /// without this host.
    pub(super) fn check_device_work(&mut self) {
        for journal in self.cli.values() {
            journal.check_senders();
        }
        #[cfg(feature = "geni-api")]
        self.check_partner_computers();
        self.pause_plans_of_devices();
        let schedules = self.workspace.devices_with_schedules();
        if self.remote_signins.is_empty() && schedules.is_empty() {
            return;
        }
        // While nobody can tell, a sign-in and a schedule check again before
        // they do anything.
        let Ok(standing) = self.reach_setup.standing() else {
            return;
        };
        for login in self.remote_signins.values_mut() {
            let from = FromDevice {
                device: login.owner.clone(),
                membership: login.membership,
            };
            let access = &mut self.reach_setup.access;
            if matches!(standing.signs_in(access, &from), Ok(false)) {
                login.cancel();
            }
        }
        for device in schedules {
            if !standing.has(&device) && standing.knows(&device) {
                let _ = self.workspace.pause_all_from_device(&device);
            }
        }
    }
}

#[cfg(all(test, feature = "geni-api"))]
mod tests {
    use super::*;
    use crate::{
        cli::{
            Outgoing,
            scripted::{Cli, Mode, Program, Script},
        },
        codex::device_login::Login,
        reach_setup::{
            Permission,
            standing::fixture::{self, Group, STARTS},
        },
        server::plans::tests::devices::{starts_a_goal, waits_for_a_person},
        workspace::{PhoneJob, Workspace, now},
    };
    use anyhow::{Context, Result, ensure};
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process::Command,
        sync::mpsc::SyncSender,
        time::Instant,
    };
    use togle_session::{
        Action, DeviceSignIn, DeviceSignInState, ManageDevices, PairedReply, Repeat, Schedule,
        TurnControl, WorkspaceView, schedules,
    };

    const NAME: &str =
        "server::device_work::tests::every_way_to_lose_a_right_ends_the_work_that_needs_it";
    const SESSION: u64 = 7;

    #[test]
    fn switching_projects_resets_control_and_survives_restart() -> Result<()> {
        use crate::reach_setup::{shares, sharing};
        use togle_session::ProjectSharing;
        if let Some(root) = env::var_os("TOGLE_TEST_SHARING_CHILD") {
            let root = PathBuf::from(root);
            ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
            let mut phone = Work::new(&root)?;
            let device = phone.group.device().to_owned();
            let shared = phone.shared.clone();
            let set = |folder: Option<PathBuf>, all_projects| Action::SetProjectSharing {
                sharing: ProjectSharing {
                    folder,
                    all_projects,
                },
            };
            for right in [Permission::Chat, Permission::Terminal] {
                phone.host.reach_setup.set_control(&device, true, right)?;
            }
            assert!(phone.host.reach_setup.status()?.phones[0].terminal);
            assert!(!shares(&sharing::SharedFolder::test(&shared), &root));
            phone.asks(set(Some(shared.clone()), true))?;
            assert!(shares(&sharing::SharedFolder::test(&shared), &root));
            assert!(!phone.host.reach_setup.status()?.phones[0].terminal);
            phone.asks(set(Some(shared.clone()), false))?;
            assert!(
                shares(&sharing::SharedFolder::test(&shared), &shared)
                    && !shares(&sharing::SharedFolder::test(&shared), &root)
            );
            assert!(!phone.host.reach_setup.status()?.phones[0].terminal);
            phone.asks(set(None, false))?;
            sharing::load(&root);
            let status = phone.host.reach_setup.status()?;
            assert!(!status.shared_project && !status.all_projects);
            assert_eq!(status.phones.len(), 1);
            assert!(!status.phones[0].chat);

            let other = phone.group.add_computer()?;
            let set_one = |id: &str, folder: Option<&PathBuf>, all| Action::SetDeviceSharing {
                device: id.into(),
                sharing: ProjectSharing {
                    folder: folder.cloned(),
                    all_projects: all,
                },
            };
            assert!(phone.asks(set_one("unknown", Some(&shared), true)).is_err());
            phone.asks(set_one(&other, Some(&shared), false))?;
            phone.asks(set_one(&device, Some(&shared), true))?;
            for id in [&device, &other] {
                for right in [Permission::Chat, Permission::Terminal] {
                    phone.host.reach_setup.set_control(id, true, right)?;
                }
            }
            sharing::load(&root);
            let status = phone.host.reach_setup.status()?;
            let scopes = status.device_sharing.unwrap();
            assert!(status.shared_project && !status.all_projects);
            assert!(status.phones[0].terminal && status.hosts[0].terminal_access == Some(true));
            assert!(scopes[&device].all_projects && !scopes[&other].all_projects);
            // Legacy builds cannot accidentally expose either device's choice.
            let old: ProjectSharing =
                serde_json::from_slice(&fs::read(root.join("device-sharing.json"))?)?;
            assert_eq!(old, ProjectSharing::default());
            phone.asks(set_one(&device, None, false))?;
            let status = phone.host.reach_setup.status()?;
            assert!(!status.phones[0].terminal && !status.phones[0].chat);
            assert_eq!(status.hosts[0].terminal_access, Some(true));
            assert!(
                phone
                    .host
                    .reach_setup
                    .set_control(&device, true, Permission::Chat)
                    .is_err()
            );
            phone.asks(set_one(&device, Some(&shared), true))?;
            assert!(!phone.host.reach_setup.status()?.phones[0].chat);
            phone.group.remove()?;
            phone.group.pair()?;
            let status = phone.host.reach_setup.status()?;
            assert_eq!(
                status.device_sharing.unwrap()[&device],
                ProjectSharing::default()
            );
            assert_eq!(status.hosts[0].terminal_access, Some(true));
            phone.asks(set(None, false))?;
            assert!(!phone.host.reach_setup.status()?.shared_project);
            return Ok(fs::write(root.join("completed"), b"")?);
        }
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("data");
        let shared = dir.path().join("Shared");
        fs::create_dir(&root)?;
        fs::create_dir(&shared)?;
        let mut child = Command::new(env::current_exe()?);
        fixture::surroundings(&mut child, &shared);
        let result = child.args(["--exact", "server::device_work::tests::switching_projects_resets_control_and_survives_restart", "--nocapture"])
            .env("TOGLE_TEST_SHARING_CHILD", &root)
            .env("TOGLE_NATIVE_DEV_DATA", &root)
            .env("TOGLE_NATIVE_FIND_AGENTS", "0")
            .status()?;
        ensure!(
            result.success() && root.join("completed").exists(),
            "Sharing test failed"
        );
        Ok(())
    }

    #[test]
    fn every_way_to_lose_a_right_ends_the_work_that_needs_it() -> Result<()> {
        if let Some(root) = env::var_os("TOGLE_TEST_DEVICE_WORK_CHILD") {
            let root = PathBuf::from(root);
            ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
            exercise(&root)?;
            let beside = root.join("beside");
            fs::create_dir(&beside)?;
            ends_with_its_pass(Work::new(&beside)?)?;
            return Ok(fs::write(root.join("completed"), b"")?);
        }
        let dir = tempfile::tempdir()?;
        let (root, shared) = (dir.path().join("data"), dir.path().join("Shared"));
        fs::create_dir(&root)?;
        fs::create_dir(&shared)?;
        let mut child = Command::new(env::current_exe()?);
        fixture::surroundings(&mut child, &shared);
        let child = child
            .args(["--exact", NAME, "--nocapture"])
            .env("TOGLE_TEST_DEVICE_WORK_CHILD", &root)
            .env("TOGLE_NATIVE_DEV_DATA", &root)
            .env("TOGLE_NATIVE_FIND_AGENTS", "0")
            .status()?;
        ensure!(
            child.success() && root.join("completed").exists(),
            "The work of the phone did not end"
        );
        Ok(())
    }

    /// What of its work still goes on: the sign-in, the goal, the schedule and
    /// the waiting reply.
    type Goes = [bool; 4];
    const ALL: Goes = [true; 4];
    const NONE: Goes = [false; 4];

    /// A phone with one of each.
    struct Work {
        host: Host,
        root: PathBuf,
        group: Group,
        shared: PathBuf,
        /// They run as long as the test keeps them.
        agent: Option<Program>,
        login: Option<SyncSender<DeviceSignIn>>,
        goals: usize,
    }

    impl Work {
        fn new(root: &Path) -> Result<Self> {
            let host = Host::new(Workspace::open(root)?, root.to_owned())?;
            let shared = PathBuf::from(env::var_os("TOGLE_NATIVE_SHARED_FOLDER").unwrap());
            let group = Group::new(root)?;
            group.pair()?;
            Ok(Self {
                agent: None,
                login: None,
                host,
                root: root.to_owned(),
                group,
                shared: shared.canonicalize()?,
                goals: 0,
            })
        }

        fn asks(&mut self, action: Action) -> Result<()> {
            self.host.request(0, action).map(|_| ())
        }

        /// The owner allows everything again, and the phone begins anew.
        fn begins(&mut self) -> Result<()> {
            let device = self.group.device().to_owned();
            for right in [Permission::Chat, Permission::Terminal] {
                self.host.reach_setup.set_control(&device, true, right)?;
            }
            for view in STARTS.into_iter().chain([
                WorkspaceView::ScheduleControl,
                WorkspaceView::ScheduleCreation,
                WorkspaceView::Calendar,
            ]) {
                self.host.reach_setup.set_project(&device, view, true)?;
            }
            let from = self.group.connected(|peer| peer.sender())?;
            let (login, sends) = Login::pretend(from.clone());
            self.host.remote_signins.clear();
            self.host.remote_signins.insert("work".into(), login);
            self.login = Some(sends);
            self.goals += 1;
            let goal = self.goal();
            starts_a_goal(&mut self.host, &self.group, &goal)?;
            let schedule = Schedule {
                title: "Read test results".into(),
                instructions: "Read the report".into(),
                profile: "profile-7".into(),
                folder: self.shared.clone(),
                time: "12:00".into(),
                first_day: "2040-01-08".into(),
                timezone: "UTC".into(),
                repeat: Repeat::Daily,
                service: None,
                meeting: None,
            };
            let owner = PhoneJob {
                device: device.clone(),
                binding: "a".repeat(64),
                profile: schedule.profile.clone(),
            };
            for job in self.host.workspace.scheduled_jobs(now()).jobs {
                self.host.workspace.remove_job(job.id, job.version)?;
            }
            self.host.workspace.save_phone_job(owner, schedule, now())?;
            let senders = self.host.reach_setup.senders();
            let Cli {
                journal, program, ..
            } = Cli::for_devices(Mode::Asking, senders);
            self.agent = Some(program);
            let origin = PairedReply {
                device,
                membership: from.membership,
                request: "a".into(),
            };
            let words = "Delete the old export".to_owned();
            ensure!(journal.reply(words, None, origin, None)?);
            self.host.cli.insert(SESSION, journal);
            self.host.check_device_work();
            ensure!(
                self.goes() == ALL,
                "The phone has access: {:?}",
                self.goes()
            );
            Ok(())
        }

        fn goal(&self) -> String {
            format!("phone-goal-{}", self.goals)
        }

        fn goes(&mut self) -> Goes {
            let login = self.host.remote_signins.values_mut().next().unwrap();
            let jobs = self.host.workspace.scheduled_jobs(now()).jobs;
            [
                login.status().state == DeviceSignInState::Waiting,
                !waits_for_a_person(&self.host, &self.goal()),
                jobs.iter().any(|job| job.enabled),
                self.host.cli[&SESSION]
                    .chat()
                    .queued
                    .iter()
                    .any(|row| row.waits()),
            ]
        }

        /// The agent is free, and the host is about to type what waited.
        fn due(&self) -> Result<Outgoing> {
            let agent = self.agent.as_ref().context("No agent")?;
            agent.act(|script| script.mode = Mode::Idle);
            let journal = &self.host.cli[&SESSION];
            journal.stays();
            journal.due_after(2).context("Nothing is due")
        }

        /// The agent works, and Geni turned YOLO on for the phone.
        fn starts_yolo(&mut self) -> Result<()> {
            let agent = self.agent.as_ref().context("No agent")?;
            agent.act(|script| script.mode = Mode::Working);
            let journal = &self.host.cli[&SESSION];
            journal.stays();
            journal.set_yolo(true, journal.chat().yolo.version)?;
            let from = self.group.connected(|peer| peer.sender())?;
            self.host.watch_yolo(SESSION, vec![from]);
            Ok(())
        }

        /// Whether YOLO is still on a second later.
        fn keeps_yolo(&mut self) -> bool {
            self.host.tick_work();
            self.host.cli[&SESSION].chat().yolo.enabled
        }

        fn sent(&self) -> Vec<String> {
            self.agent.as_ref().unwrap().sent()
        }

        /// The clock of the host looks at the work of devices again.
        fn clock(&mut self) {
            self.host.device_check = Instant::now().checked_sub(CHECK).unwrap();
            self.host.tick_jobs();
        }
    }

    fn exercise(root: &Path) -> Result<()> {
        let mut phone = Work::new(root)?;
        let device = phone.group.device().to_owned();
        let view = |view, enabled| Action::SetDeviceWorkspace {
            device: device.clone(),
            view,
            enabled,
        };

        // Another right changes nothing here, and neither does time.
        phone.begins()?;
        phone.asks(view(WorkspaceView::Calendar, false))?;
        phone.clock();
        assert_eq!(phone.goes(), ALL);

        let ways = [
            (
                Action::SetDeviceProjectTasks {
                    device: device.clone(),
                    enabled: false,
                },
                [true, false, false, true],
            ),
            (
                view(WorkspaceView::AgentSetup, false),
                [false, false, true, true],
            ),
            (
                view(WorkspaceView::TaskCreation, false),
                [true, false, true, true],
            ),
            (
                Action::SetDeviceTerminal {
                    device: device.clone(),
                    enabled: false,
                },
                [true, false, true, false],
            ),
            (
                Action::SetDeviceChat {
                    device: device.clone(),
                    enabled: false,
                },
                [true, false, true, false],
            ),
        ];
        for (action, left) in ways {
            let about = format!("{action:?}");
            phone.begins()?;
            phone.asks(action)?;
            assert_eq!(phone.goes(), left, "{about}");
            // The clock finds nothing that the handler forgot.
            phone.clock();
            assert_eq!(phone.goes(), left, "{about}");
        }

        phone.begins()?;
        phone.asks(Action::ManageDevices {
            request: ManageDevices::Remove {
                device: device.clone(),
            },
        })?;
        assert_eq!(phone.goes(), NONE);
        // The same phone comes back. Nothing old goes on by itself.
        phone.group.pair()?;
        phone.clock();
        assert_eq!(phone.goes(), NONE);

        // Another computer removes it. This host hears of it by itself.
        phone.begins()?;
        phone.group.remove()?;
        assert_eq!(phone.goes(), ALL);
        phone.clock();
        assert_eq!(phone.goes(), NONE);
        phone.group.pair()?;

        // The host types on a thread of its own. A removal is in time until
        // then, also one that this host has not heard of.
        phone.begins()?;
        let due = phone.due()?;
        phone.group.remove()?;
        due.release();
        assert!(phone.sent().is_empty());
        assert!(!phone.goes()[3]);
        phone.group.pair()?;
        phone.begins()?;
        let due = phone.due()?;
        phone.asks(Action::ManageDevices {
            request: ManageDevices::Remove {
                device: device.clone(),
            },
        })?;
        due.release();
        assert!(phone.sent().is_empty());
        assert_eq!(phone.goes(), NONE);
        phone.group.pair()?;
        phone.begins()?;
        phone.due()?.release();
        let words = |script: &Script| script.sent == ["Delete the old export"];
        phone.agent.as_ref().unwrap().until(words);

        // YOLO of an agent ends with the right of the phone, not with others.
        let yolo = |enabled| Action::SetDeviceYolo {
            device: device.clone(),
            enabled,
        };
        phone.begins()?;
        phone.asks(yolo(true))?;
        phone.starts_yolo()?;
        phone.asks(view(WorkspaceView::Calendar, false))?;
        assert!(phone.keeps_yolo());
        phone.asks(yolo(false))?;
        assert!(!phone.keeps_yolo());
        assert_eq!(phone.goes(), ALL);
        phone.asks(yolo(true))?;
        phone.starts_yolo()?;
        phone.group.remove()?;
        assert!(!phone.keeps_yolo());
        phone.group.pair()?;

        // While nobody can read the group, nothing is taken away.
        phone.begins()?;
        let saved = phone.group.breaks()?;
        phone.clock();
        assert_eq!(phone.goes(), ALL);
        phone.group.mends(&saved)?;
        phone.clock();
        assert_eq!(phone.goes(), ALL);
        waits_for_its_service(phone)
    }

    /// The work of a phone in the group of another Togle service. While that
    /// group is not in use, nothing of the work goes on and nothing of it ends.
    fn waits_for_its_service(mut phone: Work) -> Result<()> {
        phone.begins()?;
        let mut old = Group::of_another_service(&phone.root)?;
        let from = old.connected(|peer| peer.sender())?;
        let journal = &phone.host.cli[&SESSION];
        let origin = PairedReply {
            device: from.device.clone(),
            membership: from.membership,
            request: "b".into(),
        };
        ensure!(journal.reply("Read the report".into(), None, origin, None)?);
        let schedule = Schedule {
            title: "Read the report".into(),
            instructions: "Read the report".into(),
            profile: "profile-7".into(),
            folder: phone.shared.clone(),
            time: "12:00".into(),
            first_day: "2020-01-08".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Daily,
            service: None,
            meeting: None,
        };
        let owner = PhoneJob {
            device: from.device,
            binding: "b".repeat(64),
            profile: schedule.profile.clone(),
        };
        let days_ago = now() - 3 * 86_400;
        let workspace = &mut phone.host.workspace;
        let job = workspace.save_phone_job(owner, schedule, days_ago)?;
        ensure!(job.next_at.is_some_and(|at| at < now()), "It is not due");
        let schedule = |phone: &Work| {
            let jobs = phone.host.workspace.scheduled_jobs(now()).jobs;
            jobs.into_iter().find(|one| one.id == job.id).unwrap()
        };
        let message = |phone: &Work| {
            let rows = phone.host.cli[&SESSION].chat().queued;
            rows.into_iter().find(|row| row.text == "Read the report")
        };

        phone.clock();
        let row = message(&phone).context("Its message is gone")?;
        assert!(row.apart && !row.withheld && !row.waits());
        // The time passed without a run. The next one comes, and it stays on.
        let after = schedule(&phone);
        assert!(after.enabled && after.next_at.is_some_and(|at| at > now()));
        let run = after.latest.as_ref().context("No word about the time")?;
        assert_eq!(run.notice.as_deref(), Some(schedules::OTHER_SERVICE));
        // Nobody can start it by hand either, and that does not end it.
        let started = phone
            .host
            .dispatch_job(after.id, after.version, now(), false, None);
        assert_eq!(started.unwrap_err().to_string(), schedules::OTHER_SERVICE);
        assert!(schedule(&phone).enabled);
        // The phone of this group has all of its own work, and its message is
        // not behind the other one.
        assert_eq!(phone.goes(), ALL);
        phone.due()?.release();
        let words = |script: &Script| script.sent == ["Delete the old export"];
        phone.agent.as_ref().unwrap().until(words);

        // The host uses that service again. The message waits as after every
        // start of the host, until someone sends it.
        old.is_in_use(&phone.root)?;
        for right in [Permission::Chat, Permission::Terminal] {
            let device = old.device();
            phone.host.reach_setup.set_control(device, true, right)?;
        }
        phone.clock();
        assert!(schedule(&phone).enabled);
        let row = message(&phone).context("Its message is gone")?;
        assert!(row.waits());
        let agent = phone.agent.as_ref().unwrap();
        agent.act(|script| script.mode = Mode::Idle);
        let journal = &phone.host.cli[&SESSION];
        journal.stays();
        journal.control(TurnControl::Send)?;
        agent.until(|script| script.sent == ["Delete the old export", "Read the report"]);
        Ok(())
    }

    /// The other service changes nothing for a phone of this one, also when its
    /// pass ran out and this group does not name it any more.
    fn ends_with_its_pass(mut phone: Work) -> Result<()> {
        phone.begins()?;
        let other = Group::of_another_service(&phone.root)?;
        phone.clock();
        assert_eq!(phone.goes(), ALL);
        phone.group.pass_runs_out()?;
        let standing = phone.host.reach_setup.standing()?;
        assert!(!standing.has(phone.group.device()) && standing.knows(phone.group.device()));
        assert!(!standing.knows(other.device()));
        phone.clock();
        assert_eq!(phone.goes(), NONE);
        Ok(())
    }
}
