//! The pane beside a list before someone chooses one of its rows.
use super::{Density, Icon, glyph::Glyph, page::Face};
use crate::theme::{bold, palette};
use egui::{Align, FontId, Label, Rect, RichText, Sense, Ui, Vec2, vec2};

/// What the list holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listed {
    Agents,
    Tasks,
    /// Tasks that someone can still add.
    Suggestions,
    Schedules,
    Inbox,
    Meetings,
}

pub struct StartPane<'a> {
    pub listed: Listed,
    pub title: &'a str,
    pub text: &'a str,
    /// The words of its button. A pane that only explains has none.
    pub action: Option<&'a str>,
}

impl StartPane<'_> {
    /// Returns whether someone pressed its button.
    pub fn show(self, ui: &mut Ui) -> bool {
        let pane = ui.available_rect_before_wrap();
        let size = vec2(pane.width().min(340.), pane.height());
        let place = Rect::from_center_size(pane.center(), size);
        // The last frame says how high it is.
        let id = ui.id().with("start-pane");
        let height = ui.data(|data| data.get_temp(id)).unwrap_or(160_f32);
        let builder = egui::UiBuilder::new()
            .max_rect(place)
            .layout(egui::Layout::top_down(Align::Center));
        let mut view = ui.new_child(builder);
        view.spacing_mut().item_spacing.y = 0.;
        view.add_space(((size.y - height) / 2.).max(0.));
        let top = view.cursor().top();
        let pressed = self.contents(&mut view);
        let used = view.min_rect().bottom() - top;
        if (used - height).abs() > 0.5 {
            ui.data_mut(|data| data.insert_temp(id, used));
            ui.ctx().request_discard("the start pane has its height");
        }
        ui.advance_cursor_after_rect(pane);
        pressed
    }

    fn contents(self, ui: &mut Ui) -> bool {
        let colors = palette(ui.visuals());
        let (mark, _) = ui.allocate_exact_size(Vec2::splat(28.), Sense::hover());
        let icon = match self.listed {
            Listed::Agents => Err(Glyph::Terminal),
            Listed::Tasks => Err(Glyph::Todo),
            Listed::Suggestions => Ok(Icon::Sparkle),
            Listed::Schedules => Ok(Icon::Clock),
            Listed::Inbox => Ok(Icon::Inbox),
            Listed::Meetings => Ok(Icon::Calendar),
        };
        match icon {
            Ok(icon) => icon.paint(ui, mark, colors.accent),
            Err(glyph) => glyph.paint(ui.painter(), mark, colors.accent),
        }
        ui.add_space(9.);
        let title = RichText::new(self.title).font(bold(18.)).color(colors.ink);
        ui.add(Label::new(title).wrap());
        ui.add_space(4.);
        let text = RichText::new(self.text)
            .font(FontId::proportional(13.))
            .line_height(Some(19.5))
            .color(colors.muted);
        ui.add(Label::new(text).wrap());
        ui.add_space(16.);
        let face = Face::add(ui, Density::Desktop, self.action.unwrap_or("Add"), true);
        if self.action.is_none() {
            // Its room stays, so the name is in one place on every tab.
            ui.add_space(face.size.y);
            return false;
        }
        face.show(ui, true).clicked()
    }
}
