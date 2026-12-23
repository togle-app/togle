//! What opens the page of something that is not a task, such as a schedule or
//! a suggestion. Its words have the sizes and places of a task's.
use super::{
    TaskPage,
    intro::{brief, name, standing_line, tag},
};
use crate::{
    theme::palette,
    ui::{
        markdown::{self, Prose},
        task_list::Sign,
    },
};
use egui::{Color32, Rect, Sense, Ui, Vec2, vec2};

pub struct EntryIntro<'a> {
    pub title: &'a str,
    /// What the agent is asked to do.
    pub brief: Option<&'a str>,
    pub sign: Sign,
    /// How it stands, in the color for that.
    pub state: Option<(&'a str, Color32)>,
    pub detail: &'a str,
    /// The computer and the account that work on it. A wide page has them in
    /// its bar.
    pub account: Option<(&'a str, &'a str)>,
}

/// What an agent wrote, with the look of its answer under a task.
pub fn entry_text(ui: &mut Ui, text: &str) {
    markdown::show(ui, Prose::Review, text);
}

impl EntryIntro<'_> {
    pub fn show(self, ui: &mut Ui) {
        let page = TaskPage::of(ui.clip_rect().width());
        let muted = palette(ui.visuals()).muted;
        name(ui, self.title, 0., |_| ());
        ui.spacing_mut().item_spacing.y = 0.;
        brief(ui, page, self.brief.filter(|brief| *brief != self.title));
        ui.add_space(page.pick([12., 12., 9.]));
        ui.spacing_mut().interact_size.y = 18.2;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(7., 4.);
            let (cell, _) = ui.allocate_exact_size(vec2(16., 18.2), Sense::hover());
            let ink = self.state.map_or(muted, |(_, ink)| ink);
            let mark = Rect::from_center_size(cell.center(), Vec2::splat(16.));
            self.sign.paint(ui, mark, ink);
            if let Some((state, ink)) = self.state {
                standing_line(ui, state.to_owned(), ink, 18.2);
            }
            if !self.detail.is_empty() {
                let dot = if self.state.is_some() { "·  " } else { "" };
                standing_line(ui, format!("{dot}{}", self.detail), muted, 18.2);
            }
        });
        if let Some((device, account)) = self.account {
            tag(ui, page, device, account);
        }
        ui.add_space(11.);
    }
}
