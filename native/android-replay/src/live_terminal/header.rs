//! Phone session navigation. Keep the terminal canvas and its input focus
//! separate from navigation, pane selection, clipboard and approval controls.
use super::{
    super::{agents::SessionHost, session_bar::SessionBar},
    ABOVE_KEYS, Around, Below, LiveTerminal, Message, SessionAction, TerminalYolo, ViewAction,
};
use eframe::egui::{self, Ui};
use std::time::Duration;
use togle_native_terminal::{
    terminal_look,
    ui::{
        BarTone, CLI_PERMISSIONS, Density, PHONE_PERMISSIONS, STOPPED_PERMISSIONS, SessionStatus,
        ToolbarIcon, YoloMode, bar_button, bar_button_width, is_agent_report,
        page::{ButtonStyle, Words, button},
        provider_for, terminal_tab,
        thread::{BarAction, SessionFacts, at_row_end},
    },
};

const TOUCH: Density = Density::Touch;
/// How long Select says that the words were copied.
const COPIED: Duration = Duration::from_secs(2);
/// The room for a button beside the tabs.
const BUTTON: f32 = 50.;
/// The side of an icon that a finger presses, and the height of the row below
/// the name.
const ICON: f32 = 42.;
const ROW: f32 = 32.;
/// The room between two buttons.
const GAP: f32 = 7.;

#[derive(Default)]
pub(super) struct Controls {
    pub select: bool,
    pub copy: bool,
    pub paste: bool,
    pub action: Option<ViewAction>,
}

impl Below {
    fn back(self) -> &'static str {
        match self {
            Self::Agents => "Back to Agents",
            Self::Tasks => "Back to Tasks",
            Self::Conversation => "Back to conversation",
        }
    }
}

/// Something works again in a moment. It looks the same until then, so that
/// nothing flickers when another terminal opens.
fn briefly<R>(ui: &mut Ui, works: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        if !works {
            ui.disable();
            ui.set_opacity(1.);
        }
        add(ui)
    })
    .inner
}

/// An icon in the row below the name. The row stays as high as the other
/// buttons in it, and a finger can press a little above and below it.
fn in_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (_, place) = ui.allocate_space(egui::vec2(ICON, ROW));
    let place = egui::Rect::from_center_size(place.center(), egui::Vec2::splat(ICON));
    add(&mut ui.new_child(egui::UiBuilder::new().max_rect(place)))
}

/// Words between the bar and the terminal.
pub(super) fn note(ui: &mut Ui, words: Words, text: &str) {
    ui.add_space(6.);
    words.show(ui, TOUCH, text);
    ui.add_space(6.);
}

/// Why the terminal stopped. Returns whether someone connects it again.
pub(super) fn problem(ui: &mut Ui, text: &str) -> bool {
    const AGAIN: &str = "Reconnect Terminal";
    let row = egui::vec2(ui.available_width(), ICON);
    let middle = egui::Layout::left_to_right(egui::Align::Center);
    let row = ui.allocate_ui_with_layout(row, middle, |ui| {
        let button = bar_button_width(ui, AGAIN);
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width() - button - GAP);
            Words::Problem.show(ui, TOUCH, text);
        });
        ui.add_space((ui.available_width() - button).max(0.));
        bar_button(ui, AGAIN, BarTone::Link, true).clicked()
    });
    row.inner
}

