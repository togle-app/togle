//! Opening a split always creates a regular shell in the root session's
//! project. The layout may nest splits visually. Ownership is one level deep.
use super::{Host, MAX_SPLITS, Reply, Result, project_shell};

impl Host {
    /// A shell of its own. Its number belongs to another one after a restart
    /// of the host, so its title goes with the process.
    pub(super) fn start_shell(&mut self, folder: std::path::PathBuf, title: &str) -> Result<Reply> {
        let title = togle_session::session_title(title).map_err(anyhow::Error::msg)?;
        let (program, args) = project_shell();
        self.start(program, args, folder, None, title)
    }

    // The copied Hand back command identifies a live CLI, never a shell,
    // profile name, project, or the next process to resume a conversation.
    pub(super) fn claimable(
        &mut self,
        session: u64,
        client: u64,
        agent_pid: Option<u32>,
    ) -> Result<&mut super::SessionState> {
        self.ensure_job_idle(session)?;
        let state = self.session(session)?;
        anyhow::ensure!(!state.process.ended(), "Session ended");
        if let Some(pid) = agent_pid {
            let row = &state.process.session;
            anyhow::ensure!(
                row.pid == pid && (row.agent_item() || row.account_agent) && row.cli.is_some(),
                "The agent terminal changed. Choose Hand back again."
            );
            anyhow::ensure!(
                !state.entry.hold().has_other_local_viewer(client),
                "Another client holds input"
            );
        }
        Ok(state)
    }

    pub(super) fn acquire(
        &mut self,
        session: u64,
        client: u64,
        agent_pid: Option<u32>,
    ) -> Result<Reply> {
        let state = self.claimable(session, client, agent_pid)?;
        let next_input = state.entry.hold().take(client)?;
        Ok(Reply::Acquired { next_input })
    }

    pub(super) fn open_shell(&mut self, parent: u64) -> Result<Reply> {
        let folder = {
            let state = self.session(parent)?;
            anyhow::ensure!(
                state.process.session.parent.is_none(),
                "Open a shell from the primary pane"
            );
            anyhow::ensure!(!state.process.ended(), "The primary session ended");
            anyhow::ensure!(
                !state.process.session.sign_in,
                "Finish sign-in before opening a project shell"
            );
            anyhow::ensure!(
                state.process.session.background_job.is_none(),
                "Choose an interactive agent"
            );
            state.process.session.folder.clone()
        };
        let open = self
            .sessions
            .values()
            .filter(|s| s.process.session.parent == Some(parent) && !s.process.ended())
            .map(|s| s.process.session.label.as_deref())
            .collect::<Vec<_>>();
        anyhow::ensure!(
            open.len() < MAX_SPLITS,
            "Close a shell pane before opening another"
        );
        // The label belongs to the process. A sibling closing or another
        // client reconnecting must not renumber a running terminal.
        let label = (2..=togle_session::MAX_TERMINAL_PANES)
            .map(|n| format!("Terminal {n}"))
            .find(|label| !open.contains(&Some(label.as_str())))
            .ok_or_else(|| anyhow::anyhow!("No terminal slot is available"))?;
        let (program, args) = project_shell();
        self.start(program, args, folder, Some(parent), Some(label))
    }
}

#[cfg(feature = "reach-setup")]
impl Host {
    pub(super) fn paired_terminal(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &crate::reach_setup::Peer<'_>,
        mut note: serde_json::Value,
        input: bool,
        yolo: bool,
        agent_usage: bool,
    ) -> Result<crate::reach_setup::Unsent> {
        let change = if input && note["request"]["op"] == "change-pane" {
            let result = self
                .device_terminals
                .edit(&self.sessions, folder, peer, &note)
                .and_then(|edit| self.apply_edit(edit));
            // Return an ordinary screen and the current list even if the edit
            // raced another view. Closing the viewed pane uses pane-closed.
            note["request"]["op"] = serde_json::json!("keep");
            Some(result)
        } else {
            None
        };
        let access = crate::reach_setup::TerminalAccess {
            input,
            yolo,
            agent_usage,
            agents: &self.cli,
        };
        let mut replies =
            self.device_terminals
                .request(&self.sessions, folder, peer, &access, note)?;
        if let Some(change) = change
            && let Some(frame) = replies.frame()
        {
            match change {
                Ok(Some(id)) => frame["addedPane"] = serde_json::json!(id),
                Ok(None) => {}
                Err(error) => {
                    frame["paneError"] =
                        serde_json::json!(crate::reach_setup::redacted(&error.to_string(), 180));
                }
            }
        }
        Ok(replies)
    }

