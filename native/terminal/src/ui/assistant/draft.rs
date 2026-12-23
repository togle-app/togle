//! An unsent question belongs to the connection that was active while it
//! was typed. After a change of account or permission, the previous text
//! stays in this window and out of the new editor until explicitly reviewed.
use super::Density;
use crate::ui::page::{self, ButtonStyle, Words, button};
use egui::{Id, ScrollArea, Ui};
use std::sync::atomic::{AtomicUsize, Ordering};
use togle_session::SecretText;

pub struct PromptDraft {
    pub text: String,
    previous: Option<SecretText>,
    revealed: bool,
    editor: Id,
}

impl Default for PromptDraft {
    fn default() -> Self {
        Self {
            text: String::new(),
            previous: None,
            revealed: false,
            editor: fresh_editor(),
        }
    }
}

// egui stores selection, accessibility actions and Undo with the widget ID.
// Switching back to a previously selected computer must start clean too.
fn fresh_editor() -> Id {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    Id::new(("ask-geni-question", NEXT.fetch_add(1, Ordering::Relaxed)))
}

impl PromptDraft {
    pub fn editor(&self) -> Id {
        self.editor
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.previous.is_none()
    }

    pub fn needs_review(&self) -> bool {
        self.previous.is_some()
    }

    pub fn connection_changed(&mut self) {
        self.editor = fresh_editor();
        self.revealed = false;
        if !self.text.is_empty() {
            self.previous = Some(SecretText(std::mem::take(&mut self.text)));
        }
    }

    pub fn conceal(&mut self) {
        self.revealed = false;
    }

    fn restore(&mut self) {
        if self.revealed
            && let Some(mut previous) = self.previous.take()
        {
            self.text = std::mem::take(&mut previous.0);
            self.revealed = false;
            self.editor = fresh_editor();
        }
    }

    /// Render instead of the composer. No action here sends a message.
    pub fn review(&mut self, ui: &mut Ui, density: Density, connected: bool) {
        let Some(previous) = &self.previous else {
            return;
        };
        let mut choice = None;
        ui.push_id((self.editor, self.revealed, connected), |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 10.;
                ui.add_space(4.);
                page::heading(ui, density, "Unsent draft", None);
                Words::Note.show(
                    ui,
                    density,
                    "Your connection or access changed. Your draft is still on this device.",
                );
                if self.revealed {
                    ScrollArea::vertical()
                        .id_salt("local-draft")
                        .max_height((ui.available_height() - 155.).clamp(72., 240.))
                        .show(ui, |ui| Words::Body.show(ui, density, previous.0.as_str()));
                    let next = if connected {
                        "Review the current connection before using this draft."
                    } else {
                        "Reconnect to use this draft."
                    };
                    Words::Note.show(ui, density, next);
                }
                let step = match (self.revealed, connected) {
                    (false, _) => Some(("Review draft", ButtonStyle::Secondary, Choice::Reveal)),
                    (true, true) => Some(("Use draft here", ButtonStyle::Primary, Choice::Use)),
                    (true, false) => None,
                };
                if let Some((label, style, step)) = step
                    && button(ui, density, label, style, true).clicked()
                {
                    choice = Some(step);
                }
                if button(ui, density, "Discard draft", ButtonStyle::Link, true).clicked() {
                    choice = Some(Choice::Discard);
                }
            });
        });
        match choice {
            Some(Choice::Reveal) => self.revealed = true,
            Some(Choice::Use) => self.restore(),
            Some(Choice::Discard) => *self = Self::default(),
            None => {}
        }
    }
}

enum Choice {
    Reveal,
    Use,
    Discard,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_text_and_undo_cannot_enter_a_new_connection_without_review() {
        let mut draft = PromptDraft::default();
        let editor = draft.editor();
        draft.text = " work in progress  ".into();
        draft.connection_changed();
        assert_ne!(editor, draft.editor());
        assert!(draft.needs_review() && !draft.is_empty() && draft.text.is_empty());
        draft.restore();
        assert!(draft.text.is_empty());
        draft.revealed = true;
        draft.connection_changed();
        draft.restore();
        assert!(draft.text.is_empty());
        draft.revealed = true;
        draft.restore();
        assert_eq!(draft.text, " work in progress  ");
        assert!(!draft.needs_review());
        draft.connection_changed();
        let review = draft.editor();
        draft = PromptDraft::default();
        assert!(draft.is_empty());
        assert_ne!(draft.editor(), review);
        assert_ne!(draft.editor(), editor);
    }
}
