//! What the Meetings pages share: the colors of calendars, small signs, rows that can be pressed and quiet words.
use crate::{
    theme::{Palette, display, palette, semibold},
    ui::{
        Density, Icon, ToolbarIcon,
        glyph::Glyph,
        lines::{Passage, format},
        page::ButtonStyle,
    },
};
use egui::{
    Align, Color32, FontId, Id, Layout, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, WidgetInfo, WidgetType, pos2, text::LayoutJob, vec2,
};
use togle_session::{
    Provider,
    planner::{Keeper, sources::SourceKind},
};

/// The calendar of a meeting, as its dot and its rail show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tint {
    /// Only in Togle.
    #[default]
    Togle,
    Google,
    Outlook,
    /// Read by an agent, here or on another computer.
    Agent,
}

impl From<Keeper> for Tint {
    fn from(keeper: Keeper) -> Self {
        match keeper {
            Keeper::Togle => Self::Togle,
            Keeper::Google => Self::Google,
            Keeper::Outlook => Self::Outlook,
        }
    }
}

impl Tint {
    pub(super) fn color(self, ui: &Ui) -> Color32 {
        let colors = palette(ui.visuals());
        match self {
            Self::Togle => colors.muted,
            Self::Google => Color32::from_rgb(0x0a, 0x97, 0x7d),
            Self::Outlook | Self::Agent => colors.accent,
        }
    }

    pub(super) fn dot(self, ui: &Ui, center: Pos2, size: f32) {
        ui.painter()
            .circle_filled(center, size / 2., self.color(ui));
    }
}

/// A small sign of either set.
#[derive(Clone, Copy)]
pub(super) enum Sign {
    Icon(Icon),
    Glyph(Glyph),
}

impl From<Icon> for Sign {
    fn from(icon: Icon) -> Self {
        Self::Icon(icon)
    }
}

impl From<Glyph> for Sign {
    fn from(glyph: Glyph) -> Self {
        Self::Glyph(glyph)
    }
}

impl Sign {
    /// The sign of a source: its agent, or the service that an Inbox agent checks.
    pub fn source(kind: SourceKind, provider: Option<Provider>) -> Self {
        match kind {
            SourceKind::Coding => {
                provider.map_or(Self::Icon(Icon::Agents), |agent| Self::Icon(agent.into()))
            }
            SourceKind::Email => Self::Icon(Icon::Email),
            SourceKind::Slack => Self::Icon(Icon::Slack),
            SourceKind::Jira => Self::Icon(Icon::Jira),
            SourceKind::Github => Self::Glyph(Glyph::Branch),
        }
    }

    pub fn paint(self, ui: &Ui, center: Pos2, size: f32, ink: Color32) {
        let place = Rect::from_center_size(center, vec2(size, size));
        match self {
            Self::Icon(icon) => icon.paint(ui, place, ink),
            Self::Glyph(glyph) => glyph.paint(ui.painter(), place, ink),
        }
    }
}

/// The surface with a share of the ink, for something under the pointer.
pub(super) fn shade(colors: &Palette, share: f32) -> Color32 {
    colors.surface.lerp_to_gamma(colors.ink, share)
}

/// Makes a place a button. The caller paints it.
pub(super) fn press(ui: &Ui, rect: Rect, id: Id, label: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    response
}

/// The same for one choice of several.
pub(super) fn choice(ui: &Ui, rect: Rect, id: Id, label: &str, chosen: bool) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), chosen, label));
    response
}

pub(super) fn ring(ui: &Ui, rect: Rect, radius: u8, response: &Response) {
    if response.has_focus() {
        let line = Stroke::new(1.5_f32, palette(ui.visuals()).accent);
        ui.painter()
            .rect_stroke(rect, radius, line, StrokeKind::Inside);
    }
}

