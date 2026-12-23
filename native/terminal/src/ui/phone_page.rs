//! The frame of the phone's list pages: their background, the room at both
//! sides and their heading. The sizes are those of `ListPage` in
//! `mobile/src/Workspace.tsx` and of `mobile/src/ui.tsx`.
use super::{
    Icon,
    lines::{Passage, format, paragraph},
    motion::{Curve, Pace, QUICK, glide},
    phone_gutter,
};
use crate::theme::{display, palette, semibold};
use egui::{
    Align, Color32, FontId, Frame, Id, Layout, Pos2, Rect, Response, ScrollArea, Sense, Stroke,
    StrokeKind, TextureId, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, text::LayoutJob,
    vec2,
};
use std::{f32::consts::FRAC_PI_2, hash::Hash};

/// The space between two parts of a page.
pub const GAP: f32 = 14.;

/// How wide a page gets on a tablet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageWidth {
    /// One column of rows.
    Rows,
    /// Cards that can stand side by side.
    Cards,
}

/// A page that scrolls as a whole. Paint the panel under it with the theme's
/// `bg`.
pub fn list_page<R>(
    ui: &mut Ui,
    id: impl Hash,
    width: PageWidth,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let side = phone_gutter(ui.ctx());
    let most = match width {
        PageWidth::Rows => 660.,
        PageWidth::Cards => 1040. - 2. * side,
    };
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let space = ui.available_rect_before_wrap();
            let width = (space.width() - 2. * side).clamp(1., most).floor();
            let left = space.left() + ((space.width() - width) / 2.).floor();
            let place = Rect::from_min_size(pos2(left, space.top()), vec2(width, space.height()));
            ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                ui.spacing_mut().item_spacing = vec2(8., 0.);
                ui.add_space(32.);
                let inner = ui
                    .scope(|ui| {
                        ui.set_min_width(width);
                        ui.spacing_mut().item_spacing.y = GAP;
                        add(ui)
                    })
                    .inner;
                ui.add_space(26.);
                inner
            })
            .inner
        })
        .inner
}

/// The row with the name of the app above every list page. A press on the
/// first letters of `account` returns `true`.
pub fn app_header(ui: &mut Ui, logo: TextureId, name: &str, account: Option<&str>) -> bool {
    let colors = palette(ui.visuals());
    let side = phone_gutter(ui.ctx());
    // The page starts right below its line.
    let gap = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
    let size = vec2(ui.available_width(), 60.);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.spacing_mut().item_spacing.y = gap;
    ui.painter().rect_filled(rect, 0, colors.surface);
    let line = Stroke::new(1_f32, colors.line);
    ui.painter()
        .hline(rect.x_range(), rect.bottom() - 0.5, line);
    let middle = rect.center().y;
    let mark = pos2(rect.left() + side + 16., middle);
    let mark = Rect::from_center_size(mark, Vec2::splat(32.));
    egui::Image::new((logo, mark.size()))
        .corner_radius(8)
        .tint(Color32::WHITE)
        .paint_at(ui, mark);
    let right = rect.right() - side;
    let end = account.map_or(right, |_| right - 48. - 8.);
    let left = mark.right() + 8.;
    let words = tight(ui, name, display(23.), (28., -1.), end - left);
    let place = pos2(left, middle - words.height() / 2.);
    words.show(ui, place, ui.id().with("app-name"));
    let Some(account) = account else {
        return false;
    };
    let place = pos2(right - 24., middle);
    let place = Rect::from_center_size(place, Vec2::splat(48.));
    let response = ui.interact(place, ui.id().with("account"), Sense::click());
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), "Togle account"));
    if response.is_pointer_button_down_on() {
        ui.painter().circle_filled(place.center(), 22., colors.line);
    }
    let round = Rect::from_center_size(place.center(), Vec2::splat(34.));
    ui.painter().rect_filled(round, 17, colors.accent_soft);
    let letters: String = account
        .chars()
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    let letters = Passage::new(ui, letters, semibold(12.), colors.accent, 16., 34.);
    let start = round.center() - vec2(letters.width(), 16.) / 2.;
    letters.paint(ui, start);
    focus(ui, &response, round, 17);
    response.clicked()
}

/// The size of a page's name: 32 on a phone and up to 46 on a tablet.
pub fn title_size(width: f32) -> f32 {
    (width / 20.).clamp(32., 46.).round()
}

/// Words with less space between their letters than the font has.
pub(crate) fn tight(
    ui: &Ui,
    text: &str,
    font: FontId,
    (line, spacing): (f32, f32),
    width: f32,
) -> Passage {
    let color = palette(ui.visuals()).ink;
    let mut style = format(font.clone(), color, line);
    style.extra_letter_spacing = spacing;
    let mut job = LayoutJob::single_section(text.to_owned(), style);
    job.wrap.max_width = width.max(1.);
    Passage::styled(ui, job, font, color)
}

/// The name of a page, with what it offers at the right and a line about the
/// page below.
pub fn page_title(ui: &mut Ui, title: &str, detail: &str, actions: impl FnOnce(&mut Ui)) {
    let size = title_size(ui.ctx().content_rect().width());
    let line = (size * 1.2).round();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(8., 0.);
        let space = ui.available_rect_before_wrap();
        let row = Rect::from_min_size(space.min, vec2(space.width(), line.max(44.)));
        let right = Layout::right_to_left(Align::Center);
        let mut end = ui.new_child(UiBuilder::new().max_rect(row).layout(right));
        actions(&mut end);
        let used = end.min_rect();
        let room = if used.width() > 0. {
            used.left() - 8. - row.left()
        } else {
            row.width()
        };
        let words = tight(ui, title, display(size), (line, -0.045 * size), room);
        let height = words.height().max(row.height());
        let (id, place) = ui.allocate_space(vec2(space.width(), height));
        let top = place.center().y - words.height() / 2.;
        words.show(ui, pos2(place.left(), top), id);
        if !detail.is_empty() {
            ui.add_space(5.);
            let muted = palette(ui.visuals()).muted;
            paragraph(ui, detail, FontId::proportional(14.), muted, 20.);
        }
        ui.add_space(3.);
    });
}

