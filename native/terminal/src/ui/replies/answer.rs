//! What an agent said on a computer. Its options stay behind one small button
//! that shows while the pointer rests on the answer.
use super::{Quote, ReplyAction, bubble::Bubble, markdown, message_time};
use crate::{
    theme::palette,
    ui::{
        Icon, TaskPage,
        markdown::Prose,
        page::{Compact, Face},
        show_menu,
    },
};
use egui::{Popup, Rect, RectAlign, Sense, Ui, Vec2, WidgetInfo, WidgetType, vec2};

#[derive(Clone, Copy)]
pub(in crate::ui) struct AgentAnswer<'a> {
    pub text: &'a str,
    pub at: Option<u64>,
    pub can_quote: bool,
    /// The page of the task that it belongs to. There it stands in a bubble.
    pub page: Option<TaskPage>,
    /// Whether the work behind it shows. Nothing when there was none.
    pub activity: Option<bool>,
}

impl<'a> AgentAnswer<'a> {
    pub(super) fn id(&self, ui: &Ui) -> egui::Id {
        ui.make_persistent_id(("reply-actions", self.text, self.at))
    }

    pub fn show(self, ui: &mut Ui) -> Option<ReplyAction<'a>> {
        let id = self.id(ui);
        let size = vec2(28., 30.);
        let (row, corner) = if let Some(page) = self.page {
            let bubble = Bubble::Answer(self.text).show(ui, page, |ui| {
                markdown::show(ui, page.prose(), self.text);
            });
            (bubble, bubble.right_top() + vec2(2., 6.))
        } else {
            let width = ui.available_width();
            let words = ui.scope(|ui| {
                ui.set_max_width((width - 30.).max(22.));
                markdown::show(ui, Prose::Chat, self.text);
            });
            let mut row = words.response.rect;
            row.set_width(width);
            (row, row.right_top() + vec2(-size.x, -4.))
        };
        let place = Rect::from_min_size(corner, size);
        let options = ui.interact(place, id.with("options"), Sense::click());
        options.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), "Message options")
        });
        let open = Popup::is_id_open(ui.ctx(), id);
        let near = ui.rect_contains_pointer(row.union(place));
        if open || near || options.has_focus() {
            let colors = palette(ui.visuals());
            let active = open || options.hovered() || options.has_focus();
            let ink = if active { colors.accent } else { colors.muted };
            if active {
                ui.painter().rect_filled(place, 7, colors.accent_soft);
            }
            let mark = Rect::from_center_size(place.center(), Vec2::splat(16.));
            Icon::More.paint(ui, mark, ink);
        }
        // Only an open menu needs the words that a reader sees.
        let quote = (self.can_quote && (open || options.clicked()))
            .then(|| markdown::visible(ui, self.text))
            .flatten();
        let popup = Popup::menu(&options)
            .id(id)
            .align(RectAlign::BOTTOM_END)
            .gap(0.);
        show_menu(popup, &options, |ui| self.options(ui, quote)).flatten()
    }

    fn options(&self, ui: &mut Ui, quote: Option<Quote>) -> Option<ReplyAction<'a>> {
        let mut choices = Vec::new();
        if let Some(quote) = quote {
            choices.push(("Quote", ReplyAction::Quote(quote)));
        }
        choices.push(("Copy", ReplyAction::Copy(self.text)));
        match self.activity {
            Some(true) => choices.push(("Hide activity", ReplyAction::Activity(false))),
            Some(false) => choices.push(("Show activity", ReplyAction::Activity(true))),
            None => (),
        }
        let chosen = ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14., 4.);
            ui.spacing_mut().interact_size.y = 28.;
            ui.add_space(8.);
            message_time(ui, self.at);
            let mut chosen = None;
            for (label, action) in choices {
                let face = Face::compact(ui, label, Compact::Option);
                if face.show(ui, true).clicked() {
                    chosen = Some(action);
                }
            }
            chosen
        });
        if chosen.inner.is_some() {
            // A screen reader's press has no pointer release.
            ui.close();
        }
        chosen.inner
    }
}