    fn apply_edit(&mut self, edit: crate::reach_setup::PaneEdit) -> Result<Option<String>> {
        use crate::reach_setup::PaneEdit;
        match edit {
            PaneEdit::Add(parent) => match self.open_shell(parent)? {
                Reply::Started(shell) => {
                    let key = self
                        .sessions
                        .get(&shell.id)
                        .and_then(|state| state.pane_key.clone())
                        .ok_or_else(|| {
                            anyhow::anyhow!("The extra terminal is no longer available")
                        })?;
                    Ok(Some(key))
                }
                _ => anyhow::bail!("The extra terminal did not open"),
            },
            PaneEdit::Close(id) => {
                self.stop_terminal(id)?;
                Ok(None)
            }
        }
    }
}

#[cfg(all(test, feature = "reach-setup"))]
mod tests {
    use super::*;
    use crate::{
        cli::scripted::screen,
        process::Process,
        reach_setup::{Peer, Room, TerminalAccess, Terminals, View},
        renderer::Renderer,
        workspace::Workspace,
    };
    use anyhow::Context;
    use serde_json::{Value, json};
    use std::{
        path::PathBuf,
        sync::{Arc, Mutex, mpsc},
        thread,
        time::{Duration, Instant},
    };
    use togle_native_reach::{
        Candidate, DeviceKind, GroupDraft, Identity, JoinedDevice, LiveRequest, LiveTerminal,
    };
    use togle_session::Provider;

    const AT: u64 = 1_800_000_000_000;
    /// A screen that is due goes out by then. Without one the host looks at a
    /// terminal once a second.
    const SOON: Duration = Duration::from_millis(200);

    /// A shell on this computer that a paired phone follows. The test is the
    /// relay between them.
    struct Followed {
        host: Host,
        folder: PathBuf,
        book: JoinedDevice,
        phone: String,
        _root: tempfile::TempDir,
    }

    impl Followed {
        fn new() -> Result<Self> {
            Self::paired(DeviceKind::Phone)
        }

        fn paired(kind: DeviceKind) -> Result<Self> {
            let root = tempfile::tempdir()?;
            let mut host = Host::new(Workspace::open(root.path())?, root.path().to_owned())?;
            let folder = std::env::temp_dir().canonicalize()?;
            host.insert(Self::shell(7)?)?;
            let (manager, mut book) = GroupDraft::new("scope", "account", "Desk")?.preview(AT)?;
            let phone = Candidate {
                keys: Identity::generate()?.public_keys(),
                kind,
                name: "Pocket".into(),
                presence: None,
            };
            let device = phone.keys.device.clone();
            book.roster.add_approved(&manager, phone, AT)?;
            Ok(Self {
                host,
                folder,
                book,
                phone: device,
                _root: root,
            })
        }

        fn shell(id: u64) -> Result<Process> {
            #[cfg(windows)]
            let (program, args) = {
                let root = std::env::var_os("SystemRoot").context("Windows folder")?;
                let program = PathBuf::from(root).join("System32/cmd.exe");
                (program, vec!["/D".into(), "/Q".into()])
            };
            #[cfg(unix)]
            let (program, args) = ("/bin/sh".into(), Vec::new());
            Process::spawn(id, program, args, std::env::temp_dir())
        }

        /// The same with renderers, and with another terminal that this phone
        /// follows.
        fn two(first: Renderer, second: Renderer) -> Result<(Self, [Typed; 2])> {
            let mut shell = Self::new()?;
            let mut other = Self::shell(8)?;
            let typed = other.draws_with(second);
            shell.host.insert(other)?;
            let state = shell.host.sessions.get_mut(&7).context("No shell")?;
            let typed = [state.process.draws_with(first), typed];
            shell.as_phone(|host, peer| host.device_terminals.follow(peer, 8, true))?;
            Ok((shell, typed))
        }

        /// One round of what the phone hears without asking. The lease of the
        /// terminal 7 ends with this number.
        fn hears(&mut self) -> Result<Vec<Value>> {
            let folder = self.folder.clone();
            let room = Room {
                keys: 8,
                rest: 8,
                apart: Duration::ZERO,
            };
            let said = self.as_phone(|host, peer| {
                let terminals = &mut host.device_terminals;
                let mut asked = terminals.asks(&host.sessions, Instant::now(), room);
                let until = Instant::now() + Duration::from_millis(20);
                for coming in asked.values_mut() {
                    coming.here(until);
                }
                let access = TerminalAccess {
                    input: true,
                    yolo: false,
                    agent_usage: false,
                    agents: &host.cli,
                };
                let say = |terminals: &mut Terminals, _: &View, id: &str| {
                    let coming = asked.remove(id);
                    terminals.news(
                        &host.sessions,
                        &crate::reach_setup::SharedFolder::test(&folder),
                        peer,
                        &access,
                        id,
                        coming,
                    )
                };
                terminals.speak(Instant::now(), room, say)
            })?;
            let notes = said
                .into_iter()
                .flat_map(|(_, note)| note.written().notes());
            Ok(notes.collect())
        }

