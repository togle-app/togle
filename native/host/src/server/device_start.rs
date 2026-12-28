//! A paired device starts an agent or a plain shell in the folder that it
//! shares with this computer.
use super::{Host, quick_task::paired::Origin};
use crate::reach_setup::{Peer, folders};
use anyhow::{Error, Result, bail, ensure};
use std::path::Path;
use togle_session::{DeviceAgentResult, Provider, Reply, session_title};

const NO_TERMINALS: &str = "This computer doesn’t let this device use terminals.";

impl Host {
    /// Without an agent it starts a plain shell. A shell does all that its
    /// person types, so it takes the right for terminals. Each key asks for
    /// that right again.
    pub(super) fn start_for_device(
        &mut self,
        shared: &Path,
        peer: &Peer<'_>,
        agent: Option<(Provider, String)>,
        folder: &str,
        title: &str,
    ) -> Result<DeviceAgentResult> {
        ensure!(
            agent.is_some() || self.reach_setup.access.terminal(peer.book, peer.pass)?,
            NO_TERMINALS
        );
        let name = session_title(title).map_err(Error::msg)?;
        let place = folders::resolve(shared, folder)?;
        let Some((provider, profile)) = agent else {
            let Reply::Started(shell) = self.start_shell(place, title)? else {
                bail!("The host did not start a terminal");
            };
            return Ok(DeviceAgentResult::Started(shell.id.to_string()));
        };
        let Reply::Started(session) = self.launch_profile(provider, profile, place)? else {
            bail!("The host did not start an agent");
        };
        self.remember_start(shared, peer, &session, Origin::Project);
        let id = session.id.to_string();
        if let Some(name) = name {
            self.name_new(session, name);
        }
        Ok(DeviceAgentResult::Started(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cli::scripted::screen,
        process::Process,
        reach_setup::{
            Caller, Permission, Room, Service,
            standing::fixture::{self, Group},
            while_writing,
        },
        renderer::Renderer,
        server::{Mutex, connected::Paired, table::MutexGuard},
        workspace::Workspace,
    };
    use anyhow::Context;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use flate2::read::DeflateDecoder;
    use serde_json::{Value, json};
    use std::{
        cell::RefCell,
        env, fs,
        io::Read as _,
        path::PathBuf,
        process::Command,
        rc::Rc,
        sync::{Arc, mpsc},
        thread,
        time::{Duration, Instant, SystemTime},
    };
    use togle_native_reach::{CHANGES, LiveRequest, LiveTerminal, Screens, stamp_device_protocol};
    use togle_session::{Action, DeviceAgentRequest, WorkspaceView};

    const NAME: &str =
        "server::device_start::tests::a_shell_from_a_phone_obeys_it_only_while_it_has_the_right";

    #[test]
    fn a_shell_from_a_phone_obeys_it_only_while_it_has_the_right() -> Result<()> {
        if let Some(root) = env::var_os("TOGLE_TEST_DEVICE_START_CHILD") {
            let root = PathBuf::from(root);
            ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
            let mut phone = Phone::new(&root)?;
            starts(&mut phone)?;
            the_host_goes_on_while_it_writes_a_screen(&mut phone)?;
            a_screen_that_is_written_does_not_wait_for_the_host(&mut phone)?;
            a_right_ends_while_a_screen_is_written(&mut phone)?;
            the_host_goes_on_while_a_picture_comes(&mut phone)?;
            a_program_starts_again_while_its_screen_is_written(&mut phone)?;
            letters_come_as_changes(&mut phone)?;
            types(&mut phone)?;
            asks_about_its_output(&mut phone)?;
            return Ok(fs::write(root.join("completed"), b"")?);
        }
        let dir = tempfile::tempdir()?;
        let (root, shared) = (dir.path().join("data"), dir.path().join("Shared"));
        fs::create_dir(&root)?;
        fs::create_dir_all(shared.join("web"))?;
        let mut child = Command::new(env::current_exe()?);
        fixture::surroundings(&mut child, &shared);
        let child = child
            .args(["--exact", NAME, "--nocapture"])
            .env("TOGLE_TEST_DEVICE_START_CHILD", &root)
            .env("TOGLE_NATIVE_DEV_DATA", &root)
            .env("TOGLE_NATIVE_FIND_AGENTS", "0")
            .status()?;
        ensure!(
            child.success() && root.join("completed").exists(),
            "A phone kept or missed a right"
        );
        Ok(())
    }

    struct Phone {
        host: Arc<Mutex<Host>>,
        group: Group,
        shared: PathBuf,
        /// How many requests it sent.
        asked: u64,
    }

    impl Phone {
        fn new(root: &Path) -> Result<Self> {
            let host = Host::new(Workspace::open(root)?, root.to_owned())?;
            let shared = PathBuf::from(env::var_os("TOGLE_NATIVE_SHARED_FOLDER").unwrap());
            let group = Group::new(root)?;
            group.pair()?;
            Ok(Self {
                host: Arc::new(Mutex::new(host)),
                group,
                shared: shared.canonicalize()?,
                asked: 0,
            })
        }

        fn host(&self) -> MutexGuard<'_, Host> {
            self.host.lock().unwrap()
        }

        /// Sends a note as it comes over the secure channel.
        fn sends(&mut self, note: impl FnOnce(u64) -> Value) -> Result<Value> {
            let notes = self.answers(note)?;
            notes.into_iter().next_back().context("No answer")
        }

        fn answers(&mut self, note: impl FnOnce(u64) -> Value) -> Result<Vec<Value>> {
            let answers = self.group.connected(|peer| {
                let mut note = note(peer.now);
                stamp_device_protocol(&mut note);
                let from = Caller {
                    book: peer.book,
                    device: &peer.pass.keys.device,
                    connection: peer.connection,
                };
                Paired::new(&self.host).respond(
                    &crate::reach_setup::SharedFolder::test(&self.shared),
                    &from,
                    note,
                )
            })??;
            answers.saves.wait()?;
            Ok(answers.notes)
        }

        /// What it hears without asking, while the relay is free.
        fn hears(&self) -> Result<Vec<Value>> {
            let news = self.group.connected(|peer| {
                let paired = Paired::new(&self.host);
                paired.news(peer.book, Room::of(34))
            })??;
            Ok(news.notes.into_iter().map(|(_, note)| note).collect())
        }

        fn asks(&mut self, request: &DeviceAgentRequest) -> Result<DeviceAgentResult> {
            self.asked += 1;
            self.repeats(request)
        }

        /// The number of the last request once more, as after a lost answer.
        fn repeats(&mut self, request: &DeviceAgentRequest) -> Result<DeviceAgentResult> {
            let number = format!("{:0>24}", self.asked);
            let answer = self.sends(|at| {
                json!({"kind": "native-agent-setup", "n": number, "at": at, "request": request})
            })?;
            Ok(serde_json::from_value(answer["response"].clone())?)
        }

        fn problem(&mut self, request: &DeviceAgentRequest) -> Result<String> {
            match self.asks(request)? {
                DeviceAgentResult::Error(problem) => Ok(problem),
                other => bail!("{other:?}"),
            }
        }

        fn starts(&mut self, folder: &str, title: &str) -> Result<u64> {
            match self.asks(&shell(folder, title))? {
                DeviceAgentResult::Started(id) => Ok(id.parse()?),
                other => bail!("{other:?}"),
            }
        }

        /// What this computer says about its terminals.
        fn terminals(&mut self) -> Result<Option<bool>> {
            match self.asks(&DeviceAgentRequest::Inventory)? {
                DeviceAgentResult::Setup(setup) => Ok(setup.terminals),
                other => bail!("{other:?}"),
            }
        }

        fn terminal(&mut self, request: Value) -> Result<Value> {
            self.asked += 1;
            let id = format!("{:0>22}", self.asked);
            self.sends(
                |at| json!({"kind": "terminal-request", "id": id, "at": at, "request": request}),
            )
        }

        fn opens(&mut self, shell: u64) -> Result<String> {
            let opened = self.terminal(json!({"op": "open", "task": shell.to_string()}))?;
            let lease = opened["frame"]["lease"].as_str();
            Ok(lease.with_context(|| opened.to_string())?.to_owned())
        }

        fn types(&mut self, lease: &str, words: &str) -> Result<Value> {
            self.terminal(json!({
                "op": "sync", "lease": lease, "from": 0, "sequence": 1, "input": words,
            }))
        }

        fn may_use_terminals(&mut self) -> Result<()> {
            let device = self.group.device().to_owned();
            for right in [Permission::Chat, Permission::Terminal] {
                self.host().reach_setup.set_control(&device, true, right)?;
            }
            Ok(())
        }

        fn shown(&self, shell: u64) -> Result<String> {
            let host = self.host();
            let process = &host.sessions[&shell].process;
            let screen = process.screen(None, 0)?.context("A renderer")?;
            let frame = screen.frame.context("A picture")?;
            Ok(crate::shell::words(&frame.rows.concat()))
        }
    }

    fn shell(folder: &str, title: &str) -> DeviceAgentRequest {
        DeviceAgentRequest::StartShell {
            folder: folder.into(),
            title: title.into(),
        }
    }

    fn starts(phone: &mut Phone) -> Result<()> {
        let device = phone.group.device().to_owned();
        // Nobody shared a project with it.
        let nothing = phone.asks(&shell("web", "Build"))?;
        assert!(matches!(nothing, DeviceAgentResult::Unavailable));
        let project = WorkspaceView::AgentSetup;
        phone
            .host()
            .reach_setup
            .set_project(&device, project, true)?;
        assert_eq!(phone.terminals()?, Some(false));
        assert_eq!(phone.problem(&shell("web", "Build"))?, NO_TERMINALS);
        assert!(phone.host().sessions.is_empty());

        phone.may_use_terminals()?;
        assert_eq!(phone.terminals()?, Some(true));
        for outside in ["..", "../data", "web/../../data", "gone"] {
            let problem = phone.problem(&shell(outside, ""))?;
            assert!(problem.contains("shared"), "{outside}: {problem}");
        }
        let long = "x".repeat(121);
        let agent = DeviceAgentRequest::Start {
            provider: Provider::Claude,
            profile: "personal".into(),
            folder: String::new(),
            title: long.clone(),
        };
        for request in [shell("web", &long), agent] {
            let problem = phone.problem(&request)?;
            assert!(problem.contains("120 characters"), "{problem}");
        }
        assert!(phone.host().sessions.is_empty());
        assert!(phone.host().cli.is_empty());

        let request = shell("web", " Watch\u{202e} the\nbuild ");
        let DeviceAgentResult::Started(id) = phone.asks(&request)? else {
            bail!("No shell");
        };
        let id: u64 = id.parse()?;
        let row = phone.host().sessions[&id].process.session.clone();
        assert_eq!(row.label.as_deref(), Some("Watch the build"));
        assert_eq!(row.folder, phone.shared.join("web"));
        assert!(row.parent.is_none() && !row.agent_item());
        let DeviceAgentResult::Error(again) = phone.repeats(&request)? else {
            bail!("The same request started a shell again");
        };
        assert!(again.contains("already received"), "{again}");
        assert_eq!(phone.host().sessions.len(), 1);
        phone.starts("", "")?;
        assert_eq!(phone.host().sessions.len(), 2);
        Ok(())
    }

    /// The text of a picture, as the phone unpacks it.
    fn text(frame: &Value) -> Result<String> {
        let data = frame["data"].as_str().context("No picture")?;
        if frame["compressed"] != true {
            return Ok(data.into());
        }
        let mut text = String::new();
        DeflateDecoder::new(STANDARD.decode(data)?.as_slice()).read_to_string(&mut text)?;
        Ok(text)
    }

    /// The text of a large screen takes a while. Someone here types meanwhile.
    fn the_host_goes_on_while_it_writes_a_screen(phone: &mut Phone) -> Result<()> {
        if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let shell = phone.starts("web", "Print")?;
        let free = Rc::new(RefCell::new(Vec::new()));
        let (host, seen) = (Arc::clone(&phone.host), Rc::clone(&free));
        let look = move || {
            let host = Arc::clone(&host);
            let (send, came) = mpsc::channel();
            thread::spawn(move || {
                drop(host.lock().unwrap());
                let _ = send.send(());
            });
            let came = came.recv_timeout(Duration::from_secs(10));
            seen.borrow_mut().push(came.is_ok());
        };
        while_writing(look, || -> Result<()> {
            let opened = phone.terminal(json!({
                "op": "open", "task": shell.to_string(), "screenCompression": true,
                "live": true, "attempts": true,
            }))?;
            assert!(!text(&opened["frame"])?.is_empty(), "{opened}");
            let mut last = opened["frame"]["next"].as_u64().context("A screen")?;
            let lease = opened["frame"]["lease"].clone();
            let id = "k".repeat(22);
            let keys = json!({"op": "sync", "lease": lease, "from": last, "sequence": 1,
                "attempt": 0, "input": "echo in-order\r"});
            let answers = phone.answers(
                |at| json!({"kind": "terminal-request", "id": id, "at": at, "request": keys}),
            )?;
            assert!(answers.is_empty(), "{answers:?}");
            let since = Instant::now();
            loop {
                for note in phone.hears()? {
                    let frame = &note["frame"];
                    assert!(frame["rows"].is_null(), "It never asked for changes");
                    let next = frame["next"].as_u64().with_context(|| note.to_string())?;
                    if frame["reset"] != true {
                        // A receipt speaks of the screen that went out before.
                        assert_eq!((next, &frame["data"]), (last, &json!("")), "{note}");
                        continue;
                    }
                    // Nobody confirms them, so the last one can come again.
                    assert!(next >= last, "{note}");
                    last = next;
                    if text(frame)?.contains("in-order") {
                        return Ok(());
                    }
                }
                ensure!(since.elapsed() < Duration::from_secs(20), "No echo");
                thread::sleep(Duration::from_millis(5));
            }
        })?;
        let free = free.borrow();
        assert!(free.len() > 1 && free.iter().all(|free| *free), "{free:?}");
        Ok(())
    }

    /// Someone here keeps the host busy as soon as its text is written.
    fn a_screen_that_is_written_does_not_wait_for_the_host(phone: &mut Phone) -> Result<()> {
        if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let shell = phone.starts("web", "Busy")?;
        let busy = Rc::new(RefCell::new(Vec::new()));
        let (host, keeps) = (Arc::clone(&phone.host), Rc::clone(&busy));
        let look = move || {
            let host = Arc::clone(&host);
            let (has, came) = mpsc::channel();
            let (done, waits) = mpsc::channel::<()>();
            let keeper = thread::spawn(move || {
                let _host = host.lock().unwrap();
                let _ = has.send(());
                // Nobody says anything here. The other end goes away.
                let ends = waits.recv_timeout(Duration::from_secs(10));
                ends == Err(mpsc::RecvTimeoutError::Disconnected)
            });
            came.recv_timeout(Duration::from_secs(10)).unwrap();
            keeps.borrow_mut().push((done, keeper));
        };
        // Lets the host go on. Says for each picture whether it came before.
        let came_first = || -> Vec<bool> {
            let busy = busy.take().into_iter();
            busy.map(|(done, keeper)| {
                drop(done);
                keeper.join().unwrap()
            })
            .collect()
        };
        let open = json!({"op": "open", "task": shell.to_string(), "screenCompression": true,
            "live": true, "attempts": true});
        let opened = while_writing(look.clone(), || phone.terminal(open))?;
        assert_eq!(came_first(), [true]);
        assert!(!text(&opened["frame"])?.is_empty(), "{opened}");

        // The same with a screen that the host sends by itself.
        let id = "b".repeat(22);
        let keys = json!({"op": "sync", "lease": opened["frame"]["lease"], "from": 0,
            "sequence": 1, "attempt": 0, "input": "echo at-once\r"});
        let sent = |at| json!({"kind": "terminal-request", "id": id, "at": at, "request": keys});
        assert!(phone.answers(sent)?.is_empty());
        let since = Instant::now();
        while_writing(look, || -> Result<()> {
            loop {
                let notes = phone.hears()?;
                let first = came_first();
                assert!(first.iter().all(|first| *first), "{notes:?}");
                if notes.iter().any(|note| note["frame"]["reset"] == true) {
                    assert_eq!(first.len(), 1);
                    return Ok(());
                }
                ensure!(since.elapsed() < Duration::from_secs(20), "No echo");
                thread::sleep(Duration::from_millis(5));
            }
        })
    }

    /// The renderer of this terminal, or of this agent, waits for `meanwhile`
    /// before each picture. Says what the program had got by then.
    fn slow(
        phone: &Phone,
        shell: u64,
        agent: Option<Provider>,
        meanwhile: impl Fn(&Mutex<Host>) + Send + 'static,
    ) -> Result<mpsc::Receiver<Vec<u8>>> {
        let (renderer, asked, show) = Renderer::held();
        let mut table = phone.host();
        let state = table.sessions.get_mut(&shell).context("No shell")?;
        let typed = match agent {
            Some(agent) => state.process.as_agent(agent, renderer),
            None => state.process.draws_with(renderer),
        };
        drop(table);
        let host = Arc::clone(&phone.host);
        let (tell, told) = mpsc::channel();
        thread::spawn(move || {
            for () in asked {
                let _ = tell.send(typed.try_iter().flatten().collect());
                meanwhile(&host);
                if show.send(screen("\n❯ words")).is_err() {
                    return;
                }
            }
        });
        Ok(told)
    }

    /// If the host kept its table meanwhile, no picture would come in time.
    fn the_host_goes_on_while_a_picture_comes(phone: &mut Phone) -> Result<()> {
        let shell = phone.starts("web", "Slow")?;
        let told = slow(phone, shell, None, |host| drop(host.lock().unwrap()))?;
        let follow = json!({"op": "open", "task": shell.to_string(), "live": true});
        let opened = phone.terminal(follow)?;
        assert!(text(&opened["frame"])?.contains("words"), "{opened}");
        assert!(told.try_recv()?.is_empty());
        phone.host().sessions[&shell].process.prints(b"more");
        let since = Instant::now();
        let notes = loop {
            let notes = phone.hears()?;
            if told.try_recv().is_ok() {
                break notes;
            }
            ensure!(since.elapsed() < Duration::from_secs(20), "Nobody asked it");
            thread::sleep(Duration::from_millis(5));
        };
        let note = notes.first().context("The picture came too late")?;
        assert!(text(&note["frame"])?.contains("words"), "{note}");

        // An earlier phone asks for each picture.
        let lease = phone.opens(shell)?;
        assert!(told.try_recv()?.is_empty());
        let answer = phone.types(&lease, "dir")?;
        assert!(text(&answer["frame"])?.contains("words"), "{answer}");
        // The host asks for the picture only after the keys went in.
        assert_eq!(told.try_recv()?, b"dir");
        let answer = phone.terminal(json!({"op": "history", "lease": lease, "rows": 3}))?;
        assert!(text(&answer["frame"])?.contains("words"), "{answer}");
        assert!(told.try_recv()?.is_empty());

        // This key goes in because the line of the agent has words in it. The
        // host looks at them first.
        let agent = Some(Provider::Claude);
        let told = slow(phone, shell, agent, |host| drop(host.lock().unwrap()))?;
        let lease = phone.opens(shell)?;
        assert!(told.try_recv()?.is_empty());
        let answer = phone.types(&lease, "\u{4}")?;
        assert_eq!(answer["frame"]["inputNotice"], Value::Null, "{answer}");
        assert_eq!((told.try_recv()?, told.try_recv()?), (vec![], vec![4]));

        // Its right ends while the picture is on its way.
        let device = phone.group.device().to_owned();
        slow(phone, shell, None, move |host| {
            let (device, enabled) = (device.clone(), false);
            let ends = Action::SetDeviceTerminal { device, enabled };
            host.lock().unwrap().request(0, ends).unwrap();
        })?;
        let answer = phone.terminal(json!({"op": "read", "lease": lease, "from": 0}))?;
        assert_eq!(answer["code"], "no-access", "{answer}");
        assert!(answer["frame"].is_null(), "{answer}");
        phone.may_use_terminals()
    }

    /// An agent that goes on has the number that it had before. The phone
    /// followed the earlier one.
    fn a_program_starts_again_while_its_screen_is_written(phone: &mut Phone) -> Result<()> {
        if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let shell = phone.starts("web", "Again")?;
        let opened = phone.terminal(json!({"op": "open", "task": shell.to_string(),
            "screenCompression": true, "live": true, "attempts": true}))?;
        let lease = opened["frame"]["lease"].clone();
        let id = "a".repeat(22);
        let keys = json!({"op": "sync", "lease": lease, "from": 0, "sequence": 1,
            "attempt": 0, "input": "echo earlier\r"});
        let sent = |at| json!({"kind": "terminal-request", "id": id, "at": at, "request": keys});
        assert!(phone.answers(sent)?.is_empty());
        let host = Arc::clone(&phone.host);
        let again = move || {
            let host = Arc::clone(&host);
            let (send, came) = mpsc::channel();
            thread::spawn(move || {
                let mut host = host.lock().unwrap();
                let session = host.sessions[&shell].process.session.clone();
                let next = Process::pretended(session, SystemTime::now());
                let _ = send.send(host.insert(next).is_ok());
            });
            assert_eq!(came.recv_timeout(Duration::from_secs(10)), Ok(true));
        };
        let since = Instant::now();
        let told = while_writing(again, || -> Result<Value> {
            loop {
                for note in phone.hears()? {
                    if !note["error"].is_null() {
                        return Ok(note);
                    }
                    assert!(note["frame"]["reset"] != true, "{note}");
                }
                ensure!(since.elapsed() < Duration::from_secs(20), "No echo");
                thread::sleep(Duration::from_millis(5));
            }
        })?;
        // It still has the right, so it can open the new one. It may hear once
        // more that the earlier one is over.
        assert_eq!((&told["lease"], &told["code"]), (&lease, &Value::Null));
        let mut notes = phone.hears()?;
        notes.push(told);
        for note in notes {
            assert!(note["lease"] == lease && note["frame"].is_null(), "{note}");
        }
        Ok(())
    }

    /// What a phone of this version shows of one terminal.
    struct Viewer {
        live: LiveTerminal,
        shows: String,
        /// How many screens came whole, and how many as what changed.
        whole: usize,
        changes: usize,
    }

    impl Viewer {
        fn open(phone: &mut Phone, shell: u64) -> Result<Self> {
            let opened = phone.terminal(json!({
                "op": "open", "task": shell.to_string(), "screenCompression": true,
                "live": true, "attempts": true, "changes": CHANGES,
            }))?;
            let frame = &opened["frame"];
            assert_eq!(frame["changes"], CHANGES, "{opened}");
            let lease = frame["lease"].as_str().context("A lease")?;
            let seen = frame["next"].as_u64().context("A screen")?;
            let (first, screens) = Screens::opened(frame)?;
            let live = LiveTerminal::new(lease.to_owned(), seen, true, Instant::now());
            Ok(Self {
                live: live.with_screens(screens),
                shows: text(&first)?,
                whole: 0,
                changes: 0,
            })
        }

        /// Says what is due and takes what comes.
        fn turn(&mut self, phone: &mut Phone) -> Result<()> {
            let mut notes = Vec::new();
            while let Some(LiveRequest { id, request }) = self.live.due(Instant::now())? {
                notes.extend(phone.answers(|at| {
                    json!({"kind": "terminal-request", "id": id, "at": at,
                        "request": request})
                })?);
            }
            notes.extend(phone.hears()?);
            for note in notes {
                ensure!(note["error"].is_null(), "{note}");
                if let Some(id) = note["id"].as_str() {
                    self.live.answers(id);
                }
                let now = Instant::now();
                let frame = self.live.rebuilt(&note["frame"], now);
                let frame = frame.context("A late screen")?;
                let new = frame["reset"] == true;
                let sent = &note["frame"];
                assert_eq!(new, sent["reset"] == true, "A change did not fit: {note}");
                let number = frame["next"].as_u64().filter(|_| new);
                self.live.came(number, frame["sequence"].as_u64(), now);
                if new {
                    self.shows = text(&frame)?;
                    match sent["rows"]["base"].is_null() {
                        true => self.whole += 1,
                        false => self.changes += 1,
                    }
                }
            }
            self.live.check(Instant::now())
        }

        fn until(&mut self, phone: &mut Phone, shows: impl Fn(&Self) -> bool) -> Result<()> {
            let since = Instant::now();
            while !shows(self) {
                let waits = since.elapsed() < Duration::from_secs(20);
                ensure!(waits, "It still shows {:?}", self.shows);
                self.turn(phone)?;
                thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        }
    }

    /// A phone of this version and an earlier one see the same screen.
    fn letters_come_as_changes(phone: &mut Phone) -> Result<()> {
        if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let shell = phone.starts("web", "Letters")?;
        let mut viewer = Viewer::open(phone, shell)?;
        // A short prompt, so no word goes on in the next row.
        assert!(viewer.live.type_keys("cd /\r"));
        for line in ["done-1-", "done-2-"] {
            let words = format!("echo {line}{}\r", "y".repeat(50));
            assert!(viewer.live.type_keys(&words));
            // The answer begins its row. The command stands after a prompt.
            let answer = format!(";1H{line}");
            viewer.until(phone, |viewer| viewer.shows.contains(&answer))?;
        }
        let word = "quick-fox";
        viewer.changes = 0;
        for end in 1..=word.len() {
            assert!(viewer.live.type_keys(&word[end - 1..end]));
            viewer.until(phone, |viewer| viewer.shows.contains(&word[..end]))?;
        }
        assert!(viewer.changes >= word.len() / 2, "{}", viewer.changes);

        // It can ask for all rows at any time.
        viewer.whole = 0;
        let (lease, from) = (viewer.live.lease().to_owned(), viewer.live.seen());
        let ask = json!({"op": "keep", "lease": lease, "from": from, "whole": true});
        phone.terminal(ask)?;
        viewer.until(phone, |viewer| viewer.whole > 0)?;
        assert!(viewer.shows.contains(word));

        // What version 5506ef3b of the phone asks.
        let earlier = json!({"attempts": true, "live": true, "op": "open",
            "screenCompression": true, "size": {"cols": 80, "rows": 24},
            "task": shell.to_string()});
        let opened = phone.terminal(earlier)?;
        let frame = &opened["frame"];
        assert!(frame["changes"].is_null() && frame["rows"].is_null());
        assert_eq!(text(frame)?, viewer.shows);
        Ok(())
    }

    /// The picture was taken while the phone still had the right to see it.
    fn a_right_ends_while_a_screen_is_written(phone: &mut Phone) -> Result<()> {
        if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let shell = phone.starts("web", "Secret")?;
        let (host, device) = (Arc::clone(&phone.host), phone.group.device().to_owned());
        let ends = move || {
            let (host, device) = (Arc::clone(&host), device.clone());
            let (send, came) = mpsc::channel();
            thread::spawn(move || {
                let enabled = false;
                let ends = Action::SetDeviceTerminal { device, enabled };
                let _ = send.send(host.lock().unwrap().request(0, ends).is_ok());
            });
            assert_eq!(came.recv_timeout(Duration::from_secs(10)), Ok(true));
        };
        let open = json!({"op": "open", "task": shell.to_string(), "screenCompression": true,
            "live": true, "attempts": true});
        let opened = while_writing(ends.clone(), || phone.terminal(open.clone()))?;
        assert_eq!(opened["code"], "no-access", "{opened}");
        assert!(opened["frame"].is_null(), "{opened}");
        assert!(phone.hears()?.is_empty());

        // The same with a screen that the host sends by itself.
        phone.may_use_terminals()?;
        let opened = phone.terminal(open)?;
        let lease = opened["frame"]["lease"].clone();
        let id = "s".repeat(22);
        let keys = json!({"op": "sync", "lease": lease, "from": 0, "sequence": 1,
            "attempt": 0, "input": "echo hidden\r"});
        let sent = |at| json!({"kind": "terminal-request", "id": id, "at": at, "request": keys});
        assert!(phone.answers(sent)?.is_empty());
        let since = Instant::now();
        let told = while_writing(ends, || -> Result<Value> {
            loop {
                for note in phone.hears()? {
                    if !note["error"].is_null() {
                        return Ok(note);
                    }
                    assert!(note["frame"]["reset"] != true, "{note}");
                }
                ensure!(since.elapsed() < Duration::from_secs(20), "No echo");
                thread::sleep(Duration::from_millis(5));
            }
        })?;
        assert_eq!(
            (&told["lease"], &told["code"]),
            (&lease, &json!("no-access"))
        );
        assert!(
            told["frame"].is_null() && phone.hears()?.is_empty(),
            "{told}"
        );
        phone.may_use_terminals()
    }

    fn types(phone: &mut Phone) -> Result<()> {
        if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let device = phone.group.device().to_owned();
        let shell = phone.starts("web", "Watch the build")?;
        let refused = |answer: &Value| answer["error"].is_string() && answer["frame"].is_null();

        // The right ends between the start and the first key.
        let lease = phone.opens(shell)?;
        let ends = Action::SetDeviceTerminal {
            device: device.clone(),
            enabled: false,
        };
        phone.host().request(0, ends)?;
        let late = phone.types(&lease, "echo too-late-1\r")?;
        assert!(refused(&late) && late["code"] == "no-access", "{late}");
        let open = phone.terminal(json!({"op": "open", "task": shell.to_string()}))?;
        assert!(refused(&open), "{open}");
        // With the right again, the view from before is still over.
        phone.may_use_terminals()?;
        let late = phone.types(&lease, "echo too-late-2\r")?;
        assert!(refused(&late), "{late}");

        // Another computer takes the phone out of the group, and it comes back.
        let lease = phone.opens(shell)?;
        phone.group.remove()?;
        phone.host().device_access_changed(&device);
        assert!(phone.types(&lease, "echo too-late-3\r").is_err());
        phone.group.pair()?;
        let late = phone.types(&lease, "echo too-late-4\r")?;
        assert!(refused(&late) && late["code"] == "no-access", "{late}");
        phone.may_use_terminals()?;
        let late = phone.types(&lease, "echo too-late-5\r")?;
        assert!(refused(&late), "{late}");

        let lease = phone.opens(shell)?;
        let typed = phone.types(&lease, "echo in-time\r")?;
        assert!(!refused(&typed), "{typed}");
        let since = Instant::now();
        while !phone.shown(shell)?.contains("in-time") {
            ensure!(since.elapsed() < Duration::from_secs(60), "No echo");
            thread::sleep(Duration::from_millis(100));
        }
        let shown = phone.shown(shell)?;
        assert!(!shown.contains("too-late"), "{shown}");
        Ok(())
    }

    fn asks_about_its_output(phone: &mut Phone) -> Result<()> {
        if env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let device = phone.group.device().to_owned();
        // It was paired again since it got the right to the projects.
        let project = WorkspaceView::AgentSetup;
        let gone = phone.asks(&shell("web", "Server"))?;
        assert!(matches!(gone, DeviceAgentResult::Unavailable));
        phone
            .host()
            .reach_setup
            .set_project(&device, project, true)?;
        let shell = phone.starts("web", "Server")?;
        let opened = phone.terminal(json!({"op": "open", "task": shell.to_string()}))?;
        assert_eq!(opened["frame"]["shellHelp"], true, "{opened}");
        let lease = opened["frame"]["lease"].as_str().context("A lease")?;
        let lease = lease.to_owned();
        let about = |lease: &str, ask: Value| json!({"op": "shell", "lease": lease, "ask": ask});
        // Words that come before the prompt stand on a line without one, and
        // nobody can tell that they are a command.
        let since = Instant::now();
        while !phone
            .shown(shell)?
            .trim_end()
            .ends_with(['>', '$', '#', '%'])
        {
            ensure!(since.elapsed() < Duration::from_secs(60), "No prompt");
            thread::sleep(Duration::from_millis(100));
        }
        phone.types(&lease, "echo one-two\r")?;
        let since = Instant::now();
        let output = loop {
            let said = phone.terminal(about(&lease, json!("output")))?;
            let output = said["shell"]["output"].clone();
            let lines = output["lines"].as_array();
            if lines.is_some_and(|lines| lines.contains(&json!("one-two"))) {
                break output;
            }
            ensure!(since.elapsed() < Duration::from_secs(60), "{said}");
            thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(output["command"], "echo one-two");
        let port = phone.terminal(about(&lease, json!("port")))?;
        assert_eq!(port["shell"], json!({"port": null}), "{port}");
        // No command there failed, so nothing goes into the prompt.
        let free = json!({"free": {"number": 1, "port": 3001}});
        for (lease, ask) in [
            (lease.as_str(), free.clone()),
            (lease.as_str(), json!("everything")),
            ("aaaaaaaaaaaaaaaaaaaaaa", json!("output")),
        ] {
            let said = phone.terminal(about(lease, ask))?;
            assert!(
                said["error"].is_string() && said["shell"].is_null(),
                "{said}"
            );
        }

        // The right ends while the terminal is open.
        let ends = Action::SetDeviceTerminal {
            device,
            enabled: false,
        };
        phone.host().request(0, ends)?;
        for ask in [json!("output"), json!("port"), free] {
            let said = phone.terminal(about(&lease, ask))?;
            assert!(
                said["code"] == "no-access" && said["shell"].is_null(),
                "{said}"
            );
        }
        phone.may_use_terminals()?;
        let said = phone.terminal(about(&lease, json!("output")))?;
        assert!(
            said["error"].is_string() && said["shell"].is_null(),
            "{said}"
        );
        Ok(())
    }
}
