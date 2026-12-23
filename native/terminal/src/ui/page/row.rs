//! Rows that open something, choose something or switch something.
use crate::{
    theme::{Palette, palette, semibold},
    ui::{
        Density, Icon,
        glyph::Glyph,
        lines::{Passage, format},
    },
};
use egui::{
    Color32, FontId, Frame, Margin, Painter, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, WidgetType, pos2, text::LayoutJob, vec2,
};
use togle_session::Provider;

/// What stands before the title of a row.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Icon(Icon),
    Glyph(Glyph),
    /// The agent, in its own tile on the phone.
    Agent(Provider),
    /// A dot in the first line, for the state of an agent.
    State(Color32),
}

/// What stands at the end of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// The row opens a page.
    Open,
    /// The row is one choice of several.
    Check(bool),
}

/// A title above its detail. A press opens something or chooses the row.
#[derive(Clone, Copy)]
pub struct Item<'a> {
    title: &'a str,
    detail: &'a str,
    label: &'a str,
    mark: Option<Mark>,
    end: End,
    divided: bool,
}

impl<'a> Item<'a> {
    pub const fn new(title: &'a str, detail: &'a str) -> Self {
        Self {
            title,
            detail,
            label: title,
            mark: None,
            end: End::Open,
            divided: false,
        }
    }

    pub const fn icon(mut self, icon: Icon) -> Self {
        self.mark = Some(Mark::Icon(icon));
        self
    }

    pub(crate) const fn glyph(mut self, glyph: Glyph) -> Self {
        self.mark = Some(Mark::Glyph(glyph));
        self
    }

    pub const fn agent(mut self, agent: Provider) -> Self {
        self.mark = Some(Mark::Agent(agent));
        self
    }

    pub const fn state(mut self, color: Color32) -> Self {
        self.mark = Some(Mark::State(color));
        self
    }

    /// Makes the row one choice of several.
    pub const fn check(mut self, on: bool) -> Self {
        self.end = End::Check(on);
        self
    }

    /// Draws a line above, between two rows of one card.
    pub const fn divided(mut self, divided: bool) -> Self {
        self.divided = divided;
        self
    }

    /// What a screen reader says instead of the title.
    pub const fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self
    }

    pub fn show(self, ui: &mut Ui, density: Density, enabled: bool) -> Response {
        ui.add_enabled_ui(enabled, |ui| self.draw(ui, density))
            .inner
    }

    fn draw(self, ui: &mut Ui, density: Density) -> Response {
        let colors = palette(ui.visuals());
        let desktop = density == Density::Desktop;
        let chosen = self.end == End::Check(true);
        let (pad, gap, tail, least) = match (desktop, self.end) {
            (true, End::Open) => (vec2(8., 8.), 9., 13., 37.),
            (true, End::Check(_)) => (vec2(8., 8.), 9., 18., 37.),
            (false, End::Open) => (vec2(0., 9.), 12., 15., 54.),
            (false, End::Check(_)) => (vec2(0., 9.), 12., 18., 54.),
        };
        let side = match self.mark {
            None | Some(Mark::State(_)) => 0.,
            Some(_) if desktop => 16.,
            Some(Mark::Icon(_) | Mark::Glyph(_)) => 19.,
            Some(Mark::Agent(_)) => 31.,
        };
        let ink = if chosen && !desktop {
            colors.accent
        } else {
            colors.ink
        };
        let width = ui.available_width();
        let before = pad.x + if side > 0. { side + gap } else { 0. };
        let state = matches!(self.mark, Some(Mark::State(_)));
        let words = Pair::new(
            ui,
            density,
            Title {
                text: self.title,
                ink,
                indent: if state { DOT.x + DOT.y } else { 0. },
            },
            self.detail,
            desktop && !state,
            width - before - gap - tail - pad.x,
        );
        let line = if self.divided { 1. } else { 0. };
        let height = (words.height() + 2. * pad.y).max(least) + line;
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        response.widget_info(|| match self.end {
            End::Open => WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), self.label),
            End::Check(on) => {
                WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), on, self.label)
            }
        });
        super::describe(ui, response.id, self.detail);
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let place = Rect::from_min_max(rect.min + vec2(0., line), rect.max);
        back(ui, density, place, &response);
        if self.divided {
            let edge = Stroke::new(1_f32, colors.line);
            ui.painter().hline(rect.x_range(), rect.top() + 0.5, edge);
        }
        let start = pos2(rect.left() + before, place.center().y - words.height() / 2.);
        let middle = pos2(rect.left() + pad.x + side / 2., place.center().y);
        let quiet = if chosen { ink } else { colors.muted };
        match self.mark {
            None => {}
            Some(Mark::Icon(icon)) => icon.paint(ui, square(middle, side), quiet),
            Some(Mark::Glyph(glyph)) => glyph.paint(ui.painter(), square(middle, side), quiet),
            Some(Mark::Agent(agent)) => {
                let place = square(middle, side);
                let mark = if desktop {
                    place
                } else {
                    ui.painter().rect_filled(place, 9, colors.raised);
                    square(middle, 20.)
                };
                Icon::from(agent).paint(ui, mark, colors.ink);
            }
            Some(Mark::State(color)) => {
                let middle = start + vec2(DOT.x / 2., words.title_line() / 2.);
                ui.painter().circle_filled(middle, DOT.x / 2., color);
            }
        }
        words.paint(ui, start);
        let middle = pos2(rect.right() - pad.x - tail / 2., place.center().y);
        match self.end {
            End::Open if ui.is_enabled() => {
                Icon::Right.paint(ui, square(middle, tail), colors.muted);
            }
            End::Check(on) if desktop => check_box(ui, square(middle, tail), on, colors),
            End::Check(true) => Icon::Check.paint(ui, square(middle, tail), colors.accent),
            _ => {}
        }
        response
    }
}

