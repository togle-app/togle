//! A note or a banner over the top of a pane. The pane below keeps its rows.
use super::{BannerButton, Icon, lines::Passage, page::SmallStyle};
use crate::{
    theme::{palette, semibold},
    view,
};
use egui::{FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, pos2, vec2};

const LINE: f32 = 16.8;
/// The widest banner.
const BANNER: f32 = 416.;

pub struct PaneNote<'a> {
    /// Bold words over the text. With them it is a note that a person can put
    /// away. Without them it is a banner about the connection.
    pub title: Option<&'a str>,
    pub text: &'a str,
    pub action: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteAction {
    Act,
    Close,
}

impl PaneNote<'_> {
    /// Stands at the top of `room`. Returns what a person pressed and the
    /// place that is left for another one.
    pub fn show(self, ui: &mut Ui, id: Id, room: Rect) -> (Option<NoteAction>, Rect) {
        let colors = palette(ui.visuals());
        let note = self.title.is_some();
        let most = if note {
            room.width()
        } else {
            room.width().min(BANNER)
        };
        let button = self.action.map(|label| {
            let button = BannerButton {
                label,
                style: SmallStyle::Plain,
                enabled: true,
                action: NoteAction::Act,
            };
            let button = button.draw(view::colors(ui)).id(id.with("action"));
            view::lay(ui, button, None, None)
        });
        let mut end = button.as_ref().map_or(0., |button| button.size().x + 10.);
        if note {
            end += 32.;
        }
        let width = (most - 20. - end).max(40.);
        let ink = if note { colors.ink } else { colors.muted };
        let words = |text: &str, font| Passage::new(ui, text, font, ink, LINE, width);
        let title = self.title.map(|title| words(title, semibold(12.)));
        let text = words(self.text, FontId::proportional(12.));
        let above = title.as_ref().map_or(0., |title| title.height() + 2.);
        let tall = (above + text.height()).max(button.as_ref().map_or(0., |b| b.size().y));
        let wide = if note { most } else { text.width() + end + 20. };
        let size = vec2(wide.min(room.width()), tall.max(22.) + 16.);
        let left = if note {
            room.left()
        } else {
            room.right() - size.x
        };
        let place = Rect::from_min_size(pos2(left, room.top()), size);
        let (fill, edge) = if note {
            (colors.wait_soft, colors.wait)
        } else {
            (colors.bg, colors.line)
        };
        // The terminal below must not take a press between the words.
        let body = ui.interact(place, id, Sense::click());
        let said = match self.title {
            Some(title) => format!("{title} {}", self.text),
            None => self.text.to_owned(),
        };
        body.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &said));
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_live(egui::accesskit::Live::Polite);
        });
        let edge = Stroke::new(1_f32, edge);
        ui.painter().rect(place, 10, fill, edge, StrokeKind::Inside);
        let inner = place.shrink2(vec2(10., 8.));
        let mut top = inner.center().y - (above + text.height()) / 2.;
        if let Some(title) = title {
            let height = title.height();
            title.paint(ui, pos2(inner.left(), top));
            top += height + 2.;
        }
        text.paint(ui, pos2(inner.left(), top));
        let mut pressed = None;
        let mut right = inner.right();
        if note {
            let spot = Rect::from_center_size(pos2(right - 11., inner.center().y), vec2(22., 22.));
            if close(ui, id.with("close"), spot) {
                pressed = Some(NoteAction::Close);
            }
            right -= 32.;
        }
        if let Some(button) = button {
            let size = button.size();
            let corner = pos2(right - size.x, inner.center().y - size.y / 2.);
            pressed = button
                .show(ui, corner)
                .actions
                .into_iter()
                .next()
                .or(pressed);
        }
        let mut rest = room;
        rest.min.y = place.bottom() + 6.;
        (pressed, rest)
    }
}

fn close(ui: &mut Ui, id: Id, place: Rect) -> bool {
    const LABEL: &str = "Put this note away";
    let colors = palette(ui.visuals());
    let press = ui.interact(place, id, Sense::click());
    press.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, LABEL));
    if press.hovered() || press.has_focus() {
        ui.painter().rect_filled(place, 6, colors.raised);
    }
    let icon = Rect::from_center_size(place.center(), vec2(12., 12.));
    Icon::Close.paint(ui, icon, colors.muted);
    press.on_hover_text(LABEL).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Pos2, RawInput, accesskit};

    #[test]
    fn a_note_can_be_put_away_and_a_banner_reconnects() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        ctx.enable_accesskit();
        let page = Rect::from_min_size(Pos2::ZERO, vec2(320., 300.));
        let mut events = Vec::new();
        let mut pressed = Vec::new();
        for target in ["Put this note away", "Reconnect", ""] {
            for _ in 0..2 {
                let input = RawInput {
                    screen_rect: Some(page),
                    events: std::mem::take(&mut events),
                    ..Default::default()
                };
                let mut places = Vec::new();
                let output = ctx.run(input, |ctx| {
                    let panel = egui::CentralPanel::default().frame(egui::Frame::NONE);
                    panel.show(ctx, |ui| {
                        let note = PaneNote {
                            title: Some("Couldn’t paste."),
                            text: "The paste is too large. Paste a smaller amount of text.",
                            action: None,
                        };
                        let room = page.shrink(12.);
                        let (first, rest) = note.show(ui, Id::new("note"), room);
                        let banner = PaneNote {
                            title: None,
                            text: "The connection ended.",
                            action: Some("Reconnect"),
                        };
                        let (second, end) = banner.show(ui, Id::new("banner"), rest);
                        places = vec![room, rest, end];
                        pressed.extend([first, second].into_iter().flatten());
                    });
                });
                assert!(places[0].top() < places[1].top() && places[1].top() < places[2].top());
                let tree = output.platform_output.accesskit_update.unwrap();
                let find = |label: &str| {
                    let mut nodes = tree.nodes.iter();
                    let found = nodes.find(|(_, node)| node.label() == Some(label));
                    found.map(|(id, _)| *id)
                };
                if let Some(target) = find(target) {
                    events = vec![Event::AccessKitActionRequest(accesskit::ActionRequest {
                        target,
                        action: accesskit::Action::Click,
                        data: None,
                    })];
                }
            }
        }
        assert!(pressed.contains(&NoteAction::Close) && pressed.contains(&NoteAction::Act));
    }
}
