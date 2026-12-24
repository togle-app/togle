//! Answers to individual questions stay separate from ordinary Chat messages.
use super::{
    Density,
    page::{Field, SmallStyle, Words, small_button},
};
use egui::Ui;
use togle_session::{QuestionAnswer, SecretText, quote::REPLY_LIMIT};

/// An asynchronous question can stay open while normal chat continues.
/// Its own button is the only way to submit this field.
pub fn answer_field(ui: &mut Ui, density: Density, draft: &mut String, enabled: bool) -> bool {
    edit_answer(ui, density, draft, enabled).0
}

/// Keep the editor identity so a withdrawn question can drop its undo history.
pub fn edit_answer(
    ui: &mut Ui,
    density: Density,
    draft: &mut String,
    enabled: bool,
) -> (bool, egui::Id) {
    let field = Field::text("Your answer", "Type an answer", REPLY_LIMIT, 2).bare();
    let editor = ui
        .add_enabled_ui(enabled, |ui| field.show(ui, density, draft))
        .inner
        .id;
    let valid = QuestionAnswer::valid_text(draft);
    if !draft.trim().is_empty() && !valid {
        Words::Problem.show(
            ui,
            density,
            "Use up to 4,000 characters without control codes.",
        );
    }
    let send = small_button(
        ui,
        density,
        "Send answer",
        SmallStyle::Main,
        enabled && valid,
    )
    .clicked();
    (send, editor)
}

/// A draft belongs only to the offer being shown. It must never enter
/// the general composer, the message queue, or another question.
pub fn paired_answer(
    ui: &mut Ui,
    density: Density,
    request: &str,
    token: &SecretText,
    enabled: bool,
) -> Option<QuestionAnswer> {
    if !QuestionAnswer::offered(request, token) {
        return None;
    }
    ui.push_id(("answer", request, &token.0), |ui| {
        let key = ui.id().with("words");
        let mut draft = ui
            .data_mut(|data| data.remove_temp::<String>(key))
            .unwrap_or_default();
        let send = answer_field(ui, density, &mut draft, enabled);
        let answer = send.then(|| QuestionAnswer {
            request: request.to_owned(),
            token: token.clone(),
            text: draft.trim().to_owned(),
        });
        if !draft.is_empty() {
            ui.data_mut(|data| data.insert_temp(key, draft));
        }
        answer
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::probe::Probe;

    #[test]
    fn an_answer_needs_a_press_and_cannot_follow_a_changed_offer() {
        for density in [Density::Touch, Density::Desktop] {
            let token = SecretText("t".repeat(43));
            let mut probe = Probe::new(density);
            let mut sent = Vec::new();
            let mut card = |ui: &mut Ui| {
                sent.extend(paired_answer(ui, density, "7", &token, true));
            };
            probe.show(&mut card);
            assert!(!probe.offers("Send answer"));
            probe.write("Your answer", "Use the preview", &mut card);
            assert!(probe.offers("Send answer"));
            probe.press("Send answer", &mut card);
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0].request, "7");
            assert_eq!(sent[0].text, "Use the preview");
            let replacement = SecretText("u".repeat(43));
            probe.show(|ui| {
                assert!(paired_answer(ui, density, "7", &replacement, true).is_none());
            });
            assert!(!probe.offers("Send answer"));
        }
    }
}
