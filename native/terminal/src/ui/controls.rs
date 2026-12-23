use super::{Density, glyph::Glyph};
use crate::theme::{palette, primary, semibold};
use egui::{
    Align, Align2, FontId, Frame, Id, Key, Margin, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, TextEdit, Ui, WidgetInfo, WidgetType, vec2,
};

#[derive(Clone, Copy)]
pub enum ToolbarIcon {
    Back,
    /// To what comes before or after, such as the week around this one.
    Previous,
    Next,
    Settings,
    StopTyping,
    TextSelect,
    Paste,
    Chat,
    Usage,
    Calendar,
    More,
    Search,
    Close,
    Filter,
    Plus,
    MarkDone,
    Reopen,
    Edit,
    Slash,
    Send,
    Stop,
    Submit,
    /// Send and Stop of an assistant's question.
    Ask,
    StopAnswer,
}

fn background(ui: &Ui, rect: Rect, response: &Response, selected: bool) {
    let colors = palette(ui.visuals());
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect,
            8,
            if selected {
                colors.accent_soft
            } else {
                colors.raised
            },
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            8,
            Stroke::new(1.0_f32, colors.accent),
            StrokeKind::Inside,
        );
    }
}

impl ToolbarIcon {
    pub fn search(ui: &mut Ui, density: Density, open: bool, label: &str) -> Response {
        if open {
            Self::Close.show(ui, density, true, "Close search")
        } else {
            Self::Search.show(ui, density, false, label)
        }
    }

    /// The height and width of every button.
    pub(crate) const fn side(density: Density) -> f32 {
        match density {
            Density::Desktop => 30.0,
            Density::Touch => 42.0,
        }
    }

