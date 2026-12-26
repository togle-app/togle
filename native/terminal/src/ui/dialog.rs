//! One frame for every question and short form: a card in the upper part of
//! the desktop window and one near the bottom edge of the phone.
use super::{
    Density,
    edges::edges,
    page::{ButtonStyle, button},
};
use crate::{theme::palette, view};
use egui::{
    Align, Align2, Color32, Context, Frame, Id, Layout, Margin, Modal, ModalResponse, Order,
    Response, ScrollArea, Stroke, Ui, Vec2, vec2,
};

/// The desktop's title bar stays outside the space for dialogs.
const TITLE_BAR: f32 = 36.;

/// Covers the window until someone answers or presses beside it.
pub struct Dialog {
    id: Id,
    density: Density,
    order: Order,
}

impl Dialog {
    /// A question with its answers.
    pub fn new(id: Id, density: Density) -> Self {
        Self {
            id,
            density,
            order: Order::Foreground,
        }
    }

    /// Stays in front of the other dialogs.
    pub fn above_others(mut self) -> Self {
        self.order = Order::Tooltip;
        self
    }

    pub fn show<T>(self, ctx: &Context, content: impl FnOnce(&mut Ui) -> T) -> ModalResponse<T> {
        if self.density == Density::Touch {
            return touch_sheet(ctx, self.id, |ui| {
                ui.spacing_mut().item_spacing = vec2(8., 13.);
                content(ui)
            });
        }
        let window = ctx.content_rect().size();
        // A question hangs near the top, so it stays in place when it grows.
        let above = (window.y * 0.14).min(120.);
        let offset = vec2(0., TITLE_BAR + above);
        let margin = Margin::same(16);
        let room = window - vec2(34., TITLE_BAR + above + 18.) - margin.sum();
        let colors = palette(&ctx.style().visuals);
        let area = Modal::default_area(self.id).order(self.order);
        Modal::new(self.id)
            .area(area.anchor(Align2::CENTER_TOP, offset))
            .backdrop_color(Color32::from_rgba_unmultiplied(8, 10, 14, 209))
            .frame(
                Frame::new()
                    .fill(colors.surface)
                    .stroke(Stroke::new(1_f32, colors.line))
                    .corner_radius(10)
                    .inner_margin(margin),
            )
            .show(ctx, |ui| {
                scrolled(ui, self.id, vec2(room.x.min(366.), room.y), |ui| {
                    ui.spacing_mut().item_spacing = vec2(8., 12.);
                    content(ui)
                })
            })
    }
}

/// The usual question.
pub fn dialog<T>(
    ctx: &Context,
    id: Id,
    density: Density,
    content: impl FnOnce(&mut Ui) -> T,
) -> ModalResponse<T> {
    Dialog::new(id, density).show(ctx, content)
}

/// The same card as `view::dialog` has in a narrow window: 8 points from the
/// edges of the phone, and in the middle of a tablet.
fn touch_sheet<T>(ctx: &Context, id: Id, content: impl FnOnce(&mut Ui) -> T) -> ModalResponse<T> {
    card(ctx, id, |ui, most| {
        inside(ui, |ui| {
            scrolled(ui, id, most - Vec2::splat(2. * f32::from(ROOM)), |ui| {
                ui.spacing_mut().item_spacing = vec2(6., 0.);
                content(ui)
            })
        })
    })
}

/// The same with a title and a cross above it. Returns also whether someone
/// closed it.
pub fn titled_sheet<T>(
    ctx: &Context,
    id: Id,
    title: &str,
    content: impl FnOnce(&mut Ui) -> T,
) -> (T, bool) {
    let shown = card(ctx, id, |ui, most| {
        ui.set_width(most.x);
        ui.spacing_mut().item_spacing.y = 0.;
        let bar = view::title_bar(view::colors(ui), title);
        let seen = view::show_flow(ui, bar);
        let crossed = seen.answer("dialog-close").is_some_and(Response::clicked);
        let room = most - Vec2::splat(2. * f32::from(ROOM)) - vec2(0., seen.rect.height());
        let inner = inside(ui, |ui| {
            scrolled(ui, id, room, |ui| {
                ui.spacing_mut().item_spacing = vec2(8., 13.);
                content(ui)
            })
        });
        (inner, crossed)
    });
    let closes = shown.should_close();
    let (inner, crossed) = shown.inner;
    (inner, crossed || closes)
}

/// The room between the border of a card and what is in it.
const ROOM: i8 = 15;

fn inside<T>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> T) -> T {
    let frame = Frame::NONE.inner_margin(Margin::same(ROOM));
    frame.show(ui, content).inner
}

/// `content` gets the most that it can take.
fn card<T>(ctx: &Context, id: Id, content: impl FnOnce(&mut Ui, Vec2) -> T) -> ModalResponse<T> {
    /// Around the card.
    const OUTSIDE: f32 = 8.;
    let area = ctx.content_rect();
    let colors = palette(&ctx.style().visuals);
    // The clock and the bar of the phone stay free.
    let edges = edges(ctx);
    let (anchor, up, width) = if area.width() > 600. {
        (Align2::CENTER_CENTER, 0., 478.)
    } else {
        let up = OUTSIDE + edges.bottom;
        (Align2::CENTER_BOTTOM, up, area.width() - 2. * OUTSIDE)
    };
    let taken = edges.top + edges.bottom + 2. * OUTSIDE;
    let frame = Frame::new()
        .fill(colors.float)
        .stroke(Stroke::new(1_f32, colors.border))
        .corner_radius(17);
    // The border takes one point at each side.
    let most = vec2(width, area.height() - taken) - Vec2::splat(2.);
    Modal::new(id)
        .area(Modal::default_area(id).anchor(anchor, vec2(0., -up)))
        .backdrop_color(colors.veil)
        .frame(frame)
        .show(ctx, |ui| content(ui, most))
}

