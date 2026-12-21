use eframe::egui;
use togle_session::{
    PairedChat, PairedChatAction, PairedChatDraft, PairedChatPrompt, PairedReplyState,
};

#[derive(Default)]
pub(super) struct ChatControls {
    pub view: PairedChat,
    pub sending: bool,
    pub notice: Option<String>,
    pub local: LocalChat,
    pub retry_draft: bool,
    pub clear_reply: Option<String>,
    pub check_send: bool,
}

#[derive(Default)]
pub(super) struct LocalChat {
    pub draft: String,
    local_reply: Option<LocalReply>,
    pub saved: Option<PairedChatDraft>,
    pub changed_scope: bool,
}

struct LocalReply {
    id: Option<String>,
    text: String,
    status: LocalDelivery,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum LocalDelivery {
    Sending,
    Accepted,
    Unconfirmed,
}

impl ChatControls {
    pub fn confirm(&mut self, mut view: PairedChat) {
        let verified = view.draft.is_some();
        if !verified && self.local.saved.is_some() {
            view.can_send = false;
            if view.draft_error.is_none() {
                view.draft_error =
                    Some("The paired host could not verify the saved conversation.".into());
            }
        }
        if let Some(saved) = view.draft.take() {
            let changed_scope = self
                .local
                .saved
                .as_ref()
                .is_some_and(|previous| previous.scope != saved.scope);
            let keep_edit = self.draft_unsaved()
                || (self.local.saved.is_none() && !self.local.draft.is_empty())
                || (changed_scope && !self.local.draft.is_empty());
            self.local.changed_scope = (changed_scope || self.local.changed_scope) && keep_edit;
            self.use_snapshot(saved, !keep_edit);
            self.check_send = false;
        }
        if (verified || self.local.saved.is_none())
            && let Some(local) = &mut self.local.local_reply
            && let Some(receipt) = view
                .receipts
                .iter()
                .find(|receipt| Some(&receipt.id) == local.id.as_ref())
        {
            if receipt.state == PairedReplyState::Unconfirmed {
                local.status = LocalDelivery::Unconfirmed;
            } else {
                self.local.local_reply = None;
            }
        }
        self.view = view;
    }

    pub fn draft_unsaved(&self) -> bool {
        self.local
            .saved
            .as_ref()
            .is_some_and(|saved| saved.text != self.local.draft)
    }

    pub fn use_snapshot(&mut self, saved: PairedChatDraft, restore_text: bool) {
        if restore_text {
            self.local.draft.clone_from(&saved.text);
            self.local.changed_scope = false;
        }
        let previous = self.local.local_reply.take();
        self.local.local_reply = saved.pending.as_ref().map(|pending| LocalReply {
            id: Some(pending.id.clone()),
            text: pending.text.clone(),
            status: previous
                .as_ref()
                .filter(|reply| reply.id.as_ref() == Some(&pending.id))
                .map_or(LocalDelivery::Unconfirmed, |reply| reply.status),
        });
        self.local.saved = Some(saved);
    }

    pub fn durable_send_started(&mut self, saved: PairedChatDraft, sending: bool) {
        self.use_snapshot(saved, true);
        self.sending = sending;
        self.check_send = false;
        if sending && let Some(reply) = &mut self.local.local_reply {
            reply.status = LocalDelivery::Sending;
        }
    }

    pub fn submitted(&mut self, is_reply: bool, message_id: Option<String>) {
        self.sending = true;
        self.notice = None;
        if is_reply && self.local.local_reply.is_none() {
            self.local.local_reply = Some(LocalReply {
                id: message_id,
                text: std::mem::take(&mut self.local.draft),
                status: LocalDelivery::Sending,
            });
        }
    }

    pub fn waiting_for_receipt(&self) -> bool {
        self.local.local_reply.is_some()
    }

    pub fn leave(&mut self) -> Option<LocalChat> {
        let mut local = std::mem::take(self).local;
        if let Some(reply) = local
            .local_reply
            .as_mut()
            .filter(|reply| reply.status == LocalDelivery::Sending)
        {
            reply.status = LocalDelivery::Unconfirmed;
        }
        (!local.draft.is_empty()
            || local.local_reply.is_some()
            || local
                .saved
                .as_ref()
                .is_some_and(|saved| !saved.text.is_empty()))
        .then_some(local)
    }

