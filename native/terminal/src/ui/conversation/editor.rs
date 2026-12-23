//! The text field of a message. It grows with its words, up to a few lines.
use egui::{
    Align, Color32, FontId, Id, Rect, ScrollArea, TextEdit, Ui, UiBuilder, text::LayoutJob, vec2,
};

pub(crate) struct Editor<'a> {
    pub id: Id,
    pub hint: &'a str,
    /// What a screen reader calls it.
    pub label: &'a str,
    pub size: f32,
    pub lowest: f32,
    pub tallest: f32,
    /// More characters than this are not taken.
    pub limit: usize,
}

impl Editor<'_> {
    fn needed(&self, ui: &Ui, draft: &str, width: f32) -> f32 {
        let font = FontId::proportional(self.size);
        let room = (width - 8.).max(1.);
        let job = LayoutJob::simple(draft.to_owned(), font, Color32::PLACEHOLDER, room);
        ui.painter().layout_job(job).size().y + 4.
    }

    /// The height of the field for this draft.
    pub fn height(&self, ui: &Ui, draft: &str, width: f32) -> f32 {
        self.needed(ui, draft, width)
            .clamp(self.lowest, self.tallest)
    }

    /// Returns whether the person changed the draft.
    pub fn show(&self, ui: &mut Ui, place: Rect, draft: &mut String) -> bool {
        let needed = self.needed(ui, draft, place.width()).max(self.lowest);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(place));
        let area = ScrollArea::vertical()
            .id_salt(self.id.with("scroll"))
            .max_height(self.tallest)
            .min_scrolled_height(1.)
            .auto_shrink([false, true]);
        area.show(&mut ui, |ui| {
            let field = TextEdit::multiline(draft)
                .id(self.id)
                .font(FontId::proportional(self.size))
                .frame(false)
                .desired_rows(1)
                .char_limit(self.limit)
                .vertical_align(Align::Center)
                .hint_text(self.hint);
            let response = ui.add_sized(vec2(ui.available_width(), needed), field);
            #[cfg(feature = "terminal-accessibility")]
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_label(self.label));
            response.changed()
        })
        .inner
    }
}
