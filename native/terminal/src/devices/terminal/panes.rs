//! Paired windows share the local layout, divider and control components.
//! IDs in the tree are view-only. Mutations use the opaque pane IDs and
//! the latest review token on the master lease.
use super::{Pane, Terminals};
use crate::enter::Wish;
use crate::terminal_layout::{self as layout, Axis, Command, Controls, PaneId, Tree};
use eframe::egui::{Key, Modifiers, Ui};
use togle_session::PairedTerminalRequest;

#[derive(Default)]
pub(super) struct Layout {
    pub(super) tree: Tree,
    pub(super) current: PaneId,
    pub(super) zoom: Option<PaneId>,
    pub(super) next: u64,
    split: Option<(PaneId, Axis)>,
}

impl Terminals {
    pub(super) fn arrange(&mut self, added: Option<String>) {
        self.restore_shells();
        let mut shells = Vec::new();
        for (key, pane) in &mut self.panes {
            let Some(remote) = key else { continue };
            let number = *pane.number.get_or_insert_with(|| {
                self.layout.next += 1;
                self.layout.next
            });
            shells.push(number);
            if added.as_ref() == Some(remote)
                && let Some((target, axis)) = self.layout.split.take()
            {
                self.layout.tree.split(target, number, axis);
                self.layout.current = PaneId::Shell(number);
                pane.focus = true;
                self.layout.zoom = None;
            }
        }
        let present = |id| match id {
            PaneId::Primary => true,
            PaneId::Shell(id) => shells.contains(&id),
        };
        if !present(self.layout.current) {
            self.layout.current = PaneId::Primary;
        }
        if shells.is_empty() || self.layout.zoom.is_some_and(|id| !present(id)) {
            self.layout.zoom = None;
        }
        self.layout.tree = std::mem::take(&mut self.layout.tree).reconcile(&shells);
    }

    fn change(&mut self, target: PaneId, command: Command) {
        let close = match command {
            Command::Maximize | Command::Restore => {
                self.layout.zoom = matches!(command, Command::Maximize).then_some(target);
                self.layout.current = target;
                return;
            }
            Command::Split(_) => {
                if self.panes.len() >= layout::MAX_PANES {
                    return;
                }
                None
            }
            Command::Close => {
                let PaneId::Shell(id) = target else { return };
                let Some(key) = self.panes.iter().find_map(|(key, pane)| {
                    (pane.number == Some(id)).then(|| key.clone()).flatten()
                }) else {
                    return;
                };
                Some(key)
            }
        };
        if self.input_pending() {
            return;
        }
        let Some(master) = self.panes.get_mut(&None) else {
            return;
        };
        if master.read_only && close.is_none() {
            return;
        }
        let Some(token) = master.token.clone() else {
            return;
        };
        self.layout.split = match command {
            Command::Split(axis) => Some((target, axis)),
            _ => None,
        };
        master.edit = Some(PairedTerminalRequest::ChangePane { token, close });
    }

