//! In-memory answers are independent of Chat's persistent message draft.
use eframe::egui::{Context, Id, Ui, text_edit::TextEditState};
use std::collections::BTreeMap;
use togle_native_terminal::ui::{
    BannerButton, Density, answer::edit_answer, offers, page::SmallStyle,
};
use togle_session::{PairedChat, PairedChatPrompt, QuestionAnswer, SecretText};

#[derive(Default)]
pub(super) struct Answers(BTreeMap<String, Draft>);

struct Draft {
    conversation: Option<String>,
    token: SecretText,
    words: SecretText,
    editor: Option<(Context, Id)>,
}

impl Draft {
    fn forget_editor(&mut self) {
        // A later appearance of the same card must not be able to undo a
        // discard, including after access was withdrawn or the account changed.
        if let Some((ctx, editor)) = self.editor.take() {
            ctx.memory_mut(|memory| memory.surrender_focus(editor));
            ctx.data_mut(|data| data.remove::<TextEditState>(editor));
        }
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        self.forget_editor();
    }
}

impl Answers {
    pub(super) fn unfinished(&self) -> bool {
        self.0.values().any(|draft| !draft.words.0.is_empty())
    }

    pub(super) fn forget_empty(&mut self) {
        self.0.retain(|_, draft| !draft.words.0.is_empty());
    }

    pub(super) fn confirm(&mut self, view: &PairedChat) {
        self.0.retain(|request, draft| {
            view.can_send
                && draft.conversation == view.conversation
                && view.pending.iter().any(|row| {
                    let PairedChatPrompt::Question {
                        answer: Some(token),
                        ..
                    } = &row.prompt
                    else {
                        return false;
                    };
                    row.id == *request && token.0 == draft.token.0
                })
        });
    }

    pub(super) fn sent(&mut self, answer: &QuestionAnswer) {
        if self
            .0
            .get(&answer.request)
            .is_some_and(|draft| draft.token.0 == answer.token.0)
        {
            self.0.remove(&answer.request);
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        conversation: Option<&str>,
        request: &str,
        token: &SecretText,
        enabled: bool,
    ) -> Option<QuestionAnswer> {
        if !QuestionAnswer::offered(request, token) {
            return None;
        }
        if self.0.get(request).is_none_or(|draft| {
            draft.token.0 != token.0 || draft.conversation.as_deref() != conversation
        }) {
            self.0.insert(
                request.to_owned(),
                Draft {
                    conversation: conversation.map(str::to_owned),
                    token: token.clone(),
                    words: SecretText(String::new()),
                    editor: None,
                },
            );
        }
        let draft = self.0.get_mut(request)?;
        let (send, editor) = edit_answer(ui, Density::Desktop, &mut draft.words.0, enabled);
        if draft
            .editor
            .as_ref()
            .is_none_or(|(_, previous)| *previous != editor)
        {
            draft.forget_editor();
            draft.editor = Some((ui.ctx().clone(), editor));
        }
        let discard = BannerButton {
            label: "Discard answer",
            style: SmallStyle::Quiet,
            enabled,
            action: (),
        };
        if !draft.words.0.is_empty() && offers(ui, "discard-answer", vec![discard]).is_some() {
            self.0.remove(request);
            return None;
        }
        send.then(|| QuestionAnswer {
            request: request.to_owned(),
            token: token.clone(),
            text: draft.words.0.trim().to_owned(),
        })
    }
}
