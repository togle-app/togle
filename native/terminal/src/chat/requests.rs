//! What the agent asks through Togle: questions, and approvals of commands.
use super::{DESKTOP, Pressed};
use eframe::egui::{Align, Frame, Label, RichText, Sense, TextEdit, Ui};
use std::collections::BTreeMap;
use togle_native_terminal::ui::page::{SmallStyle, Words, small_button};
use togle_session::{Action, ChatRequest, Prompt, Question};

/// The request that a person came for, in one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reveal {
    Nothing,
    Scroll(u64),
    /// Someone answered it in the meantime.
    Expired,
}

struct Selected {
    id: u64,
    reveal: bool,
}

#[derive(Default)]
pub(super) struct Requests {
    answers: BTreeMap<(u64, String), String>,
    selected: Option<Selected>,
}

impl Requests {
    pub fn review(&mut self, id: u64) {
        self.selected = Some(Selected { id, reveal: true });
    }

    /// Whether an answer is written and not sent.
    pub fn answering(&self) -> bool {
        self.answers.values().any(|answer| !answer.is_empty())
    }

    pub fn forget_empty(&mut self) {
        self.answers.retain(|_, answer| !answer.is_empty());
    }

    #[cfg(test)]
    pub fn write(&mut self, request: u64, question: &str, answer: &str) {
        self.answers
            .insert((request, question.into()), answer.into());
    }

    #[cfg(test)]
    pub fn written(&self, request: u64, question: &str) -> Option<&str> {
        let answer = self.answers.get(&(request, question.into()));
        answer.map(String::as_str)
    }

    /// Drops the answers to requests that are gone.
    pub fn keep(&mut self, pending: &[ChatRequest]) {
        self.answers
            .retain(|(id, _), _| pending.iter().any(|request| request.id == *id));
    }

    pub fn reveal(&mut self, pending: &[ChatRequest]) -> Reveal {
        let Some(selected) = &mut self.selected else {
            return Reveal::Nothing;
        };
        let now = std::mem::take(&mut selected.reveal);
        let id = selected.id;
        if pending.iter().any(|request| request.id == id) {
            return if now {
                Reveal::Scroll(id)
            } else {
                Reveal::Nothing
            };
        }
        self.selected = None;
        if now {
            Reveal::Expired
        } else {
            Reveal::Nothing
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        session: u64,
        pending: &[ChatRequest],
        reveal: Reveal,
        pressed: &mut Pressed,
    ) {
        for request in pending {
            let selected = self
                .selected
                .as_ref()
                .is_some_and(|selected| selected.id == request.id);
            let mut card = Frame::group(ui.style());
            if selected {
                card.stroke = ui.visuals().selection.stroke;
            }
            ui.push_id(("pending-request", request.id), |ui| {
                card.show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 6.;
                    let title = match request.prompt {
                        Prompt::Questions { .. } => "Question for you",
                        Prompt::Command { .. } => "Command approval",
                    };
                    let mut heading = Label::new(RichText::new(title).strong());
                    if selected {
                        heading = heading.sense(Sense::focusable_noninteractive());
                    }
                    let heading = ui.add(heading);
                    if reveal == Reveal::Scroll(request.id) {
                        heading.scroll_to_me(Some(Align::Center));
                        heading.request_focus();
                    }
                    match &request.prompt {
                        Prompt::Questions { questions } => {
                            self.questions(ui, session, request.id, questions, pressed);
                        }
                        Prompt::Command { .. } => command(ui, session, request, pressed),
                    }
                });
            });
        }
    }

    fn questions(
        &mut self,
        ui: &mut Ui,
        session: u64,
        request: u64,
        questions: &[Question],
        pressed: &mut Pressed,
    ) {
        let mut answers = Vec::new();
        for question in questions {
            ui.label(&question.text);
            let answer = self
                .answers
                .entry((request, question.id.clone()))
                .or_default();
            ui.push_id((request, &question.id), |ui| {
                for option in &question.options {
                    ui.radio_value(answer, option.clone(), option);
                }
                if question.free {
                    let field = TextEdit::singleline(answer)
                        .password(question.secret)
                        .hint_text("Answer");
                    ui.add(field);
                }
            });
            answers.push((question.id.clone(), answer.clone()));
        }
        let ready = answers.iter().all(|(_, text)| !text.trim().is_empty());
        if small_button(ui, DESKTOP, "Send answers", SmallStyle::Main, ready).clicked() {
            pressed.act(Action::CodexAnswer {
                session,
                request,
                answers,
            });
        }
    }
}

fn command(ui: &mut Ui, session: u64, request: &ChatRequest, pressed: &mut Pressed) {
    let Prompt::Command {
        command,
        folder,
        approve,
        deny,
    } = &request.prompt
    else {
        return;
    };
    Words::Small.show(ui, DESKTOP, folder.as_str());
    ui.add(Label::new(RichText::new(command).monospace()).wrap());
    ui.horizontal(|ui| {
        for (offered, allow, label, style) in [
            (*approve, true, "Approve once", SmallStyle::Main),
            (*deny, false, "Deny", SmallStyle::Plain),
        ] {
            if offered && small_button(ui, DESKTOP, label, style, true).clicked() {
                pressed.act(Action::CodexDecide {
                    session,
                    request: request.id,
                    allow,
                });
            }
        }
    });
}