        /// Goes on until the phone hears of this terminal.
        fn hears_of(&mut self, session: u64) -> Result<Value> {
            let since = Instant::now();
            while since.elapsed() < Duration::from_secs(20) {
                let notes = self.hears()?;
                let mut of = notes.into_iter().filter(|note| comes_from(note, session));
                if let Some(note) = of.next() {
                    return Ok(note);
                }
                thread::sleep(Duration::from_millis(2));
            }
            anyhow::bail!("It never heard of {session}")
        }

        /// So many letters are on the next picture of the terminal 7.
        fn shown(&mut self) -> Result<u64> {
            loop {
                if let Some(taken) = self.hears_of(7)?["frame"]["taken"].as_u64() {
                    return Ok(taken);
                }
            }
        }

        fn as_phone<T>(&mut self, run: impl FnOnce(&mut Host, &Peer<'_>) -> T) -> Result<T> {
            let pass = self.book.roster.trusted(&self.phone, AT);
            let peer = Peer {
                book: &self.book.roster,
                pass: pass.context("No phone")?,
                now: AT,
                connection: "test",
            };
            Ok(run(&mut self.host, &peer))
        }

        fn follow(&mut self, attempts: bool) -> Result<String> {
            self.as_phone(|host, peer| host.device_terminals.follow(peer, 7, attempts))
        }

        /// Hands this request over. Nothing comes back for keys that went in.
        fn hands(&mut self, sent: &LiveRequest) -> Result<Option<Value>> {
            let folder = self.folder.clone();
            let note = json!({"id": sent.id, "at": AT, "request": sent.request});
            let written = self
                .as_phone(|host, peer| {
                    host.paired_terminal(
                        &crate::reach_setup::SharedFolder::test(&folder),
                        peer,
                        note,
                        true,
                        false,
                        false,
                    )
                })??
                .written();
            assert!(!written.ends());
            let answers = written.notes();
            assert!(answers.len() < 2);
            Ok(answers.into_iter().next())
        }

        /// Someone at this computer takes the terminal, or lets go of it.
        fn taken(&self, owner: Option<u64>) {
            let mut hold = self.host.sessions[&7].entry.hold();
            match owner {
                Some(client) => {
                    let _ = hold.take(client);
                }
                None => {
                    let _ = hold.release(1);
                }
            }
        }
    }

    type Typed = mpsc::Receiver<Vec<u8>>;

    fn comes_from(note: &Value, session: u64) -> bool {
        let lease = note["frame"]["lease"].as_str().unwrap_or_default();
        lease.ends_with(&session.to_string())
    }

    fn shows(words: &str) -> Renderer {
        Renderer::drawn(Arc::new(Mutex::new(screen(words))))
    }

    #[test]
    fn a_picture_that_takes_long_holds_up_no_other_terminal() -> Result<()> {
        let (renderer, asked, show) = Renderer::held();
        let (mut shell, _typed) = Followed::two(renderer, shows("\nwords"))?;
        shell.follow(true)?;
        // The other one has its turn several times while the picture is due.
        for turn in 0..5 {
            if turn > 0 {
                shell.host.sessions[&8].process.prints(b"more");
            }
            let note = shell.hears_of(8)?;
            assert_eq!(note["frame"]["reset"], true, "{note}");
        }
        // It is asked only once, and it draws more in the meantime.
        assert_eq!(asked.try_iter().count(), 1);
        shell.host.sessions[&7].process.prints(b"more");
        show.send(screen("\nlate"))?;
        let note = shell.hears_of(7)?;
        assert_eq!(note["frame"]["reset"], true, "{note}");
        // The program does not say once more that it drew.
        let now = Instant::now();
        let (_, rest) = shell.host.device_terminals.due(now);
        assert!(rest.context("Nothing to say")? <= now + SOON);
        Ok(())
    }

    #[test]
    fn keys_that_wait_for_the_program_are_looked_at_beside_the_table() -> Result<()> {
        let (renderer, asked, show) = Renderer::held();
        let mut shell = Followed::new()?;
        let state = shell.host.sessions.get_mut(&7).context("No shell")?;
        let typed = state.process.as_agent(Provider::Claude, renderer);
        while state.process.send(b"x".to_vec()).is_ok() {}
        // The keys of the phone find no room, and it waits for a word.
        state.process.prints(b"more");
        let lease = shell.follow(true)?;
        let mut phone = LiveTerminal::new(lease.clone(), 1, true, Instant::now());
        for words in ["di", "r\r"] {
            let keys = types(&mut phone, words)?;
            assert_eq!(shell.hands(&keys)?, None);
            let terminals = &mut shell.host.device_terminals;
            terminals.keep_keys(&lease, Duration::from_secs(20));
        }
        assert!(typed.try_iter().all(|key| key == b"x"));
        let since = Instant::now();
        let keys = loop {
            let notes = shell.hears()?;
            assert!(notes.iter().all(|note| note["code"].is_null()), "{notes:?}");
            // It comes only after a round, so nobody waits in one for it.
            let open = asked.try_iter().count();
            if let Ok(keys) = typed.try_recv() {
                assert_eq!(open, 0, "The host waited for a picture");
                break keys;
            }
            (0..open).try_for_each(|_| show.send(screen("\n❯ ")))?;
            assert!(since.elapsed() < Duration::from_secs(20), "They wait on");
        };
        assert_eq!(keys, b"dir\r");
        Ok(())
    }

