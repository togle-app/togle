//! The host owns the set of shells. A local layout only chooses where to
//! draw those shells. Discovering a remote split never takes local input.
use crate::{Pane, PaneId, Window, Workspace};
use anyhow::{Result, anyhow, bail, ensure};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use togle_native_host::Client;
use togle_session::{Action, Reply, Session};

const UNCONFIRMED: &str = "Could not confirm the original agent terminal. Reopen it from Agents.";

/// The agent is always the primary pane. Only an explicit request for one
/// of its still-open project shells can change the initial selection.
pub(crate) fn requested_pane(sessions: &[Session], requested: u64) -> Result<(&Session, PaneId)> {
    let row = sessions
        .iter()
        .find(|row| row.id == requested)
        .ok_or_else(|| anyhow!("Unknown session"))?;
    let Some(parent) = row.parent else {
        return Ok((row, PaneId::Primary));
    };
    let root = sessions
        .iter()
        .find(|root| root.id == parent && !row.ended && row.shell_of(root))
        .ok_or_else(|| anyhow!("This project terminal is no longer available."))?;
    Ok((root, PaneId::Shell(requested)))
}

/// A conversation on its way into the window. The host reads all of it first,
/// and a program in a terminal takes a moment to close. The window goes on
/// meanwhile.
pub(crate) struct Opening {
    answer: Receiver<Result<Session>>,
}

impl Opening {
    /// `take_over` moves it here from a terminal.
    pub fn start(
        ctx: &eframe::egui::Context,
        client: &Client,
        original: &Session,
        take_over: bool,
    ) -> Result<Self> {
        let mut client = client.another()?;
        let (tell, answer) = sync_channel(1);
        let (ctx, original) = (ctx.clone(), original.clone());
        std::thread::Builder::new()
            .name("togle-continue".into())
            .spawn(move || {
                let started = if take_over {
                    let session = original.id;
                    started(&mut client, &original, Action::TakeOver { session })
                } else {
                    continue_agent(&mut client, &original)
                };
                let _ = tell.send(started);
                ctx.request_repaint();
            })?;
        Ok(Self { answer })
    }

    /// The session that opened, or why it did not.
    pub fn poll(&self) -> Option<Result<Session>> {
        match self.answer.try_recv() {
            Ok(started) => Some(started),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow!(UNCONFIRMED))),
        }
    }
}

/// A Continue click can overlap a resume on another device. Keep the exact
/// master returned by the host through to focus, including its process id.
pub(crate) fn continue_agent(client: &mut Client, original: &Session) -> Result<Session> {
    ensure!(
        original.agent_item(),
        "Select an agent session to continue."
    );
    let session = original.id;
    let request = if original.terminal_history() {
        Action::ResumeCli { session }
    } else {
        Action::ResumeCodex { session }
    };
    started(client, original, request)
}

fn started(client: &mut Client, original: &Session, request: Action) -> Result<Session> {
    match client.call(request)? {
        Reply::Started(started) if same_agent(original, &started) => Ok(started),
        Reply::Error(error) => bail!("{error}"),
        _ => bail!(UNCONFIRMED),
    }
}

pub(crate) fn same_process(confirmed: &Session, current: &Session) -> bool {
    confirmed.pid == current.pid && same_agent(confirmed, current)
}

fn same_agent(original: &Session, running: &Session) -> bool {
    let Some(profile) = &running.cli else {
        return false;
    };
    original.agent_item()
        && running.agent_item()
        && !running.ended
        && running.pid != 0
        && original.id == running.id
        && original.folder == running.folder
        && original.imported == running.imported
        && match &original.cli {
            Some(previous) => previous.id == profile.id && previous.provider == profile.provider,
            None => {
                let matches_profile =
                    |id: &str, provider| id == profile.id && provider == profile.provider;
                match (&original.imported, &original.codex_profile) {
                    (Some(saved), _) => {
                        matches_profile(&saved.profile, saved.provider)
                            && original.codex_profile.as_ref().is_none_or(|id| {
                                matches_profile(id, togle_session::Provider::Codex)
                            })
                    }
                    (None, Some(id)) => matches_profile(id, togle_session::Provider::Codex),
                    _ => false,
                }
            }
        }
}

impl Workspace {
    pub(super) fn attach_cli(&mut self, session: &Session) -> Result<Pane> {
        ensure!(
            same_agent(&self.master, session),
            "The selected agent changed. Reopen it from Agents."
        );
        let pane = Pane::attach(&self.ghostty, &self.endpoint, session)?;
        self.master = session.clone();
        // A saved conversation can be continued on another device. Reveal
        // the new PTY without taking its keyboard or replacing the splits.
        self.show_chat = false;
        self.controls = Default::default();
        self.terminal_history = true;
        if let Some(chat) = &mut self.codex {
            chat.attached_cli();
        }
        Ok(pane)
    }
}

