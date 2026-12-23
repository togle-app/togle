//! Phone session navigation. Keep the terminal canvas and its input focus
//! separate from navigation, pane selection, clipboard and approval controls.
use super::{
    super::{agents::SessionHost, session_bar::SessionBar},
    LiveTerminal, Message, SessionAction, TerminalYolo, ViewAction,
};
use eframe::egui::{self, Ui};
use std::time::Duration;
use togle_native_terminal::ui::{
    BarTone, CLI_PERMISSIONS, Density, PHONE_PERMISSIONS, STOPPED_PERMISSIONS, SessionStatus,
    ToolbarIcon, YoloMode, bar_button, bar_button_width, is_agent_report,
    page::{ButtonStyle, button},
    provider_for, terminal_tab,
    thread::{BarAction, SessionFacts, at_row_end},
};

const TOUCH: Density = Density::Touch;

#[derive(Default)]
pub(super) struct Controls {
    pub select: bool,
    pub copy: bool,
    pub paste: bool,
    pub action: Option<ViewAction>,
}

impl LiveTerminal {
    pub(super) fn header(
        &mut self,
        ui: &mut Ui,
        host: SessionHost<'_>,
        from_chat: bool,
        writable: bool,
        task_action: Option<SessionAction>,
    ) -> Controls {
        let mut controls = Controls::default();
        let back = if from_chat {
            "Back to conversation"
        } else {
            "Back to Agents"
        };
        let details = !self.keys.pending() && !self.yolo_control.is_open();
        let task = self.task.clone();
        let linked = task_action == Some(SessionAction::Open);
        let bar = SessionBar {
            host,
            task: Some(&task),
            linked: linked.then_some("View task"),
        };
        let pressed = bar.show(ui, back, details, |ui| {
            let chat = !from_chat && task.can_read;
            self.tools(ui, host, writable, &mut controls, (chat, linked));
        });
        match pressed {
            Some(BarAction::Back) => controls.action = Some(ViewAction::Back),
            Some(BarAction::Details) => self.details = true,
            Some(BarAction::Task) => controls.action = Some(ViewAction::Task(SessionAction::Open)),
            None => {}
        }
        if self.yolo_control.is_open() {
            self.stop_typing(ui);
        }
        if self.details {
            self.stop_typing(ui);
            let facts = SessionFacts {
                updated: (task.updated_at > 0).then_some(task.updated_at),
                ..SessionFacts::default()
            };
            if bar.sheet(ui, &facts, |ui| {
                if self.selected != 0
                    && let Some(pane) = self.panes.get(self.selected - 1)
                {
                    ui.label(
                        pane.label
                            .clone()
                            .unwrap_or_else(|| format!("Terminal {}", self.selected + 1)),
                    );
                }
                if let Some(action) = task_action
                    && action.button(ui, !self.editing)
                {
                    controls.action = Some(ViewAction::Task(action));
                }
                if !from_chat
                    && self.task.can_read
                    && button(
                        ui,
                        Density::Touch,
                        "Chat",
                        ButtonStyle::Secondary,
                        !self.editing,
                    )
                    .clicked()
                {
                    controls.action = Some(ViewAction::Chat);
                }
                controls.action.is_some()
            }) {
                self.details = false;
            }
        }
        controls
    }

