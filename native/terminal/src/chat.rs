use eframe::egui;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{
    Action, Chat, ChatPage, ChatRequest, Delivery, ImageAttachment, Prompt, Reply,
};

#[derive(Default)]
pub struct ChatPanel {
    view: Option<Chat>,
    history: Option<ChatPage>,
    draft: String,
    draft_version: u64,
    draft_conflict: bool,
    answers: BTreeMap<(u64, String), String>,
    review: Option<RequestReview>,
    updated: Option<Instant>,
    error: Option<String>,
    text_only: bool,
    screenshot: crate::screenshot::Screenshot,
    #[cfg(feature = "voice")]
    dictation: Option<Dictation>,
}

struct RequestReview {
    id: u64,
    reveal: bool,
}

impl RequestReview {
    fn for_frame(review: &mut Option<Self>, pending: &[ChatRequest]) -> (Option<u64>, bool) {
        let Some(selected) = review else {
            return (None, false);
        };
        let reveal = std::mem::take(&mut selected.reveal);
        if !pending.iter().any(|request| request.id == selected.id) {
            *review = None;
            return (None, reveal);
        }
        (reveal.then_some(selected.id), false)
    }
}

#[cfg(feature = "voice")]
struct Dictation {
    held: bool,
    checked: Instant,
}

impl ChatPanel {
    pub fn new(text_only: bool) -> Self {
        Self {
            text_only,
            ..Self::default()
        }
    }

    pub fn pending(&self) -> usize {
        self.view.as_ref().map_or(0, |view| view.pending.len())
    }

    pub fn review(&mut self, request: u64) {
        self.review = Some(RequestReview {
            id: request,
            reveal: true,
        });
        self.updated = None;
    }

    pub fn yolo_control(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        session: u64,
    ) -> Option<String> {
        let view = self.view.as_ref()?;
        let enabled = view.yolo.enabled;
        let response = ui
            .add_enabled(
                view.ready && !view.disconnected,
                egui::Button::new(if enabled { "YOLO on" } else { "YOLO off" }).selected(enabled),
            )
            .on_hover_text("Auto-approve eligible commands in this project for this session");
        if !response.clicked() {
            return None;
        }
        self.updated = None;
        match client.call(Action::SetCodexYolo {
            session,
            enabled: !enabled,
            version: view.yolo.version,
        }) {
            Ok(Reply::Ok) => None,
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not change YOLO for this session.".into()),
        }
    }

