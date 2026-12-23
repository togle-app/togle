//! The same task destinations, accessible labels and completion action are
//! used by desktop and touch review panes. Callers decide which link is live.
use super::{
    Density, Icon, ToolbarIcon, arrow_back,
    page::{ButtonStyle, Face},
    shadow::Shadow,
    single_line,
    task_page::soft,
};
use crate::theme::{palette, semibold};
use egui::{
    Color32, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
    vec2,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewAction {
    Back,
    OpenAgent,
    /// The meeting that a suggestion came from.
    OpenMeeting,
    /// Starts a schedule before its time.
    RunNow,
    Complete,
    Reopen,
    /// Give the task to a new agent.
    Start,
    /// Go on with an agent that someone began to choose.
    ReviewStart,
    Remove,
    /// The answers when someone removes a task.
    Cancel,
    ConfirmRemove,
}

impl ReviewAction {
    pub fn toggle(done: bool) -> Self {
        if done { Self::Reopen } else { Self::Complete }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Back => "Back to Tasks",
            Self::OpenAgent => "Open agent",
            Self::OpenMeeting => "Open meeting",
            Self::RunNow => "Run now",
            Self::Complete => "Mark as done",
            Self::Reopen => "Reopen task",
            Self::Start => "Start with an agent",
            Self::ReviewStart => "Review agent assignment",
            Self::Remove => "Remove",
            Self::Cancel => "Cancel",
            Self::ConfirmRemove => "Remove task",
        }
    }

    pub fn button(self, ui: &mut Ui, density: Density, enabled: bool) -> Response {
        ui.add_enabled_ui(enabled, |ui| self.draw(ui, density))
            .inner
    }

    fn draw(self, ui: &mut Ui, density: Density) -> Response {
        let touch = density == Density::Touch;
        if touch && matches!(self, Self::Complete | Self::Reopen) {
            let style = if self == Self::Complete {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Secondary
            };
            return Face::action(ui, density, self.label(), style).show(ui, ui.is_enabled());
        }
        let colors = palette(ui.visuals());
        let primary = self == Self::Complete;
        let (title, icon, ink) = match self {
            Self::Back => ("Tasks", Some(Icon::Left), colors.ink),
            Self::OpenAgent | Self::OpenMeeting | Self::Start | Self::ReviewStart => {
                (self.label(), Some(Icon::External), colors.accent)
            }
            Self::RunNow => (self.label(), Some(Icon::Play), colors.accent),
            Self::Complete => (self.label(), Some(Icon::Check), Color32::WHITE),
            Self::Reopen => (self.label(), Some(Icon::Refresh), colors.ink),
            Self::Cancel | Self::ConfirmRemove => (self.label(), None, colors.ink),
            Self::Remove => (self.label(), None, colors.muted),
        };
        let end = icon == Some(Icon::External);
        let filled = matches!(
            self,
            Self::Complete | Self::Reopen | Self::Cancel | Self::ConfirmRemove
        );
        let padding = match (touch, filled) {
            (true, true) => 12.,
            (true, false) => 6.,
            (false, true) => 13.,
            (false, false) => 8.,
        };
        let (size, gap) = match icon {
            None => (0., 0.),
            Some(_) if end || self == Self::RunNow => (15., 5.),
            Some(_) if filled => (17., if touch { 7. } else { 6. }),
            Some(_) => (17., 5.),
        };
        let bar = matches!(
            self,
            Self::Back | Self::OpenAgent | Self::OpenMeeting | Self::RunNow
        );
        let font = semibold(match (touch, bar) {
            (_, true) => 13.,
            (true, false) => 14.,
            (false, false) => 13.5,
        });
        let label = ui
            .painter()
            .layout_no_wrap(title.to_owned(), font.clone(), ink);
        let width = label.size().x.ceil() + padding * 2. + size + gap;
        let height = if touch {
            44.
        } else if filled {
            36.
        } else {
            34.
        };
        let width = if ui.layout().main_wrap {
            width
        } else {
            width.min(ui.available_width().max(44.))
        };
        let (rect, mut response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        if self == Self::Back {
            response = arrow_back(ui, density, response);
        }
        response
            .widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), self.label()));
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let painter = ui.painter();
        let focus = response.has_focus();
        let surface = if touch {
            rect.shrink2(vec2(0., 2.))
        } else {
            rect
        };
        if primary {
            // .tw-primary uses a solid fill in both themes. The lighter
            // dark-theme link color does not contrast with a white check.
            let fill = if response.hovered() {
                Color32::from_rgb(52, 65, 189)
            } else {
                Color32::from_rgb(67, 80, 207)
            };
            if !touch {
                let shadow = Shadow {
                    y: 1.,
                    blur: 2.,
                    spread: 0.,
                };
                let color = Color32::from_rgba_unmultiplied(54, 61, 186, 38);
                painter.add(shadow.under(surface, 10., color));
            }
            painter.rect_filled(surface, 10, fill);
        } else if touch {
            if filled || response.hovered() {
                painter.rect_filled(surface, 10, colors.raised);
            }
        } else {
            let fill = if response.hovered() {
                soft(colors)
            } else {
                colors.surface
            };
            if filled {
                let edge = Stroke::new(1_f32, colors.line);
                painter.rect(surface, 10, fill, edge, StrokeKind::Inside);
            } else {
                painter.rect_filled(surface, 8, fill);
            }
        }
        if focus {
            let ring = if primary { colors.ink } else { colors.accent };
            painter.rect_stroke(
                surface.expand(1.),
                10,
                Stroke::new(1.4_f32, ring),
                StrokeKind::Outside,
            );
        }
        let label_width = (width - padding * 2. - size - gap).max(0.);
        let start = rect.left_center() + vec2(padding, 0.);
        let mark = if end {
            rect.right_center() - vec2(padding + size / 2., 0.)
        } else {
            start + vec2(size / 2., 0.)
        };
        let text = if end {
            start
        } else {
            start + vec2(size + gap, 0.)
        };
        if let Some(icon) = icon {
            icon.paint(ui, Rect::from_center_size(mark, vec2(size, size)), ink);
        }
        single_line(ui, text, label_width, title, font, ink);
        response
    }
}