    #[test]
    fn a_picture_that_comes_before_the_next_try_of_the_keys_lets_them_in() -> Result<()> {
        let (renderer, asked, show) = Renderer::held();
        let mut shell = Followed::new()?;
        let state = shell.host.sessions.get_mut(&7).context("No shell")?;
        let typed = state.process.as_agent(Provider::Claude, renderer);
        while state.process.send(b"x".to_vec()).is_ok() {}
        state.process.prints(b"more");
        let lease = shell.follow(true)?;
        let mut phone = LiveTerminal::new(lease.clone(), 1, true, Instant::now());
        // In one go the Enter would ask for its own look at once.
        for words in ["di", "r\r"] {
            let keys = types(&mut phone, words)?;
            assert_eq!(shell.hands(&keys)?, None);
            let terminals = &mut shell.host.device_terminals;
            terminals.keep_keys(&lease, Duration::from_secs(60));
        }
        assert!(typed.try_iter().all(|key| key == b"x"));
        let shows = |count| (0..count).try_for_each(|_| show.send(screen("\n❯ ")));
        let since = Instant::now();
        loop {
            shell.hears()?;
            let open = asked.try_iter().count();
            let waits = shell.host.device_terminals.put_off_keys(&lease);
            shows(open)?;
            if waits {
                break;
            }
            anyhow::ensure!(since.elapsed() < Duration::from_secs(10), "Nobody looks");
        }
        let keys = loop {
            thread::sleep(Duration::from_millis(2));
            shell.hears()?;
            if let Ok(keys) = typed.try_recv() {
                break keys;
            }
            shows(asked.try_iter().count())?;
            anyhow::ensure!(
                since.elapsed() < Duration::from_secs(10),
                "The look got lost"
            );
        };
        assert_eq!(keys, b"dir\r");
        Ok(())
    }

    #[test]
    fn a_picture_says_nothing_about_the_keys_that_came_after_it() -> Result<()> {
        let (renderer, asked, show) = Renderer::held();
        let (mut shell, _typed) = Followed::two(renderer, Renderer::unchanged())?;
        let lease = shell.follow(true)?;
        while asked.try_recv().is_err() {
            shell.hears()?;
            thread::sleep(Duration::from_millis(2));
        }
        let mut phone = LiveTerminal::new(lease, 1, true, Instant::now());
        let keys = types(&mut phone, "dir")?;
        assert_eq!(shell.hands(&keys)?, None);
        // The program has shown them long ago when the picture comes.
        thread::sleep(Duration::from_millis(120));
        show.send(screen("\nearlier"))?;
        show.send(screen("\ndir"))?;
        assert_eq!(shell.shown()?, 0);
        // It went out in a later round, and still counts as an echo of now.
        assert!(shell.host.device_terminals.echoed());
        assert_eq!(shell.shown()?, 3);
        Ok(())
    }

    #[test]
    fn a_terminal_that_shows_nothing_new_uses_no_turn() -> Result<()> {
        let (mut shell, _typed) = Followed::two(Renderer::unchanged(), shows("\nwords"))?;
        let lease = shell.follow(true)?;
        // The first word says what else belongs to a terminal.
        let since = Instant::now();
        let mut heard = [false; 2];
        while heard != [true; 2] {
            for note in shell.hears()? {
                heard[0] |= comes_from(&note, 7);
                heard[1] |= comes_from(&note, 8) && note["frame"]["reset"] == true;
            }
            assert!(since.elapsed() < Duration::from_secs(20), "{heard:?}");
        }
        let until = Instant::now() + SOON;
        while Instant::now() < until {
            shell.host.sessions[&7].process.prints(b"same");
            let notes = shell.hears()?;
            assert!(!notes.iter().any(|note| comes_from(note, 7)), "{notes:?}");
            thread::sleep(Duration::from_millis(2));
        }
        // Someone who types hears that the program has the keys. A picture that
        // was due before says first that it does not show them yet.
        let mut phone = LiveTerminal::new(lease, 1, true, Instant::now());
        let keys = types(&mut phone, "dir")?;
        assert_eq!(shell.hands(&keys)?, None);
        let taken = match shell.shown()? {
            0 => shell.shown()?,
            taken => taken,
        };
        assert_eq!(taken, 3);
        Ok(())
    }