/// The complete dialog scrolls, so its last answer stays within reach in a
/// low window and above a keyboard.
fn scrolled<T>(ui: &mut Ui, id: Id, most: Vec2, content: impl FnOnce(&mut Ui) -> T) -> T {
    let most = most.max(Vec2::splat(1.));
    ui.set_width(most.x);
    // An anchored Area starts with egui's default 400-point height and
    // remembers its previous size, including after IME dismissal. Give a
    // short dialog room to grow before clamping long content.
    ui.set_max_height(most.y);
    ScrollArea::vertical()
        .id_salt((id, "sheet"))
        .max_height(most.y)
        .auto_shrink([false, true])
        .show(ui, content)
        .inner
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Confirm,
    Other,
    Cancel,
}

/// The answers of a dialog, with the main one at the right. Only an explicit
/// press returns an answer.
pub struct Answers<'a> {
    confirm: &'a str,
    style: ButtonStyle,
    other: Option<&'a str>,
    cancel: &'a str,
    guard: bool,
}

impl<'a> Answers<'a> {
    pub fn new(confirm: &'a str, style: ButtonStyle) -> Self {
        Self {
            confirm,
            style,
            other: None,
            cancel: "Cancel",
            guard: false,
        }
    }

    pub fn or(mut self, other: &'a str) -> Self {
        self.other = Some(other);
        self
    }

    pub fn cancel(mut self, label: &'a str) -> Self {
        self.cancel = label;
        self
    }

    /// Enter then means Cancel. Pass true in the first frame of the dialog.
    pub fn guard(mut self, guard: bool) -> Self {
        self.guard = guard;
        self
    }

    pub fn show(self, ui: &mut Ui, density: Density) -> Option<Answer> {
        let (height, cancel) = match density {
            Density::Touch => (39., ButtonStyle::Plain),
            Density::Desktop => (29., ButtonStyle::Secondary),
        };
        let row = Layout::right_to_left(Align::Center).with_main_wrap(true);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), height), row, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(8.);
            self.rows(ui, density, cancel)
        })
        .inner
    }

    fn rows(self, ui: &mut Ui, density: Density, cancel: ButtonStyle) -> Option<Answer> {
        let mut answer = None;
        let mut add = |label, style, meaning| {
            let response = button(ui, density, label, style, true);
            if self.guard && meaning == Answer::Cancel {
                response.request_focus();
            }
            if response.clicked() {
                answer = Some(meaning);
            }
        };
        add(self.confirm, self.style, Answer::Confirm);
        if let Some(label) = self.other {
            add(label, ButtonStyle::Secondary, Answer::Other);
        }
        add(self.cancel, cancel, Answer::Cancel);
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, RawInput, Rect, Sense};

    /// A row as tall as a finger needs it.
    fn line(ui: &mut Ui) -> Rect {
        let size = vec2(ui.available_width(), 46.);
        ui.allocate_exact_size(size, Sense::click()).0
    }

    #[test]
    fn a_sheet_can_grow_after_the_keyboard_closes() {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        for height in [405., 864., 405., 864.] {
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(410., height));
            let mut bounds = Rect::NOTHING;
            let mut last = Rect::NOTHING;
            for _ in 0..4 {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        bounds = touch_sheet(ctx, Id::new("filters"), |ui| {
                            for _ in 0..12 {
                                last = line(ui);
                            }
                        })
                        .response
                        .rect;
                    },
                );
            }
            assert_eq!(
                bounds.contains_rect(last),
                height > 800.,
                "{last:?} in {bounds:?} on {screen:?}"
            );
            assert!(screen.expand(1.).contains_rect(bounds));
        }
    }

    #[test]
    fn narrow_phone_scrolls_and_a_wide_picker_stays_centered() {
        for (width, height) in [(320., 405.), (390., 844.), (600., 640.), (800., 620.)] {
            let ctx = Context::default();
            crate::theme::register_fonts(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
            let mut bounds = Rect::NOTHING;
            let mut last = Rect::NOTHING;
            for _ in 0..4 {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        bounds = touch_sheet(ctx, Id::new("test"), |ui| {
                            for _ in 0..24 {
                                last = line(ui);
                            }
                        })
                        .response
                        .rect;
                    },
                );
            }
            assert!(
                screen.expand(1.).contains_rect(bounds),
                "{bounds:?} on {screen:?}"
            );
            assert!(last.bottom() > bounds.bottom());
            assert!((last.height() - 46.).abs() < 1.);
            if width > 600. {
                assert!((bounds.width() - 478.).abs() < 1.);
                assert!(bounds.center().distance(screen.center()) < 1.);
            } else {
                assert!((bounds.width() - (width - 16.)).abs() < 1.);
                assert!((bounds.bottom() - (height - 8.)).abs() < 1.);
            }
        }
    }
}
