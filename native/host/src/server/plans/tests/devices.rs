//! A phone starts goals here and loses its access while they run.
use super::*;
use crate::reach_setup::{
    Permission,
    standing::fixture::{self, Group, STARTS},
};
use togle_session::plans::Answer;

const NAME: &str =
    "server::plans::tests::devices::a_goal_of_a_phone_needs_its_right_for_each_agent";
const FIRST_WORDS: &str = "Prepare a change.";
const THEN: &str = "Review the change.";

#[test]
fn a_goal_of_a_phone_needs_its_right_for_each_agent() -> Result<()> {
    if let Some(directory) = env::var_os("TOGLE_TEST_PLANS_CHILD") {
        let root = PathBuf::from(directory);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        ensure!(root.join("isolated-test").is_file());
        let mut run = Phone::new(&root)?;
        run.works_while_it_has_access()?;
        run.stops_after_a_removal()?;
        run.stops_after_a_restart()?;
        run.keeps_words_that_still_wait()?;
        run.waits_while_nobody_can_tell()?;
        run.waits_for_the_service_of_its_phone()?;
        run.asks_about_older_goals()?;
        return Ok(fs::write(root.join("completed"), b"")?);
    }
    if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        eprintln!("Set TOGLE_GHOSTTY_VT to run the rehearsal of a goal");
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    let shared = dir.path().join("Shared");
    fs::create_dir(&root)?;
    fs::create_dir_all(shared.join("Storefront"))?;
    fs::write(root.join("isolated-test"), b"")?;
    let exe = crate::cli::scripted::terminal_agent(dir.path())?;
    let mut child = Program::new(env::current_exe()?);
    fixture::surroundings(&mut child, &shared);
    let child = child
        .args(["--exact", NAME, "--nocapture"])
        .env("TOGLE_TEST_PLANS_CHILD", &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CODEX", &exe)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .status()?;
    ensure!(
        child.success() && root.join("completed").exists(),
        "The rehearsal of a goal failed"
    );
    Ok(())
}

/// The phone, the host, and the two accounts of the goals.
struct Phone {
    run: Rehearsal,
    root: PathBuf,
    shared: PathBuf,
    group: Group,
    writer: (String, PathBuf),
    reviewer: (String, PathBuf),
    requests: u32,
    agents: usize,
}

impl Phone {
    fn new(root: &Path) -> Result<Self> {
        let [writer, reviewer] = ["Writer", "Reviewer"].map(|name| {
            let profile = local::save(Provider::Codex, None, name).unwrap();
            let home = local::home(Provider::Codex, &profile.id).unwrap();
            fs::write(home.join("auth.json"), b"{}").unwrap();
            (profile.id, home)
        });
        let shared = PathBuf::from(env::var_os("TOGLE_NATIVE_SHARED_FOLDER").unwrap());
        let mut phone = Self {
            run: Rehearsal {
                host: Host::new(Workspace::open(root)?, root.to_owned())?,
            },
            root: root.to_owned(),
            shared: shared.canonicalize()?,
            group: Group::new(root)?,
            writer,
            reviewer,
            requests: 0,
            agents: 0,
        };
        phone.group.pair()?;
        phone.allow()?;
        Ok(phone)
    }

    /// The owner lets the phone start work.
    fn allow(&mut self) -> Result<()> {
        let device = self.group.device();
        let setup = &mut self.run.host.reach_setup;
        for right in [Permission::Chat, Permission::Terminal] {
            setup.set_control(device, true, right)?;
        }
        for view in STARTS {
            setup.set_project(device, view, true)?;
        }
        Ok(())
    }

    fn asks(&mut self, command: Command) -> Result<Answer> {
        self.requests += 1;
        let (id, host) = (self.requests, &mut self.run.host);
        let answer = self.group.connected(|peer| {
            let note = json!({"n": format!("{id:0>24}"), "at": peer.now, "request": command});
            host.paired_plans(
                &crate::reach_setup::SharedFolder::test(&self.shared),
                peer,
                &note,
            )
        })??;
        Ok(serde_json::from_value(answer["response"].clone())?)
    }

    fn does(&mut self, command: Command) -> Result<()> {
        let answer = self.asks(command)?;
        ensure!(matches!(answer, Answer::Plans(_)), "{answer:?}");
        Ok(())
    }

    fn agent(&mut self, home: &Path) -> Result<Account> {
        self.agents += 1;
        let thread = format!("12345678-1234-4000-8000-{:012}", 100 + self.agents);
        Account::new(home, thread.leak())
    }

    /// The phone starts a goal. Its first agent opens and waits for its words.
    fn starts(&mut self, id: &str) -> Result<Account> {
        let writer = self.agent(&self.writer.1.clone())?;
        let plan = Box::new(Draft {
            id: id.into(),
            title: "Fix the checkout form".into(),
            folder: "Storefront".into(),
            implement: worker(Provider::Codex, &self.writer.0, FIRST_WORDS),
            review: worker(Provider::Codex, &self.reviewer.0, THEN),
        });
        self.does(Command::Start { plan })?;
        Ok(writer)
    }

    fn takes_its_words(&mut self, id: &str, writer: &Account) -> Result<()> {
        let pid = self.run.pid(id, Role::Implement);
        writer.opens(&self.shared.join("Storefront"))?;
        self.run.until("the instruction of the first agent", |_| {
            writer.got(pid) == [FIRST_WORDS]
        })?;
        writer.begins(FIRST_WORDS)
    }

    /// The host goes on for some seconds.
    fn later(&mut self, long: Duration) {
        let until = Instant::now() + long;
        while Instant::now() < until {
            self.run.tick();
            thread::sleep(Duration::from_millis(60));
        }
    }

    fn agents_run(&self) -> usize {
        let agents = self.run.host.cli.values();
        agents.filter(|agent| !agent.live().ended).count()
    }

    fn held(&self, id: &str) -> String {
        match self.run.plan(id).held {
            Some(Held::NotStarted { text, .. }) => text,
            other => format!("{other:?}"),
        }
    }

    fn reviews(&mut self, id: &str) -> Result<()> {
        self.run.until("the second agent", |run| {
            run.plan(id).phase == Phase::Review
        })?;
        assert_eq!(self.run.plan(id).held, None);
        self.ends(id)
    }

    fn ends(&mut self, id: &str) -> Result<()> {
        self.run.ask(Command::Stop { id: id.into() })?;
        self.closes()
    }

    fn closes(&mut self) -> Result<()> {
        for session in self.run.host.cli.keys().copied().collect::<Vec<_>>() {
            self.run.host.stop_terminal(session)?;
        }
        Ok(())
    }

    /// The host ends and starts again. `between` happens while it is off.
    fn restarts(&mut self, between: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        self.closes()?;
        between(self)?;
        self.run.host = Host::new(Workspace::open(&self.root)?, self.root.clone())?;
        Ok(())
    }

    /// The first agent is done, and nobody has opened the second one yet.
    fn first_is_done(&mut self, id: &str, writer: &Account) -> Result<()> {
        self.takes_its_words(id, writer)?;
        self.does(Command::Pause { id: id.into() })?;
        writer.answers("The form checks each field.")?;
        self.run.until("the answer of the first agent", |run| {
            run.host.plans.store.get(id).unwrap().finished
        })?;
        let mut kept = self.run.host.plans.store.get(id).unwrap().clone();
        kept.plan.paused = false;
        self.run.host.plans.store.put(kept);
        Ok(())
    }

    fn works_while_it_has_access(&mut self) -> Result<()> {
        let id = "a11111111111";
        let writer = self.starts(id)?;
        self.takes_its_words(id, &writer)?;
        self.agent(&self.reviewer.1.clone())?;
        writer.answers("The form checks each field.")?;
        // The host checks all work of devices meanwhile.
        self.run.host.check_device_work();
        self.reviews(id)?;

        // The host was off between the two agents.
        let id = "a22222222222";
        let writer = self.starts(id)?;
        self.first_is_done(id, &writer)?;
        self.agent(&self.reviewer.1.clone())?;
        self.restarts(|_| Ok(()))?;
        self.reviews(id)
    }

    fn stops_after_a_removal(&mut self) -> Result<()> {
        let id = "b11111111111";
        let writer = self.starts(id)?;
        self.takes_its_words(id, &writer)?;
        self.group.remove()?;
        writer.answers("The form checks each field.")?;
        self.later(SETTLED + Duration::from_secs(4));
        let plan = self.run.plan(id);
        assert_eq!((plan.phase, plan.review.session), (Phase::Implement, None));
        assert_eq!(self.agents_run(), 1);
        let words = "Pocket started this plan and can no longer start work here. Resume it to go on yourself.";
        assert_eq!(self.held(id), words);
        assert!(plan.valid());

        // The same phone comes back. Its old goal does not go on by itself.
        self.group.pair()?;
        self.allow()?;
        self.later(SETTLED + Duration::from_secs(1));
        assert_eq!(self.held(id), words);
        assert_eq!(self.agents_run(), 1);
        // It may resume the goal with the right that it has now.
        self.agent(&self.reviewer.1.clone())?;
        self.does(Command::Resume { id: id.into() })?;
        self.reviews(id)
    }

    fn stops_after_a_restart(&mut self) -> Result<()> {
        let id = "b22222222222";
        let writer = self.starts(id)?;
        self.first_is_done(id, &writer)?;
        self.restarts(|phone| phone.group.remove())?;
        self.later(Duration::from_secs(1));
        assert!(self.held(id).starts_with("Pocket started this plan"));
        assert_eq!(self.agents_run(), 0);
        // The owner goes on with it, also without the phone.
        self.agent(&self.reviewer.1.clone())?;
        self.run.ask(Command::Resume { id: id.into() })?;
        let kept = self.run.host.plans.store.get(id).unwrap();
        assert_eq!(kept.by, Some(Starter::Owner));
        self.reviews(id)?;
        self.group.pair()?;
        self.allow()
    }

    /// The agent has not taken its words when the right ends.
    fn keeps_words_that_still_wait(&mut self) -> Result<()> {
        let id = "c11111111111";
        // A busy computer can take longer than the agent to get this far.
        let hold = self.writer.1.join("fixture-hold-prompt");
        fs::write(&hold, b"")?;
        let writer = self.starts(id)?;
        let pid = self.run.pid(id, Role::Implement);
        let device = self.group.device().to_owned();
        self.run.host.request(
            0,
            Action::SetDeviceWorkspace {
                device: device.clone(),
                view: togle_session::WorkspaceView::TaskCreation,
                enabled: false,
            },
        )?;
        assert!(self.held(id).starts_with("Pocket started this plan"));
        // Its right to type here ends too, before the agent is ready.
        self.run.host.request(
            0,
            Action::SetDeviceTerminal {
                device,
                enabled: false,
            },
        )?;
        assert_eq!(writer.got(pid), [""; 0], "Its prompt was not there yet.");
        fs::remove_file(hold)?;
        writer.opens(&self.shared.join("Storefront"))?;
        self.later(Duration::from_secs(4));
        assert_eq!(writer.got(pid), [""; 0]);
        let session = self.run.plan(id).implement.session.unwrap();
        let rows = self.run.host.cli[&session].chat().queued;
        assert!(rows.len() == 1 && rows[0].withheld);

        self.run.ask(Command::Resume { id: id.into() })?;
        self.run.until("the words of the owner's goal", |_| {
            writer.got(pid) == [FIRST_WORDS]
        })?;
        assert_eq!(self.run.plan(id).held, None);
        self.ends(id)?;
        self.allow()
    }

    fn waits_while_nobody_can_tell(&mut self) -> Result<()> {
        let id = "d11111111111";
        let writer = self.starts(id)?;
        self.first_is_done(id, &writer)?;
        self.agent(&self.reviewer.1.clone())?;
        let saved = self.group.breaks()?;
        self.later(Duration::from_secs(1));
        assert!(
            self.held(id)
                .starts_with("Togle can’t check the access of Pocket")
        );
        assert_eq!(self.agents_run(), 1);
        // It goes on without a person, because the phone had access all along.
        self.group.mends(&saved)?;
        self.reviews(id)
    }

    /// Its phone is in the group that another Togle service has here.
    fn waits_for_the_service_of_its_phone(&mut self) -> Result<()> {
        let id = "f11111111111";
        let writer = self.starts(id)?;
        self.first_is_done(id, &writer)?;
        self.agent(&self.reviewer.1.clone())?;
        let old = Group::of_another_service(&self.root)?;
        let mut kept = self.run.host.plans.store.get(id).unwrap().clone();
        kept.by = Some(Starter::Device {
            from: old.connected(|peer| peer.sender())?,
            name: "Old phone".into(),
            right: "right".into(),
        });
        self.run.host.plans.store.put(kept);
        self.later(Duration::from_secs(1));
        assert!(
            self.held(id)
                .starts_with("Togle can’t check the access of Old phone")
        );
        assert_eq!(self.agents_run(), 1);
        // The host asked once and wrote it once. It leaves the goal alone now.
        assert!(self.run.host.plans.apart.contains(id));
        let kept = self.run.host.plans.store.get(id).unwrap().clone();
        assert!(!kept.needs_a_person());
        self.run.host.pause_plans_of_devices();
        self.later(Duration::from_secs(1));
        assert!(self.run.host.plans.store.get(id) == Some(&kept));
        // The owner can still go on with it.
        self.run.ask(Command::Resume { id: id.into() })?;
        self.reviews(id)
    }

    fn asks_about_older_goals(&mut self) -> Result<()> {
        let id = "e11111111111";
        let writer = self.starts(id)?;
        self.first_is_done(id, &writer)?;
        let mut kept = self.run.host.plans.store.get(id).unwrap().clone();
        kept.by = None;
        self.run.host.plans.store.put(kept);
        self.restarts(|_| Ok(()))?;
        self.later(Duration::from_secs(1));
        assert!(
            self.held(id)
                .starts_with("An older Togle started this plan")
        );
        assert_eq!(self.agents_run(), 0);
        self.agent(&self.reviewer.1.clone())?;
        self.run.ask(Command::Resume { id: id.into() })?;
        self.reviews(id)
    }
}

/// Keeps a goal that this phone started, without its agents.
pub(in crate::server) fn starts_a_goal(host: &mut Host, group: &Group, id: &str) -> Result<()> {
    let shared = PathBuf::from(env::var_os("TOGLE_NATIVE_SHARED_FOLDER").unwrap());
    let shared = shared.canonicalize()?;
    let mut kept = kept(id);
    kept.plan.folder = shared.to_str().unwrap().into();
    kept.by = group.connected(|peer| host.starter(&shared, peer))??;
    ensure!(kept.by.is_some(), "The phone may not start work");
    host.plans.store.add(kept)
}

/// Whether the goal waits for a person, because its phone may not go on.
pub(in crate::server) fn waits_for_a_person(host: &Host, id: &str) -> bool {
    host.plans.store.get(id).unwrap().needs_a_person()
}

/// Without any device that could start work, an older goal is the owner's.
#[test]
fn an_older_goal_goes_on_when_no_device_could_start_it() -> Result<()> {
    let home = tempfile::tempdir()?;
    let root = home.path().join("data");
    fs::create_dir(&root)?;
    let mut host = Host::new(Workspace::open(&root)?, root)?;
    host.plans.store.add(kept("first-plan"))?;
    host.tick_plans();
    let kept = host.plans.store.get("first-plan").unwrap();
    assert_eq!(kept.by, Some(Starter::Owner));
    Ok(())
}