    fn types(phone: &mut LiveTerminal, words: &str) -> Result<LiveRequest> {
        assert!(phone.type_keys(words));
        phone.due(Instant::now())?.context("No keys went out")
    }

    #[test]
    fn a_paired_view_only_takes_the_grid_when_its_computer_types() -> Result<()> {
        use togle_session::Action;

        for kind in [DeviceKind::Computer, DeviceKind::Phone] {
            let mut shell = Followed::paired(kind)?;
            let state = shell.host.sessions.get_mut(&7).context("No shell")?;
            let typed = state.process.draws_with(shows("\nready"));
            let process = &state.process;
            // A pending picture records the program and the actual PTY grid
            // at the time of the request, independent of the test renderer.
            process.resize(145, 50)?;
            let remote = process.pictures().ask(None, 0);
            process.resize(95, 24)?;
            state.entry.hold().set_local_grid(1, (95, 24));
            let local = process.pictures().ask(None, 0);
            let first = process.pictures().ask(None, 0);
            shell.host.device_terminals.ready(Some(first));
            let open = LiveRequest {
                id: "o".repeat(22),
                request: json!({"op":"open","live":true,"attempts":true,"task":"7",
                    "size":{"cols":145,"rows":50}}),
            };
            let opened = match shell.hands(&open)? {
                Some(reply) if reply["frame"]["lease"].is_string() => reply,
                Some(_) if kind == DeviceKind::Computer => {
                    // Opening a paired computer resized the PTY before snapshotting, so the
                    // stale 95x24 frame is rejected and a fresh 145x50 frame is served.
                    let sized = shell.host.sessions[&7].process.pictures().ask(None, 0);
                    shell.host.device_terminals.ready(Some(sized));
                    shell.hands(&open)?.context("Open reply after resize")?
                }
                other => anyhow::bail!("Unexpected open reply: {other:?}"),
            };
            let lease = opened["frame"]["lease"].as_str().context("Lease")?;
            let active = if kind == DeviceKind::Computer {
                &remote
            } else {
                &local
            };
            // Computers open immediately at their final grid; phones never resize the PTY.
            assert!(active.shows(&shell.host.sessions[&7].process));
            let keep = LiveRequest {
                id: "k".repeat(22),
                request: json!({"op":"keep","lease":lease,"from":0,
                    "size":{"cols":145,"rows":50}}),
            };
            shell.hands(&keep)?;
            assert!(active.shows(&shell.host.sessions[&7].process));
            let mut viewer = LiveTerminal::new(lease.to_owned(), 0, true, Instant::now());
            for input in ["\x1b[A", "\x1b[<64;3;4M", "\x1b[Ma%*", "\x1bOB"] {
                let mut scroll = types(&mut viewer, input)?;
                scroll.request["size"] = keep.request["size"].clone();
                assert_eq!(shell.hands(&scroll)?, None);
                assert_eq!(typed.try_recv()?, input.as_bytes());
                assert!(active.shows(&shell.host.sessions[&7].process));
            }
            shell.taken(Some(1));
            let mut also_typed = types(&mut viewer, "x")?;
            also_typed.request["size"] = keep.request["size"].clone();
            assert_eq!(shell.hands(&also_typed)?, None);
            assert_eq!(typed.try_recv()?, b"x");
            assert!(active.shows(&shell.host.sessions[&7].process));
            // Registering a smaller local desktop grid never shrinks below the sticky paired grid.
            let local_size = |force| Action::Resize {
                session: 7,
                cols: 95,
                rows: 24,
                force,
            };
            shell.host.request(1, local_size(false))?;
            assert!(active.shows(&shell.host.sessions[&7].process));
            shell.taken(None);
            let write = types(&mut viewer, "a")?;
            assert_eq!(shell.hands(&write)?, None);
            assert_eq!(typed.try_recv()?, b"a");
            assert!(active.shows(&shell.host.sessions[&7].process));
            shell.taken(Some(1));
            let base = shell.host.sessions[&7]
                .entry
                .hold()
                .next_input_for(1)
                .context("local sequence")?;
            shell.host.request(1, local_size(false))?;
            assert!(active.shows(&shell.host.sessions[&7].process));
            for (offset, input) in ["\x1b[A", "z"].into_iter().enumerate() {
                shell.host.request(
                    1,
                    Action::Input {
                        session: 7,
                        sequence: base + offset as u64,
                        bytes: input.as_bytes().to_vec(),
                    },
                )?;
                assert_eq!(typed.try_recv()?, input.as_bytes());
                shell.host.request(1, local_size(false))?;
                assert!(active.shows(&shell.host.sessions[&7].process));
                shell.host.request(1, local_size(true))?;
                assert!(active.shows(&shell.host.sessions[&7].process));
            }
            shell.taken(None);
            // A delayed duplicate cannot repeat a key or change the grid.
            assert!(shell.hands(&write)?.context("Stale input")?["error"].is_string());
            shell.hands(&keep)?;
            assert!(active.shows(&shell.host.sessions[&7].process));
            assert_eq!(shell.hands(&types(&mut viewer, "b")?)?, None);
            assert_eq!(typed.try_recv()?, b"b");
            assert!(active.shows(&shell.host.sessions[&7].process));
            if kind == DeviceKind::Computer {
                // Closing the paired computer lease keeps the sticky grid (zero SIGWINCH blink).
                let close = LiveRequest {
                    id: "c".repeat(22),
                    request: json!({"op": "close", "lease": lease}),
                };
                let _ = shell.hands(&close)?;
                assert!(remote.shows(&shell.host.sessions[&7].process));
                // Reopening with the same desktop size is an instant no-op with zero blink.
                let reopen_pic = shell.host.sessions[&7].process.pictures().ask(None, 0);
                shell.host.device_terminals.ready(Some(reopen_pic));
                let reopened = shell.hands(&open)?.context("Reopen reply")?;
                assert!(reopened["frame"]["lease"].is_string());
                assert!(remote.shows(&shell.host.sessions[&7].process));
            }
        }
        Ok(())
    }

