//! A setting with its value at the end of the row. The value is a button.
use super::{ButtonStyle, SmallStyle, Words, action::Face, aside, describe};
use crate::{
    theme::{palette, semibold},
    ui::{
        Density,
        lines::{Passage, format},
        menu,
    },
};
use egui::{FontId, Response, Ui, text::LayoutJob};

pub struct Setting<'a> {
    pub title: (Words, &'a str),
    /// Follows the title in quiet words.
    pub note: &'a str,
    /// Stands below the title.
    pub detail: &'a str,
    /// The words of the button.
    pub value: &'a str,
    /// What a screen reader says for the button.
    pub label: &'a str,
}

impl Setting<'_> {
    /// The button opens a list with these choices.
    pub fn choices<R>(
        self,
        ui: &mut Ui,
        density: Density,
        enabled: bool,
        add: impl FnOnce(&mut Ui) -> R,
    ) -> Option<R> {
        let face = Face::small(ui, density, self.value, SmallStyle::Plain).opens();
        let button = self.row(ui, density, face, enabled)?;
        menu(&button, add)
    }

    /// The button opens a page or a dialog. Returns whether someone pressed it.
    pub fn opens(self, ui: &mut Ui, density: Density, enabled: bool) -> bool {
        let face = Face::small(ui, density, self.value, SmallStyle::Plain).opens();
        let button = self.row(ui, density, face, enabled);
        button.is_some_and(|button| button.clicked())
    }

    /// The button is what most people need here. Returns whether someone pressed it.
    pub fn primary(self, ui: &mut Ui, density: Density, hint: &'static str) -> bool {
        let face = Face::action(ui, density, self.value, ButtonStyle::Primary).hint(hint);
        let button = self.row(ui, density, face, true);
        button.is_some_and(|button| button.clicked())
    }

    fn row(self, ui: &mut Ui, density: Density, face: Face, enabled: bool) -> Option<Response> {
        let colors = palette(ui.visuals());
        let (words, title) = self.title;
        let (font, color, line) = words.style(density, colors);
        let quiet = |size| FontId::proportional(size);
        let mut job = LayoutJob::default();
        job.wrap.max_width = (ui.available_width() - face.size.x - 9.).max(1.);
        job.append(title, 0., format(font.clone(), color, line));
        if !self.note.is_empty() {
            let note = format!(" · {}", self.note);
            job.append(&note, 0., format(quiet(font.size), colors.muted, line));
        }
        if !self.detail.is_empty() {
            let detail = format!("\n{}", self.detail);
            job.append(&detail, 0., format(quiet(12.), colors.muted, 17.));
        }
        let base = match words {
            Words::Title => semibold(font.size),
            _ => font,
        };
        let words = Passage::styled(ui, job, base, color);
        let face = face.named(self.label.to_owned());
        let button = aside(ui, words, 29., Some((face, enabled)))?;
        if self.value != self.label {
            describe(ui, button.id, self.value);
        }
        Some(button)
    }
}