/// The small capitals over a group of rows.
pub(super) fn group_label(ui: &mut Ui, text: &str, above: f32) {
    let muted = palette(ui.visuals()).muted;
    ui.add_space(above);
    let mut words = format(semibold(11.), muted, 15.4);
    words.extra_letter_spacing = 0.77;
    let job = LayoutJob::single_section(text.to_uppercase(), words);
    let words = Passage::styled(ui, job, semibold(11.), muted);
    let size = vec2(ui.available_width(), words.height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
    words.paint(ui, rect.min + vec2(8., 0.));
    ui.add_space(6.);
}

/// One quiet line about what goes on.
pub(super) fn hint(ui: &mut Ui, text: &str) {
    let muted = palette(ui.visuals()).muted;
    let font = FontId::proportional(13.);
    let words = Passage::new(ui, text, font, muted, 18.9, ui.available_width());
    let size = vec2(words.width(), words.height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
    words.show(ui, rect.min, response.id.with("words"));
}

/// Quiet words where rows would be.
pub(super) fn quiet(ui: &mut Ui, text: &str) {
    let muted = palette(ui.visuals()).muted;
    ui.add_space(20.);
    let room = ui.available_width() - 16.;
    let words = Passage::new(ui, text, FontId::proportional(13.), muted, 18.2, room);
    let size = vec2(ui.available_width(), words.height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    words.show(ui, rect.min + vec2(8., 0.), response.id.with("words"));
    ui.add_space(20.);
}

/// The first line of a dialog. Returns whether someone closed it.
pub(super) fn sheet_title(ui: &mut Ui, title: &str) -> bool {
    let ink = palette(ui.visuals()).ink;
    let side = ToolbarIcon::side(Density::Desktop);
    let room = ui.available_width() - side - 12.;
    let words = Passage::new(ui, title, display(18.), ink, 22.5, room);
    let size = vec2(ui.available_width(), words.height().max(side));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let top = rect.center().y - words.height() / 2.;
    words.show(ui, pos2(rect.left(), top), response.id.with("title"));
    let corner = Rect::from_center_size(
        pos2(rect.right() - side / 2. + 4., rect.center().y),
        vec2(side, side),
    );
    at(ui, corner, |ui| {
        ToolbarIcon::Close
            .show(ui, Density::Desktop, false, "Close dialog")
            .clicked()
    })
}

/// Draws something at a place of its own. The words around it don't move.
pub(super) fn at<R>(ui: &mut Ui, place: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let builder = UiBuilder::new()
        .max_rect(place)
        .layout(Layout::left_to_right(Align::Center));
    add(&mut ui.new_child(builder))
}

/// A line that shows and hides what is under it.
pub(super) fn fold(ui: &mut Ui, id: Id, label: &str, ink: Color32) -> bool {
    let mut open = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    let font = FontId::proportional(13.);
    let words = Passage::new(ui, label, font, ink, 18.2, ui.available_width() - 18.);
    let size = vec2(words.width() + 18., words.height() + 10.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::CollapsingHeader, ui.is_enabled(), open, label)
    });
    ring(ui, rect, 6, &response);
    let sign = if open { Icon::Down } else { Icon::Right };
    Sign::Icon(sign).paint(ui, rect.left_center() + vec2(6., 0.), 12., ink);
    words.paint(ui, rect.min + vec2(18., 5.));
    if response.clicked() {
        open = !open;
        ui.data_mut(|data| data.insert_temp(id, open));
    }
    open
}

/// What stops the person, or what they have to know, in a box or under a form.
pub(super) fn problem(ui: &mut Ui, text: &str) {
    let color = palette(ui.visuals()).danger;
    let font = FontId::proportional(13.);
    let words = Passage::new(ui, text, font, color, 19.5, ui.available_width());
    let size = vec2(ui.available_width(), words.height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    // A screen reader says it without being asked.
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_live(egui::accesskit::Live::Assertive);
    });
    words.show(ui, rect.min, response.id.with("words"));
}

/// The foot of a dialog: buttons from the right, and one quiet choice at the left.
pub(super) struct Foot<'a> {
    pub main: &'a str,
    pub style: ButtonStyle,
    pub enabled: bool,
    pub other: &'a str,
    pub left: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FootAnswer {
    Main,
    Other,
    Left,
}

impl Foot<'_> {
    pub fn show(self, ui: &mut Ui) -> Option<FootAnswer> {
        use crate::ui::page::button;
        let mut answer = None;
        let row = vec2(ui.available_width(), 31.);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            if button(ui, Density::Desktop, self.main, self.style, self.enabled).clicked() {
                answer = Some(FootAnswer::Main);
            }
            let other = ButtonStyle::Secondary;
            if button(ui, Density::Desktop, self.other, other, true).clicked() {
                answer = Some(FootAnswer::Other);
            }
            if let Some(label) = self.left {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if quiet_danger(ui, label, self.enabled).clicked() {
                        answer = Some(FootAnswer::Left);
                    }
                });
            }
        });
        answer
    }
}

/// Words in red that ask before they remove something.
fn quiet_danger(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let color = palette(ui.visuals()).danger;
    let font = FontId::proportional(13.);
    let words = Passage::new(ui, label, font, color, 18.2, f32::INFINITY);
    let size = vec2(words.width(), 26.);
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
        ring(ui, rect, 4, &response);
        if response.hovered() && enabled {
            let line = Stroke::new(1_f32, color);
            ui.painter()
                .hline(rect.x_range(), rect.center().y + 7.5, line);
        }
        words.paint(ui, pos2(rect.left(), rect.center().y - 9.1));
        response
    })
    .inner
}