/// The size of a state dot and the space after it.
const DOT: egui::Vec2 = vec2(7., 7.);

/// A setting that is on or off.
pub struct Toggle<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub on: bool,
}

impl Toggle<'_> {
    /// Returns whether someone switched it.
    pub fn show(self, ui: &mut Ui, density: Density, enabled: bool) -> bool {
        ui.add_enabled_ui(enabled, |ui| self.draw(ui, density))
            .inner
            .clicked()
    }

    fn draw(self, ui: &mut Ui, density: Density) -> Response {
        let colors = palette(ui.visuals());
        let (pad, gap, track, least) = match density {
            Density::Desktop => (vec2(8., 8.), 9., vec2(30., 17.), 37.),
            Density::Touch => (vec2(0., 9.), 12., vec2(42., 24.), 54.),
        };
        let width = ui.available_width();
        let room = width - 2. * pad.x - gap - track.x;
        let title = Title {
            text: self.title,
            ink: colors.ink,
            indent: 0.,
        };
        let words = Pair::new(ui, density, title, self.detail, false, room);
        let height = (words.height() + 2. * pad.y).max(least);
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), self.on, self.title)
        });
        if !ui.is_rect_visible(rect) {
            return response;
        }
        back(ui, density, rect, &response);
        let top = rect.center().y - words.height() / 2.;
        words.paint(ui, pos2(rect.left() + pad.x, top));
        let middle = pos2(rect.right() - pad.x - track.x / 2., rect.center().y);
        let track = Rect::from_center_size(middle, track);
        let fill = if self.on { colors.accent } else { colors.muted };
        let round = track.height() / 2.;
        ui.painter().rect_filled(track, round, fill);
        let knob = if self.on {
            track.right() - round
        } else {
            track.left() + round
        };
        ui.painter()
            .circle_filled(pos2(knob, middle.y), round - 2., colors.surface);
        response
    }
}

struct Title<'a> {
    text: &'a str,
    ink: Color32,
    /// Room for a dot in the first line.
    indent: f32,
}

/// A title above its detail.
struct Pair {
    title: Passage,
    detail: Option<Passage>,
    density: Density,
}

impl Pair {
    fn new(
        ui: &Ui,
        density: Density,
        title: Title<'_>,
        detail: &str,
        one_line: bool,
        room: f32,
    ) -> Self {
        let muted = palette(ui.visuals()).muted;
        let (size, line, small, below) = match density {
            Density::Desktop => (13., 19., 11.5, 17.),
            Density::Touch => (15., 20., 12., 17.),
        };
        let most = if one_line { 1 } else { usize::MAX };
        let small = FontId::proportional(small);
        let mut job = LayoutJob::default();
        let words = format(semibold(size), title.ink, line);
        job.append(title.text, title.indent, words);
        job.wrap.max_width = room.max(1.);
        Self {
            title: Passage::styled(ui, job, semibold(size), title.ink),
            detail: (!detail.is_empty())
                .then(|| Passage::clamped(ui, detail, small, muted, below, room, most)),
            density,
        }
    }

