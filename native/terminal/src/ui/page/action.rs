//! Buttons and links with one way to measure, press and paint them.
use crate::{
    theme::{medium, palette, primary, semibold},
    ui::{Density, glyph::Glyph, lines::Passage},
};
use egui::{
    Align, Color32, FontId, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
    WidgetInfo, WidgetType, pos2, text::LayoutJob, vec2,
};

/// What pressing a button means for the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    Primary,
    Secondary,
    Danger,
    Link,
    /// Words without a box that only lead back, such as Cancel on the phone.
    Plain,
}

/// A small action beside others, such as those of a `BannerButton`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmallStyle {
    Main,
    Plain,
    Quiet,
    Danger,
}

/// The desktop's smallest buttons, in a list, a card or the reply box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub(crate) enum Compact {
    /// Stops the agent.
    Stop,
    /// Shows the rest of something.
    More,
    /// What a person can do with an answer.
    Option,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Button(ButtonStyle),
    Compact(Compact),
}

struct Sizes {
    font: FontId,
    line: f32,
    pad: Vec2,
    least: f32,
    radius: u8,
    icon: f32,
    gap: f32,
}

impl Kind {
    fn sizes(self, density: Density) -> Sizes {
        let (font, line, pad, least, radius) = match (self, density) {
            // The buttons of a dialog on the phone, as in the design.
            (Self::Button(ButtonStyle::Primary), Density::Touch) => {
                (semibold(13.), 17., vec2(12., 7.), 39., 8)
            }
            (Self::Button(_), Density::Touch) => (medium(13.), 17., vec2(12., 7.), 39., 8),
            (Self::Button(ButtonStyle::Link), Density::Desktop) => {
                (FontId::proportional(12.), 17., vec2(0., 2.), 22., 4)
            }
            (Self::Button(ButtonStyle::Primary), Density::Desktop) => {
                (semibold(12.), 17., vec2(13., 7.), 29., 8)
            }
            (Self::Button(_), Density::Desktop) => (semibold(12.), 17., vec2(10., 4.), 29., 8),
            (Self::Compact(Compact::Stop), _) => (semibold(12.), 17., vec2(10., 4.), 26., 8),
            (Self::Compact(Compact::Option), _) => {
                (FontId::proportional(13.), 18., Vec2::ZERO, 28., 4)
            }
            (Self::Compact(Compact::More), _) => {
                (FontId::proportional(11.), 15.4, Vec2::ZERO, 15., 4)
            }
        };
        let (icon, gap) = match (self, density) {
            (Self::Compact(_), _) => (11., 5.),
            (_, Density::Desktop) => (14., 5.),
            (_, Density::Touch) => (16., 6.),
        };
        Sizes {
            font,
            line,
            pad,
            least,
            radius,
            icon,
            gap,
        }
    }

    /// The fill, the border and the words.
    fn colors(self, ui: &Ui, density: Density, response: &Response) -> [Color32; 3] {
        let colors = palette(ui.visuals());
        let desktop = density == Density::Desktop;
        let over = desktop && ui.is_enabled() && response.hovered();
        let down = ui.is_enabled() && response.is_pointer_button_down_on();
        let clear = Color32::TRANSPARENT;
        match self {
            Self::Button(ButtonStyle::Plain) => {
                let fill = if down { colors.strong } else { clear };
                [fill, clear, colors.body]
            }
            Self::Button(ButtonStyle::Danger) if !desktop => [
                colors.bad_bg,
                if down { colors.bad } else { clear },
                colors.bad,
            ],
            Self::Button(ButtonStyle::Secondary) if !desktop => {
                let fill = if down {
                    colors.raised
                } else {
                    colors.paper.gamma_multiply(0.55)
                };
                [fill, colors.border, colors.body]
            }
            Self::Button(ButtonStyle::Primary) => {
                let (fill, ink) = primary(ui.visuals(), over);
                let fill = if down {
                    fill.lerp_to_gamma(ink, 0.2)
                } else {
                    fill
                };
                [fill, fill, ink]
            }
            Self::Button(ButtonStyle::Link) => {
                let fill = if down && !desktop {
                    colors.raised
                } else {
                    clear
                };
                [fill, clear, colors.accent]
            }
            Self::Button(style) => {
                let fill = if down { colors.raised } else { colors.surface };
                let edge = if over { colors.muted } else { colors.line };
                let ink = if style == ButtonStyle::Danger {
                    colors.danger
                } else {
                    colors.ink
                };
                [fill, edge, ink]
            }
            Self::Compact(style) => match style {
                Compact::More | Compact::Option if over => [clear, clear, colors.ink],
                Compact::More | Compact::Option => [clear, clear, colors.accent],
                Compact::Stop if over => [colors.danger_soft, colors.danger, colors.danger],
                Compact::Stop => {
                    let edge = colors.line.lerp_to_gamma(colors.danger, 0.4);
                    [colors.surface, edge, colors.danger]
                }
            },
        }
    }
}

/// One button before it has a place.
pub(crate) struct Face {
    kind: Kind,
    density: Density,
    label: String,
    hint: &'static str,
    /// Stands before the words.
    glyph: Option<Glyph>,
    lines: LayoutJob,
    words: Vec2,
    pub size: Vec2,
}