/// The action beside the name of a page.
pub fn title_action(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> Response {
    let colors = palette(ui.visuals());
    let words = Passage::new(ui, label, semibold(13.), colors.accent, 16., f32::INFINITY);
    let size = vec2(12. + 17. + 5. + words.width().ceil() + 12., 44.);
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
        let fill = if response.is_pointer_button_down_on() {
            colors.raised
        } else {
            colors.accent_soft
        };
        ui.painter().rect_filled(rect, 14, fill);
        let middle = rect.center().y;
        let place = Rect::from_min_size(pos2(rect.left() + 12., middle - 8.5), vec2(17., 17.));
        icon.paint(ui, place, colors.accent);
        words.paint(ui, pos2(place.right() + 5., middle - 8.));
        focus(ui, &response, rect, 14);
        response
    })
    .inner
}

/// A border around rows that fill its whole width.
pub(crate) fn panel<R>(ui: &mut Ui, radius: u8, add: impl FnOnce(&mut Ui) -> R) -> R {
    let colors = palette(ui.visuals());
    Frame::NONE
        .fill(colors.surface)
        .stroke(Stroke::new(1_f32, colors.line))
        .corner_radius(radius)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The line between two rows, at the top of the second one.
pub(crate) fn rule(ui: &Ui, place: Rect) {
    let line = Stroke::new(1_f32, palette(ui.visuals()).line);
    let height = place.top() + 0.5;
    ui.painter().hline(place.x_range(), height, line);
}

/// An arrow that points down while its part is open.
pub(crate) fn fold_arrow(ui: &Ui, id: Id, center: Pos2, side: f32, open: bool) {
    let to = if open { 1. } else { 0. };
    let pace = Pace(QUICK, Curve::Arriving);
    let turned = glide(ui.ctx(), id.with("arrow"), to, to, pace);
    let place = Rect::from_center_size(center, Vec2::splat(side));
    let muted = palette(ui.visuals()).muted;
    Icon::Right.paint_turned(ui, place, muted, turned * FRAC_PI_2);
}

/// Shows which control a keyboard or a screen reader is on.
pub(crate) fn focus(ui: &Ui, response: &Response, rect: Rect, radius: u8) {
    if response.has_focus() {
        let line = Stroke::new(1.5_f32, palette(ui.visuals()).accent);
        ui.painter()
            .rect_stroke(rect, radius, line, StrokeKind::Inside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Frame, RawInput};

    fn draw(width: f32, mut add: impl FnMut(&mut Ui)) {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 800.))),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ctx, |ui| add(ui));
            });
        }
    }

    #[test]
    fn the_account_opens_from_the_end_of_the_header() {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        ctx.enable_accesskit();
        let mut events = Vec::new();
        let mut presses = 0;
        for pass in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(360., 200.))),
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let logo = TextureId::default();
                    let pressed = app_header(ui, logo, "Togle", Some("sam@example.com"));
                    presses += usize::from(pressed);
                    assert_eq!(ui.cursor().top(), 60., "the page starts below it");
                });
            });
            let update = output.platform_output.accesskit_update.unwrap();
            let mut nodes = update.nodes.into_iter();
            let (target, node) = nodes
                .find(|(_, node)| node.label() == Some("Togle account"))
                .expect("the button with the account");
            let place = node.bounds().unwrap();
            assert_eq!((place.x0, place.x1), (300., 348.));
            if pass == 1 {
                events.push(egui::Event::AccessKitActionRequest(
                    egui::accesskit::ActionRequest {
                        target,
                        action: egui::accesskit::Action::Click,
                        data: None,
                    },
                ));
            }
        }
        assert_eq!(presses, 1);
    }

    #[test]
    fn a_name_grows_with_the_screen() {
        assert_eq!(title_size(360.), 32.);
        assert_eq!(title_size(800.), 40.);
        assert_eq!(title_size(1400.), 46.);
    }

    #[test]
    fn a_page_keeps_the_room_of_its_design_at_both_sides() {
        for (screen, kind, expected) in [
            (360., PageWidth::Rows, 336.),
            (412., PageWidth::Rows, 380.),
            (1200., PageWidth::Rows, 660.),
            (1200., PageWidth::Cards, 964.),
        ] {
            let mut place = Rect::NOTHING;
            draw(screen, |ui| {
                list_page(ui, "page", kind, |ui| {
                    place = ui.allocate_space(vec2(ui.available_width(), 10.)).1;
                });
            });
            assert_eq!(place.width(), expected, "{screen}");
            assert_eq!(place.top(), 32.);
            assert!((place.center().x - screen / 2.).abs() <= 1.);
        }
    }

    #[test]
    fn a_long_name_and_its_action_stay_on_the_page() {
        let mut action = Rect::NOTHING;
        let mut below = 0.;
        draw(320., |ui| {
            list_page(ui, "page", PageWidth::Rows, |ui| {
                let name = "Agents on every device";
                page_title(ui, name, "2 sessions", |ui| {
                    action = title_action(ui, Icon::Plus, "Add device", true).rect;
                });
                below = ui.cursor().top();
            });
        });
        assert_eq!(action.right(), 308.);
        assert_eq!(action.height(), 44.);
        // Two lines of the name, and the line about the page.
        assert!(below > 32. + 2. * 38. + 25., "{below}");
    }
}