    const fn title_line(&self) -> f32 {
        match self.density {
            Density::Desktop => 19.,
            Density::Touch => 20.,
        }
    }

    const fn gap(&self) -> f32 {
        match self.density {
            Density::Desktop => 2.,
            Density::Touch => 3.,
        }
    }

    fn height(&self) -> f32 {
        let detail = self.detail.as_ref();
        let below = detail.map_or(0., |detail| self.gap() + detail.height());
        self.title.height() + below
    }

    fn paint(self, ui: &Ui, at: egui::Pos2) {
        let below = at + vec2(0., self.title.height() + self.gap());
        self.title.paint(ui, at);
        if let Some(detail) = self.detail {
            detail.paint(ui, below);
        }
    }
}

/// Every choice of a few, side by side. Returns whether the choice changed.
pub fn segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    density: Density,
    choices: &[(T, &str)],
    value: &mut T,
) -> bool {
    let colors = palette(ui.visuals());
    let desktop = density == Density::Desktop;
    let (height, gap, outer, inner, font, fill) = if desktop {
        (29., 3., 9, 6, semibold(12.), colors.bg)
    } else {
        (40., 2., 13, 9, semibold(13.), colors.raised)
    };
    let line = Stroke::new(1_f32, colors.line);
    let edge = if desktop { line } else { Stroke::NONE };
    let before = *value;
    Frame::NONE
        .fill(fill)
        .stroke(edge)
        .corner_radius(outer)
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.);
            let count = choices.len().max(1) as f32;
            let width = ((ui.available_width() - gap * (count - 1.)) / count).max(1.);
            ui.horizontal(|ui| {
                for (choice, label) in choices {
                    let on = *choice == before;
                    let size = vec2(width, height);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    response.widget_info(|| {
                        WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), on, *label)
                    });
                    if on {
                        ui.painter()
                            .rect(rect, inner, colors.surface, edge, StrokeKind::Inside);
                    }
                    if response.has_focus() {
                        focus(ui, rect, inner);
                    }
                    let ink = if on || desktop && response.hovered() {
                        colors.ink
                    } else {
                        colors.muted
                    };
                    let room = width - 8.;
                    let words = Passage::clamped(ui, *label, font.clone(), ink, 17., room, 1);
                    let at = rect.center() - vec2(words.width(), words.height()) / 2.;
                    words.paint(ui, at);
                    if response.clicked() {
                        *value = *choice;
                    }
                }
            });
        });
    *value != before
}

fn square(center: egui::Pos2, side: f32) -> Rect {
    Rect::from_center_size(center, vec2(side, side))
}

/// Shows where the pointer, a finger or the keyboard is.
fn back(ui: &Ui, density: Density, rect: Rect, response: &Response) {
    let colors = palette(ui.visuals());
    let fill = if response.is_pointer_button_down_on() && ui.is_enabled() {
        Some(colors.accent_soft)
    } else if density == Density::Desktop && response.hovered() && ui.is_enabled() {
        Some(colors.raised)
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 8, fill);
    }
    if response.has_focus() {
        focus(ui, rect, 8);
    }
}

fn focus(ui: &Ui, rect: Rect, radius: u8) {
    let line = Stroke::new(1_f32, palette(ui.visuals()).accent);
    ui.painter()
        .rect_stroke(rect, radius, line, StrokeKind::Inside);
}

fn check_box(ui: &Ui, rect: Rect, on: bool, colors: &Palette) {
    let painter: &Painter = ui.painter();
    if !on {
        let line = Stroke::new(1_f32, colors.muted);
        painter.rect_stroke(rect, 5, line, StrokeKind::Inside);
        return;
    }
    painter.rect_filled(rect, 5, colors.accent);
    Icon::Check.paint(ui, rect.shrink(2.5), colors.bg);
}