impl Window {
    pub(crate) fn reveal_shell(&mut self, id: u64) -> Result<()> {
        let live = self
            .shells
            .iter()
            .filter_map(|pane| pane.live.as_ref())
            .find(|live| live.session == id && !live.ended)
            .ok_or_else(|| anyhow!("This project terminal is no longer available."))?;
        if let Some(workspace) = &mut self.workspace {
            workspace.show_chat = false;
        }
        self.active_pane = PaneId::Shell(id);
        self.maximized = None;
        self.focus_pane = live.input.is_some().then_some(self.active_pane);
        Ok(())
    }

    pub(crate) fn master_process(&self) -> Option<(u32, bool)> {
        self.workspace
            .as_ref()
            .map(|workspace| (workspace.master.pid, self.primary.ended()))
    }

    pub(crate) fn focus_resumed(&mut self, confirmed: &Session) -> Result<()> {
        ensure!(
            self.workspace
                .as_ref()
                .is_some_and(|w| same_process(confirmed, &w.master))
                && self.primary.live.as_ref().is_some_and(|live| {
                    live.session == confirmed.id
                        && live.agent_pid == Some(confirmed.pid)
                        && !live.ended
                        && !self.primary.follow_failed
                }),
            "The agent terminal changed. Reopen it from Agents."
        );
        self.focus_cli();
        Ok(())
    }

    /// A task refers to the agent item, including after its CLI exits.
    /// Returning to it may reveal a retained shell, but never starts another CLI.
    pub(super) fn open_linked_agent(&mut self) -> Result<()> {
        let Some(workspace) = self.workspace.as_mut() else {
            return Ok(());
        };
        if !workspace.master.opens_terminal()
            || workspace.master.ended
            || workspace.terminal_history && self.primary.ended()
        {
            let selected = self
                .shells
                .iter()
                .filter_map(|pane| pane.live.as_ref())
                .filter(|live| !live.ended)
                .min_by_key(|live| PaneId::Shell(live.session) != self.active_pane);
            workspace.show_chat = selected.is_none();
            workspace.message = None;
            self.maximized = None;
            self.focus_pane = None;
            if let Some(live) = selected {
                self.active_pane = PaneId::Shell(live.session);
                // Browsing a link must not take input from the phone or a
                // second desktop that now owns the selected shell.
                if live.input.is_some() {
                    self.focus_pane = Some(self.active_pane);
                }
            }
            return Ok(());
        }
        if workspace.codex.is_some() {
            if self.primary.live.as_ref().is_none_or(|live| live.ended) {
                self.primary = workspace.master_terminal()?;
            }
            workspace.show_chat = false;
            workspace.message = None;
        }
        self.maximized = None;
        self.focus_cli();
        Ok(())
    }

