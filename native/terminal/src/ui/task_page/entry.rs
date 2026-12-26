//! What opens the page of something that is not a task, such as a schedule or
//! a suggestion. Its words have the sizes and places of a task's.
use crate::ui::markdown::{self, Prose};
use egui::Ui;

/// What an agent wrote, with the look of its answer under a task.
pub fn entry_text(ui: &mut Ui, text: &str) {
    markdown::show(ui, Prose::Review, text);
}