    #[test]
    fn a_phone_that_turns_on_its_side_gets_its_own_size_and_nobody_else_does() -> Result<()> {
        let mut shell = Followed::paired(DeviceKind::Phone)?;
        let state = shell.host.sessions.get_mut(&7).context("No shell")?;
        let _typed = state.process.draws_with(shows("\nready"));
        state.process.resize(95, 24)?;
        state.entry.hold().set_local_grid(1, (95, 24));
        let program = state.process.pictures().ask(None, 0);
        let first = state.process.pictures().ask(None, 0);
        shell.host.device_terminals.ready(Some(first));
        let open = LiveRequest {
            id: "o".repeat(22),
            request: json!({"op":"open","live":true,"attempts":true,"task":"7",
                "size":{"cols":46,"rows":28}}),
        };
        let opened = shell.hands(&open)?.context("Open reply")?;
        let frame = &opened["frame"];
        assert_eq!(frame["sizes"], true, "{opened}");
        let sizes = |shell: &Followed| {
            let hold = shell.host.sessions[&7].entry.hold();
            hold.other_sizes_at(Instant::now())
        };
        assert_eq!(sizes(&shell), [(46, 28)]);
        let lease = frame["lease"].as_str().context("Lease")?;
        let mut phone = LiveTerminal::new(lease.to_owned(), 0, true, Instant::now())
            .with_size(frame["sizes"] == true, (46, 28));
        assert!(phone.due(Instant::now())?.is_none());
        phone.shows((100, 11));
        let turned = phone.due(Instant::now())?.context("No word of the size")?;
        let answer = shell.hands(&turned)?.context("Answer")?;
        assert!(answer["error"].is_null(), "{answer}");
        assert_eq!(sizes(&shell), [(100, 11)]);
        assert!(program.shows(&shell.host.sessions[&7].process));
        Ok(())
    }

    #[test]
    fn keys_that_a_relay_held_back_stay_refused() -> Result<()> {
        let mut shell = Followed::new()?;
        let state = shell.host.sessions.get_mut(&7).context("No shell")?;
        let typed = state.process.draws_with(Renderer::unchanged());
        while state.process.send(b"x".to_vec()).is_ok() {}
        let lease = shell.follow(true)?;
        let mut phone = LiveTerminal::new(lease.clone(), 1, true, Instant::now());
        let command = types(&mut phone, "del notes.txt")?;
        let late = types(&mut phone, "\r")?;
        assert_eq!(shell.hands(&command)?, None);
        shell
            .host
            .device_terminals
            .keep_keys(&lease, Duration::ZERO);
        let refusal = shell
            .hears()?
            .into_iter()
            .find(|n| n["code"] == "in-use")
            .context("Burst should expire while queue is full")?;
        assert_eq!(refusal["code"], "in-use");
        while typed.try_recv().is_ok() {}
        assert!(phone.turned_away(&command.id));
        let next = types(&mut phone, "dir")?;
        assert_eq!(shell.hands(&next)?, None);
        // The relay hands over the Enter of the refused command only now. Its
        // number is the next one again.
        assert_eq!(late.request["sequence"], 2);
        let refusal = shell.hands(&late)?.context("These keys were refused")?;
        assert_eq!(refusal["code"], "in-use");
        // The phone let go of it long ago, and types on.
        assert!(!phone.turned_away(&late.id));
        let enter = types(&mut phone, "\r")?;
        assert_eq!(enter.request["sequence"], 2);
        assert_eq!(shell.hands(&enter)?, None);
        Ok(())
    }