    /// The row below the name. `leads` says whether it goes to the
    /// conversation and to the task of this agent.
    fn tools(
        &mut self,
        ui: &mut Ui,
        host: SessionHost<'_>,
        writable: bool,
        controls: &mut Controls,
        (chat, linked): (bool, bool),
    ) {
        const GAP: f32 = 7.;
        if self.error.is_none() {
            let status = if self.offer.as_ref().is_some_and(|o| o.master_ended) {
                SessionStatus::Stopped
            } else {
                SessionStatus::from_report(&self.task.state, !self.task.pending.is_empty())
            };
            status.pill(ui, TOUCH);
        }
        if let Some(selection) = &self.selection {
            let labels = ["Copy", "Cancel"];
            let widths = labels.map(|label| bar_button_width(ui, label));
            at_row_end(ui, widths[0] + GAP + widths[1]);
            ui.spacing_mut().item_spacing.x = GAP;
            let some = !selection.cells.is_empty();
            controls.copy = bar_button(ui, labels[0], BarTone::Link, some).clicked();
            if bar_button(ui, labels[1], BarTone::Plain, true).clicked() {
                self.selection = None;
            }
            return;
        }
        ui.spacing_mut().item_spacing.x = 0.;
        if self.history > 0 && bar_button(ui, "Live", BarTone::Plain, true).clicked() {
            self.send(Message::History(-(self.history as i32)));
        }
        if self.frame.is_some() {
            let copied = self
                .copied_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2));
            let (icon, label) = if copied {
                (ToolbarIcon::MarkDone, "Copied")
            } else {
                (ToolbarIcon::TextSelect, "Select")
            };
            controls.select = icon.show(ui, TOUCH, copied, label).clicked();
            controls.paste = writable
                && !self.keys.active
                && ToolbarIcon::Paste.show(ui, TOUCH, false, "Paste").clicked();
        }
        let yolo = is_agent_report(&self.task.agent, self.task.can_read)
            .then(|| self.permissions(writable));
        let mut widths = Vec::new();
        widths.extend(yolo.map(|mode| bar_button_width(ui, mode.label())));
        for (shows, label) in [(chat, "Chat"), (linked, "Open task")] {
            widths.extend(shows.then(|| bar_button_width(ui, label)));
        }
        if widths.is_empty() {
            return;
        }
        let width = widths.iter().sum::<f32>() + GAP * (widths.len() - 1) as f32;
        at_row_end(ui, width);
        ui.spacing_mut().item_spacing.x = GAP;
        if let Some(mode) = yolo {
            self.permission_control(ui, host, mode);
        }
        if chat && bar_button(ui, "Chat", BarTone::Link, true).clicked() {
            controls.action = Some(ViewAction::Chat);
        }
        if linked && bar_button(ui, "Open task", BarTone::Link, true).clicked() {
            controls.action = Some(ViewAction::Task(SessionAction::Open));
        }
    }

    /// What this phone can change about the permissions of the agent.
    fn permissions(&self, writable: bool) -> YoloMode<'static, TerminalYolo> {
        match self.yolo {
            Some(yolo) => YoloMode {
                enabled: yolo.enabled(),
                control: if !writable || self.selected != 0 {
                    Err("Open the live agent terminal first.")
                } else if yolo.enabled() && !yolo.controlled {
                    Err("YOLO was enabled on another device. Change it there.")
                } else {
                    Ok(yolo)
                },
            },
            None if self.stopped_master() => YoloMode::unavailable(STOPPED_PERMISSIONS),
            None if self.selected != 0 => YoloMode::unavailable(
                "This is an extra terminal. Select the agent terminal to review its permissions.",
            ),
            None if self.task.native_panes.is_some() => YoloMode::unavailable(CLI_PERMISSIONS),
            _ => YoloMode::unavailable(PHONE_PERMISSIONS),
        }
    }

    fn permission_control(
        &mut self,
        ui: &mut Ui,
        host: SessionHost<'_>,
        mode: YoloMode<'_, TerminalYolo>,
    ) {
        if self.keys.pending() {
            self.yolo_control.dismiss();
            bar_button(ui, mode.label(), BarTone::Plain, false);
            return;
        }
        let title = format!("{} · {}", host.title(&self.task), host.name);
        if let Some((reviewed, enabled)) = self.yolo_control.show(ui, TOUCH, mode, &title) {
            self.send(Message::Yolo(enabled, reviewed));
        }
    }

    pub(super) fn tabs(&mut self, ui: &mut Ui) {
        if self.panes.is_empty() && self.offer.is_none() {
            return;
        }
        let previous = self.selected;
        let reveal = std::mem::take(&mut self.reveal_tab);
        let selected = self.selected_pane();
        let can_add = self
            .offer
            .as_ref()
            .is_some_and(|o| o.allows(&o.token, None));
        let can_close = selected.as_deref().is_some_and(|id| {
            self.offer
                .as_ref()
                .is_some_and(|o| o.allows(&o.token, Some(id)))
        });
        let width = (ui.available_width() - 50. * (u8::from(can_add) + u8::from(can_close)) as f32)
            .max(70.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.add_enabled_ui(!self.editing, |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt(("terminal-pane-tabs", &self.host, &self.task.key))
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .max_width(width)
                    .max_height(46.)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = 42.;
                            let primary = terminal_tab(
                                ui,
                                super::super::agents::program(&self.task),
                                provider_for(&self.task.agent),
                                previous == 0,
                            );
                            if primary.clicked() {
                                self.selected = 0;
                            }
                            if reveal && previous == 0 {
                                primary.scroll_to_me(Some(egui::Align::Center));
                            }
                            for (index, pane) in self.panes.iter().enumerate() {
                                let label = pane
                                    .label
                                    .clone()
                                    .unwrap_or_else(|| format!("Terminal {}", index + 2));
                                let tab = ui
                                    .push_id(&pane.id, |ui| {
                                        terminal_tab(ui, &label, None, previous == index + 1)
                                    })
                                    .inner;
                                if tab.clicked() {
                                    self.selected = index + 1;
                                }
                                if reveal && previous == index + 1 {
                                    tab.scroll_to_me(Some(egui::Align::Center));
                                }
                            }
                        });
                    });
            });
            let enabled = !self.editing
                && self.selection.is_none()
                && self.history == 0
                && self.pending_input.is_empty()
                && self.worker.idle()
                && self.selected == previous;
            ui.add_enabled_ui(enabled, |ui| {
                if can_add
                    && ToolbarIcon::Plus
                        .show(ui, Density::Touch, false, "Add terminal")
                        .clicked()
                {
                    self.change_pane(ui, None);
                }
                if can_close
                    && ToolbarIcon::Close
                        .show(ui, Density::Touch, false, "Close terminal")
                        .clicked()
                {
                    self.change_pane(ui, selected);
                }
            });
        });
        if self.selected != previous {
            self.requested_pane = Some(self.selected_pane());
            self.selected = previous;
            ui.ctx().request_repaint();
        }
    }
}
