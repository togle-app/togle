//! The pictures of a conversation on a phone: a small one with its message,
//! and a large one over the whole page.
use crate::{
    theme::palette,
    ui::{
        Density,
        edges::edges,
        lines::Passage,
        page::{Face, Words},
    },
};
use egui::{
    Align2, Color32, Context, FontId, Frame, Id, Margin, Modal, Rect, Response, Sense, Spinner,
    Stroke, StrokeKind, TextureId, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

const TOUCH: Density = Density::Touch;

/// A picture that this device has already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub texture: TextureId,
    pub size: [usize; 2],
}

impl Loaded {
    /// All of it, as large as `room` allows.
    fn fit(self, room: Rect) -> Rect {
        let [width, height] = self.size.map(|side| side.max(1) as f32);
        let scale = (room.width() / width).min(room.height() / height);
        Rect::from_center_size(room.center(), vec2(width, height) * scale)
    }

    fn paint(self, ui: &Ui, room: Rect) {
        let whole = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        ui.painter()
            .image(self.texture, self.fit(room), whole, Color32::WHITE);
    }
}

/// The width of a small picture where nothing limits it.
pub(super) const SMALL: f32 = 192.;

/// Draws it with its message, at most `most` points wide. Returns whether
/// someone wants to see it large.
pub(super) fn small(ui: &mut Ui, id: Id, name: &str, picture: Loaded, most: f32) -> bool {
    let colors = palette(ui.visuals());
    let size = vec2(most.min(SMALL), 112.);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let line = Stroke::new(1_f32, colors.line);
    ui.painter()
        .rect(rect, 7, colors.surface, line, StrokeKind::Inside);
    picture.paint(ui, rect.shrink(1.));
    press(ui, id, rect, &format!("View {name}")).clicked()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureView {
    Loading,
    Ready(Loaded),
    Unavailable,
}

/// One picture over the whole page. Returns whether someone closed it.
pub fn picture_page(ctx: &Context, id: Id, name: &str, view: PictureView) -> bool {
    let colors = palette(&ctx.style().visuals);
    let screen = ctx.content_rect();
    let edges = edges(ctx);
    let margin = Margin {
        left: 16,
        right: 16,
        top: (16. + edges.top).round() as i8,
        bottom: (16. + edges.bottom).round().min(120.) as i8,
    };
    let room = screen.size() - margin.sum();
    let modal = Modal::new(id)
        .area(Modal::default_area(id).anchor(Align2::LEFT_TOP, Vec2::ZERO))
        .backdrop_color(colors.bg)
        .frame(Frame::NONE.inner_margin(margin))
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(room, Sense::hover());
            let mut page = ui.new_child(UiBuilder::new().max_rect(rect));
            let closed = heading(&mut page, name);
            page.add_space(12.);
            let place = page.available_rect_before_wrap();
            match view {
                PictureView::Loading => loading(&page, place),
                PictureView::Ready(picture) => {
                    let response = page.interact(place, id.with("picture"), Sense::hover());
                    response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, name));
                    picture.paint(&page, place);
                }
                PictureView::Unavailable => {
                    Words::Note.show(&mut page, TOUCH, "Could not load this picture.");
                }
            }
            closed
        });
    modal.inner || modal.should_close()
}

fn heading(ui: &mut Ui, name: &str) -> bool {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let face = Face::link(ui, TOUCH, "Close").named("Close image".into());
    let size = vec2(ui.available_width(), face.size.y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let close = Rect::from_min_max(pos2(rect.right() - face.size.x, rect.top()), rect.max);
    let room = close.left() - 12. - rect.left();
    let ink = palette(ui.visuals()).ink;
    let words = Passage::clamped(ui, name, FontId::proportional(15.), ink, 22., room, 1);
    let start = pos2(rect.left(), rect.center().y - 11.);
    words.show(ui, start, response.id.with("name"));
    face.place(ui, response.id.with("close"), close, true)
        .clicked()
}

fn loading(ui: &Ui, place: Rect) {
    let middle = pos2(place.center().x, place.top() + 11.);
    let spot = Rect::from_center_size(middle, Vec2::splat(22.));
    let response = ui.interact(spot, ui.id().with("loading"), Sense::hover());
    let kind = WidgetType::ProgressIndicator;
    response.widget_info(|| WidgetInfo::labeled(kind, true, "Loading picture"));
    Spinner::new().paint_at(ui, spot);
}

/// A place that someone can press. It shows a frame while it has the keys.
fn press(ui: &mut Ui, id: Id, place: Rect, label: &str) -> Response {
    let colors = palette(ui.visuals());
    let response = ui.interact(place, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let fill = if response.is_pointer_button_down_on() {
        colors.raised
    } else {
        Color32::TRANSPARENT
    };
    let edge = if response.has_focus() {
        colors.accent
    } else {
        Color32::TRANSPARENT
    };
    let line = Stroke::new(1_f32, edge);
    ui.painter().rect(place, 8, fill, line, StrokeKind::Inside);
    response
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;

    #[test]
    fn a_picture_opens_over_the_whole_page_and_closes() {
        let stage = Stage::new(360.);
        let page = |view| move |ui: &mut Ui| picture_page(ui.ctx(), Id::new("page"), "Cart", view);
        assert!(
            stage
                .show(page(PictureView::Loading))
                .has("Loading picture")
        );
        let missing = stage.show(page(PictureView::Unavailable));
        assert!(missing.has("Could not load this picture.") && !missing.has("Loading picture"));
        let ready = PictureView::Ready(Loaded {
            texture: TextureId::User(1),
            size: [800, 600],
        });
        let shown = stage.show(page(ready));
        assert!(shown.has("Cart") && !shown.answer);
        assert_eq!(shown.at("Close image").right(), 360. - 16.);
        assert!(stage.press("Close image", page(ready)));
    }

    #[test]
    fn all_of_a_picture_fits_its_place() {
        let room = Rect::from_min_size(pos2(10., 20.), vec2(300., 100.));
        let fit = |size| {
            let texture = TextureId::User(1);
            Loaded { texture, size }.fit(room)
        };
        assert_eq!(fit([200, 100]).size(), vec2(200., 100.));
        assert_eq!(fit([600, 100]).size(), vec2(300., 50.));
        assert_eq!(fit([10, 20]).center(), room.center());
        assert!(fit([0, 0]).is_finite());
    }
}
