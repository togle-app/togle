//! The line below the terminal: how it is, YOLO, and what a finger needs to
//! mark, to paste and to type. The keys take its place while someone types.
use super::{
    super::{agents::YoloReview, clipboard::Clipboard},
    Around, Below, LiveTerminal, Marking, Message, TerminalYolo, ViewAction,
};
use eframe::egui::Ui;
use std::{
    borrow::Cow,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    canvas::Selection,
    pages::{
        team::Slot,
        terminal::{Connection, Foot, FootPress, Tools, foot},
    },
    theme::palette,
    ui::{
        CLI_PERMISSIONS, Density, PHONE_PERMISSIONS, STOPPED_PERMISSIONS, SessionStatus, YoloMode,
        bar_button_width, is_agent_report,
    },
    view,
};

/// How long the line says that the words were copied.
const COPIED: Duration = Duration::from_secs(2);

impl LiveTerminal {
    pub(super) fn foot(
        &mut self,
        ui: &mut Ui,
        clipboard: &Clipboard,
        around: &Around<'_>,
    ) -> Option<ViewAction> {
        let review = YoloReview::of(&self.task, &around.host, true);
        let mut permission = self.yolo_control;
        let mut answer = None;
        let mut control = None;
        if let Some(mode) = self.permissions() {
            let width = bar_button_width(ui, mode.label());
            let (review, yolo, answer) = (&review, &mut permission, &mut answer);
            let draw = move |ui: &mut Ui| {
                *answer = yolo.show(ui, Density::Touch, mode, || review.page.clone());
            };
            control = Some((width, Box::new(draw) as Slot<'_>));
        }
        let asks = control.is_some();
        let page = Foot {
            connection: self.connection(),
            control,
            tools: self.tools(ui, around),
        };
        let page = foot(palette(ui.visuals()), page, ui.available_width());
        let seen = view::show_flow(ui, page);
        if !asks {
            // Nothing shows the open question any more.
            permission.dismiss();
        }
        self.yolo_control = permission;
        if let Some((reviewed, enabled)) = answer {
            let seen = enabled.then_some(review.seen);
            self.send(Message::Yolo {
                enabled,
                reviewed,
                seen,
            });
        }
        let press = seen.actions.first().copied()?;
        ui.ctx().request_repaint();
        match press {
            FootPress::Chat => return self.leaves(ui, ViewAction::Chat),
            FootPress::Mark => self.mark(ui),
            FootPress::Copy => self.copy(clipboard),
            FootPress::Cancel => self.marking = None,
            FootPress::Paste => self.wants_paste = true,
            FootPress::Type => self.wants_keys = true,
            FootPress::Rest => {}
        }
        None
    }

    fn connection(&self) -> Connection {
        if self.error.is_some() {
            return Connection::Offline;
        }
        if !self.live {
            return Connection::Opens;
        }
        let reads = !self.native_controls();
        // The state is that of the agent. A shell beside it is just there.
        if self.selected != 0 {
            return Connection::Live {
                state: SessionStatus::Idle,
                says: None,
                reads,
            };
        }
        let standing = self.task.standing();
        let ended = self.offer.as_ref().is_some_and(|o| o.master_ended);
        let state = if ended && !matches!(standing.state, "failed" | "offline") {
            SessionStatus::Stopped
        } else {
            SessionStatus::from_report(standing.state, false)
        };
        let says = standing.says.filter(|_| !ended);
        Connection::Live {
            state,
            says: says.map(Cow::into_owned),
            reads,
        }
    }

    fn tools(&self, ui: &Ui, around: &Around<'_>) -> Tools {
        if let Some(marking) = &self.marking {
            return Tools::Marks(!marking.cells.is_empty());
        }
        let copied = self.copied_at.map(|at| at.elapsed());
        let copied = copied.filter(|since| *since < COPIED);
        if let Some(since) = copied {
            ui.ctx().request_repaint_after(COPIED - since);
        }
        // The header of a Geni session has a Chat of its own.
        let leads = around.geni.as_ref().is_some_and(|one| one.linked.is_some());
        let types = self.native_controls() && !self.stopped_master();
        Tools::All {
            chat: around.below != Below::Conversation && self.task.can_read && !leads,
            marks: !self.screen.is_empty(),
            copied: copied.is_some(),
            types: types.then_some(self.error.is_none()),
        }
    }

    /// What this phone can change about the permissions of the agent. A shell
    /// has none, and nobody changes them while words are marked.
    fn permissions(&self) -> Option<YoloMode<'static, TerminalYolo>> {
        let asks = self.selected == 0 && self.marking.is_none();
        if !asks || !is_agent_report(&self.task.agent, self.task.can_read) {
            return None;
        }
        Some(match self.yolo {
            Some(yolo) => YoloMode {
                enabled: yolo.enabled(),
                control: if !self.writable() {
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
            None if self.native_controls() => YoloMode::unavailable(CLI_PERMISSIONS),
            None => YoloMode::unavailable(PHONE_PERMISSIONS),
        })
    }

    /// Stops the rows in view, so that someone can mark words in them.
    fn mark(&mut self, ui: &Ui) {
        self.wants_keys = false;
        let rows = self.screen.freeze(ui);
        self.marking = rows.map(|rows| Marking {
            rows,
            cells: Selection::default(),
        });
        let input = self.input_id();
        ui.memory_mut(|memory| memory.surrender_focus(input));
    }

    fn copy(&mut self, clipboard: &Clipboard) {
        let Some(marking) = self.marking.take() else {
            return;
        };
        let text = marking.rows.text(&marking.cells);
        if text.is_empty() {
            self.marking = Some(marking);
        } else if clipboard.copy(&text).is_ok() {
            self.copied_at = Some(Instant::now());
        } else {
            self.marking = Some(marking);
            self.shared.say("Could not copy to the clipboard.");
        }
    }
}
