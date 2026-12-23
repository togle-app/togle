//! Buttons, chips and links with one way to measure, press and paint them.
use super::{Card, Words};
use crate::{
    theme::{bold, palette, primary, semibold},
    ui::{Density, Icon, glyph::Glyph, lines::Passage},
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
}

/// A small action beside others. The phone shows chips. The desktop shows
/// buttons and, for a quiet action, a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmallStyle {
    Main,
    Plain,
    Quiet,
    Danger,
}

impl SmallStyle {
    fn kind(self, density: Density) -> Kind {
        match (density, self) {
            (Density::Touch, _) => Kind::Chip {
                active: self == Self::Main,
                danger: self == Self::Danger,
            },
            (Density::Desktop, Self::Quiet) => Kind::Button(ButtonStyle::Link),
            (Density::Desktop, Self::Danger) => Kind::Button(ButtonStyle::Danger),
            (Density::Desktop, _) => Kind::Button(ButtonStyle::Secondary),
        }
    }
}

/// The desktop's smallest buttons, in a list, a card or the reply box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub(crate) enum Compact {
    /// The one that most people press.
    Main,
    Plain,
    /// Shows what is behind it.
    Ghost,
    /// Belongs to one row of a list.
    Row,
    /// Stops the agent.
    Stop,
    /// Words without a frame, in the accent.
    Text,
    /// Words without a frame that matter less.
    Quiet,
    /// Shows the rest of something.
    More,
    /// What a person can do with an answer.
    Option,
    /// The sources behind an answer or a meeting brief.
    Source,
    /// Round, and opens a choice.
    Pill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Button(ButtonStyle),
    Chip { active: bool, danger: bool },
    Compact(Compact),
}

/// What stands before the words of a button.
#[derive(Clone, Copy)]
enum Sign {
    Icon(Icon),
    Glyph(Glyph),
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
            (Self::Chip { .. }, _) => (semibold(13.), 16., vec2(14., 10.), 41., 12),
            (Self::Button(ButtonStyle::Link), Density::Touch) => {
                (bold(14.), 19., vec2(8., 11.), 48., 10)
            }
            (Self::Button(_), Density::Touch) => (bold(14.), 19., vec2(16., 11.), 48., 10),
            (Self::Button(ButtonStyle::Link), Density::Desktop) => {
                (FontId::proportional(12.), 17., vec2(0., 2.), 22., 4)
            }
            (Self::Button(ButtonStyle::Primary), Density::Desktop) => {
                (semibold(12.), 17., vec2(13., 7.), 29., 8)
            }
            (Self::Button(_), Density::Desktop) => (semibold(12.), 17., vec2(10., 4.), 29., 8),
            (Self::Compact(Compact::Row), _) => (semibold(12.), 17., vec2(8., 2.), 22., 8),
            (Self::Compact(Compact::Stop), _) => (semibold(12.), 17., vec2(10., 4.), 26., 8),
            (Self::Compact(Compact::Text | Compact::Quiet), _) => {
                (semibold(12.), 17., Vec2::ZERO, 24., 4)
            }
            (Self::Compact(Compact::Option), _) => {
                (FontId::proportional(13.), 18., Vec2::ZERO, 28., 4)
            }
            (Self::Compact(Compact::Pill), _) => (semibold(12.), 17., vec2(10., 6.), 29., 15),
            (Self::Compact(Compact::More), _) => {
                (FontId::proportional(11.), 15.4, Vec2::ZERO, 15., 4)
            }
            (Self::Compact(Compact::Source), _) => (semibold(11.5), 16., vec2(7., 2.), 23., 6),
            (Self::Compact(_), _) => (semibold(12.), 17., vec2(10., 4.), 25., 8),
        };
        let (icon, gap) = match (self, density) {
            (Self::Compact(Compact::Row | Compact::Source), _) => (12., 5.),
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
            Self::Button(ButtonStyle::Primary) => {
                let (fill, ink) = primary(ui.visuals(), desktop, over);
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
            Self::Compact(style) => {
                let edge = if over { colors.muted } else { colors.line };
                match style {
                    Compact::Main => {
                        let (fill, ink) = primary(ui.visuals(), true, over);
                        [fill, fill, ink]
                    }
                    Compact::Plain if down => [colors.raised, edge, colors.ink],
                    Compact::Plain | Compact::Pill => [colors.surface, edge, colors.ink],
                    Compact::Ghost => [clear, edge, colors.ink],
                    Compact::Row => [clear, edge, if over { colors.ink } else { colors.muted }],
                    Compact::Text | Compact::Quiet | Compact::More | Compact::Option if over => {
                        [clear, clear, colors.ink]
                    }
                    Compact::Text | Compact::More | Compact::Option => {
                        [clear, clear, colors.accent]
                    }
                    Compact::Quiet => [clear, clear, colors.muted],
                    Compact::Source => {
                        let edge = if over { colors.accent } else { clear };
                        [colors.accent_soft, edge, colors.accent]
                    }
                    Compact::Stop if over => [colors.danger_soft, colors.danger, colors.danger],
                    Compact::Stop => {
                        let edge = colors.line.lerp_to_gamma(colors.danger, 0.4);
                        [colors.surface, edge, colors.danger]
                    }
                }
            }
            Self::Chip { active, danger } => {
                let fill = if active || down {
                    colors.accent_soft
                } else {
                    colors.surface
                };
                let edge = if active { colors.accent } else { colors.line };
                let ink = match (danger, active) {
                    (true, _) => colors.danger,
                    (_, true) => colors.accent,
                    _ => colors.ink,
                };
                [fill, edge, ink]
            }
        }
    }
}