    pub(crate) fn follow_shells(&mut self, sessions: &[Session]) {
        let Some(workspace) = &mut self.workspace else {
            return;
        };
        let Some(root) = sessions
            .iter()
            .find(|row| row.id == workspace.master.id && row.parent.is_none())
        else {
            return;
        };
        // A continuation from another window keeps the logical session. Attach
        // a fresh screen without carrying over a selection, keyboard lease,
        // pending stop confirmation or any bytes from the old process.
        if root.cli.is_some()
            && !root.ended
            && root.agent_item()
            && (workspace.master.pid != root.pid
                || self.primary.ended()
                || self.primary.live.is_none())
        {
            match workspace.attach_cli(root) {
                Ok(pane) => {
                    self.primary = pane;
                    if self.focus_pane == Some(PaneId::Primary) {
                        self.focus_pane = None;
                    }
                    workspace.message = None;
                }
                Err(error) => {
                    workspace.message = Some(error.to_string());
                    return;
                }
            }
        }
        if root.ended && root.pid == workspace.master.pid {
            workspace.master.ended = true;
        }
        workspace.master.program.clone_from(&root.program);
        // Someone can open a saved conversation in their own terminal.
        workspace.master.outside = root.outside;
        workspace.master.can_resume = root.can_resume;
        let current: Vec<_> = self
            .shells
            .iter()
            .filter_map(|pane| pane.live.as_ref().map(|live| live.session))
            .collect();
        let expected: Vec<_> = sessions
            .iter()
            .filter(|row| row.shell_of(root) && !row.ended)
            .collect();
        let mut added = Vec::new();
        for row in &expected {
            if current.contains(&row.id) {
                continue;
            }
            match Pane::shell(&workspace.ghostty, &workspace.endpoint, row) {
                Ok(pane) => added.push(pane),
                // A short-lived shell may disappear between List and Attach.
                // The next authoritative list will confirm it or retry.
                Err(_) => continue,
            }
        }
        let mut changed = !added.is_empty();
        // An old shell and a new sibling can arrive in one report. Never
        // briefly switch to history between those changes.
        self.shells.extend(added);
        for id in current {
            if !expected.iter().any(|row| row.id == id) {
                self.forget_shell(id);
                changed = true;
            }
        }
        if changed {
            let open: Vec<_> = self
                .shells
                .iter()
                .filter_map(|pane| pane.live.as_ref().map(|live| live.session))
                .collect();
            self.layout = std::mem::take(&mut self.layout).reconcile(&open);
            self.save_layout();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_opens_its_own_primary_unless_a_live_child_is_requested() {
        let mut rows: Vec<Session> = serde_json::from_value(serde_json::json!([
            {"id":9,"pid":122,"parent":5,"folder":"project"},
            {"id":6,"pid":121,"folder":"project","cli":{"provider":"codex","id":"first","name":"First"}},
            {"id":5,"pid":120,"folder":"project","cli":{"provider":"codex","id":"second","name":"Second"}}
        ])).unwrap();
        let (root, pane) = requested_pane(&rows, 5).unwrap();
        assert_eq!((root.pid, pane), (120, PaneId::Primary));
        assert!(root.opens_terminal());
        let (root, pane) = requested_pane(&rows, 9).unwrap();
        assert_eq!((root.pid, pane), (120, PaneId::Shell(9)));
        rows[0].ended = true;
        assert!(requested_pane(&rows, 9).is_err());
        rows[0].ended = false;
        rows[0].folder = "other".into();
        assert!(requested_pane(&rows, 9).is_err());
        rows[2].ended = true;
        let (saved, pane) = requested_pane(&rows, 5).unwrap();
        assert_eq!(pane, PaneId::Primary);
        assert!(!saved.opens_terminal());
        assert!(saved.has_chat());
    }

    #[test]
    fn focus_only_the_confirmed_process_after_continue() {
        let confirmed: Session = serde_json::from_value(serde_json::json!({
            "id":15,"pid":901,"folder":"project","ended":false,
            "cli":{"provider":"claude","id":"work","name":"Work"}
        }))
        .unwrap();
        let mut current = confirmed.clone();
        current.cli.as_mut().unwrap().name = "Updated".into();
        assert!(same_process(&confirmed, &current));
        current.pid += 1;
        assert!(same_agent(&confirmed, &current));
        assert!(!same_process(&confirmed, &current));
        current.pid = confirmed.pid;
        current.parent = Some(14);
        assert!(!same_process(&confirmed, &current));
        current.parent = None;
        current.ended = true;
        assert!(!same_process(&confirmed, &current));
    }

    #[test]
    fn earlier_codex_record_attaches_only_to_its_own_profile_and_task() {
        let original: Session = serde_json::from_value(
            serde_json::json!({"id":41,"pid":0,"folder":"project","ended":true,"codex_profile":"company"})
        ).unwrap();
        let mut current: Session = serde_json::from_value(
            serde_json::json!({"id":41,"pid":100,"folder":"project","ended":false,
                "cli":{"provider":"codex","id":"company","name":"Renamed"}}),
        )
        .unwrap();
        assert!(same_agent(&original, &current));
        current.cli.as_mut().unwrap().provider = togle_session::Provider::Claude;
        assert!(!same_agent(&original, &current));
        current.cli.as_mut().unwrap().provider = togle_session::Provider::Codex;
        current.cli.as_mut().unwrap().id = "other".into();
        assert!(!same_agent(&original, &current));
        current.cli.as_mut().unwrap().id = "company".into();
        current.background_job = Some(41);
        assert!(!same_agent(&original, &current));
    }

    #[test]
    fn continuation_keeps_the_same_agent_even_if_the_profile_is_renamed() {
        let original: Session = serde_json::from_value(
            serde_json::json!({"id":15,"pid":901,"folder":"project","ended":true,
              "cli":{"provider":"claude","id":"work","name":"Work"}}),
        )
        .unwrap();
        let mut current = original.clone();
        current.ended = false;
        current.pid = 915;
        current.cli.as_mut().unwrap().name = "Renamed".into();
        assert!(same_agent(&original, &current));
        current.id += 1;
        assert!(!same_agent(&original, &current));
        current.id = original.id;
        current.parent = Some(14);
        assert!(!same_agent(&original, &current));
        current.parent = None;
        current.cli.as_mut().unwrap().id = "other".into();
        assert!(!same_agent(&original, &current));
        current.cli.as_mut().unwrap().id = "work".into();
        current.cli.as_mut().unwrap().provider = togle_session::Provider::Codex;
        assert!(!same_agent(&original, &current));
    }
}