    #[test]
    fn a_terminal_that_waits_for_room_does_not_forget_that_it_drew() -> Result<()> {
        let mut shell = Followed::new()?;
        shell.follow(true)?;
        let now = Instant::now();
        let (typed, rest) = shell.as_phone(|host, _| {
            let terminals = &mut host.device_terminals;
            terminals.notice(&host.sessions, now);
            let none = Room::of(9);
            let said = terminals.speak(now + SOON, none, |_, _, _| Some(()));
            assert!(said.is_empty());
            terminals.due(now + SOON)
        })?;
        assert!(rest.context("Nothing to say")? <= now + SOON);
        // Nobody types. Later it needs no more room than an echo.
        assert!(typed.context("It waits for ever")? > now + SOON);
        Ok(())
    }

    #[test]
    fn a_refusal_ends_the_view_of_an_earlier_viewer_and_says_why() -> Result<()> {
        let mut shell = Followed::new()?;
        let state = shell.host.sessions.get_mut(&7).context("No shell")?;
        let typed = state.process.draws_with(Renderer::unchanged());
        let lease = shell.follow(false)?;
        let mut phone = LiveTerminal::new(lease.clone(), 1, false, Instant::now());
        let first = types(&mut phone, "di")?;
        let second = types(&mut phone, "r")?;
        let third = types(&mut phone, "\r")?;
        assert_eq!(shell.hands(&first)?, None);
        // Fill the PTY input channel and expire the queued burst to trigger a refusal.
        let state = shell.host.sessions.get_mut(&7).context("No shell")?;
        while state.process.send(b"x".to_vec()).is_ok() {}
        assert_eq!(shell.hands(&second)?, None);
        shell
            .host
            .device_terminals
            .keep_keys(&lease, Duration::ZERO);
        let notes = shell.hears()?;
        let refusal = notes
            .iter()
            .find(|n| n["code"] == "update")
            .context("Earlier viewer must hear update refusal")?;
        let words = refusal["error"].as_str().unwrap_or_default();
        assert!(words.contains("Update Togle here"), "{words}");
        // Nothing that it sent before can go in any more.
        while typed.try_recv().is_ok() {}
        let refusal = shell.hands(&third)?.context("The view ended")?;
        assert!(refusal["error"].is_string());
        Ok(())
    }

    #[test]
    fn a_paired_computer_can_fit_an_idle_terminal_but_a_phone_cannot() -> Result<()> {
        for kind in [DeviceKind::Computer, DeviceKind::Phone] {
            let mut shell = Followed::paired(kind)?;
            let state = shell.host.sessions.get_mut(&7).context("No shell")?;
            let _typed = state.process.draws_with(shows("\nready"));
            state.process.resize(112, 36)?;
            let lease = shell.follow(true)?;
            let fit = LiveRequest {
                id: "fitrequest000000000001".into(),
                request: json!({"op": "fit", "lease": lease, "from": 0, "size": {"cols": 140, "rows": 42}}),
            };
            if kind == DeviceKind::Phone {
                let err = shell.hands(&fit)?.context("Phone must be refused")?;
                assert_eq!(err["code"], "no-access");
                continue;
            }
            // Reporting desktop dimensions succeeds even while a local client holds input,
            // using max-grid consensus across active desktop viewers.
            shell.taken(Some(1));
            shell.host.request(
                1,
                togle_session::Action::Resize {
                    session: 7,
                    cols: 120,
                    rows: 48,
                    force: false,
                },
            )?;
            let accepted = shell.hands(&fit)?;
            assert!(accepted.is_none() || accepted.as_ref().is_some_and(|v| v["error"].is_null()));
            let state = &shell.host.sessions[&7];
            assert_eq!(state.entry.hold().target_size(), Some((140, 42)));
            shell.taken(None);
            let mut ok = false;
            for _ in 0..20 {
                let snap = state.process.pictures().ask(None, 0).wait()?;
                if let Some(frame) = snap.frame() {
                    let _ = frame;
                    ok = true;
                    break;
                }
            }
            assert!(ok);
        }
        Ok(())
    }

