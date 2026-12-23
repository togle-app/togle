//! The picture that goes with a reply, in the reply box of a phone. It stays
//! there, with how far it got, until its computer has it.
use super::{Density, glyph::Glyph, lines::Passage, page::Face};
use crate::theme::{palette, semibold};
use egui::{
    FontId, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2,
    vec2,
};

/// The room for its icon, and for the cross at its other end.
const SIDE: f32 = 44.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureAction {
    Open,
    /// Takes it out of the reply, or does what `drop` says.
    Drop,
}

#[derive(Clone, Copy, Debug)]
pub struct AttachedPicture<'a> {
    pub name: &'a str,
    /// How far it got, once it is on its way.
    pub state: &'a str,
    /// What a person can do about it then. Before that, a cross removes it.
    pub drop: Option<&'a str>,
}

impl AttachedPicture<'_> {
    pub fn show(self, ui: &mut Ui) -> Option<PictureAction> {
        let colors = palette(ui.visuals());
        let width = ui.available_width();
        let link = self.drop.map(|label| Face::link(ui, Density::Touch, label));
        let cross = link.is_none() && self.state.is_empty();
        let end = match &link {
            Some(face) => face.size.x + 4.,
            None if cross => SIDE,
            None => 12.,
        };
        // A link that leaves no room for the name goes below it.
        let below = link.is_some() && width - SIDE - end < 90.;
        let end = if below { 12. } else { end };
        let room = (width - SIDE - end).max(24.);
        let clamped =
            |ui: &Ui, text, font, ink, line| Passage::clamped(ui, text, font, ink, line, room, 1);
        let name = clamped(ui, self.name, semibold(13.), colors.ink, 18.);
        let state = (!self.state.is_empty()).then(|| {
            let font = FontId::proportional(12.);
            clamped(ui, self.state, font, colors.muted, 17.)
        });
        let words = name.height() + state.as_ref().map_or(0., Passage::height);
        let first = (words + 12.).max(SIDE);
        let more = link.as_ref().filter(|_| below).map_or(0., |f| f.size.y);
        let (rect, response) = ui.allocate_exact_size(vec2(width, first + more), Sense::hover());
        let id = response.id;
        let middle = rect.top() + first / 2.;
        ui.painter().rect_filled(rect, 10, colors.raised);
        let icon = pos2(rect.left() + SIDE / 2., middle);
        let icon = Rect::from_center_size(icon, Vec2::splat(20.));
        Glyph::File.paint(ui.painter(), icon, colors.muted);
        let start = pos2(rect.left() + SIDE, middle - words / 2.);
        let below_name = start + vec2(0., name.height());
        name.paint(ui, start);
        if let Some(state) = state {
            state.show(ui, below_name, id.with("state"));
        }
        let opens = pos2(rect.right() - end, rect.top() + first);
        let opens = Rect::from_min_max(rect.min, opens);
        let open = press(ui, id.with("open"), opens, self.name);
        let mut action = open.clicked().then_some(PictureAction::Open);
        let dropped = if let Some(face) = link {
            let at = if below {
                pos2(rect.left() + SIDE - 8., rect.top() + first)
            } else {
                pos2(rect.right() - face.size.x - 4., middle - face.size.y / 2.)
            };
            let place = Rect::from_min_size(at, face.size);
            face.place(ui, id.with("drop"), place, true).clicked()
        } else if cross {
            let place = pos2(rect.right() - SIDE / 2., middle);
            let mark = Rect::from_center_size(place, Vec2::splat(16.));
            Glyph::Close.paint(ui.painter(), mark, colors.muted);
            let place = Rect::from_center_size(place, Vec2::splat(SIDE));
            press(ui, id.with("drop"), place, "Remove image").clicked()
        } else {
            false
        };
        if dropped {
            action = Some(PictureAction::Drop);
        }
        action
    }
}

fn press(ui: &Ui, id: Id, place: Rect, label: &str) -> Response {
    let response = ui.interact(place, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    if response.has_focus() {
        let ring = Stroke::new(1_f32, palette(ui.visuals()).accent);
        ui.painter()
            .rect_stroke(place, 10, ring, StrokeKind::Inside);
    }
    response
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;

    #[test]
    fn a_picture_says_its_name_its_state_and_what_ends_it() {
        let picture = AttachedPicture {
            name: "A long name of a photo from the last summer.png",
            state: "",
            drop: None,
        };
        let sent = AttachedPicture {
            state: "Uploading image…",
            drop: Some("Cancel upload"),
            ..picture
        };
        for width in [190., 330., 700.] {
            let stage = Stage::new(width);
            for (picture, end) in [(picture, "Remove image"), (sent, "Cancel upload")] {
                let shown = stage.show(|ui| picture.show(ui));
                let (name, place) = (shown.at(picture.name), shown.at(end));
                assert!(place.height() >= 44. && name.height() >= 44.);
                assert!(name.right() <= place.left() + 0.5 || name.bottom() <= place.top() + 0.5);
                assert_eq!(shown.has("Uploading image…"), !picture.state.is_empty());
                let open = stage.press(picture.name, |ui| picture.show(ui));
                assert_eq!(open, Some(PictureAction::Open));
                let drop = stage.press(end, |ui| picture.show(ui));
                assert_eq!(drop, Some(PictureAction::Drop));
            }
            // The computer reads it. Nothing can stop that.
            let read = AttachedPicture { drop: None, ..sent };
            let shown = stage.show(|ui| read.show(ui));
            assert_eq!(shown.buttons(), [(read.name, true)]);
        }
    }
}