    pub fn refresh(&mut self, ctx: &egui::Context, client: &mut Client, session: u64) {
        let interval = Duration::from_millis(180);
        ctx.request_repaint_after(interval);
        if self.updated.is_some_and(|last| last.elapsed() < interval) {
            return;
        }
        self.updated = Some(Instant::now());
        match client.call(Action::CodexChat { session }) {
            Ok(Reply::Chat(view)) => {
                if let Some(history) = &mut self.history
                    && let Some(previous) = &self.view
                    && let Some(first) = view.messages.first()
                    && let Some(end) = previous
                        .messages
                        .iter()
                        .position(|message| message.id == first.id)
                {
                    history
                        .messages
                        .extend_from_slice(&previous.messages[..end]);
                }
                self.answers
                    .retain(|(id, _), _| view.pending.iter().any(|request| request.id == *id));
                if self.draft_version != view.draft.version && !self.draft_conflict {
                    self.draft.clone_from(&view.draft.text);
                    self.draft_version = view.draft.version;
                }
                self.view = Some(view);
            }
            _ => {
                if let Some(view) = &mut self.view {
                    view.disconnected = true;
                    view.pending.clear();
                }
                self.error = Some("Could not read Codex. Reopen the window to reconnect.".into());
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, client: &mut Client, session: u64, label: &str) {
        #[cfg(feature = "voice")]
        if !self.text_only {
            self.poll_dictation(ui, client, session);
        }
        if !self.text_only
            && ui.input(|input| input.focused && input.key_pressed(egui::Key::F8))
            && self.view.as_ref().is_some_and(|view| !view.disconnected)
            && let Err(error) = self.screenshot.start()
        {
            self.error = Some(error.to_string());
        }
        match self.screenshot.preview(ui.ctx()) {
            Ok(Some(file)) if !self.draft_conflict => {
                match client.call(Action::AddCodexImage {
                    session,
                    source: file.to_path_buf(),
                    version: self.draft_version,
                }) {
                    Ok(Reply::Draft(draft)) => {
                        self.draft_version = draft.version;
                        self.updated = None;
                    }
                    Ok(Reply::Error(error)) => self.error = Some(error),
                    _ => self.error = Some("Could not attach the screenshot".into()),
                }
            }
            Ok(Some(_)) => {
                self.error = Some("Save the current draft before attaching a screenshot".into())
            }
            Ok(None) => {}
            Err(error) => self.error = Some(error.to_string()),
        }
        let mut action = None;
        let Some(view) = &self.view else {
            ui.label(self.error.as_deref().unwrap_or("Connecting to agent…"));
            return;
        };
        let (reveal, expired) = RequestReview::for_frame(&mut self.review, &view.pending);
        if expired && !view.disconnected {
            self.error = Some("That request is no longer pending.".into());
        }
        let status = if view.disconnected {
            "Disconnected"
        } else if !view.pending.is_empty() {
            "Waiting for you"
        } else if view.working {
            "Working"
        } else if view.ready {
            "Idle"
        } else {
            "Setup needed"
        };
        ui.horizontal(|ui| {
            ui.strong(label);
            ui.label(status);
        });
        if view.usage.session_tokens.is_some()
            || view.usage.primary.is_some()
            || view.usage.secondary.is_some()
            || view.usage.context.is_some()
        {
            ui.horizontal_wrapped(|ui| {
                if let Some(tokens) = view.usage.session_tokens {
                    ui.small(format!("This session · {tokens} tokens"));
                }
                if let Some(context) = &view.usage.context {
                    if context.capacity > 0 {
                        ui.small(format!(
                            "Context · {} / {} tokens",
                            context.used, context.capacity
                        ));
                    } else if context.used > 0 {
                        ui.small(format!("Context · {} tokens", context.used));
                    }
                    if let Some(cost) = &context.cost {
                        let amount = format_session_cost(cost.amount);
                        ui.small(format!(
                            "Reported session cost · {amount} {}",
                            cost.currency
                        ));
                    }
                }
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |time| time.as_secs());
                for limit in [&view.usage.primary, &view.usage.secondary]
                    .into_iter()
                    .flatten()
                {
                    if limit.resets_at.is_some_and(|resets| resets <= now) {
                        continue;
                    }
                    let label = match limit.duration_mins {
                        Some(10_080) => "Weekly".to_owned(),
                        Some(minutes) if minutes % 60 == 0 => format!("{} h", minutes / 60),
                        Some(minutes) => format!("{minutes} min"),
                        None => "Account limit".to_owned(),
                    };
                    ui.small(format!("{label} · {}% used", limit.used_percent));
                }
            });
        }
        let mut earlier_before = None;
        let transcript = egui::ScrollArea::vertical()
            .max_height((ui.available_height() - 105.0).max(100.0))
            .stick_to_bottom(true)
            .show(ui, |ui| {
                let mut sections = Vec::new();
                let loaded = self
                    .history
                    .as_ref()
                    .map_or(&[][..], |page| page.messages.as_slice());
                let earlier = self
                    .history
                    .as_ref()
                    .map_or(view.earlier, |page| page.earlier);
                if earlier
                    && let Some(oldest) = loaded.first().or_else(|| view.messages.first())
                    && ui.small_button("Earlier messages").clicked()
                {
                    earlier_before = Some(oldest.id.clone());
                }
                for message in loaded.iter().chain(&view.messages) {
                    if message.user {
                        let response = egui::Frame::new()
                            .fill(ui.visuals().selection.bg_fill.gamma_multiply(0.28))
                            .corner_radius(8)
                            .inner_margin(9)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.strong("You");
                                    togle_native_terminal::canvas::draw_receipt(ui, true);
                                });
                                ui.label(&message.text);
                                copied_images(ui, &message.images, session, false, &mut action);
                            });
                        sections.push((response.response.rect, message.text.as_str()));
                    } else {
                        ui.label(&message.text);
                        copied_images(ui, &message.images, session, false, &mut action);
                    }
                    ui.add_space(10.0);
                }
                for message in &view.queued {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong("You");
                            if message.legacy_receipt.is_none() {
                                togle_native_terminal::canvas::draw_receipt(ui, false);
                            }
                            ui.strong(match message.state {
                                Delivery::Queued => "Queued",
                                Delivery::Sending => "Sending",
                                Delivery::Unconfirmed => "Delivery unconfirmed",
                            });
                        });
                        if !message.text.is_empty() {
                            ui.label(&message.text);
                        }
                        if let Some(receipt) = message.legacy_receipt {
                            use togle_session::LegacyReceipt;
                            ui.small(match receipt {
                                LegacyReceipt::TogleQueue => "Previously waiting in Togle",
                                LegacyReceipt::AgentQueue => "Previously in the agent’s queue",
                                LegacyReceipt::Sending => "Previously sending",
                                LegacyReceipt::HandedToAgent => "Previously handed to the agent",
                                LegacyReceipt::Failed => "Previous send failed",
                            });
                        }
                        copied_images(ui, &message.images, session, false, &mut action);
                        let button = match message.state {
                            Delivery::Queued => Some("Remove"),
                            Delivery::Unconfirmed if view.ready => Some("Dismiss"),
                            Delivery::Unconfirmed => None,
                            Delivery::Sending => None,
                        };
                        if button.is_some_and(|label| ui.button(label).clicked()) {
                            action = Some(Action::RemoveCodexMessage {
                                session,
                                message: message.id,
                            });
                        }
                    });
                }
                for request in &view.pending {
                    let selected = self
                        .review
                        .as_ref()
                        .is_some_and(|review| review.id == request.id);
                    let mut card = egui::Frame::group(ui.style());
                    if selected {
                        card.stroke = ui.visuals().selection.stroke;
                    }
                    ui.push_id(("pending-request", request.id), |ui| {
                        card.show(ui, |ui| {
                            let title = match request.prompt {
                                Prompt::Questions { .. } => "Question for you",
                                Prompt::Command { .. } => "Command approval",
                            };
                            let mut heading = egui::Label::new(egui::RichText::new(title).strong());
                            if selected {
                                heading = heading.sense(egui::Sense::focusable_noninteractive());
                            }
                            let heading = ui.add(heading);
                            if reveal == Some(request.id) {
                                heading.scroll_to_me(Some(egui::Align::Center));
                                heading.request_focus();
                            }
                            match &request.prompt {
                                Prompt::Questions { questions } => {
                                    let mut values = Vec::new();
                                    for question in questions {
                                        ui.label(&question.text);
                                        let value = self
                                            .answers
                                            .entry((request.id, question.id.clone()))
                                            .or_default();
                                        ui.push_id((request.id, &question.id), |ui| {
                                            for option in &question.options {
                                                ui.radio_value(value, option.clone(), option);
                                            }
                                            if question.free {
                                                ui.add(
                                                    egui::TextEdit::singleline(value)
                                                        .password(question.secret)
                                                        .hint_text("Answer"),
                                                );
                                            }
                                        });
                                        values.push((question.id.clone(), value.clone()));
                                    }
                                    let ready =
                                        values.iter().all(|(_, text)| !text.trim().is_empty());
                                    if ui
                                        .add_enabled(ready, egui::Button::new("Send answers"))
                                        .clicked()
                                    {
                                        action = Some(Action::CodexAnswer {
                                            session,
                                            request: request.id,
                                            answers: values,
                                        });
                                    }
                                }
                                Prompt::Command {
                                    command,
                                    folder,
                                    approve,
                                    deny,
                                } => {
                                    ui.label(folder);
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(command).monospace())
                                            .wrap(),
                                    );
                                    ui.horizontal(|ui| {
                                        if *approve && ui.button("Approve once").clicked() {
                                            action = Some(Action::CodexDecide {
                                                session,
                                                request: request.id,
                                                allow: true,
                                            });
                                        }
                                        if *deny && ui.button("Deny").clicked() {
                                            action = Some(Action::CodexDecide {
                                                session,
                                                request: request.id,
                                                allow: false,
                                            });
                                        }
                                    });
                                }
                            }
                        })
                    });
                }
                sections
            });
        togle_native_terminal::canvas::draw_chat_header(
            ui,
            transcript.inner_rect,
            &transcript.inner,
            "You",
        );
        if let Some(before) = earlier_before {
            match client.call(Action::EarlierChat { session, before }) {
                Ok(Reply::EarlierChat(mut page)) => {
                    if let Some(loaded) = self.history.take() {
                        page.messages.extend(loaded.messages);
                    }
                    self.history = Some(page);
                    self.error = None;
                }
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some("Could not load earlier messages.".into()),
            }
        }
        if let Some(notice) = &view.notice {
            ui.label(notice);
        }
        if view.can_resume && ui.button("Continue").clicked() {
            let resume = if self.text_only {
                Action::ResumeAcp { session }
            } else {
                Action::ResumeCodex { session }
            };
            match client.call(resume) {
                Ok(Reply::Started(_)) => self.error = None,
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some("Could not continue this conversation.".into()),
            }
            self.updated = None;
        }
        if let Some(error) = &self.error {
            ui.label(error);
        }
        let can_send = view.ready && !view.disconnected;
        let send_label = if view.working || !view.pending.is_empty() || !view.queued.is_empty() {
            "Queue"
        } else {
            "Send"
        };
        let mut save = false;
        let mut files: Vec<PathBuf> = ui.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .take(4)
                .collect()
        });
        ui.horizontal_wrapped(|ui| {
            for image in &view.draft.images {
                ui.push_id(image.id, |ui| {
                    ui.label(&image.name);
                    save_image(ui, image, session, view.can_save_copied_images, &mut action);
                    if !view.disconnected && ui.small_button("Remove").clicked() {
                        action = Some(Action::RemoveCodexImage {
                            session,
                            image: image.id,
                            version: self.draft_version,
                        });
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.text_only && !self.draft_conflict && !view.disconnected,
                    egui::Button::new("Attach image"),
                )
                .clicked()
                && let Some(paths) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg"])
                    .pick_files()
            {
                files.extend(paths.into_iter().take(4));
            }
            let edit = ui.add(
                egui::TextEdit::multiline(&mut self.draft)
                    .interactive(!view.disconnected)
                    .desired_width((ui.available_width() - 58.0).max(100.0))
                    .desired_rows(2)
                    .hint_text(if self.text_only {
                        "Message agent"
                    } else {
                        "Message Codex"
                    }),
            );
            save = edit.changed() && !self.draft_conflict;
            if ui
                .add_enabled(
                    can_send
                        && !self.draft_conflict
                        && if self.text_only {
                            !self.draft.trim().is_empty() && view.draft.images.is_empty()
                        } else {
                            !self.draft.trim().is_empty() || !view.draft.images.is_empty()
                        },
                    egui::Button::new(send_label),
                )
                .clicked()
            {
                action = Some(Action::CodexSend {
                    session,
                    text: self.draft.clone(),
                    draft_version: Some(self.draft_version),
                });
            }
            if view.can_interrupt && ui.button("Stop").clicked() {
                action = Some(Action::CodexInterrupt { session });
            }
        });
        let keep = self.draft_conflict && ui.button("Save this draft").clicked();
        if save || keep {
            let version = if keep {
                view.draft.version
            } else {
                self.draft_version
            };
            match client.call(Action::CodexDraft {
                session,
                text: self.draft.clone(),
                version,
            }) {
                Ok(Reply::Draft(draft)) => {
                    self.draft_version = draft.version;
                    self.draft_conflict = false;
                    self.error = None;
                    if let Some(Action::CodexSend { draft_version, .. }) = &mut action {
                        *draft_version = Some(draft.version);
                    }
                    if let Some(Action::RemoveCodexImage { version, .. }) = &mut action {
                        *version = draft.version;
                    }
                }
                Ok(Reply::Error(error)) => {
                    self.error = Some(error);
                    self.draft_conflict = true;
                    self.updated = None;
                    return;
                }
                _ => {
                    self.error = Some("Could not save this draft.".into());
                    self.draft_conflict = true;
                    return;
                }
            }
        }
        if !self.draft_conflict && !files.is_empty() {
            for source in files.into_iter().take(4) {
                match client.call(Action::AddCodexImage {
                    session,
                    source,
                    version: self.draft_version,
                }) {
                    Ok(Reply::Draft(draft)) => {
                        self.draft_version = draft.version;
                        self.error = None;
                    }
                    Ok(Reply::Error(error)) => {
                        self.error = Some(error);
                        break;
                    }
                    _ => {
                        self.error = Some("Could not attach the image".into());
                        break;
                    }
                }
            }
            self.updated = None;
            return;
        }
        if let Some(action) = action {
            let draft = matches!(action, Action::CodexSend { .. });
            match client.call(action) {
                Ok(Reply::Queued | Reply::Ok) => {
                    if draft {
                        self.draft.clear();
                    }
                    self.error = None;
                    self.updated = None;
                }
                Ok(Reply::Draft(draft)) => {
                    self.draft_version = draft.version;
                    self.error = None;
                    self.updated = None;
                }
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some("Codex did not confirm receipt.".into()),
            }
        }
    }

    pub fn cancel_dictation(&mut self, client: &mut Client, session: u64) {
        #[cfg(feature = "voice")]
        if let Some(state) = &mut self.dictation
            && state.held
        {
            state.held = false;
            let _ = client.call(Action::FinishDictation {
                session,
                transcribe: false,
            });
        }
        #[cfg(not(feature = "voice"))]
        let _ = (client, session);
    }

    #[cfg(feature = "voice")]
    fn poll_dictation(&mut self, ui: &mut egui::Ui, client: &mut Client, session: u64) {
        let (focused, press, release) = ui.input(|input| {
            (
                input.focused,
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::F9,
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                }),
                input.key_released(egui::Key::F9),
            )
        });
        if !focused {
            self.cancel_dictation(client, session);
        }
        let operation = match &mut self.dictation {
            Some(state) if state.held && release => {
                state.held = false;
                Some(Action::FinishDictation {
                    session,
                    transcribe: focused,
                })
            }
            Some(state) if state.checked.elapsed() >= Duration::from_millis(250) => {
                state.checked = Instant::now();
                Some(Action::Dictation { session })
            }
            None if focused
                && press
                && !release
                && self
                    .view
                    .as_ref()
                    .is_some_and(|view| view.ready && !view.disconnected) =>
            {
                self.dictation = Some(Dictation {
                    held: true,
                    checked: Instant::now(),
                });
                Some(Action::StartDictation { session })
            }
            _ => None,
        };
        if let Some(operation) = operation {
            match client.call(operation) {
                Ok(Reply::Dictation { busy, text }) => {
                    if !busy {
                        self.dictation = None;
                    }
                    if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
                        if !self.draft.is_empty() && !self.draft.ends_with(char::is_whitespace) {
                            self.draft.push(' ');
                        }
                        self.draft.push_str(text.trim());
                        match client.call(Action::CodexDraft {
                            session,
                            text: self.draft.clone(),
                            version: self.draft_version,
                        }) {
                            Ok(Reply::Draft(draft)) => self.draft_version = draft.version,
                            _ => {
                                self.draft_conflict = true;
                                self.error = Some(
                                    "The draft changed. Review the dictated text before saving."
                                        .into(),
                                );
                            }
                        }
                    }
                }
                Ok(Reply::Error(error)) => {
                    self.error = Some(error);
                    self.dictation = None;
                }
                _ => {
                    self.error = Some("Dictation disconnected".into());
                    self.dictation = None;
                }
            }
        }
        if let Some(state) = &self.dictation {
            ui.small(if state.held {
                "Recording · Release F9 to transcribe"
            } else {
                "Finishing dictation…"
            });
        }
    }
}

