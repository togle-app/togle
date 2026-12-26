//! The part of the box that asks for one name: of an account or of a folder.
use eframe::egui::{Key, Modifiers, Ui};
use togle_native_terminal::{
    pages::settings::{Button, Field, Part, field_id, show_parts},
    view::Look,
};

pub(super) struct Naming<'a> {
    pub title: &'a str,
    pub hint: &'a str,
    pub limit: usize,
    /// The words of the button that takes the name.
    pub save: &'a str,
    /// Nothing else is in the way of the name.
    pub ready: bool,
    /// The field gets the keys when it appears.
    pub starts: bool,
}

impl Naming<'_> {
    /// Returns true for a name that is ready, and false when someone gave up.
    pub fn show(self, ui: &mut Ui, name: &mut String) -> Option<bool> {
        let id = field_id(self.title);
        let typing = ui.memory(|memory| memory.has_focus(id));
        let ready = self.ready && !name.trim().is_empty();
        let field = Field::new(self.title, name)
            .hint(self.hint)
            .limit(self.limit)
            .enter(ready.then_some(true));
        let field = if self.starts { field.start() } else { field };
        let buttons = vec![
            Button::new(Look::Plain, "Cancel", false),
            Button::new(Look::Primary, self.save, true).when(ready),
        ];
        let parts = vec![Part::Line(field.into()), Part::Actions(buttons)];
        let answer = show_parts(ui, self.title, parts).into_iter().next();
        // These keys end here, so they neither send the words nor close the
        // box.
        let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if typing {
            key(Key::Enter);
        }
        if key(Key::Escape) {
            return Some(false);
        }
        answer
    }
}