/// The side of a sign after the words.
const TAIL: f32 = 13.;

/// One button before it has a place.
pub(crate) struct Face {
    kind: Kind,
    density: Density,
    label: String,
    hint: &'static str,
    sign: Option<Sign>,
    /// Stands after the words.
    tail: Option<Icon>,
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
            sign: None,
            tail: None,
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

    /// Stays inside `room`. Words that need more lines start at the left.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn fitting(ui: &Ui, words: &str, style: Compact, room: f32) -> Self {
        let kind = Kind::Compact(style);
        let mut face = Self::new(ui, Density::Desktop, kind, words, room);
        face.lines.halign = Align::LEFT;
        face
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

    pub fn glyph(self, glyph: Glyph) -> Self {
        self.sign(Sign::Glyph(glyph))
    }

    /// The button opens a list or a dialog with more choices.
    pub fn opens(self) -> Self {
        self.tail(Icon::Down)
    }

    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn icon(self, icon: Icon) -> Self {
        self.sign(Sign::Icon(icon))
    }

    /// A small sign after the words, such as an arrow that opens a list.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    pub fn tail(mut self, icon: Icon) -> Self {
        self.size.x += TAIL + 4.;
        self.tail = Some(icon);
        self
    }

    fn sign(mut self, sign: Sign) -> Self {
        let sizes = self.kind.sizes(self.density);
        if self.words.x > 0. {
            self.size.x += sizes.icon + sizes.gap;
        } else {
            self.size = Vec2::splat(sizes.least);
        }
        self.sign = Some(sign);
        self
    }

    /// Adds something to the page or to one part of it.
    pub fn add(ui: &Ui, density: Density, label: &str, page: bool) -> Self {
        let room = ui.available_width() * 0.7;
        let (kind, plus) = match (density, page) {
            (Density::Touch, _) => {
                let kind = Kind::Chip {
                    active: true,
                    danger: false,
                };
                (kind, true)
            }
            (Density::Desktop, true) => (Kind::Button(ButtonStyle::Primary), true),
            (Density::Desktop, false) => (Kind::Button(ButtonStyle::Link), false),
        };
        let face = Self::new(ui, density, kind, label, room);
        if plus {
            face.sign(Sign::Icon(Icon::Plus))
        } else {
            face
        }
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

    /// A small action at the end of a row of words.
    pub fn small(ui: &Ui, density: Density, label: &str, style: SmallStyle) -> Self {
        let room = ui.available_width() * 0.7;
        Self::new(ui, density, style.kind(density), label, room)
    }

    pub fn place(self, ui: &mut Ui, id: Id, rect: Rect, enabled: bool) -> Response {
        // A child fades the paint of a disabled button and leaves the rest.
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
        if !enabled {
            ui.disable();
        }
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| {
            let (enabled, label) = (ui.is_enabled(), self.label.as_str());
            // An active chip without an icon is the current choice.
            match self.kind {
                Kind::Chip { active: true, .. } if self.sign.is_none() => {
                    WidgetInfo::selected(WidgetType::Button, enabled, true, label)
                }
                _ => WidgetInfo::labeled(WidgetType::Button, enabled, label),
            }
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
        let mark = match self.sign {
            None => 0.,
            Some(_) if self.words.x > 0. => sizes.icon + sizes.gap,
            Some(_) => sizes.icon,
        };
        let tail = self.tail.map_or(0., |_| TAIL + 4.);
        let left = rect.center().x - (self.words.x + mark + tail) / 2.;
        if let Some(icon) = self.tail {
            let middle = pos2(left + mark + self.words.x + 4. + TAIL / 2., rect.center().y);
            let place = Rect::from_center_size(middle, Vec2::splat(TAIL));
            icon.paint(ui, place, ink);
        }
        let (sign_at, words_at) = (left, left + mark);
        if let Some(sign) = self.sign {
            let middle = pos2(sign_at + sizes.icon / 2., rect.center().y);
            let place = Rect::from_center_size(middle, Vec2::splat(sizes.icon));
            match sign {
                Sign::Icon(icon) => icon.paint(ui, place, ink),
                Sign::Glyph(glyph) => glyph.paint(ui.painter(), place, ink),
            }
        }
        for section in &mut self.lines.sections {
            section.format.color = ink;
        }
        let start = words_at;
        let start = match self.lines.halign {
            Align::Center => start + self.words.x / 2.,
            _ => start,
        };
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

pub fn small_button(
    ui: &mut Ui,
    density: Density,
    label: &str,
    style: SmallStyle,
    enabled: bool,
) -> Response {
    let room = ui.max_rect().width();
    Face::new(ui, density, style.kind(density), label, room).show(ui, enabled)
}

/// Two actions of the same width in one row. Returns which one was pressed.
pub fn halves(ui: &mut Ui, density: Density, buttons: [(&str, ButtonStyle, bool); 2]) -> [bool; 2] {
    let gap = 8.;
    let room = ui.available_width();
    let width = ((room - gap) / 2.).max(1.);
    let face = |label, style| Face::new(ui, density, Kind::Button(style), label, width);
    let faces = buttons.map(|(label, style, enabled)| (face(label, style), enabled));
    let height = faces[0].0.size.y.max(faces[1].0.size.y);
    let (id, row) = ui.allocate_space(vec2(room, height));
    let mut left = row.left();
    faces.map(|(face, enabled)| {
        let place = Rect::from_min_size(pos2(left, row.top()), vec2(width, height));
        let id = id.with(face.label.as_str());
        left += width + gap;
        face.place(ui, id, place, enabled).clicked()
    })
}

/// Words with small buttons at their end. The buttons go below the words when
/// less than `least` is left for them.
pub(crate) fn with_buttons<T>(
    ui: &mut Ui,
    least: f32,
    gap: Vec2,
    words: impl Fn(&Ui, f32) -> Passage,
    buttons: Vec<(Face, T, bool)>,
) -> Option<T> {
    let width = ui.available_width();
    let taken: f32 = buttons.iter().map(|(face, ..)| face.size.x + gap.x).sum();
    let high = buttons.iter().map(|(f, ..)| f.size.y).fold(0., f32::max);
    let below = width - taken < least && !buttons.is_empty();
    let words = words(ui, if below { width } else { width - taken });
    let height = if below {
        words.height() + gap.y + high
    } else {
        words.height().max(high)
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let (top, mut left, middle) = if below {
        (rect.top(), rect.left(), rect.bottom() - high / 2.)
    } else {
        let middle = rect.center().y;
        let left = rect.right() - taken + gap.x;
        (middle - words.height() / 2., left, middle)
    };
    let id = response.id;
    words.show(ui, pos2(rect.left(), top), id.with("words"));
    let mut pressed = None;
    for (index, (face, action, enabled)) in buttons.into_iter().enumerate() {
        let place = Rect::from_min_size(pos2(left, middle - face.size.y / 2.), face.size);
        left += face.size.x + gap.x;
        if face.place(ui, id.with(index), place, enabled).clicked() {
            pressed = Some(action);
        }
    }
    pressed
}

/// Actions side by side. They continue on the next line when they must.
pub fn actions<R>(ui: &mut Ui, density: Density, add: impl FnOnce(&mut Ui) -> R) -> R {
    let gap = match density {
        Density::Desktop => 6.,
        Density::Touch => 8.,
    };
    ui.scope(|ui| {
        if density == Density::Touch {
            // Words beside chips stand in the middle of their height.
            ui.spacing_mut().interact_size.y = 41.;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            add(ui)
        })
        .inner
    })
    .inner
}

/// Asks before something is gone for good.
pub struct Confirm<'a> {
    /// Only the desktop has room for a title.
    pub title: &'a str,
    pub text: &'a str,
    pub yes: &'a str,
    pub no: &'a str,
}

impl Confirm<'_> {
    /// Returns true for yes and false for no.
    pub fn show(self, ui: &mut Ui, density: Density, enabled: bool) -> Option<bool> {
        let id = ui.id().with(("confirm", self.yes));
        let start = ui.cursor().min;
        let answer = self.card(ui, density, enabled);
        let place = Rect::from_min_max(start, ui.min_rect().max);
        super::reveal(ui, id, place);
        answer
    }

    fn card(self, ui: &mut Ui, density: Density, enabled: bool) -> Option<bool> {
        Card::Plain.show(ui, density, |ui| {
            let mut answer = None;
            if density == Density::Touch {
                Words::Body.show(ui, density, self.text);
                if button(ui, density, self.yes, ButtonStyle::Danger, enabled).clicked() {
                    answer = Some(true);
                }
                if button(ui, density, self.no, ButtonStyle::Link, true).clicked() {
                    answer = Some(false);
                }
                return answer;
            }
            if !self.title.is_empty() {
                Words::Title.show(ui, density, self.title);
            }
            Words::Note.show(ui, density, self.text);
            actions(ui, density, |ui| {
                if button(ui, density, self.no, ButtonStyle::Secondary, true).clicked() {
                    answer = Some(false);
                }
                if button(ui, density, self.yes, ButtonStyle::Danger, enabled).clicked() {
                    answer = Some(true);
                }
            });
            answer
        })
    }
}
