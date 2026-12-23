//! Pane membership is supplied by the host. Keep UI selection by pane ID,
//! even when a sibling closes and the positions of later tabs change.
use super::{DevicePane, Frame, LiveTerminal, Message, TerminalYolo};
use eframe::egui::Ui;
use std::sync::{Arc, Mutex};
use togle_session::PaneOffer;

pub(super) type Screen = Arc<Mutex<Mailbox>>;

#[derive(Default)]
pub(super) struct Mailbox {
    pub master_closed: bool,
    pub result: Option<Result<Rendered, String>>,
    pub closed: Vec<String>,
    pub added: Option<String>,
    pub edited: bool,
}

pub(super) struct Rendered {
    pub pane: Option<String>,
    pub frame: Frame,
    pub history: u32,
    pub yolo: Option<TerminalYolo>,
    pub offer: Option<PaneOffer>,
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

    pub(super) fn receive_screen(&mut self) -> bool {
        let mailbox = std::mem::take(&mut *self.latest.lock().unwrap());
        if mailbox.master_closed {
            self.selected = 0;
            self.panes.clear();
            return true;
        }
        for closed in mailbox.closed {
            if let Some(index) = self.panes.iter().position(|pane| pane.id == closed) {
                self.panes.remove(index);
                if self.selected == index + 1 {
                    self.selected = 0;
                    self.reveal_tab = true;
                    self.frame = None;
                    self.history = 0;
                    self.selection = None;
                    self.pending_input.clear();
                    self.input_since = None;
                    self.keys = Default::default();
                    self.gesture = None;
                    self.yolo = None;
                    self.offer = None;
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
                        self.frame = None;
                        self.offer = None;
                        return false;
                    };
                    self.reveal_tab |= self.selected != index;
                    self.selected = index;
                }
                self.offer = render.offer;
                if self.stopped_master() {
                    if !self.pending_input.is_empty() {
                        *self.notice.lock().unwrap() =
                            Some("The agent exited before the last keys could be sent.".into());
                    }
                    self.pending_input.clear();
                    self.input_since = None;
                    self.keys = Default::default();
                }
                self.frame = Some(render.frame);
                self.history = render.history;
                self.yolo = render.yolo;
                if let Some(added) = mailbox
                    .added
                    .filter(|id| self.panes.iter().any(|pane| pane.id == *id))
                {
                    self.requested_pane = Some(Some(added));
                }
            }
            Some(Err(error)) => {
                self.frame = None;
                self.offer = None;
                self.error = Some(error);
                self.editing = false;
            }
            // An old lease can still have a final frame in flight after a tap.
            _ => {}
        }
        false
    }

    pub(super) fn change_pane(&mut self, ui: &mut Ui, close: Option<String>) {
        let Some(offer) = &self.offer else { return };
        if !offer.allows(&offer.token, close.as_deref())
            || self.editing
            || self.requested_pane.is_some()
            || !self.pending_input.is_empty()
            || self.selection.is_some()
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
            *self.notice.lock().unwrap() =
                Some("Check the terminal connection and try again.".into());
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
