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
                row.pid == pid && row.agent_item() && row.cli.is_some(),
                "The agent terminal changed. Choose Hand back again."
            );
        }
        let owner = state.entry.hold().owner;
        anyhow::ensure!(
            owner.is_none_or(|owner| owner == client),
            "Another client holds input"
        );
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
        folder: &std::path::Path,
        peer: &crate::reach_setup::Peer<'_>,
        mut note: serde_json::Value,
        input: bool,
        yolo: bool,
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
        process::Process,
        reach_setup::{Peer, Room},
        workspace::Workspace,
    };
    use anyhow::Context;
    use serde_json::{Value, json};
    use std::{
        path::PathBuf,
        time::{Duration, Instant},
    };
    use togle_native_reach::{
        Candidate, DeviceKind, GroupDraft, Identity, JoinedDevice, LiveRequest, LiveTerminal,
    };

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
            let root = tempfile::tempdir()?;
            let mut host = Host::new(Workspace::open(root.path())?, root.path().to_owned())?;
            #[cfg(windows)]
            let (program, args) = {
                let root = std::env::var_os("SystemRoot").context("Windows folder")?;
                let program = PathBuf::from(root).join("System32/cmd.exe");
                (program, vec!["/D".into(), "/Q".into()])
            };
            #[cfg(unix)]
            let (program, args) = ("/bin/sh".into(), Vec::new());
            let folder = std::env::temp_dir().canonicalize()?;
            host.insert(Process::spawn(7, program, args, std::env::temp_dir())?)?;
            let (manager, mut book) = GroupDraft::new("scope", "account", "Desk")?.preview(AT)?;
            let phone = Candidate {
                keys: Identity::generate()?.public_keys(),
                kind: DeviceKind::Phone,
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
                .as_phone(|host, peer| host.paired_terminal(&folder, peer, note, true, false))??
                .written();
            assert!(!written.ends());
            let answers = written.notes();
            assert!(answers.len() < 2);
            Ok(answers.into_iter().next())
        }

        /// Someone at this computer takes the terminal, or lets go of it.
        fn taken(&self, owner: Option<u64>) {
            self.host.sessions[&7].entry.hold().owner = owner;
        }
    }

    fn types(phone: &mut LiveTerminal, words: &str) -> Result<LiveRequest> {
        assert!(phone.type_keys(words));
        phone.due(Instant::now())?.context("No keys went out")
    }

    #[test]
    fn keys_that_a_relay_held_back_stay_refused() -> Result<()> {
        let mut shell = Followed::new()?;
        let lease = shell.follow(true)?;
        let mut phone = LiveTerminal::new(lease, 1, true, Instant::now());
        let command = types(&mut phone, "del notes.txt")?;
        let late = types(&mut phone, "\r")?;
        shell.taken(Some(1));
        let refusal = shell.hands(&command)?.context("Someone types there")?;
        assert_eq!(refusal["code"], "in-use");
        shell.taken(None);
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
            let none = Room { keys: 1, rest: 0 };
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
        let lease = shell.follow(false)?;
        let mut phone = LiveTerminal::new(lease, 1, false, Instant::now());
        let first = types(&mut phone, "di")?;
        let second = types(&mut phone, "r")?;
        let third = types(&mut phone, "\r")?;
        assert_eq!(shell.hands(&first)?, None);
        shell.taken(Some(1));
        let refusal = shell.hands(&second)?.context("Someone types there")?;
        assert_eq!(refusal["code"], "update");
        let words = refusal["error"].as_str().unwrap_or_default();
        assert!(words.contains("Update Togle here"), "{words}");
        // Nothing that it sent before can go in any more.
        shell.taken(None);
        let refusal = shell.hands(&third)?.context("The view ended")?;
        assert!(refusal["error"].is_string());
        Ok(())
    }
}