impl Face {
    fn new(ui: &Ui, density: Density, kind: Kind, label: &str, room: f32) -> Self {
        let sizes = kind.sizes(density);
        let format = crate::ui::lines::format(sizes.font, Color32::PLACEHOLDER, sizes.line);
        let mut lines = LayoutJob::single_section(label.to_owned(), format);
        lines.wrap.max_width = (room - 2. * sizes.pad.x).max(1.);
        lines.halign = Align::Center;
        let words = if label.is_empty() {
            Vec2::ZERO
        } else {
            ui.painter().layout_job(lines.clone()).size()
        };
        let height = (words.y + 2. * sizes.pad.y).max(sizes.least);
        Self {
            kind,
            density,
            label: label.to_owned(),
            hint: "",
            glyph: None,
            lines,
            words,
            size: vec2(words.x + 2. * sizes.pad.x, height),
        }
    }

    /// Without words, `named` says what the button does.
    pub fn compact(ui: &Ui, words: &str, style: Compact) -> Self {
        let kind = Kind::Compact(style);
        Self::new(ui, Density::Desktop, kind, words, f32::INFINITY)
    }

    pub fn link(ui: &Ui, density: Density, words: &str) -> Self {
        let kind = Kind::Button(ButtonStyle::Link);
        Self::new(ui, density, kind, words, f32::INFINITY)
    }

    /// What a screen reader says instead of the words.
    pub fn named(mut self, label: String) -> Self {
        self.label = label;
        self
    }

    /// What a pointer that rests on it shows.
    pub const fn hint(mut self, text: &'static str) -> Self {
        self.hint = text;
        self
    }

    pub fn glyph(mut self, glyph: Glyph) -> Self {
        let sizes = self.kind.sizes(self.density);
        if self.words.x > 0. {
            self.size.x += sizes.icon + sizes.gap;
        } else {
            self.size = Vec2::splat(sizes.least);
        }
        self.glyph = Some(glyph);
        self
    }

    pub fn show(self, ui: &mut Ui, enabled: bool) -> Response {
        let (id, rect) = ui.allocate_space(self.size);
        self.place(ui, id, rect, enabled)
    }

    /// A button of its natural width.
    pub fn action(ui: &Ui, density: Density, label: &str, style: ButtonStyle) -> Self {
        let room = ui.available_width();
        Self::new(ui, density, Kind::Button(style), label, room)
    }

    pub fn place(self, ui: &mut Ui, id: Id, rect: Rect, enabled: bool) -> Response {
        // A child fades the paint of a disabled button and leaves the rest.
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        if !enabled {
            ui.disable();
        }
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), self.label.as_str())
        });
        let hint = self.hint;
        if ui.is_rect_visible(rect) {
            self.paint(&ui, rect, &response);
        }
        if hint.is_empty() {
            response
        } else {
            response.on_hover_text(hint)
        }
    }

    fn paint(mut self, ui: &Ui, rect: Rect, response: &Response) {
        let sizes = self.kind.sizes(self.density);
        let accent = palette(ui.visuals()).accent;
        let [fill, mut edge, ink] = self.kind.colors(ui, self.density, response);
        if response.has_focus() {
            edge = accent;
        }
        let border = Stroke::new(1_f32, edge);
        ui.painter()
            .rect(rect, sizes.radius, fill, border, StrokeKind::Inside);
        let mark = match self.glyph {
            None => 0.,
            Some(_) if self.words.x > 0. => sizes.icon + sizes.gap,
            Some(_) => sizes.icon,
        };
        let left = rect.center().x - (self.words.x + mark) / 2.;
        let words_at = left + mark;
        if let Some(glyph) = self.glyph {
            let middle = pos2(left + sizes.icon / 2., rect.center().y);
            let place = Rect::from_center_size(middle, Vec2::splat(sizes.icon));
            glyph.paint(ui.painter(), place, ink);
        }
        for section in &mut self.lines.sections {
            section.format.color = ink;
        }
        let start = words_at + self.words.x / 2.;
        let words = Passage::styled(ui, self.lines, sizes.font, ink);
        words.paint(ui, pos2(start, rect.center().y - self.words.y / 2.));
        let link = self.kind == Kind::Button(ButtonStyle::Link);
        if link && self.density == Density::Desktop && response.hovered() && ui.is_enabled() {
            let line = words_at..=words_at + self.words.x;
            let below = rect.center().y + self.words.y / 2. - 2.;
            ui.painter().hline(line, below, Stroke::new(1_f32, ink));
        }
    }
}

/// In a column, the main action takes the whole width. So does every button
/// on the phone.
pub fn button(
    ui: &mut Ui,
    density: Density,
    label: &str,
    style: ButtonStyle,
    enabled: bool,
) -> Response {
    let room = ui.max_rect().width();
    let mut face = Face::new(ui, density, Kind::Button(style), label, room);
    let wide = density == Density::Touch || style == ButtonStyle::Primary;
    if wide && !ui.layout().is_horizontal() {
        face.size.x = ui.available_width();
    }
    face.show(ui, enabled)
}

/// Actions side by side. They continue on the next line when they must.
pub fn actions<R>(ui: &mut Ui, density: Density, add: impl FnOnce(&mut Ui) -> R) -> R {
    let gap = match density {
        Density::Desktop => 6.,
        Density::Touch => 8.,
    };
    ui.scope(|ui| {
        if density == Density::Touch {
            // Words beside buttons stand in the middle of their height.
            ui.spacing_mut().interact_size.y = 36.;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            add(ui)
        })
        .inner
    })
    .inner
}