    pub fn show(self, ui: &mut Ui, density: Density, selected: bool, label: &str) -> Response {
        let side = Self::side(density);
        let (rect, mut response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
        if matches!(self, Self::Back) {
            response = super::arrow_back(ui, density, response);
        }
        response.widget_info(|| match self {
            Self::Back
            | Self::Previous
            | Self::Next
            | Self::Settings
            | Self::StopTyping
            | Self::TextSelect
            | Self::Paste
            | Self::Chat
            | Self::Usage
            | Self::Calendar
            | Self::Plus
            | Self::MarkDone
            | Self::Reopen
            | Self::Edit
            | Self::Send
            | Self::Stop
            | Self::Submit
            | Self::Ask
            | Self::StopAnswer => WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label),
            _ => WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, label),
        });
        let colors = palette(ui.visuals());
        let painter = ui.painter();
        background(
            ui,
            rect.shrink(if density == Density::Touch { 3.0 } else { 0.0 }),
            &response,
            selected,
        );
        let point = |x, y| rect.center() + vec2(x, y);
        let color = if selected || (matches!(self, Self::Submit) && ui.is_enabled()) {
            colors.accent
        } else if matches!(
            self,
            Self::Search | Self::Filter | Self::MarkDone | Self::Reopen
        ) {
            colors.ink
        } else {
            colors.muted
        };
        let stroke = Stroke::new(1.5_f32, color);
        match self {
            Self::Usage => usage_icon(ui, rect.center(), color),
            Self::Settings => settings_icon(
                painter,
                Rect::from_center_size(rect.center(), vec2(18., 18.)),
                color,
            ),
            Self::Calendar => super::Icon::Calendar.paint(
                ui,
                Rect::from_center_size(rect.center(), vec2(18., 18.)),
                color,
            ),
            Self::Chat => super::Icon::Chat.paint(
                ui,
                Rect::from_center_size(rect.center(), vec2(18., 18.)),
                color,
            ),
            Self::TextSelect => {
                // Brackets frame the text range and the center caret.
                for side in [-1., 1.] {
                    painter.add(Shape::line(
                        vec![
                            point(side * 5., -7.),
                            point(side * 8., -7.),
                            point(side * 8., 7.),
                            point(side * 5., 7.),
                        ],
                        stroke,
                    ));
                }
                painter.line_segment([point(0., -5.), point(0., 5.)], stroke);
                for y in [-5., 5.] {
                    painter.line_segment([point(-2.5, y), point(2.5, y)], stroke);
                }
            }
            Self::Paste => {
                painter.add(Shape::line(
                    vec![
                        point(-3., -6.),
                        point(-7., -6.),
                        point(-7., 8.),
                        point(7., 8.),
                        point(7., -6.),
                        point(3., -6.),
                    ],
                    stroke,
                ));
                painter.rect_stroke(
                    Rect::from_two_pos(point(-3., -8.), point(3., -4.)),
                    1,
                    stroke,
                    StrokeKind::Middle,
                );
                for y in [0., 3.] {
                    painter.line_segment([point(-3., y), point(3., y)], stroke);
                }
            }
            Self::StopTyping => {
                painter.add(Shape::line(
                    vec![point(-6., -2.), point(0., 4.), point(6., -2.)],
                    stroke,
                ));
            }
            Self::Edit => {
                let place = Rect::from_center_size(rect.center(), vec2(16., 16.));
                Glyph::Pencil.paint(painter, place, color);
            }
            Self::Previous | Self::Next => {
                let place = Rect::from_center_size(rect.center(), vec2(16., 16.));
                let arrow = if matches!(self, Self::Next) {
                    Glyph::After
                } else {
                    Glyph::Before
                };
                arrow.paint(painter, place, color);
            }
            Self::MarkDone => {
                painter.add(Shape::line(
                    vec![point(-6., 0.), point(-2., 4.), point(6., -4.)],
                    stroke,
                ));
            }
            Self::Reopen => {
                let arc = (0..=24)
                    .map(|i| {
                        let angle = -2.5 + i as f32 * 5.2 / 24.;
                        point(angle.cos() * 6., angle.sin() * 6.)
                    })
                    .collect();
                painter.add(Shape::line(arc, stroke));
                painter.add(Shape::line(
                    vec![point(-5., -7.), point(-5., -3.), point(-1., -3.)],
                    stroke,
                ));
            }
            Self::Back => {
                painter.line_segment([point(-6., 0.), point(6., 0.)], stroke);
                painter.add(Shape::line(
                    vec![point(-0.5, -5.5), point(-6., 0.), point(-0.5, 5.5)],
                    stroke,
                ));
            }
            Self::Search | Self::More => {
                let icon = if matches!(self, Self::More) {
                    super::Icon::More
                } else {
                    super::Icon::Search
                };
                icon.paint(
                    ui,
                    Rect::from_center_size(rect.center(), vec2(17., 17.)),
                    color,
                );
            }
            Self::Close => {
                painter.line_segment([point(-4.5, -4.5), point(4.5, 4.5)], stroke);
                painter.line_segment([point(-4.5, 4.5), point(4.5, -4.5)], stroke);
            }
            Self::Filter => {
                for (y, half) in [(-4.8, 6.3), (0.0, 4.4), (4.8, 1.7)] {
                    painter.line_segment([point(-half, y), point(half, y)], stroke);
                }
            }
            Self::Plus => {
                painter.line_segment([point(-5.5, 0.0), point(5.5, 0.0)], stroke);
                painter.line_segment([point(0.0, -5.5), point(0.0, 5.5)], stroke);
            }
            Self::Slash => {
                let touch = density == Density::Touch;
                let (place, radius, reach) = if touch {
                    (rect.shrink(1.), 11, vec2(4., 8.))
                } else {
                    (rect, 7, vec2(3., 6.))
                };
                painter.rect_stroke(
                    place,
                    radius,
                    Stroke::new(1.0_f32, colors.line),
                    StrokeKind::Inside,
                );
                let ink = if touch { colors.ink } else { color };
                painter.line_segment(
                    [point(-reach.x, reach.y), point(reach.x, -reach.y)],
                    Stroke::new(if touch { 2.0_f32 } else { 1.5 }, ink),
                );
            }
            Self::Stop | Self::StopAnswer => {
                if matches!(self, Self::StopAnswer) && density == Density::Desktop {
                    let square = Rect::from_center_size(rect.center(), vec2(11., 11.));
                    painter.rect_filled(square, 2, colors.ink);
                } else if density == Density::Desktop {
                    painter.circle_filled(rect.center(), 14., colors.danger_soft);
                    painter.rect_filled(
                        Rect::from_center_size(rect.center(), vec2(12., 12.)),
                        2,
                        colors.danger,
                    );
                } else {
                    painter.rect_filled(
                        Rect::from_center_size(rect.center(), vec2(14., 14.)),
                        3,
                        colors.ink,
                    );
                }
            }
            Self::Submit | Self::Send | Self::Ask => {
                let desktop = density == Density::Desktop;
                let mut painter = painter.clone();
                if matches!(self, Self::Ask) {
                    // An empty question hardly fades the button.
                    let faded = desktop && !ui.is_enabled();
                    painter.set_opacity(if faded { 0.85 } else { 1. });
                }
                let main = primary(ui.visuals(), desktop, response.hovered());
                let quiet = (colors.raised, colors.muted);
                let button = match self {
                    Self::Send => Some((
                        if ui.is_enabled() { main } else { quiet },
                        rect.shrink(1.),
                        14,
                    )),
                    Self::Ask if desktop => Some((main, rect, 9)),
                    Self::Ask => Some((main, rect.shrink(1.), 11)),
                    _ => None,
                };
                let stroke = match button {
                    Some(((fill, ink), place, radius)) => {
                        painter.rect_filled(place, radius, fill);
                        Stroke::new(2.0_f32, ink)
                    }
                    None => stroke,
                };
                painter.line_segment([point(0.0, -6.0), point(0.0, 6.0)], stroke);
                painter.add(Shape::line(
                    vec![point(-4.5, -1.5), point(0.0, -6.0), point(4.5, -1.5)],
                    stroke,
                ));
            }
        }
        response.on_hover_text(label)
    }
}

