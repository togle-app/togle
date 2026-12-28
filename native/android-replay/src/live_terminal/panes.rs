//! Pane membership is supplied by the host. Keep UI selection by pane ID,
//! even when a sibling closes and the positions of later tabs change.
use super::{DevicePane, LiveTerminal, Message, TerminalYolo};
use eframe::egui::Ui;
use togle_native_terminal::{Frame, canvas::ScreenPlace};
use togle_session::{AgentStatus, PaneOffer, TerminalMarks};

#[derive(Default)]
pub(super) struct Mailbox {
    pub master_closed: bool,
    pub result: Option<Result<Rendered, String>>,
    /// The host does not show this terminal to this phone any more.
    pub denied: bool,
    /// The last keys did not go to the program.
    pub refused: bool,
    pub lines: Option<Lines>,
    pub closed: Vec<String>,
    pub added: Option<String>,
    pub edited: bool,
}

/// The live screen.
pub(super) struct Rendered {
    pub pane: Option<String>,
    /// None for an input receipt or a status change on the same screen.
    pub frame: Option<Frame>,
    /// Explicit links and wrapped lines belong to these exact cells.
    pub marks: TerminalMarks,
    /// None from an older host.
    pub place: Option<ScreenPlace>,
    /// Byte count that accompanied the actual pixels. A later receipt
    /// can arrive in the same batch, before the phone paints this screen.
    /// Without a frame it says that the last one still stood by then.
    pub frame_taken: Option<u64>,
    /// Latest input receipt, even if there is no new screen.
    pub taken: Option<u64>,
    /// The host takes keys while others are on their way.
    pub instant: bool,
    /// It is a shell, and the host answers questions about it.
    pub helps: bool,
    /// How many rows back an older host shows its terminal.
    pub history: u32,
    pub yolo: Option<TerminalYolo>,
    pub usage: Option<togle_session::Usage>,
    pub offer: Option<PaneOffer>,
    pub agent_status: Option<AgentStatus>,
}

impl Rendered {
    /// The status belongs to the group even when a shell is selected.
    fn status(&self) -> Option<AgentStatus> {
        if self.offer.as_ref().is_some_and(|offer| offer.master_ended) {
            Some(match self.agent_status {
                Some(status @ (AgentStatus::Failed | AgentStatus::Offline)) => status,
                _ => AgentStatus::Stopped,
            })
        } else {
            self.agent_status
        }
    }
}

impl Mailbox {
    /// The worker may see a receipt before the UI has consumed its screen.
    /// Preserve that screen without cloning it or leaking it into a new tab.
    pub(super) fn publish(&mut self, mut next: Rendered) {
        if next.frame.is_none()
            && let Some(Ok(previous)) = self.result.take()
            && next.pane == previous.pane
            && next.history == previous.history
        {
            // A screen that nobody has painted yet keeps its own count.
            if previous.frame.is_some() || next.frame_taken.is_none() {
                next.frame_taken = previous.frame_taken;
            }
            next.frame = previous.frame;
            next.place = previous.place;
            next.marks = previous.marks;
            next.taken = next.taken.max(previous.taken);
        }
        self.result = Some(Ok(next));
    }
}

/// Earlier lines, unless the host had none to send.
pub(super) struct Lines {
    pub pane: Option<String>,
    pub page: Option<(Frame, ScreenPlace, TerminalMarks)>,
}

fn reconcile(
    panes: &mut Vec<DevicePane>,
    selected: Option<&str>,
    offer: &PaneOffer,
) -> Option<usize> {
    let index = match selected {
        None => 0,
        Some(id) => offer.panes.iter().position(|p| p.id == id)? + 1,
    };
    *panes = offer
        .panes
        .iter()
        .map(|p| DevicePane {
            id: p.id.clone(),
            label: (!p.label.is_empty() && p.label != "Project shell").then(|| p.label.clone()),
        })
        .collect();
    Some(index)
}

impl LiveTerminal {
    pub(super) fn stopped_master(&self) -> bool {
        self.selected == 0 && self.offer.as_ref().is_some_and(|o| o.master_ended)
    }

    /// Lets go of the last screens of this agent's terminals. `kept` says
    /// which ones may stay.
    fn forget_screens(&self, kept: impl Fn(Option<&str>) -> bool) {
        self.screens.forget(|key| {
            key.host == self.host && key.task == self.task.key && !kept(key.pane.as_deref())
        });
    }

    fn observe(&mut self, status: Option<AgentStatus>) {
        if let Some(status) = status
            && (self.task.state != status.as_str() || self.task.standing().state != status.as_str())
        {
            self.task.observe_status(status);
            self.status_update = Some(status);
            // Each wait asks something else.
            self.requests_read = None;
        }
    }

    /// Chat shares this stream. Follow the agent without reflowing hidden
    /// frames, and discard a revoked screen even if nobody opens it again.
    pub(in crate::phone) fn receive_hidden(&mut self) -> bool {
        let mailbox = self.shared.mailbox();
        if mailbox.denied || mailbox.master_closed {
            drop(mailbox);
            return self.receive_screen();
        }
        let status = match &mailbox.result {
            Some(Ok(render)) if render.pane == self.selected_pane() => render.status(),
            _ => None,
        };
        drop(mailbox);
        self.observe(status);
        false
    }

