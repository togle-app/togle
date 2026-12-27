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
            self.paired_geni.revoke(device);
            #[cfg(feature = "geni-api")]
            self.geni.revoke_goals(device);
        }
        self.check_device_work();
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
        WorkspaceView,
    };

    const NAME: &str =
        "server::device_work::tests::every_way_to_lose_a_right_ends_the_work_that_needs_it";
    const SESSION: u64 = 7;

    #[test]
    fn every_way_to_lose_a_right_ends_the_work_that_needs_it() -> Result<()> {
        if let Some(root) = env::var_os("TOGLE_TEST_DEVICE_WORK_CHILD") {
            let root = PathBuf::from(root);
            ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
            exercise(&root)?;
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
        Ok(())
    }
}