/// Returns the button for more options, and whether the draft was sent.
pub fn task_composer(
    ui: &mut Ui,
    density: Density,
    id: Id,
    draft: &mut String,
    focus: bool,
    limit: usize,
) -> (Response, bool) {
    let colors = palette(ui.visuals());
    let border = if ui.memory(|memory| memory.has_focus(id)) {
        colors.accent
    } else {
        colors.line
    };
    let touch = density == Density::Touch;
    let height = if touch { 42.0 } else { 30.0 };
    Frame::new()
        .fill(colors.surface)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(3, if touch { 0 } else { 4 }))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let plus = ToolbarIcon::Plus.show(ui, density, false, "Task options");
                let send_width = if !draft.is_empty() { height + 2.0 } else { 0.0 };
                let width = (ui.available_width() - send_width).max(24.0);
                let response = ui.add_sized(
                    [width, height],
                    TextEdit::singleline(draft)
                        .id(id)
                        .frame(false)
                        .vertical_align(Align::Center)
                        .char_limit(limit)
                        .hint_text("Add a task"),
                );
                #[cfg(feature = "terminal-accessibility")]
                ui.ctx()
                    .accesskit_node_builder(response.id, |node| node.set_label("Add a task"));
                if focus {
                    response.request_focus();
                }
                let enabled = !draft.trim().is_empty() && draft.chars().count() <= limit;
                let clicked = send_width > 0.0
                    && ui
                        .add_enabled_ui(enabled, |ui| {
                            ToolbarIcon::Submit
                                .show(ui, density, false, "Add")
                                .clicked()
                        })
                        .inner;
                if plus.clicked() {
                    response.surrender_focus();
                }
                let entered =
                    response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                let sent = !plus.clicked() && enabled && (clicked || entered);
                (plus, sent)
            })
            .inner
        })
        .inner
}

