//! One frame for every question and short form: a card in the upper part of
//! the desktop window and a sheet at the bottom edge of the phone.
use super::{
    Density,
    page::{ButtonStyle, button},
};
use crate::theme::palette;
use egui::{
    Align, Align2, Color32, Context, CornerRadius, Frame, Id, Layout, Margin, Modal, ModalResponse,
    Order, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2, vec2,
};

/// The desktop's title bar stays outside the space for dialogs.
const TITLE_BAR: f32 = 36.;

/// Covers the window until someone answers or presses beside it.
pub struct Dialog {
    id: Id,
    density: Density,
    form: bool,
    order: Order,
    /// The width of a form's words, when it is not the usual one.
    width: Option<f32>,
    /// A page of its own size that arranges its parts itself.
    panel: Option<Vec2>,
}

impl Dialog {
    /// A question with its answers.
    pub fn new(id: Id, density: Density) -> Self {
        Self {
            id,
            density,
            form: false,
            order: Order::Foreground,
            width: None,
            panel: None,
        }
    }

    /// Something to fill in has more room.
    pub fn form(mut self) -> Self {
        self.form = true;
        self
    }

    /// A form whose words are this wide.
    pub fn sheet(mut self, width: f32) -> Self {
        self.width = Some(width);
        self.form()
    }

    /// A page of this size, or as much of it as the window has room for. Its parts scroll by themselves.
    pub fn panel(mut self, size: Vec2) -> Self {
        self.panel = Some(size);
        self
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
        if let Some(size) = self.panel {
            return self.whole(ctx, size.min(window - vec2(36., 42. + TITLE_BAR)), content);
        }
        let (most, margin, radius) = if let Some(width) = self.width {
            (width, Margin::symmetric(22, 20), 15)
        } else if self.form {
            (438., Margin::symmetric(20, 18), 12)
        } else {
            (366., Margin::same(16), 10)
        };
        // A form stands in the middle. A question hangs near the top, so it
        // stays in place when it grows.
        let above = (window.y * 0.14).min(120.);
        let (anchor, offset, outside) = if self.form {
            (Align2::CENTER_CENTER, TITLE_BAR / 2., 36.)
        } else {
            (Align2::CENTER_TOP, TITLE_BAR + above, above + 16.)
        };
        let room = window - vec2(34., TITLE_BAR + outside + 2.) - margin.sum();
        let colors = palette(&ctx.style().visuals);
        let area = Modal::default_area(self.id).order(self.order);
        Modal::new(self.id)
            .area(area.anchor(anchor, vec2(0., offset)))
            .backdrop_color(Color32::from_rgba_unmultiplied(8, 10, 14, 209))
            .frame(
                Frame::new()
                    .fill(colors.surface)
                    .stroke(Stroke::new(1_f32, colors.line))
                    .corner_radius(radius)
                    .inner_margin(margin),
            )
            .show(ctx, |ui| {
                scrolled(ui, self.id, vec2(room.x.min(most), room.y), |ui| {
                    ui.spacing_mut().item_spacing = vec2(8., 12.);
                    content(ui)
                })
            })
    }
}

