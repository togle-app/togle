//! Paired windows share the local layout, divider and control components.
//! IDs in the tree are view-only. Mutations use the opaque pane IDs and
//! the latest review token on the master lease.
use super::{Pane, Terminals, live::AGAIN};
use crate::devices::entry::early_words;
use crate::enter::{First, OPENING, Place, Says, Wish, cursor_row};
use crate::terminal_layout::{self as layout, Axis, Command, Controls, PaneId, Title, Tree};
use crate::terminal_pane::{bar, pad};
use eframe::egui::{self, Align, Key, Modifiers, Rect, Ui, UiBuilder};
use togle_native_terminal::{
    pages::{
        session::{alert, waiting},
        team::command::Yolo,
    },
    theme::palette,
    ui::{AgentMark, CLI_PERMISSIONS, Density, Symbol, YoloControl, YoloMode, usage_line},
    view::{self, Look, btn},
};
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
        let mut viewport = layout::place(ui);
        let broken = |pane: &Pane| pane.fault.is_some();
        let before = self.panes.get(&None).is_some_and(broken);
        viewport.min.y = self.fault_line(ui, viewport);
        // Someone opens a terminal again and types there next.
        let mended = before && !self.panes.get(&None).is_some_and(broken);
        let mut again = mended.then_some(PaneId::Primary);
        viewport.min.y = self.waits_line(ui, viewport);
        if self.layout.zoom.is_some()
            && !self.help.writes()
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
            enters.end();
        }
        let mut keys_taken = false;
        let mut focused = None;
        let mut action = None;
        let mut wish = None;
        let around = self.around();
        let alone = geometry.len() == 1;
        let mark = AgentMark::reported(&self.program);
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
            let mut pane_ui = layout::pane_ui(ui, ("paired-terminal", key), bounds);
            let title = Title {
                text: provider
                    .filter(|_| id == PaneId::Primary && !pane.read_only)
                    .map(togle_session::Provider::label)
                    .unwrap_or(&pane.title),
                mark: mark.filter(|_| id == PaneId::Primary),
                active,
            };
            let header = layout::pane_header(&mut pane_ui, title, zoom, controls);
            let bar = bar(pane_ui.available_rect_before_wrap());
            pane.screen.pad = pad(alone);
            let (clicked, command) = (header.focus, header.command);
            if header.find {
                pane.look_for_words();
            }
            if let Some(command) = command {
                action = Some((id, command));
            }
            if press.is_some() {
                pane.focus = false;
            }
            pane.focus |= clicked;
            pane.focus |= active && pane.takes_keys() && enters.come(ui.ctx());
            let quiet = press.is_some() || action.is_some();
            let before = broken(pane);
            if pane.show(&mut pane_ui, quiet, &mut keys_taken) {
                focused = Some(id);
            }
            if before && !broken(pane) {
                again = Some(id);
            }
            if let Some(bar) = bar {
                let attach = (!pane.read_only).then(|| pane.attaches());
                let foot = layout::foot(ui, ("paired-foot", id), bar, &pane.connection(), attach);
                if foot.attaches {
                    pane.screen.wants_files = true;
                    ui.ctx().request_repaint();
                }
                if id == PaneId::Primary && provider.is_some() && foot.rest.width() > 80. {
                    permission_and_usage(ui, foot.rest, pane.usage.as_ref());
                }
            }
            wish = wish.or(self.help.show(ui, id, pane, &around));
        }
        if press.is_none()
            && let Some(focused) = focused
            && focused != self.layout.current
        {
            self.layout.current = focused;
            ui.ctx().request_repaint();
        }
        if let Some(id) = again {
            self.layout.current = id;
            enters.want(ui.ctx());
        }
        if let Some((id, command)) = action {
            self.change(id, command);
            ui.ctx().request_repaint();
        }
        if let Some(wish) = wish {
            self.follow_wish(ui.ctx(), wish);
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

impl Terminals {
    /// The terminal that gets what someone typed while it opened.
    pub(in crate::devices) fn place(&self, page: Rect) -> Place {
        let front = self.front();
        let pane = self.panes.values().find(|pane| pane.view_id() == front);
        let shows = pane.is_some_and(|pane| pane.screen.frame.is_some());
        // After a while the program can show something else than this.
        let again = shows && pane.is_some_and(|pane| !pane.shows_now());
        let shell = pane.filter(|pane| pane.agent.is_none());
        let frame = shell.and_then(|pane| pane.screen.frame.as_ref());
        Place {
            terminal: early_words(front),
            page,
            pane: pane.and_then(|pane| pane.screen.place()),
            keyboard: pane.and_then(|pane| pane.screen.keyboard()),
            settled: pane.is_some_and(|pane| !pane.focus),
            first: pane.map_or(First::Opens, Pane::first),
            shows,
            old: shows && shell.is_some_and(|pane| pane.handle.is_none() || pane.earlier),
            row: frame.and_then(cursor_row),
            most: if again { AGAIN.as_secs_f64() } else { OPENING },
        }
    }

    /// The terminal in front goes on to its newest lines.
    pub(in crate::devices) fn go_to_end(&mut self) {
        let front = self.front();
        let mut panes = self.panes.values_mut();
        if let Some(pane) = panes.find(|pane| pane.view_id() == front) {
            pane.screen.jump_to_latest();
            if pane.position() > 0 {
                pane.seek(0);
            }
        }
    }

    /// What became of words that came before the prompt of the terminal in
    /// front.
    pub(in crate::devices) fn hears(&mut self, says: Says) {
        let front = self.front();
        let mut panes = self.panes.values_mut();
        if let Some(pane) = panes.find(|pane| pane.view_id() == front) {
            pane.screen.hears(says);
        }
    }

    /// Why the agent has no terminal now, above all of them. Returns where
    /// the terminals begin.
    fn fault_line(&mut self, ui: &mut Ui, viewport: Rect) -> f32 {
        let Some(master) = self.panes.get_mut(&None) else {
            return viewport.top();
        };
        let Some(fault) = &master.fault else {
            return viewport.top();
        };
        let p = palette(ui.visuals());
        let builder = UiBuilder::new().id_salt("paired-fault");
        let mut line = ui.new_child(builder.max_rect(viewport));
        let again = btn(p, Look::Text, "Reconnect Terminal").ink(p.warn).on(());
        let seen = view::show_flow(&mut line, alert(p, Symbol::Offline, fault, again));
        if !seen.actions.is_empty() {
            master.fault = None;
            master.next_poll = None;
            ui.ctx().request_repaint();
        }
        seen.rect.bottom().min(viewport.bottom())
    }

    /// What the agent waits for, as long as it has a terminal.
    fn waits_line(&mut self, ui: &mut Ui, viewport: Rect) -> f32 {
        let master = self.panes.get(&None);
        let there = master.is_some_and(|master| master.fault.is_none());
        let Some(waits) = self.waits.filter(|_| there) else {
            return viewport.top();
        };
        let p = palette(ui.visuals());
        let builder = UiBuilder::new().id_salt("paired-waits");
        let mut line = ui.new_child(builder.max_rect(viewport));
        let seen = view::show_flow(&mut line, waiting(p, waits, ()));
        self.answers |= !seen.actions.is_empty();
        seen.rect.bottom().min(viewport.bottom())
    }
}

/// The CLI of a paired agent keeps its own permissions, and shows any shared
/// usage figures beside the button.
fn permission_and_usage(ui: &mut Ui, rest: Rect, usage: Option<&togle_session::Usage>) {
    let layout = egui::Layout::left_to_right(Align::Center);
    let builder = UiBuilder::new().id(ui.id().with("paired-permission"));
    let mut line = ui.new_child(builder.max_rect(rest).layout(layout));
    let mode = YoloMode::unavailable(CLI_PERMISSIONS);
    YoloControl::<()>::default().show(&mut line, Density::Desktop, mode, Yolo::default);
    if let Some(usage) = usage
        && line.available_width() > 140.
    {
        line.add_space(10.);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |at| at.as_secs());
        usage_line(&mut line, usage, now);
    }
}

impl Pane {
    pub(super) fn view_id(&self) -> PaneId {
        self.number.map(PaneId::Shell).unwrap_or_default()
    }

    /// Opens the search, or closes it and gives the keyboard back.
    fn look_for_words(&mut self) {
        self.screen.look_for_words(self.position());
        self.focus |= !self.screen.finds_words();
    }

    /// Whether its program takes words from someone who has not seen it yet.
    fn first(&self) -> First {
        if self.fault.is_some() || self.read_only {
            return First::Never;
        }
        match (&self.screen.frame, self.agent) {
            (Some(frame), None) if self.shows_now() => First::of_shell(frame),
            (Some(frame), Some(_)) if self.shows_now() => First::of_agent(frame),
            _ => First::Opens,
        }
    }

    /// Its newest screen came over the connection of now. Until then the one
    /// from before can stand there, or older lines.
    fn shows_now(&self) -> bool {
        self.handle.is_some() && self.screen.frame.is_some() && !self.earlier && self.history == 0
    }

    pub(super) fn takes_keys(&self) -> bool {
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
