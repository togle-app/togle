//! Shared controls for tasks and paired schedules.
use crate::{
    theme::{palette, semibold},
    ui::{
        Answer, Answers, Density, Dialog,
        page::{self, Item, Words},
        sheet_choice, touch_sheet,
    },
};
use egui::{Context, Id, ModalResponse, Response, Ui, vec2};
pub use page::ButtonStyle;

pub fn button(ui: &mut Ui, label: &str, style: ButtonStyle, enabled: bool) -> bool {
    page::button(ui, Density::Touch, label, style, enabled).clicked()
}

pub fn heading(ui: &mut Ui, title: &str) {
    ui.label(egui::RichText::new(title).font(semibold(20.)));
    ui.add_space(10.);
}

pub fn label(ui: &mut Ui, title: &str) -> Response {
    ui.label(egui::RichText::new(title).font(semibold(14.)))
}

pub fn notice(ui: &mut Ui, text: &str) {
    ui.add_space(5.);
    ui.colored_label(palette(ui.visuals()).danger, text);
}

/// The same steps in the sheet of a phone and in the dialog of a computer.
#[derive(Clone, Copy)]
pub(super) struct Look(pub Density);

impl Look {
    fn touch(self) -> bool {
        self.0 == Density::Touch
    }

    pub fn sheet<T>(
        self,
        ctx: &Context,
        id: Id,
        content: impl FnOnce(&mut Ui) -> T,
    ) -> ModalResponse<T> {
        if self.touch() {
            return touch_sheet(ctx, id, content);
        }
        Dialog::new(id, self.0).form().show(ctx, |ui| {
            // The steps set the room between their parts themselves.
            ui.spacing_mut().item_spacing = vec2(6., 2.);
            content(ui)
        })
    }

    pub fn heading(self, ui: &mut Ui, title: &str) {
        if self.touch() {
            return heading(ui, title);
        }
        Words::Heading.show(ui, self.0, title);
        ui.add_space(6.);
    }

    pub fn label(self, ui: &mut Ui, title: &str) {
        if self.touch() {
            label(ui, title);
        } else {
            Words::Title.show(ui, self.0, title);
        }
    }

    pub fn text(self, ui: &mut Ui, text: impl Into<String>) {
        if self.touch() {
            ui.label(text.into());
        } else {
            Words::Body.show(ui, self.0, text);
        }
    }

    pub fn note(self, ui: &mut Ui, text: impl Into<String>) {
        if self.touch() {
            ui.weak(text.into());
        } else {
            Words::Note.show(ui, self.0, text);
        }
    }

    pub fn notice(self, ui: &mut Ui, text: &str) {
        if self.touch() {
            return notice(ui, text);
        }
        ui.add_space(5.);
        Words::Problem.show(ui, self.0, text);
    }

    pub fn button(self, ui: &mut Ui, label: &str, style: ButtonStyle, enabled: bool) -> bool {
        page::button(ui, self.0, label, style, enabled).clicked()
    }

    /// The step's main answer and the way back.
    pub fn answers(self, ui: &mut Ui, main: &str, enabled: bool, back: &str) -> Option<Answer> {
        ui.add_space(10.);
        let answers = Answers::new(main, ButtonStyle::Primary);
        answers.enabled(enabled).cancel(back).show(ui, self.0)
    }

    /// The only answer of a step that someone finishes with a choice.
    pub fn cancel(self, ui: &mut Ui) -> bool {
        if self.touch() {
            return self.button(ui, "Cancel", ButtonStyle::Link, true);
        }
        ui.add_space(8.);
        self.button(ui, "Cancel", ButtonStyle::Secondary, true)
    }

    /// One of a few to choose from, or a row that leads to the next step when
    /// `selected` is None. The phone has the detail above or below its row.
    pub fn choice(
        self,
        ui: &mut Ui,
        key: impl std::hash::Hash,
        (title, detail): (&str, &str),
        selected: Option<bool>,
        enabled: bool,
    ) -> bool {
        if self.touch() {
            let on = selected == Some(true);
            let row = |ui: &mut Ui| sheet_choice(ui, key, title, on);
            return ui.add_enabled_ui(enabled, row).inner.clicked();
        }
        let mut row = Item::new(title, detail);
        if let Some(on) = selected {
            row = row.check(on);
        }
        let shown = ui.push_id(key, |ui| row.show(ui, self.0, enabled));
        shown.inner.clicked()
    }
}