    /// `enters` says that someone chose this agent. The keys go into its
    /// terminal as soon as that has a screen.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        provider: Option<togle_session::Provider>,
        enters: &mut Wish,
    ) {
        if self.panes.is_empty() {
            return;
        }
        let viewport = ui.available_rect_before_wrap();
        if self.layout.zoom.is_some()
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.layout.zoom = None;
        }
        let Some(master) = self.panes.get(&None) else {
            return;
        };
        let edit = master.token.is_some() && !self.input_pending();
        let can_split = edit && !master.read_only;
        let geometry = if let Some(id) = self.layout.zoom {
            vec![(id, viewport)]
        } else {
            self.layout
                .tree
                .geometry(ui, viewport, master.handle.unwrap_or(0))
                .panes
        };
        let press = ui.input(|i| i.pointer.press_origin().filter(|_| i.pointer.any_pressed()));
        if let Some((id, _)) =
            press.and_then(|p| geometry.iter().find(|(_, rect)| rect.contains(p)))
        {
            self.layout.current = *id;
        }
        if press.is_some() {
            *enters = Wish::default();
        }
        let mut keys_taken = false;
        let mut focused = None;
        let mut action = None;
        for (id, bounds) in geometry {
            let active = self.layout.current == id;
            let zoom = if self.layout.zoom == Some(id) {
                Some(Command::Restore)
            } else if self.panes.len() > 1 {
                Some(Command::Maximize)
            } else {
                None
            };
            let controls = active.then_some(Controls {
                split: can_split
                    && self.layout.zoom.is_none()
                    && self.panes.len() < layout::MAX_PANES,
                zoom,
                close: edit && id != PaneId::Primary,
            });
            let Some((key, pane)) = self.panes.iter_mut().find(|(_, p)| p.view_id() == id) else {
                continue;
            };
            let mut pane_ui = layout::pane_ui(ui, ("paired-terminal", key), bounds, Some(active));
            let title = provider
                .filter(|_| id == PaneId::Primary && !pane.read_only)
                .map(togle_session::Provider::label)
                .unwrap_or(&pane.title);
            let header = layout::pane_header(&mut pane_ui, title, zoom, controls, None);
            let (clicked, command) = (header.focus, header.command);
            if let Some(command) = command {
                action = Some((id, command));
            }
            if press.is_some() {
                pane.focus = false;
            }
            pane.focus |= clicked;
            pane.focus |= active && pane.takes_keys() && enters.come(ui.ctx());
            let quiet = press.is_some() || action.is_some();
            if pane.show(&mut pane_ui, quiet, &mut keys_taken) {
                focused = Some(id);
            }
        }
        if press.is_none()
            && let Some(focused) = focused
            && focused != self.layout.current
        {
            self.layout.current = focused;
            ui.ctx().request_repaint();
        }
        if let Some((id, command)) = action {
            self.change(id, command);
            ui.ctx().request_repaint();
        }
        let warning = super::interrupted_input();
        if ui
            .data(|data| data.get_temp::<bool>(warning))
            .unwrap_or(false)
            && togle_native_terminal::ui::toast(
                ui.ctx(),
                warning,
                viewport,
                "The previous terminal disconnected. Check whether the last input arrived before retrying.",
                Some("Dismiss"),
            )
        {
            ui.data_mut(|data| data.remove_temp::<bool>(warning));
        }
    }
}

impl Pane {
    fn view_id(&self) -> PaneId {
        self.number.map(PaneId::Shell).unwrap_or_default()
    }

    fn takes_keys(&self) -> bool {
        self.handle.is_some()
            && self.screen.frame.is_some()
            && self.fault.is_none()
            && !self.read_only
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maximize_and_close_never_rebind_the_master() {
        let mut group = Terminals::default();
        group.panes.insert(
            None,
            Pane {
                token: Some("current".into()),
                ..Default::default()
            },
        );
        group.panes.insert(Some("sibling".into()), Pane::default());
        group.arrange(None);
        group.change(PaneId::Primary, Command::Close);
        assert!(group.panes[&None].edit.is_none());
        group.panes.get_mut(&None).unwrap().read_only = true;
        group.change(PaneId::Shell(1), Command::Split(Axis::Rows));
        assert!(group.panes[&None].edit.is_none());
        group.change(PaneId::Shell(1), Command::Maximize);
        group.change(PaneId::Shell(1), Command::Close);
        assert!(
            matches!(&group.panes[&None].edit,Some(PairedTerminalRequest::ChangePane{token,close:Some(id)}) if token=="current" && id=="sibling")
        );
        group.panes.remove(&Some("sibling".into()));
        group.arrange(None);
        assert!(group.layout.zoom.is_none());
        assert_eq!(group.layout.current, PaneId::Primary);
        assert_eq!(group.layout.tree, Tree::default());
    }
}