    #[test]
    fn phone_alone_uses_its_own_size_and_smaller_devices_never_change_main_size() -> Result<()> {
        // Phone alone sets the main size to its own exact (cols, rows).
        let mut phone_only = Followed::paired(DeviceKind::Phone)?;
        let state = phone_only.host.sessions.get_mut(&7).context("No shell")?;
        let _typed = state.process.draws_with(shows("\nready"));
        let first = state.process.pictures().ask(None, 0);
        phone_only.host.device_terminals.ready(Some(first));
        let open_phone = LiveRequest {
            id: "p".repeat(22),
            request: json!({"op":"open","live":true,"attempts":true,"task":"7",
                "size":{"cols":46,"rows":28}}),
        };
        let opened = match phone_only.hands(&open_phone)? {
            Some(reply) if reply["frame"]["lease"].is_string() => reply,
            Some(_) => {
                let sized = phone_only.host.sessions[&7].process.pictures().ask(None, 0);
                phone_only.host.device_terminals.ready(Some(sized));
                phone_only.hands(&open_phone)?.context("Phone open")?
            }
            None => anyhow::bail!("Expected open reply"),
        };
        let phone_lease = opened["frame"]["lease"].as_str().context("Lease")?;
        assert_eq!(
            phone_only.host.sessions[&7].entry.hold().target_size(),
            Some((46, 28))
        );

        // Local computer joining takes over main size; phone typing never shrinks it back.
        let local_resize = togle_session::Action::Resize {
            session: 7,
            cols: 190,
            rows: 45,
            force: false,
        };
        phone_only
            .host
            .request(1, togle_session::Action::Acquire { session: 7 })?;
        phone_only.host.request(1, local_resize)?;
        assert_eq!(
            phone_only.host.sessions[&7].entry.hold().target_size(),
            Some((190, 45))
        );
        phone_only
            .host
            .request(1, togle_session::Action::Release { session: 7 })?;
        let mut phone_viewer = LiveTerminal::new(phone_lease.to_owned(), 0, true, Instant::now());
        let mut keys = types(&mut phone_viewer, "a")?;
        keys.request["size"] = json!({"cols":46,"rows":28});
        let _ = phone_only.hands(&keys)?;
        assert_eq!(
            phone_only.host.sessions[&7].entry.hold().target_size(),
            Some((190, 45))
        );
        assert_eq!(
            phone_only.host.sessions[&7]
                .entry
                .hold()
                .other_sizes_at(Instant::now()),
            vec![(46, 28)]
        );
        // Closing phone leaves main size unchanged at 190x45.
        let close = LiveRequest {
            id: "c".repeat(22),
            request: json!({"op":"close","lease":phone_lease}),
        };
        let _ = phone_only.hands(&close)?;
        assert_eq!(
            phone_only.host.sessions[&7].entry.hold().target_size(),
            Some((190, 45))
        );
        Ok(())
    }

    #[test]
    fn phone_and_pc_type_alternately_without_in_use_and_paste_stays_atomic() -> Result<()> {
        let mut shell = Followed::paired(DeviceKind::Phone)?;
        let state = shell.host.sessions.get_mut(&7).context("No shell")?;
        let typed = state.process.draws_with(shows("\nready"));
        let lease = shell.follow(true)?;
        let mut phone = LiveTerminal::new(lease.clone(), 0, true, Instant::now());
        shell
            .host
            .request(1, togle_session::Action::Acquire { session: 7 })?;
        // Phone and PC alternate typing with zero "in-use" refusals.
        assert_eq!(shell.hands(&types(&mut phone, "p1")?)?, None);
        assert_eq!(typed.try_recv()?, b"p1");
        shell.host.request(
            1,
            togle_session::Action::Input {
                session: 7,
                sequence: 0,
                bytes: b"c1".to_vec(),
            },
        )?;
        assert_eq!(typed.try_recv()?, b"c1");
        assert_eq!(shell.hands(&types(&mut phone, "p2")?)?, None);
        assert_eq!(typed.try_recv()?, b"p2");

        // Local PC starts a split bracketed paste; phone input waits cleanly and
        // lands strictly after the closing marker with zero refusal.
        shell.host.request(
            1,
            togle_session::Action::Input {
                session: 7,
                sequence: 1,
                bytes: b"\x1b[200~part1 ".to_vec(),
            },
        )?;
        assert_eq!(typed.try_recv()?, b"\x1b[200~part1 ");
        assert_eq!(shell.hands(&types(&mut phone, "Y")?)?, None);
        assert!(typed.try_recv().is_err(), "phone must wait for paste end");
        shell.host.request(
            1,
            togle_session::Action::Input {
                session: 7,
                sequence: 2,
                bytes: b"part2\x1b[201~".to_vec(),
            },
        )?;
        let mut out = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !out.ends_with(b"Y") {
            let _ = shell.hears()?;
            while let Ok(chunk) = typed.try_recv() {
                out.extend_from_slice(&chunk);
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(out, b"part2\x1b[201~Y");
        Ok(())
    }

    #[test]
    fn paired_viewer_prevents_unused_and_ended_cleanup() -> Result<()> {
        let shell = Followed::paired(DeviceKind::Phone)?;
        shell.host.sessions[&7]
            .entry
            .hold()
            .add_paired_viewer(&shell.phone);
        assert!(shell.host.sessions[&7].entry.hold().has_viewers());
        assert!(!shell.host.rests_for_good(7, false));
        shell.host.sessions[&7]
            .entry
            .hold()
            .remove_paired_viewer(&shell.phone);
        assert!(!shell.host.sessions[&7].entry.hold().has_viewers());
        Ok(())
    }
}