impl LiveTerminal {
    pub(super) fn header(&mut self, ui: &mut Ui, around: &Around<'_>) -> Controls {
        let mut controls = Controls::default();
        let details = !self.keys.pending() && !self.yolo_control.is_open();
        let task = self.task.clone();
        let chat = around.below != Below::Conversation && task.can_read;
        let linked = around.task == Some(SessionAction::Open);
        let bar = SessionBar {
            host: around.host,
            task: Some(&task),
            linked: linked.then_some("View task"),
        };
        let pressed = bar.show(ui, around.below.back(), details, |ui| {
            self.tools(ui, around, &mut controls, (chat, linked));
        });
        match pressed {
            Some(BarAction::Back) => controls.action = Some(ViewAction::Back),
            Some(BarAction::Details) => self.details = true,
            Some(BarAction::Task) if around.ready => {
                controls.action = Some(ViewAction::Task(SessionAction::Open));
            }
            _ => {}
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
                if let Some(action) = around.task
                    && action.button(ui, around.ready && !self.editing)
                {
                    controls.action = Some(ViewAction::Task(action));
                }
                let style = ButtonStyle::Secondary;
                if chat && button(ui, TOUCH, "Chat", style, !self.editing).clicked() {
                    controls.action = Some(ViewAction::Chat);
                }
                Words::Title.show(ui, TOUCH, "Terminal colors and text");
                self.restyled |= terminal_look::controls(ui, TOUCH);
                Words::Note.show(ui, TOUCH, "Hold a word to select it. Drag to extend the selection. In apps that accept mouse clicks, tap with the keyboard open to click.");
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
        around: &Around<'_>,
        controls: &mut Controls,
        (chat, linked): (bool, bool),
    ) {
        let writable = self.writable();
        let paste = self.native_controls() && !self.stopped_master();
        let yolo = is_agent_report(&self.task.agent, self.task.can_read)
            .then(|| self.permissions(writable));
        let mut width = 0.;
        for label in [
            yolo.map(|mode| mode.label()),
            chat.then_some("Chat"),
            linked.then_some("Open task"),
        ]
        .into_iter()
        .flatten()
        {
            if width > 0. {
                width += GAP;
            }
            width += bar_button_width(ui, label);
        }
        if self.error.is_none() {
            let standing = self.task.standing();
            let ended = self.offer.as_ref().is_some_and(|o| o.master_ended);
            let status = if ended && !matches!(standing.state, "failed" | "offline") {
                SessionStatus::Stopped
            } else {
                SessionStatus::from_report(standing.state, false)
            };
            // A longer label must not move the tabs or the on-screen keys
            // as an agent switches between working, waiting and finished.
            let reserved = if self.marking.is_some() {
                bar_button_width(ui, "Copy") + GAP + bar_button_width(ui, "Cancel")
            } else {
                width + if paste { ICON * 2. } else { ICON }
            };
            let room = (ui.available_width() - reserved - 2. * GAP).max(ICON);
            if let Some(words) = standing.says.filter(|_| !ended) {
                status.pill_saying_fitting(ui, TOUCH, &words, room);
            } else {
                status.pill_fitting(ui, TOUCH, room);
            }
        }
        if let Some(marking) = &self.marking {
            let labels = ["Copy", "Cancel"];
            let widths = labels.map(|label| bar_button_width(ui, label));
            at_row_end(ui, widths[0] + GAP + widths[1]);
            ui.spacing_mut().item_spacing.x = GAP;
            let some = !marking.cells.is_empty();
            controls.copy = bar_button(ui, labels[0], BarTone::Link, some).clicked();
            if bar_button(ui, labels[1], BarTone::Plain, true).clicked() {
                self.marking = None;
            }
            return;
        }
        ui.spacing_mut().item_spacing.x = 0.;
        let said = self.copied_at.map(|at| at.elapsed());
        let said = said.filter(|since| *since < COPIED);
        let (icon, label) = match said {
            Some(since) => {
                ui.ctx().request_repaint_after(COPIED - since);
                (ToolbarIcon::MarkDone, "Copied")
            }
            None => (ToolbarIcon::TextSelect, "Select"),
        };
        controls.select = in_row(ui, |ui| {
            ui.add_enabled_ui(!self.screen.is_empty(), |ui| {
                icon.show(ui, TOUCH, said.is_some(), label)
            })
            .inner
            .clicked()
        });
        if paste {
            let paste = |ui: &mut Ui| ToolbarIcon::Paste.show(ui, TOUCH, false, "Paste");
            controls.paste = in_row(ui, |ui| {
                let paste = if self.error.is_some() {
                    ui.add_enabled_ui(false, paste).inner
                } else {
                    briefly(ui, writable, paste)
                };
                paste.clicked()
            });
        }
        if width == 0. {
            return;
        }
        at_row_end(ui, width);
        ui.spacing_mut().item_spacing.x = GAP;
        if let Some(mode) = yolo {
            self.permission_control(ui, around.host, mode);
        }
        if chat && bar_button(ui, "Chat", BarTone::Link, true).clicked() {
            controls.action = Some(ViewAction::Chat);
        }
        if linked && bar_button(ui, "Open task", BarTone::Link, around.ready).clicked() {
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
            // What its computer said last holds until the screen arrives.
            None if self.waits() || (!self.live && self.error.is_none()) => YoloMode {
                enabled: self.task.yolo.is_some_and(|yolo| yolo.enabled),
                control: Err("Open the live agent terminal first."),
            },
            None if self.stopped_master() => YoloMode::unavailable(STOPPED_PERMISSIONS),
            None if self.selected != 0 => YoloMode::unavailable(
                "This is an extra terminal. Select the agent terminal to review its permissions.",
            ),
            None if self.native_controls() => YoloMode::unavailable(CLI_PERMISSIONS),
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
        if !self.native_controls() {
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
        ui.add_space(ABOVE_KEYS);
        // The same room for every tab, with or without Close.
        let width = (ui.available_width() - 2. * BUTTON).max(70.);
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
            let enabled = self.live
                && !self.editing
                && self.marking.is_none()
                && self.history == 0
                && self.typed.keys.is_empty()
                && self.worker.idle()
                && self.selected == previous;
            let buttons = |ui: &mut Ui| {
                let add = can_add
                    && ToolbarIcon::Plus
                        .show(ui, TOUCH, false, "Add terminal")
                        .clicked();
                let close = can_close
                    && ToolbarIcon::Close
                        .show(ui, TOUCH, false, "Close terminal")
                        .clicked();
                (add, close)
            };
            let steady = self.error.is_none() && !self.editing && self.marking.is_none();
            let (add, close) = if steady {
                briefly(ui, enabled, buttons)
            } else {
                ui.add_enabled_ui(false, buttons).inner
            };
            if add {
                self.change_pane(ui, None);
            } else if close {
                self.change_pane(ui, selected);
            }
        });
        if self.selected != previous {
            self.requested_pane = Some(self.selected_pane());
            self.selected = previous;
            ui.ctx().request_repaint();
        }
    }
}
