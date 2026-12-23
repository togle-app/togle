//! A row that is not a task, such as a schedule or a suggestion. Its words and
//! its sign stand where those of a task do.
use crate::{
    theme::{palette, semibold},
    ui::{
        Icon,
        glyph::Glyph,
        lines::Passage,
        task_page::soft,
        task_row::{BETWEEN, COLUMN, LINE, PAD, TITLE, caption, focus_ring, surface},
    },
};
use egui::{Color32, Popup, Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2};
use togle_session::Service;

/// The room for a button at the end of the first line.
const BUTTON: f32 = 28.;

/// What stands before the name of a row and of its page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Icon(Icon),
    /// What a background agent reads.
    Service(Service),
}

impl From<Icon> for Sign {
    fn from(icon: Icon) -> Self {
        Self::Icon(icon)
    }
}

impl Sign {
    pub fn paint(self, ui: &Ui, rect: Rect, ink: Color32) {
        let icon = match self {
            Self::Icon(icon) => icon,
            Self::Service(Service::Github) => {
                return Glyph::Branch.paint(ui.painter(), rect, ink);
            }
            Self::Service(Service::Slack) => Icon::Slack,
            Self::Service(Service::Jira) => Icon::Jira,
            Self::Service(Service::Calendar) => Icon::Calendar,
            Self::Service(Service::Email) => Icon::Email,
        };
        icon.paint(ui, rect, ink);
    }
}

pub struct ListRow<'a> {
    pub sign: Sign,
    pub title: &'a str,
    /// How it stands, with the color for that.
    pub state: Option<(&'a str, Color32)>,
    pub detail: &'a str,
    pub selected: bool,
    pub action: RowAction,
}

/// What someone can do with a row from the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowAction {
    /// Nothing opens, so the row is only text.
    Text,
    #[default]
    Open,
    /// A button that opens a menu. It shows under a pointer.
    Options,
    /// A button that takes the row into another list. These words say where.
    Add(&'static str),
}

pub struct ShownRow {
    pub row: Response,
    pub button: Option<Response>,
}

impl ListRow<'_> {
    pub fn show(self, ui: &mut Ui) -> ShownRow {
        let colors = palette(ui.visuals());
        let width = ui.available_width();
        let left = PAD + COLUMN;
        let right = width - PAD;
        let buttons = matches!(self.action, RowAction::Options | RowAction::Add(_));
        let aside = if buttons { BUTTON } else { 0. };
        let room = right - left;
        let font = semibold(TITLE);
        let title = Passage::clamped(ui, self.title, font, colors.ink, LINE, room - aside, 2);
        let below = caption(ui, self.state, Some(self.detail), room);
        let height = (title.height() + BETWEEN + below.height() + 20.).max(60.);
        let sense = match self.action {
            RowAction::Text => Sense::hover(),
            _ => Sense::click(),
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
        response.widget_info(|| {
            let label = self.spoken();
            if self.action == RowAction::Text {
                return WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), label);
            }
            WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), self.selected, label)
        });
        let place = Rect::from_center_size(
            pos2(rect.right() - PAD - BUTTON / 2. + 6., rect.top() + 20.),
            Vec2::splat(BUTTON),
        );
        let button =
            buttons.then(|| ui.interact(place, response.id.with("button"), Sense::click()));
        if !ui.is_rect_visible(rect) {
            return ShownRow {
                row: response,
                button,
            };
        }
        let menu = button
            .as_ref()
            .is_some_and(|button| Popup::is_id_open(ui.ctx(), Popup::default_response_id(button)));
        let near = menu || button.as_ref().is_some_and(Response::hovered);
        if self.action != RowAction::Text {
            surface(ui, &response, self.selected, near, true);
        }
        let sign = pos2(rect.left() + PAD + 9., rect.top() + 20.);
        let ink = self.state.map_or(colors.muted, |(_, ink)| ink);
        self.sign
            .paint(ui, Rect::from_center_size(sign, Vec2::splat(17.)), ink);
        let start = rect.min + vec2(left, 10.);
        let under = start + vec2(0., title.height() + BETWEEN);
        title.paint(ui, start);
        below.paint(ui, under);
        let button = button.map(|button| {
            let shown = near || response.hovered() || response.has_focus() || button.has_focus();
            self.button(ui, place, button, shown)
        });
        ShownRow {
            row: response,
            button,
        }
    }

    fn button(&self, ui: &Ui, place: Rect, response: Response, shown: bool) -> Response {
        let colors = palette(ui.visuals());
        let (icon, label) = match self.action {
            RowAction::Add(label) => (Icon::Plus, label),
            _ => (Icon::More, "Options"),
        };
        response.widget_info(|| {
            let name = match self.action {
                RowAction::Add(label) => format!("{label} · {}", self.title),
                _ => format!("Options for {}", self.title),
            };
            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name)
        });
        if response.hovered() {
            ui.painter().rect_filled(place, 8, soft(colors));
        }
        if response.has_focus() {
            focus_ring(ui, place, 8);
        }
        if shown || matches!(self.action, RowAction::Add(_)) {
            let ink = if response.hovered() {
                colors.ink
            } else {
                colors.muted
            };
            icon.paint(
                ui,
                Rect::from_center_size(place.center(), Vec2::splat(16.)),
                ink,
            );
        }
        response.on_hover_text(label)
    }

    fn spoken(&self) -> String {
        let parts = [
            self.title,
            self.state.map_or("", |(state, _)| state),
            self.detail,
        ];
        let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        parts.join(", ")
    }
}
