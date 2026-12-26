//! Reopen only an existing shared session from the same pairing. A dev
//! checkpoint cannot start a session, grant access or supply a terminal frame.
use super::{Client, PairedSelection, PairedSessions, terminal::Line};
use std::time::{Duration, Instant};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct PairedView {
    device: String,
    scope: String,
    key: String,
    terminal: bool,
    #[serde(default)]
    history: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    panes: Option<super::terminal::PaneLayout>,
}

impl PairedSessions {
    pub(super) fn restore_focus(&self) -> Option<(String, u64)> {
        let (view, since) = self.resume.as_ref()?;
        let host = &self.catalog.entries.get(&view.device)?.host;
        if !view.history
            || since.elapsed() >= Duration::from_secs(20)
            || host.project_task_scope.as_ref() != Some(&view.scope)
        {
            return None;
        }
        Some((view.device.clone(), view.key.parse().ok()?))
    }

    pub(crate) fn dev_view(&self) -> Option<PairedView> {
        if let Some((view, since)) = &self.resume
            && since.elapsed() < Duration::from_secs(20)
        {
            return Some(view.clone());
        }
        let device = self.device.as_ref()?;
        let (key, _) = self.selected.as_ref()?;
        let entry = self.catalog.entries.get(device)?;
        let scope = entry.host.project_task_scope.clone()?;
        let snapshot = entry.current(Instant::now())?;
        snapshot
            .rows
            .iter()
            .find(|row| row.key == *key && (row.terminal || row.can_read))?;
        Some(PairedView {
            device: device.clone(),
            scope,
            key: key.clone(),
            terminal: self.show_terminal,
            history: snapshot.history.is_some(),
            panes: if self.reset_terminal {
                None
            } else {
                self.terminals.layout_view()
            },
        })
    }

    pub(crate) fn restore_view(&mut self, view: PairedView) {
        self.resume = Some((view, Instant::now()));
    }

    pub(super) fn resume_selection(&mut self, client: &mut Client) {
        let Some((view, since)) = self.resume.take() else {
            return;
        };
        if since.elapsed() >= Duration::from_secs(20) {
            return;
        }
        let Some(entry) = self.catalog.entries.get(&view.device) else {
            return;
        };
        if entry.host.project_task_scope.as_ref() != Some(&view.scope) {
            return;
        }
        let Some(report) = entry.current(Instant::now()) else {
            self.resume = Some((view, since));
            return;
        };
        let Some(row) = report.rows.iter().find(|row| row.key == view.key) else {
            return;
        };
        let chat = !view.terminal && row.can_read;
        let selection = PairedSelection::of(view.device, view.key);
        // A task has its own agent here already. This one waits for Sessions.
        if self.home.is_some() {
            self.home = Some(Some(selection));
            return;
        }
        self.choose(client, selection);
        if self.show_terminal {
            self.terminals.close(&mut Line::of(client));
            self.reset_terminal = false;
            self.terminals.restore_layout(view.panes);
        }
        if chat && self.show_terminal {
            self.show_terminal = false;
            self.read(client);
        }
    }
}
