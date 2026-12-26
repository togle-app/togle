//! An unsent question belongs to the connection that was active while it
//! was typed. After a change of account or permission, the previous text
//! stays in this window and out of the new editor until explicitly reviewed.
use egui::Id;
use std::sync::atomic::{AtomicUsize, Ordering};
use togle_session::SecretText;

pub struct PromptDraft {
    pub text: String,
    previous: Option<SecretText>,
    revealed: bool,
    editor: Id,
}

/// A draft that was written for another connection.
pub struct Previous<'a> {
    /// None until someone asks for it.
    pub text: Option<&'a str>,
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

/// Both texts, with a line between them.
fn after(words: &str, later: &str) -> String {
    match later.is_empty() {
        true => words.to_owned(),
        false => format!("{}\n\n{later}", words.trim_end()),
    }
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
            let text = std::mem::take(&mut self.text);
            self.previous = Some(SecretText(match self.previous.take() {
                Some(earlier) => after(&earlier.0, &text),
                None => text,
            }));
        }
    }

    /// Words that someone sent come back. They stand before what someone writes
    /// already.
    pub fn put_before(&mut self, words: &str) {
        self.text = after(words, &self.text);
    }

    /// The same for words that went to another connection. Someone has to
    /// review them here.
    pub fn put_before_review(&mut self, words: &str) {
        self.editor = fresh_editor();
        self.revealed = false;
        let later = self.previous.take();
        let later = later.as_ref().map_or("", |later| later.0.as_str());
        self.previous = Some(SecretText(after(words, later)));
    }

    pub fn conceal(&mut self) {
        self.revealed = false;
    }

    /// The draft of the last connection. Nobody sees its words before
    /// someone asks for them.
    pub fn previous(&self) -> Option<Previous<'_>> {
        self.previous.as_ref().map(|text| Previous {
            text: self.revealed.then_some(text.0.as_str()),
        })
    }

    pub fn reveal(&mut self) {
        self.revealed = true;
    }

    /// What someone wrote here since then stays.
    pub fn discard(&mut self) {
        self.previous = None;
        self.revealed = false;
        self.editor = fresh_editor();
    }

    /// Writes with it here, after it was shown.
    pub fn restore(&mut self) {
        if self.revealed
            && let Some(previous) = self.previous.take()
        {
            self.text = after(&previous.0, &self.text);
            self.revealed = false;
            self.editor = fresh_editor();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_come_back_lose_nothing_and_wait_for_a_review() {
        let mut draft = PromptDraft::default();
        draft.put_before("First ");
        assert_eq!(draft.text, "First ");
        draft.put_before("Before it\n");
        assert_eq!(draft.text, "Before it\n\nFirst ");

        // The answer for the last connection fails after the change.
        draft.text = "Second".into();
        draft.connection_changed();
        draft.put_before_review("First");
        draft.text = "Third".into();
        draft.connection_changed();
        assert!(draft.needs_review() && draft.text.is_empty());
        draft.reveal();
        draft.restore();
        assert_eq!(draft.text, "First\n\nSecond\n\nThird");

        draft.put_before_review("Old");
        draft.discard();
        assert!(!draft.needs_review());
        assert_eq!(draft.text, "First\n\nSecond\n\nThird");
    }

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