pub fn task_group_heading(
    ui: &mut Ui,
    density: Density,
    label: &str,
    count: usize,
    expanded: bool,
) -> Response {
    fold_heading(ui, density, label, expanded, Some(count), false)
}

/// The same 24-unit settings glyph as the desktop navigation rail.
pub fn settings_icon(painter: &egui::Painter, rect: Rect, color: egui::Color32) {
    let scale = rect.width() / 24.;
    let stroke = Stroke::new(1.25_f32, color);
    let teeth = (0..=32).map(|index| {
        let a = (index as f32 - 1.5) * std::f32::consts::TAU / 32.;
        let radius = if index % 4 < 2 { 10.4 } else { 8.2 };
        rect.center() + vec2(a.cos(), a.sin()) * (radius * scale)
    });
    painter.add(Shape::line(teeth.collect(), stroke));
    painter.circle_stroke(rect.center(), 3.0 * scale, stroke);
}

fn usage_icon(ui: &Ui, center: egui::Pos2, color: egui::Color32) {
    super::Icon::Usage.paint(ui, Rect::from_center_size(center, vec2(17., 17.)), color);
}

pub(super) fn section_heading(
    ui: &mut Ui,
    density: Density,
    label: &str,
    expanded: bool,
    chart: bool,
) -> Response {
    fold_heading(ui, density, label, expanded, None, chart)
}

fn fold_heading(
    ui: &mut Ui,
    density: Density,
    label: &str,
    expanded: bool,
    count: Option<usize>,
    chart: bool,
) -> Response {
    let colors = palette(ui.visuals());
    let boxed = chart && density == Density::Desktop;
    let height = if density == Density::Touch {
        42.0
    } else if boxed {
        34.
    } else {
        28.0
    };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::CollapsingHeader,
            ui.is_enabled(),
            expanded,
            count.map_or_else(|| label.to_owned(), |n| format!("{label}, {n} tasks")),
        )
    });
    let painter = ui.painter();
    let rect = if boxed {
        painter.rect(
            rect,
            8,
            if response.hovered() {
                colors.raised
            } else {
                colors.surface
            },
            Stroke::new(
                1.0_f32,
                if response.has_focus() {
                    colors.accent
                } else {
                    colors.line
                },
            ),
            egui::StrokeKind::Inside,
        );
        rect.shrink2(vec2(10., 0.))
    } else {
        background(ui, rect.shrink2(vec2(0.0, 2.0)), &response, false);
        rect
    };
    let chart = chart && rect.width() >= 140.;
    if chart {
        usage_icon(ui, rect.left_center() + vec2(9., 0.), colors.muted);
    }
    let title = painter.text(
        rect.left_center() + vec2(if chart { 25.0 } else { 2.0 }, 0.0),
        Align2::LEFT_CENTER,
        label,
        semibold(if boxed { 12. } else { 14. }),
        colors.ink,
    );
    let center = if let Some(count) = count {
        let count = painter.text(
            title.right_center() + vec2(4.0, 0.0),
            Align2::LEFT_CENTER,
            format!("· {count}"),
            FontId::proportional(13.0),
            colors.muted,
        );
        count.right_center() + vec2(12.0, 0.0)
    } else {
        rect.right_center() - vec2(10.0, 0.0)
    };
    let points = if expanded {
        [(-3.5, -1.8), (0.0, 1.8), (3.5, -1.8)]
    } else {
        [(-1.8, -3.5), (1.8, 0.0), (-1.8, 3.5)]
    };
    painter.add(Shape::line(
        points.map(|(x, y)| center + vec2(x, y)).to_vec(),
        Stroke::new(1.25_f32, colors.muted),
    ));
    response
}
