//! A picture that goes with a message on a computer: a chip over the reply
//! box while the reply is being written, and a small tag once it is said.
use super::{
    glyph::Glyph,
    lines::Passage,
    page::{Compact, Face},
};
use crate::theme::{palette, semibold};
use egui::{FontId, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAction {
    Save,
    Remove,
}

#[derive(Clone, Copy, Debug)]
pub struct FileTag<'a> {
    pub name: &'a str,
    /// It goes with the reply in the box and can still be taken out.
    pub draft: bool,
    /// Togle keeps a copy that a person can save.
    pub copy: bool,
}

struct Look {
    side: f32,
    above: f32,
    gap: f32,
    icon: f32,
    radius: u8,
    font: FontId,
    widest: f32,
}

impl FileTag<'_> {
    fn look(self) -> Look {
        if self.draft {
            Look {
                side: 8.,
                above: 6.,
                gap: 8.,
                icon: 16.,
                radius: 10,
                font: semibold(13.),
                widest: 352.,
            }
        } else {
            Look {
                side: 7.,
                above: 3.,
                gap: 5.,
                icon: 14.,
                radius: 5,
                font: FontId::proportional(13.),
                widest: f32::INFINITY,
            }
        }
    }

    /// Belongs into a row that wraps.
    pub fn show(self, ui: &mut Ui) -> Option<FileAction> {
        let colors = palette(ui.visuals());
        let look = self.look();
        let save = self.copy.then(|| {
            Face::compact(ui, "Save copy", Compact::Text)
                .named(format!("Save a copy of {}", self.name))
        });
        let saves = save.as_ref().map_or(0., |face| face.size.x + look.gap);
        let cross = if self.draft { 20. } else { 0. };
        let before = look.side + look.icon + look.gap;
        // The cross stands in the corner, six points from both edges.
        let after = saves + if self.draft { cross + 14. } else { look.side };
        let most = ui.max_rect().width().min(look.widest) - before - after;
        let words = Passage::clamped(
            ui,
            self.name,
            look.font.clone(),
            colors.ink,
            18.2,
            most.max(24.),
            1,
        );
        let height = words.height().max(cross) + 2. * look.above;
        let size = vec2(before + words.width() + after, height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let id = response.id;
        if self.draft {
            ui.painter().rect_filled(rect, look.radius, colors.raised);
        }
        let line = Stroke::new(1_f32, colors.line);
        let painter = ui.painter();
        painter.rect_stroke(rect, look.radius, line, StrokeKind::Inside);
        let middle = rect.center().y;
        let icon = pos2(rect.left() + look.side + look.icon / 2., middle);
        let icon = Rect::from_center_size(icon, Vec2::splat(look.icon));
        Glyph::File.paint(painter, icon, colors.muted);
        let left = rect.left() + before;
        let end = left + words.width() + look.gap;
        let top = middle - words.height() / 2.;
        words.show(ui, pos2(left, top), id.with("name"));
        let mut action = None;
        if let Some(face) = save {
            let place = pos2(end, middle - face.size.y / 2.);
            let place = Rect::from_min_size(place, face.size);
            if face.place(ui, id.with("save"), place, true).clicked() {
                action = Some(FileAction::Save);
            }
        }
        if self.draft && self.cross(ui, id.with("remove"), rect) {
            action = Some(FileAction::Remove);
        }
        action
    }

    fn cross(self, ui: &mut Ui, id: egui::Id, chip: Rect) -> bool {
        let colors = palette(ui.visuals());
        let place = Rect::from_min_size(chip.right_top() + vec2(-26., 6.), Vec2::splat(20.));
        let remove = ui.interact(place, id, Sense::click());
        let label = format!("Remove {}", self.name);
        remove.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &label));
        let over = ui.is_enabled() && (remove.hovered() || remove.has_focus());
        let (edge, ink) = if over {
            (colors.muted, colors.ink)
        } else {
            (colors.line, colors.muted)
        };
        let line = Stroke::new(1_f32, edge);
        ui.painter()
            .rect(place, 10, colors.surface, line, StrokeKind::Inside);
        let mark = Rect::from_center_size(place.center(), Vec2::splat(10.));
        Glyph::Close.paint(ui.painter(), mark, ink);
        remove.on_hover_text("Remove").clicked()
    }
}