    pub fn finished(&mut self, error: Option<String>) {
        self.sending = false;
        if let Some(reply) = self
            .local
            .local_reply
            .as_mut()
            .filter(|reply| reply.status == LocalDelivery::Sending)
        {
            reply.status = if error.is_some() {
                LocalDelivery::Unconfirmed
            } else {
                LocalDelivery::Accepted
            };
        }
        self.notice = error;
        self.view.pending.clear();
        self.view.can_send = false;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, busy: bool, fresh: bool) -> Option<PairedChatAction> {
        let mut request = None;
        let can_send = fresh
            && self.view.can_send
            && !self.waiting_for_receipt()
            && !self.check_send
            && !self.draft_unsaved()
            && !self.local.changed_scope;
        if (fresh && self.view.can_send) || !self.local.draft.is_empty() {
            let too_long = self.local.draft.len() > 4000;
            egui::TopBottomPanel::bottom(ui.id().with("paired-chat-composer"))
                .exact_height(if too_long { 88.0 } else { 66.0 })
                .show_inside(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 48.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let valid = !too_long && !self.local.draft.trim().is_empty();
                            if ui
                                .add_enabled(can_send && valid && !busy, egui::Button::new("Send"))
                                .clicked()
                            {
                                request = Some(PairedChatAction::Send {
                                    text: self.local.draft.clone(),
                                });
                            }
                            egui::ScrollArea::vertical()
                                .max_height(48.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut self.local.draft)
                                            .hint_text("Reply to this agent")
                                            .desired_rows(2)
                                            .desired_width(f32::INFINITY),
                                    );
                                });
                        },
                    );
                    if too_long {
                        ui.label("Replies can be up to 4 KB.");
                    }
                });
        }
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for message in &self.view.messages {
                    if message.user {
                        ui.strong("You");
                    }
                    ui.add(egui::Label::new(&message.text).selectable(true));
                    if message.user
                        && message.cursor.as_ref().is_some_and(|cursor| {
                            self.view.receipts.iter().any(|receipt| {
                                receipt.state == PairedReplyState::Delivered
                                    && receipt.cursor.as_ref() == Some(cursor)
                            })
                        })
                    {
                        ui.small("✓✓ Delivered");
                    }
                    ui.add_space(8.0);
                }
                for receipt in self
                    .view
                    .receipts
                    .iter()
                    .filter(|receipt| receipt.state != PairedReplyState::Delivered)
                    .filter(|receipt| {
                        self.local
                            .local_reply
                            .as_ref()
                            .and_then(|local| local.id.as_ref())
                            != Some(&receipt.id)
                    })
                {
                    if let Some(text) = &receipt.text {
                        ui.strong("You");
                        ui.label(text);
                    }
                    ui.small(match receipt.state {
                        PairedReplyState::Queued => "✓ Queued",
                        PairedReplyState::Unconfirmed => "Delivery not confirmed",
                        PairedReplyState::Delivered => unreachable!(),
                    });
                    ui.add_space(8.0);
                }
                if let Some(reply) = &self.local.local_reply {
                    ui.strong("You");
                    ui.label(&reply.text);
                    ui.small(match reply.status {
                        LocalDelivery::Sending => "Sending…",
                        LocalDelivery::Accepted => "Accepted by host",
                        LocalDelivery::Unconfirmed => "Delivery not confirmed",
                    });
                    if reply.status != LocalDelivery::Sending
                        && ui
                            .add_enabled(
                                !busy && !self.check_send,
                                egui::Button::new("Copy and clear"),
                            )
                            .clicked()
                    {
                        ui.ctx().copy_text(reply.text.clone());
                        if self.local.saved.is_some() {
                            self.clear_reply = reply.id.clone();
                        } else {
                            self.local.local_reply = None;
                        }
                    }
                    ui.add_space(8.0);
                }
                if self.sending
                    && self
                        .local
                        .local_reply
                        .as_ref()
                        .is_none_or(|reply| reply.status != LocalDelivery::Sending)
                {
                    ui.label("Sending to the paired host…");
                }
                for pending in self.view.pending.iter().filter(|_| fresh) {
                    ui.push_id(&pending.id, |ui| {
                        ui.group(|ui| match &pending.prompt {
                            PairedChatPrompt::Question { question, choices } => {
                                ui.strong("Question from the agent");
                                ui.label(question);
                                for (index, choice) in choices.iter().enumerate() {
                                    if ui.add_enabled(!busy, egui::Button::new(choice)).clicked() {
                                        request = Some(PairedChatAction::Choice {
                                            request: pending.id.clone(),
                                            index,
                                        });
                                    }
                                }
                            }
                            PairedChatPrompt::Command {
                                command,
                                folder,
                                approval,
                            } => {
                                ui.strong("Command approval");
                                ui.add(
                                    egui::Label::new(egui::RichText::new(command).monospace())
                                        .selectable(true),
                                );
                                ui.label(folder);
                                ui.horizontal(|ui| {
                                    for (allow, label) in [(true, "Approve once"), (false, "Deny")]
                                    {
                                        if ui.add_enabled(!busy, egui::Button::new(label)).clicked()
                                        {
                                            request = Some(PairedChatAction::Decide {
                                                request: pending.id.clone(),
                                                approval: approval.clone(),
                                                allow,
                                            });
                                        }
                                    }
                                });
                            }
                        })
                    });
                    ui.add_space(8.0);
                }
            });
        request
    }

    pub fn draft_recovery(&mut self, ui: &mut egui::Ui) {
        if !self.draft_unsaved() && !self.local.changed_scope {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(if self.local.changed_scope {
                "This draft belongs to the previous pairing."
            } else {
                "Draft not saved."
            });
            if ui
                .add_enabled(
                    !self.local.changed_scope && !self.check_send,
                    egui::Button::new("Save this draft"),
                )
                .clicked()
            {
                self.retry_draft = true;
            }
            if ui.button("Copy draft").clicked() {
                ui.ctx().copy_text(self.local.draft.clone());
            }
            if let Some(saved) = &self.local.saved
                && ui.button("Use saved draft").clicked()
            {
                self.local.draft.clone_from(&saved.text);
                self.local.changed_scope = false;
                self.notice = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{PairedChatRequest, SecretText};

    #[test]
    fn saved_snapshots_keep_unsaved_local_text_separate_from_a_conflict() {
        let mut chat = ChatControls::default();
        let view = |scope: &str, version, draft: &str| PairedChat {
            draft: Some(PairedChatDraft {
                scope: scope.into(),
                runner: "codex".into(),
                conversation: "f".repeat(64),
                version,
                text: draft.into(),
                pending: None,
            }),
            ..PairedChat::default()
        };
        chat.confirm(view("scope-one", 1, "Saved text"));
        assert_eq!(chat.local.draft, "Saved text");
        chat.local.draft = "My unsaved edit".into();
        chat.confirm(view("scope-one", 2, "Another window's draft"));
        assert_eq!(chat.local.draft, "My unsaved edit");
        assert_eq!(chat.local.saved.as_ref().unwrap().version, 2);
        assert!(chat.draft_unsaved());
        chat.confirm(view("scope-two", 0, ""));
        assert_eq!(chat.local.draft, "My unsaved edit");
        assert!(chat.local.changed_scope);
    }

    #[test]
    fn unresolved_reply_survives_navigation_and_only_its_receipt_changes_it() {
        let mut chat = ChatControls::default();
        chat.local.draft = "Original text".into();
        chat.submitted(true, Some("original".into()));
        chat.local.draft = "Next draft".into();
        assert!(chat.waiting_for_receipt());
        let local = chat.leave().unwrap();
        assert_eq!(local.local_reply.as_ref().unwrap().text, "Original text");
        assert!(local.local_reply.as_ref().unwrap().status == LocalDelivery::Unconfirmed);
        chat.local = local;
        let report = |id: &str, state| PairedChat {
            receipts: vec![togle_session::PairedChatReceipt {
                id: id.into(),
                state,
                cursor: None,
                text: None,
            }],
            ..PairedChat::default()
        };
        chat.confirm(report("unrelated", PairedReplyState::Delivered));
        chat.confirm(report("original", PairedReplyState::Unconfirmed));
        assert!(chat.waiting_for_receipt());
        chat.confirm(report("original", PairedReplyState::Queued));
        assert!(!chat.waiting_for_receipt());
        assert_eq!(chat.local.draft, "Next draft");
    }

    #[test]
    fn paired_chat_renders_clickable_send_and_review_controls() {
        let mut chat = ChatControls {
            local: LocalChat {
                draft: "Fixture reply".into(),
                ..LocalChat::default()
            },
            view: PairedChat {
                can_send: true,
                pending: vec![PairedChatRequest {
                    id: "7".into(),
                    prompt: PairedChatPrompt::Command {
                        command: "git status".into(),
                        folder: "/fixture".into(),
                        approval: SecretText("x".repeat(43)),
                    },
                }],
                ..PairedChat::default()
            },
            ..ChatControls::default()
        };
        let ctx = egui::Context::default();
        let mut draw = |events| {
            let mut request = None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(530.0, 325.0),
                    )),
                    events,
                    ..egui::RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| request = chat.show(ui, false, true));
                },
            );
            (output, request)
        };
        let (output, _) = draw(vec![]);
        for label in ["Send", "Approve once", "Deny"] {
            let bounds = output
                .shapes
                .iter()
                .find_map(|shape| {
                    let egui::Shape::Text(text) = &shape.shape else {
                        return None;
                    };
                    if text.galley.text() != label {
                        return None;
                    }
                    let bounds = text.visual_bounding_rect();
                    assert!(shape.clip_rect.contains_rect(bounds), "{label} is clipped");
                    Some(bounds)
                })
                .expect("visible paired Chat button");
            let position = bounds.center();
            let pointer = |pressed| egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw(vec![egui::Event::PointerMoved(position), pointer(true)]);
            let (_, request) = draw(vec![pointer(false)]);
            match (label, request) {
                ("Send", Some(PairedChatAction::Send { text })) => {
                    assert_eq!(text, "Fixture reply")
                }
                (
                    "Approve once" | "Deny",
                    Some(PairedChatAction::Decide {
                        request,
                        approval,
                        allow,
                    }),
                ) => {
                    assert_eq!(request, "7");
                    assert_eq!(approval.0, "x".repeat(43));
                    assert_eq!(allow, label == "Approve once");
                }
                _ => panic!("{label} did not send its action"),
            }
        }
    }
}