impl Dialog {
    fn whole<T>(
        self,
        ctx: &Context,
        size: Vec2,
        content: impl FnOnce(&mut Ui) -> T,
    ) -> ModalResponse<T> {
        let colors = palette(&ctx.style().visuals);
        let area = Modal::default_area(self.id).order(self.order);
        Modal::new(self.id)
            .area(area.anchor(Align2::CENTER_CENTER, vec2(0., TITLE_BAR / 2.)))
            .backdrop_color(Color32::from_rgba_unmultiplied(8, 10, 14, 209))
            .frame(
                Frame::new()
                    .fill(colors.surface)
                    .stroke(Stroke::new(1_f32, colors.line))
                    .corner_radius(16),
            )
            .show(ctx, |ui| {
                let size = size.max(Vec2::splat(1.)).floor();
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                // Nothing may show beside the round corners.
                ui.shrink_clip_rect(rect);
                content(&mut ui.new_child(UiBuilder::new().max_rect(rect)))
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

/// Match the product's edge-to-edge phone sheet and centered tablet card.
pub fn touch_sheet<T>(
    ctx: &Context,
    id: Id,
    content: impl FnOnce(&mut Ui) -> T,
) -> ModalResponse<T> {
    let area = ctx.content_rect();
    let wide = area.width() > 600.;
    let colors = palette(&ctx.style().visuals);
    let (anchor, frame, width, padding) = if wide {
        (
            Align2::CENTER_CENTER,
            Frame::new()
                .corner_radius(20)
                .inner_margin(21)
                .stroke(Stroke::new(1_f32, colors.line)),
            386.,
            60.,
        )
    } else {
        (
            Align2::CENTER_BOTTOM,
            Frame::new()
                .corner_radius(CornerRadius {
                    nw: 16,
                    ne: 16,
                    sw: 0,
                    se: 0,
                })
                .inner_margin(Margin::symmetric(16, 18)),
            area.width() - 32.,
            44.,
        )
    };
    Modal::new(id)
        .area(Modal::default_area(id).anchor(anchor, Vec2::ZERO))
        .backdrop_color(Color32::from_rgba_unmultiplied(17, 20, 43, 110))
        .frame(frame.fill(colors.surface))
        .show(ctx, |ui| {
            scrolled(ui, id, vec2(width, area.height() - padding), |ui| {
                ui.spacing_mut().item_spacing = vec2(6., 0.);
                content(ui)
            })
        })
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

/// The answers of a dialog. The main one stands at the right on the desktop
/// and first on the phone. Only an explicit press returns an answer.
pub struct Answers<'a> {
    confirm: &'a str,
    style: ButtonStyle,
    enabled: bool,
    other: Option<&'a str>,
    cancel: &'a str,
    guard: bool,
}

impl<'a> Answers<'a> {
    pub fn new(confirm: &'a str, style: ButtonStyle) -> Self {
        Self {
            confirm,
            style,
            enabled: true,
            other: None,
            cancel: "Cancel",
            guard: false,
        }
    }

    /// Whether the main answer is possible now.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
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
        if density == Density::Touch {
            return self.rows(ui, density, ButtonStyle::Link);
        }
        let row = Layout::right_to_left(Align::Center).with_main_wrap(true);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 29.), row, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(8.);
            self.rows(ui, density, ButtonStyle::Secondary)
        })
        .inner
    }

    fn rows(self, ui: &mut Ui, density: Density, cancel: ButtonStyle) -> Option<Answer> {
        let mut answer = None;
        let mut add = |label, style, enabled, meaning| {
            let response = button(ui, density, label, style, enabled);
            if self.guard && meaning == Answer::Cancel {
                response.request_focus();
            }
            if response.clicked() {
                answer = Some(meaning);
            }
        };
        add(self.confirm, self.style, self.enabled, Answer::Confirm);
        if let Some(label) = self.other {
            add(label, ButtonStyle::Secondary, true, Answer::Other);
        }
        add(self.cancel, cancel, true, Answer::Cancel);
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::sheet_choice;
    use egui::{Pos2, RawInput, Rect};

    #[test]
    fn a_filter_sheet_can_grow_after_the_keyboard_closes() {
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
                            for index in 0..12 {
                                last = sheet_choice(ui, index, "Ready for review", index == 1).rect;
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
                            for index in 0..24 {
                                last = sheet_choice(
                                    ui,
                                    index,
                                    &"A very long project ".repeat(30),
                                    index == 1,
                                )
                                .rect;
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
            assert!((last.height() - 54.).abs() < 1.);
            if width > 600. {
                assert!((bounds.width() - 430.).abs() < 1.);
                assert!(bounds.center().distance(screen.center()) < 1.);
            } else {
                assert!((bounds.width() - width).abs() < 1.);
                assert!((bounds.bottom() - height).abs() < 1.);
            }
        }
    }
}
