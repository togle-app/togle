//! Restore pane selection only if both the session number and the host process
//! still match. Never replay terminal input or launch a replacement shell.
use crate::{PaneId, Window};
use togle_session::Session;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct LocalView {
    chat: bool,
    split: Option<(u64, u32)>,
    maximized: bool,
    input: bool,
}

impl LocalView {
    pub(super) fn capture(window: &Window, sessions: &[Session]) -> Option<Self> {
        let workspace = window.workspace.as_ref()?;
        let active = window.maximized.unwrap_or(window.active_pane);
        let (split, pane) = match active {
            PaneId::Primary => (None, &window.primary),
            PaneId::Shell(id) => {
                let row = sessions
                    .iter()
                    .find(|row| row.id == id && row.shell_of(&workspace.master) && !row.ended)?;
                let pane = window
                    .shells
                    .iter()
                    .find(|pane| pane.live.as_ref().is_some_and(|live| live.session == id))?;
                (Some((id, row.pid)), pane)
            }
        };
        Some(Self {
            chat: workspace.show_chat,
            split,
            maximized: window.maximized.is_some(),
            input: !workspace.show_chat
                && pane
                    .live
                    .as_ref()
                    .is_some_and(|live| live.input.is_some() && !live.ended),
        })
    }

    fn pane(&self, primary: &Session, sessions: &[Session]) -> Option<PaneId> {
        match self.split {
            None => Some(PaneId::Primary),
            Some((id, pid)) => sessions
                .iter()
                .find(|row| row.id == id && row.pid == pid && !row.ended && row.shell_of(primary))
                .map(|_| PaneId::Shell(id)),
        }
    }

    pub(super) fn restore(&self, window: &mut Window, sessions: &[Session], visible: bool) {
        let Some(workspace) = &mut window.workspace else {
            return;
        };
        if self.chat && workspace.codex.is_some() && !workspace.master.opens_terminal() {
            workspace.show_chat = true;
        }
        let Some(active) = self.pane(&workspace.master, sessions) else {
            return;
        };
        let has_splits = !window.shells.is_empty();
        let pane = match active {
            PaneId::Primary if workspace.master.ended => return,
            PaneId::Primary => &mut window.primary,
            PaneId::Shell(id) => {
                let Some(pane) = window
                    .shells
                    .iter_mut()
                    .find(|pane| pane.live.as_ref().is_some_and(|live| live.session == id))
                else {
                    return;
                };
                pane
            }
        };
        window.active_pane = active;
        if self.maximized && has_splits {
            window.maximized = Some(active);
        }
        let Some(live) = pane.live.as_mut().filter(|live| !live.ended) else {
            return;
        };
        if !self.chat {
            workspace.show_chat = false;
        }
        if visible && self.input && !workspace.show_chat {
            pane.message = live.take_input().err().map(|error| error.to_string());
            if live.input.is_some() {
                window.focus_pane = Some(active);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_replaced_or_reparented_shells_never_receive_input() {
        let view = LocalView {
            split: Some((8, 902)),
            chat: false,
            maximized: true,
            input: true,
        };
        let mut shell: Session = serde_json::from_value(
            serde_json::json!({"id":8,"pid":902,"folder":"project","parent":5}),
        )
        .unwrap();
        let master: Session = serde_json::from_value(
            serde_json::json!({"id":5,"pid":901,"folder":"project","cli":{"provider":"claude","id":"work","name":"Work"}})
        ).unwrap();
        let selected = |row: &Session| view.pane(&master, std::slice::from_ref(row));
        assert_eq!(selected(&shell), Some(PaneId::Shell(8)));
        shell.pid = 900;
        assert_eq!(selected(&shell), None);
        shell.pid = 902;
        shell.parent = Some(7);
        assert_eq!(selected(&shell), None);
        shell.parent = Some(5);
        shell.ended = true;
        assert_eq!(selected(&shell), None);
        shell.ended = false;
        shell.folder = "other".into();
        assert_eq!(selected(&shell), None);
        shell.folder = master.folder.clone();
        shell.cli = master.cli.clone();
        assert_eq!(selected(&shell), None);
        assert_eq!(view.pane(&master, &[]), None);
    }
}
