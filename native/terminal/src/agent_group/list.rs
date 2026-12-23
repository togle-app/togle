//! Desktop headings shared by local and paired Agents. The caller owns
//! selection and actions. No title or path is used as a session identity.
use eframe::egui::{
    self, Align2, Color32, FontId, Frame, Margin, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, WidgetType, pos2, vec2,
};
use togle_native_terminal::{
    theme::{palette, semibold},
    ui::{Density, Icon, SessionStatus, ToolbarIcon, show_menu, single_line},
};

pub(crate) fn project_frame(ui: &Ui, active: bool) -> Frame {
    let p = palette(ui.visuals());
    Frame::new()
        .fill(p.raised.linear_multiply(0.55))
        .inner_margin(Margin::same(6))
        .corner_radius(12)
        .stroke(Stroke::new(1.0_f32, if active { p.ink } else { p.line }))
}

fn chevron(ui: &Ui, rect: Rect, folded: bool) {
    let center = rect.left_center() + vec2(9., 0.);
    let path = if folded {
        [(-1., -3.), (2., 0.), (-1., 3.)]
    } else {
        [(-3., -1.), (0., 2.), (3., -1.)]
    };
    ui.painter_at(rect).add(egui::Shape::line(
        path.map(|(x, y)| center + vec2(x, y)).to_vec(),
        Stroke::new(1.3_f32, palette(ui.visuals()).muted),
    ));
}

pub(crate) enum Mark<'a> {
    Device(Icon),
    Group(&'a str),
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Counts {
    pub waiting: usize,
    pub working: usize,
    pub new: usize,
}

impl FromIterator<SessionStatus> for Counts {
    fn from_iter<T: IntoIterator<Item = SessionStatus>>(states: T) -> Self {
        let mut counts = Self::default();
        for state in states {
            match state {
                SessionStatus::Waiting => counts.waiting += 1,
                SessionStatus::Working => counts.working += 1,
                _ => {}
            }
        }
        counts
    }
}

impl Counts {
    pub(crate) fn local(rows: &[&togle_session::Session]) -> Self {
        let mut counts: Counts = rows
            .iter()
            .map(|row| SessionStatus::from_local(row))
            .collect();
        counts.new = rows.iter().filter(|row| row.new_turn.is_some()).count();
        counts
    }

    fn paint(self, ui: &Ui, rect: Rect, left: f32, mut right: f32) -> f32 {
        let p = palette(ui.visuals());
        let paint = ui.painter_at(rect);
        for (count, ink, fill) in [
            (self.new, p.ok, p.ok_soft),
            (self.working, p.accent, p.accent_soft),
            (self.waiting, p.wait, p.wait_soft),
        ] {
            if count == 0 || right - left < 60. {
                continue;
            }
            let text = count.to_string();
            let galley = paint.layout_no_wrap(text, semibold(11.), ink);
            let width = (galley.size().x + 12.).max(20.);
            let pill =
                Rect::from_center_size(pos2(right - width / 2., rect.center().y), vec2(width, 18.));
            paint.rect_filled(pill, 9, fill);
            paint.galley(pill.center() - galley.size() * 0.5, galley, ink);
            right -= width + 4.;
        }
        right
    }
}

pub(crate) struct SubjectHeading<'a> {
    pub name: &'a str,
    pub size: usize,
    pub folded: bool,
    pub selected: bool,
    pub counts: Counts,
}

impl SubjectHeading<'_> {
    pub fn show(&self, ui: &mut Ui) -> Response {
        let p = palette(ui.visuals());
        let (rect, button) =
            ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::click());
        let label = format!("{} · {} tasks", self.name, self.size);
        button.widget_info(|| {
            WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), !self.folded, &label)
        });
        let paint = ui.painter_at(rect);
        if button.hovered() {
            paint.rect_filled(rect, 8, p.ink.linear_multiply(0.06));
        }
        if button.has_focus() || (self.folded && self.selected) {
            paint.rect_stroke(
                rect,
                8,
                Stroke::new(1.0_f32, if button.has_focus() { p.accent } else { p.ink }),
                StrokeKind::Inside,
            );
        }
        chevron(ui, rect, self.folded);
        let left = rect.left() + 22.;
        let right = self.counts.paint(ui, rect, left + 18., rect.right() - 6.);
        let text = paint.layout_no_wrap(self.size.to_string(), FontId::proportional(12.), p.muted);
        let width = (right - left - text.size().x - 7.).max(0.);
        single_line(
            ui,
            pos2(left, rect.center().y),
            width,
            self.name,
            semibold(13.),
            p.ink,
        );
        let used = paint
            .layout_no_wrap(self.name.to_owned(), semibold(13.), p.ink)
            .size()
            .x
            .min(width);
        paint.galley(
            pos2(left + used + 6., rect.center().y - text.size().y / 2.),
            text,
            p.muted,
        );
        let hints = self.counts;
        let tooltip = if hints.waiting + hints.working + hints.new > 0 {
            format!(
                "{label}\n{} waiting, {} working, {} new",
                hints.waiting, hints.working, hints.new
            )
        } else {
            label
        };
        button.on_hover_text(tooltip)
    }
}

pub(crate) struct Heading<'a> {
    pub mark: Mark<'a>,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub label: &'a str,
    pub folded: bool,
    pub counts: Counts,
    pub add: Option<&'a str>,
}

