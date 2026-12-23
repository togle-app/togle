//! Opening a split always creates a regular shell in the root session's
//! project. The layout may nest splits visually. Ownership is one level deep.
use super::{Host, MAX_SPLITS, Reply, Result, project_shell};

impl Host {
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
        anyhow::ensure!(
            state.owner.is_none() || state.owner == Some(client),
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
        state.owner = Some(client);
        let next_input = state.next_input;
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
        self.start(program, args, folder, Some((parent, label)))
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
    ) -> Result<Vec<serde_json::Value>> {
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
            && let Some(frame) = replies.last_mut().and_then(|reply| reply.get_mut("frame"))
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