fn format_session_cost(amount: f64) -> String {
    if amount > 0.0 && amount < 0.0001 {
        return "<0.0001".into();
    }
    let precision = if amount > 0.0 && amount < 0.01 { 4 } else { 2 };
    format!("{amount:.precision$}")
}

fn copied_images(
    ui: &mut egui::Ui,
    images: &[ImageAttachment],
    session: u64,
    allow_legacy: bool,
    action: &mut Option<Action>,
) {
    for image in images {
        ui.horizontal_wrapped(|ui| {
            ui.small(&image.name);
            save_image(ui, image, session, allow_legacy, action);
        });
    }
}

fn save_image(
    ui: &mut egui::Ui,
    image: &ImageAttachment,
    session: u64,
    allow_legacy: bool,
    action: &mut Option<Action>,
) {
    if (image.copied || allow_legacy)
        && ui.small_button("Save copy").clicked()
        && let Some(destination) = rfd::FileDialog::new()
            .set_file_name(&image.name)
            .add_filter("Images", &["png", "jpg", "jpeg"])
            .save_file()
    {
        *action = Some(Action::SaveCopiedImage {
            session,
            image: image.id,
            destination,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_geni_review_does_not_select_a_different_pending_request() {
        let request = |id| ChatRequest {
            id,
            prompt: Prompt::Command {
                command: format!("echo {id}"),
                folder: "fixture".into(),
                approve: true,
                deny: true,
            },
        };
        let mut chat = ChatPanel::default();
        chat.review(2);
        let pending = [request(1), request(2)];
        assert_eq!(
            RequestReview::for_frame(&mut chat.review, &pending),
            (Some(2), false)
        );
        assert_eq!(
            RequestReview::for_frame(&mut chat.review, &pending),
            (None, false)
        );
        assert_eq!(
            RequestReview::for_frame(&mut chat.review, &pending[..1]),
            (None, false)
        );
        assert!(chat.review.is_none());

        chat.review(2);
        assert_eq!(
            RequestReview::for_frame(&mut chat.review, &pending[..1]),
            (None, true)
        );
        assert!(chat.review.is_none());
    }
}