/// The decisions at the end of a task's page on a computer.
pub fn review_actions<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(10.);
    ui.spacing_mut().interact_size.y = 36.;
    let row = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(10.);
        contents(ui)
    });
    row.inner
}

pub fn completion_icon(ui: &mut Ui, density: Density, done: bool, enabled: bool) -> Response {
    let action = ReviewAction::toggle(done);
    if density == Density::Touch {
        let icon = if done { Icon::Refresh } else { Icon::Check };
        return mark(ui, icon, action.label(), enabled);
    }
    let icon = if done {
        ToolbarIcon::Reopen
    } else {
        ToolbarIcon::MarkDone
    };
    let response = ui
        .add_enabled_ui(enabled, |ui| icon.show(ui, density, false, action.label()))
        .inner;
    response.on_hover_text(format!("{} · Ctrl+Alt+Enter", action.label()))
}

/// An icon at the end of a phone's bar, with room for a finger.
fn mark(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> Response {
    let colors = palette(ui.visuals());
    let (id, rect) = ui.allocate_space(Vec2::splat(44.));
    let works = enabled && ui.is_enabled();
    let sense = if works {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, works, label));
    if works && (response.is_pointer_button_down_on() || response.has_focus()) {
        ui.painter().rect_filled(rect.shrink(3.), 8, colors.raised);
    }
    let ink = if works { colors.ink } else { colors.muted };
    let place = Rect::from_center_size(rect.center(), Vec2::splat(18.));
    icon.paint(ui, place, ink);
    response
}

/// The account mark is distinct from the Agents tab's robot glyph.
pub fn profile_mark(ui: &Ui, rect: Rect, color: Color32) {
    let stroke = Stroke::new(1.15_f32, color);
    let center = rect.center();
    ui.painter()
        .circle_stroke(center - vec2(0., 3.2), 2.45, stroke);
    ui.painter().add(Shape::line(
        vec![
            center + vec2(-4.8, 5.8),
            center + vec2(-4.4, 3.6),
            center + vec2(-3., 2.),
            center + vec2(0., 1.5),
            center + vec2(3., 2.),
            center + vec2(4.4, 3.6),
            center + vec2(4.8, 5.8),
        ],
        stroke,
    ));
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use egui::{
        Context, RawInput,
        accesskit::{Action, ActionRequest},
    };

    #[test]
    fn controls_keep_labels_bounds_and_permission_state() {
        for density in [Density::Touch, Density::Desktop] {
            let ctx = Context::default();
            ctx.enable_accesskit();
            crate::theme::register_fonts(&ctx);
            let mut activate = None;
            let mut render = |click, enabled| {
                let mut input = RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 480.))),
                    ..Default::default()
                };
                if let Some(target) = click {
                    input
                        .events
                        .push(egui::Event::AccessKitActionRequest(ActionRequest {
                            target,
                            action: Action::Click,
                            data: None,
                        }));
                }
                let frame = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.;
                            let back = ReviewAction::Back.button(ui, density, true);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let toggle = completion_icon(ui, density, false, enabled);
                                    let open = ReviewAction::OpenAgent.button(ui, density, true);
                                    assert!(
                                        open.rect.left() >= back.rect.right()
                                            && open.rect.right() <= toggle.rect.left()
                                    );
                                    if density == Density::Touch {
                                        assert!(open.rect.height() >= 44.)
                                    }
                                    if open.clicked() {
                                        activate = Some(ReviewAction::OpenAgent)
                                    }
                                    if toggle.clicked() {
                                        activate = Some(ReviewAction::Complete)
                                    }
                                },
                            );
                        });
                        for action in [ReviewAction::Complete, ReviewAction::Reopen] {
                            if action.button(ui, density, enabled).clicked() {
                                activate = Some(action)
                            }
                        }
                    });
                });
                (
                    frame.platform_output.accesskit_update.unwrap().nodes,
                    activate.take(),
                )
            };
            let (controls, _) = render(None, false);
            let get = |title: &str| {
                controls
                    .iter()
                    .find(|(_, node)| node.label() == Some(title))
                    .unwrap()
            };
            assert!(!get("Back to Tasks").1.is_disabled());
            assert!(get("Mark as done").1.is_disabled());
            let (reopen, node) = get("Reopen task");
            assert!(node.is_disabled());
            assert_eq!(render(Some(*reopen), false).1, None);
            assert_eq!(
                render(Some(get("Open agent").0), false).1,
                Some(ReviewAction::OpenAgent)
            );
            render(None, true);
            assert_eq!(render(Some(*reopen), true).1, Some(ReviewAction::Reopen));
        }
    }
}