    /// Returns true once the agent and all its terminals are gone.
    pub(super) fn receive_screen(&mut self) -> bool {
        // The previous worker may have withdrawn the cached page after
        // this one opened it but before our own connection answered.
        if !self.live && !self.screen.is_empty() && !self.screen.is_kept() {
            self.forget_screen();
            self.show_pane();
        }
        let mailbox = std::mem::take(&mut *self.shared.mailbox());
        if mailbox.master_closed {
            self.status_update = Some(AgentStatus::Stopped);
            self.selected = 0;
            self.panes.clear();
            self.forget_screen();
            self.forget_screens(|_| false);
            return true;
        }
        for closed in mailbox.closed {
            if let Some(index) = self.panes.iter().position(|pane| pane.id == closed) {
                self.panes.remove(index);
                if self.selected == index + 1 {
                    self.selected = 0;
                    self.reveal_tab = true;
                    self.forget_screen();
                    self.show_pane();
                } else if self.selected > index + 1 {
                    self.selected -= 1;
                    self.reveal_tab = true;
                }
            }
        }
        if mailbox.edited {
            self.editing = false;
        }
        match mailbox.result {
            Some(Ok(render)) if render.pane == self.selected_pane() => {
                if let Some(offer) = &render.offer {
                    let Some(index) = reconcile(&mut self.panes, render.pane.as_deref(), offer)
                    else {
                        // The selected shell closed while the host was reading the screen.
                        self.live = false;
                        return false;
                    };
                    self.reveal_tab |= self.selected != index;
                    self.selected = index;
                    self.forget_screens(|pane| {
                        pane.is_none_or(|id| self.panes.iter().any(|pane| pane.id == id))
                    });
                }
                self.observe(render.status());
                self.offer = render.offer;
                if self.stopped_master() {
                    if !self.typed.keys.is_empty() {
                        self.shared
                            .say("The agent exited before the last keys could be sent.");
                    }
                    self.drop_typed();
                    self.keys = Default::default();
                }
                self.typed.instant = render.instant;
                self.shells.helps = render.helps;
                if let Some(frame) = render.frame {
                    self.rows = frame.rows.len();
                    if render.history == 0 {
                        self.came(frame, render.place, render.marks, render.frame_taken);
                    } else {
                        self.came_earlier(frame, render.marks);
                    }
                    self.live = true;
                    self.history = render.history;
                } else if render.history == 0 {
                    self.still(render.frame_taken);
                }
                if render.history == 0 {
                    self.receipt(render.taken);
                }
                self.yolo = render.yolo;
                if render.usage.is_some() {
                    self.usage = render.usage;
                }
                if let Some(added) = mailbox
                    .added
                    .filter(|id| self.panes.iter().any(|pane| pane.id == *id))
                {
                    self.requested_pane = Some(Some(added));
                }
            }
            Some(Err(error)) => {
                self.failed(error);
                if mailbox.denied {
                    self.forget_screen();
                    self.forget_screens(|_| false);
                    // Revoking Terminal says nothing about the agent's
                    // connection or whether its Chat is still available.
                    self.status_update = None;
                    self.offer = None;
                    self.yolo = None;
                    self.usage = None;
                    self.yolo_control.dismiss();
                    self.requested_pane = None;
                    self.keys = Default::default();
                    return false;
                }
            }
            // An old lease can still have a final frame in flight after a tap.
            _ => {}
        }
        if mailbox.refused {
            self.drop_typed();
        }
        if let Some(lines) = mailbox.lines
            && lines.pane == self.selected_pane()
        {
            match lines.page {
                Some((frame, place, marks)) => self.screen.add_marked(frame, place, marks),
                None => self.screen.unanswered(),
            }
        }
        false
    }

    pub(super) fn change_pane(&mut self, ui: &mut Ui, close: Option<String>) {
        let Some(offer) = &self.offer else { return };
        if !offer.allows(&offer.token, close.as_deref())
            || !self.live
            || self.editing
            || self.requested_pane.is_some()
            || !self.typed.keys.is_empty()
            || self.marking.is_some()
            || self.history != 0
            || !self.worker.idle()
        {
            return;
        }
        if self
            .worker
            .try_send(Message::Edit {
                token: offer.token.clone(),
                pane: self.selected_pane(),
                close,
            })
            .is_ok()
        {
            self.editing = true;
            ui.memory_mut(|m| m.surrender_focus(self.input_id()));
            ui.ctx().request_repaint();
        } else {
            self.shared
                .say("Check the terminal connection and try again.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::SharedTerminalPane;

    #[test]
    fn a_closed_sibling_never_redirects_the_keyboard_to_another_tab() {
        let mut panes = Vec::new();
        let mut review = PaneOffer {
            master_ended: false,
            token: "t".repeat(22),
            panes: ["a", "b", "c"]
                .map(|id| SharedTerminalPane {
                    id: format!("pane/{}", id.repeat(22)),
                    label: "Project shell".into(),
                })
                .to_vec(),
        };
        let selected = review.panes[1].id.clone();
        assert!(review.allows(&review.token, None));
        review.master_ended = true;
        assert!(!review.allows(&review.token, None));
        assert!(review.allows(&review.token, Some(&selected)));
        assert_eq!(reconcile(&mut panes, Some(&selected), &review), Some(2));
        review.panes.remove(0);
        assert_eq!(reconcile(&mut panes, Some(&selected), &review), Some(1));
        assert_eq!(panes[0].id, selected);
        review.panes.remove(0);
        assert_eq!(reconcile(&mut panes, Some(&selected), &review), None);
        assert_eq!(reconcile(&mut panes, None, &review), Some(0));
    }
}