impl Heading<'_> {
    pub fn show(self, ui: &mut Ui) -> (Response, bool) {
        let p = palette(ui.visuals());
        let device = matches!(self.mark, Mark::Device(_));
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            let width = (ui.available_width() - if self.add.is_some() { 34. } else { 0. }).max(32.);
            let (rect, button) =
                ui.allocate_exact_size(vec2(width, if device { 44. } else { 42. }), Sense::click());
            button.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::Button,
                    ui.is_enabled(),
                    !self.folded,
                    self.label,
                )
            });
            let paint = ui.painter_at(rect);
            if button.has_focus() {
                paint.rect_stroke(rect, 8, Stroke::new(1.0_f32, p.accent), StrokeKind::Inside);
            }
            chevron(ui, rect, self.folded);
            let mut left = rect.left() + 24.;
            if rect.width() >= 100. {
                let tile =
                    Rect::from_center_size(pos2(left + 14., rect.center().y), vec2(28., 28.));
                match self.mark {
                    Mark::Device(icon) => {
                        paint.rect(
                            tile,
                            7,
                            p.surface,
                            Stroke::new(1.0_f32, p.line),
                            StrokeKind::Inside,
                        );
                        icon.paint(ui, tile.shrink(6.5), p.muted);
                    }
                    Mark::Group(key) => super::mark(ui, tile, key, self.title),
                }
                left += 36.;
            }
            let mut right = rect.right() - 4.;
            right = self.counts.paint(ui, rect, left, right);
            let y = rect.center().y;
            let title = if device {
                self.title.to_uppercase()
            } else {
                self.title.to_owned()
            };
            single_line(
                ui,
                pos2(left, if self.subtitle.is_empty() { y } else { y - 8. }),
                right - left,
                &title,
                semibold(if device { 11. } else { 13.5 }),
                if device { p.muted } else { p.ink },
            );
            if !self.subtitle.is_empty() {
                single_line(
                    ui,
                    pos2(left, y + 9.),
                    right - left,
                    self.subtitle,
                    FontId::proportional(11.),
                    p.muted,
                );
            }
            let start = self.add.is_some_and(|label| {
                let add = ToolbarIcon::Plus.show(ui, Density::Desktop, false, label);
                if !device {
                    ui.painter().rect_stroke(
                        add.rect.shrink2(vec2(2., 1.)),
                        8,
                        Stroke::new(1.0_f32, p.line),
                        StrokeKind::Inside,
                    );
                }
                add.on_hover_text(label).clicked()
            });
            (button, start)
        });
        if device {
            let rect = row.response.rect;
            ui.painter().line_segment(
                [rect.left_bottom(), rect.right_bottom()],
                Stroke::new(1.0_f32, p.line),
            );
            ui.add_space(2.);
        }
        row.inner
    }
}

/// The same focus target opens the session normally and exposes management
/// on the secondary button or Shift+F10. These gestures never type in a CLI.
pub(crate) fn actions(button: &egui::Response, menu: impl FnOnce(&mut Ui)) {
    let id = egui::Popup::default_response_id(button);
    let ctx = &button.ctx;
    // Use the modifiers carried by the key press. Shift may have been
    // released before this frame processed the F10 event.
    if button.has_focus()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10))
    {
        egui::Popup::open_id(ctx, id);
    }
    let mut popup = egui::Popup::context_menu(button);
    if !button.secondary_clicked() && egui::Popup::position_of_id(ctx, id).is_none() {
        popup = popup.anchor(button.rect);
    }
    show_menu(popup, button, menu);
    #[cfg(feature = "terminal-accessibility")]
    ctx.accesskit_node_builder(button.id, |node| {
        node.set_description("Press Shift+F10 for more actions.")
    });
}

pub(crate) fn new_button(ui: &mut Ui, width: f32, title: &str, primary: bool) -> Response {
    let p = palette(ui.visuals());
    let (rect, response) = ui.allocate_exact_size(vec2(width, 33.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), title));
    let active = response.hovered() || response.has_focus();
    let (fill, ink) = if !primary {
        (if active { p.raised } else { p.surface }, p.ink)
    } else if ui.visuals().dark_mode {
        (if active { Color32::WHITE } else { p.ink }, p.bg)
    } else {
        (
            if active {
                Color32::from_rgb(51, 65, 188)
            } else {
                p.accent
            },
            Color32::WHITE,
        )
    };
    let paint = ui.painter_at(rect);
    let border = if response.has_focus() {
        p.accent
    } else if primary {
        fill
    } else {
        p.line
    };
    paint.rect(
        rect,
        8,
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let font = semibold(12.);
    let text_width = paint
        .layout_no_wrap(title.to_owned(), font.clone(), ink)
        .size()
        .x;
    let icon = width >= text_width + 29.;
    let center = rect.center();
    if icon {
        let point = |x: f32, y: f32| {
            center
                + vec2(
                    -text_width * 0.5 - 3. + (x - 12.) * 0.625,
                    (y - 12.) * 0.625,
                )
        };
        let stroke = Stroke::new(1.2_f32, ink);
        if primary {
            paint.line_segment([point(4., 12.), point(20., 12.)], stroke);
            paint.line_segment([point(12., 4.), point(12., 20.)], stroke);
        } else {
            paint.add(egui::Shape::line(
                vec![
                    point(3., 7.),
                    point(5., 5.),
                    point(9., 5.),
                    point(11., 7.),
                    point(19., 7.),
                    point(21., 9.),
                    point(21., 17.),
                    point(19., 19.),
                    point(5., 19.),
                    point(3., 17.),
                    point(3., 7.),
                ],
                stroke,
            ));
            paint.line_segment([point(12., 10.), point(12., 16.)], stroke);
            paint.line_segment([point(9., 13.), point(15., 13.)], stroke);
        }
    }
    paint.text(
        center + vec2(if icon { 10.5 } else { 0. }, 0.),
        Align2::CENTER_CENTER,
        title,
        font,
        ink,
    );
    response
}
