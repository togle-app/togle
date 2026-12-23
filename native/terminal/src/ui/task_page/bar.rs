//! The bar over the page beside a list. A task, a suggestion and a schedule
//! have it in the same place, with the same height and way back.
use super::{TaskPage, intro::who, rule, soft, title_away};
use crate::{
    theme::{palette, semibold},
    ui::{
        Icon, TaskStatus,
        lines::Passage,
        single_line,
        task_row::{LINE, TITLE, caption},
    },
};
use egui::{
    Align, FontId, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
    WidgetInfo, WidgetType, pos2, vec2,
};

/// What stands at the left of the bar while the page shows its own name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BarLead<'a> {
    /// The computer and the account that work on it. The account is empty
    /// while nobody chose one.
    Account(&'a str, &'a str),
    /// Where it came from, such as a meeting or another device.
    From(Icon, &'a str),
    /// How the task stands and who works on it. A terminal fills the page, so
    /// the name has no other place.
    Task(TaskStatus, &'a str),
}

pub struct PageBar<'a> {
    pub title: &'a str,
    /// The page took the place of the list, so a button leads back.
    pub alone: bool,
    pub lead: Option<BarLead<'a>>,
}

impl PageBar<'_> {
    /// How high the header is over a page this wide, with the line under it.
    /// The Inbox and Meetings have the same.
    pub fn height(pane: f32) -> f32 {
        TaskPage::of(pane).pick([56., 50., 50.])
    }

    /// Returns whether someone goes back, and what `end` returned. It draws
    /// from the right.
    pub fn show<R>(self, ui: &mut Ui, end: impl FnOnce(&mut Ui, TaskPage) -> R) -> (bool, R) {
        let colors = palette(ui.visuals());
        let width = ui.available_width();
        let page = TaskPage::of(width);
        let (bar, _) = ui.allocate_exact_size(vec2(width, Self::height(width)), Sense::hover());
        underline(ui, bar);
        let (left, right, gap) = page.pick([(24., 20., 10.), (13., 13., 6.), (10., 10., 4.)]);
        let mut place = bar;
        place.min.x += left;
        place.max.x -= right;
        let builder = UiBuilder::new()
            .max_rect(place)
            .layout(Layout::right_to_left(Align::Center));
        let mut tools = ui.new_child(builder);
        tools.spacing_mut().item_spacing.x = gap;
        let inner = end(&mut tools, page);
        place.max.x = (tools.min_rect().left() - gap).max(place.min.x);
        // The name shows here while it is out of sight on the page.
        let away = title_away(ui);
        let task = match self.lead {
            Some(BarLead::Task(status, detail)) => Some((status, detail)),
            _ => None,
        };
        let mut leaves = false;
        if self.alone {
            let words = match (task, away) {
                (Some(_), _) => "",
                (None, true) => self.title,
                (None, false) => "Tasks",
            };
            let button = back(ui, place, words);
            leaves = button.clicked();
            place.min.x = button.rect.right() + 4.;
        }
        if let Some((status, detail)) = task {
            self.task(ui, place, status, detail);
        } else if self.alone {
            // The way back takes this room.
        } else if away {
            let font = semibold(13.);
            single_line(
                ui,
                place.left_center(),
                place.width(),
                self.title,
                font,
                colors.ink,
            );
        } else {
            match self.lead {
                Some(BarLead::Account(device, account)) if page == TaskPage::Wide => {
                    who(
                        ui,
                        place,
                        12.5,
                        device,
                        account,
                        ui.id().with("bar-account"),
                    );
                }
                Some(BarLead::From(icon, name)) => from(ui, place, icon, name),
                _ => {}
            }
        }
        (leaves, inner)
    }

    fn task(&self, ui: &Ui, place: Rect, status: TaskStatus, detail: &str) {
        let ink = palette(ui.visuals()).ink;
        let room = (place.width() - 27.).max(1.);
        let title = Passage::clamped(ui, self.title, semibold(TITLE), ink, LINE, room, 1);
        let state = Some((status.summary(), status.color(ui)));
        let below = caption(ui, state, Some(detail), room);
        let top = place.center().y - (title.height() + below.height()) / 2.;
        let start = pos2(place.left() + 27., top);
        status.paint(ui, pos2(place.left() + 9., top + LINE / 2.), 18.);
        let under = start + vec2(0., title.height());
        title.show(ui, start, ui.id().with("bar-title"));
        below.show(ui, under, ui.id().with("bar-state"));
    }
}

/// The line under the header of a page. Every page has it.
pub(in crate::ui) fn underline(ui: &Ui, bar: Rect) {
    let line = rule(palette(ui.visuals()));
    ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, line);
}

/// Where the page came from.
fn from(ui: &Ui, place: Rect, icon: Icon, name: &str) {
    let muted = palette(ui.visuals()).muted;
    let mark = Rect::from_center_size(place.left_center() + vec2(7.5, 0.), Vec2::splat(15.));
    icon.paint(ui, mark, muted);
    let room = (place.width() - 22.).max(1.);
    let words = Passage::clamped(ui, name, FontId::proportional(12.5), muted, 18., room, 1);
    let start = pos2(place.left() + 22., place.center().y - words.height() / 2.);
    words.show(ui, start, ui.id().with("bar-from"));
}

/// Leads to the list. Its words give way first.
fn back(ui: &mut Ui, place: Rect, title: &str) -> Response {
    let font = semibold(13.);
    let ink = palette(ui.visuals()).ink;
    let words = Passage::clamped(ui, title, font, ink, 18.2, (place.width() - 30.).max(1.), 1);
    let size = vec2(words.width() + 30., 38.);
    let corner = pos2(place.left() - 4., place.center().y - size.y / 2.);
    let rect = Rect::from_min_size(corner, size);
    let response = ui.interact(rect, ui.id().with("back-to-tasks"), Sense::click());
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), "Back to Tasks"));
    surface(ui, rect, &response);
    let icon = Rect::from_center_size(rect.left_center() + vec2(12.5, 0.), Vec2::splat(17.));
    Icon::Left.paint(ui, icon, ink);
    let top = rect.center().y - words.height() / 2.;
    words.paint(ui, pos2(rect.left() + 26., top));
    response
}

pub(super) fn surface(ui: &Ui, rect: Rect, response: &Response) {
    let colors = palette(ui.visuals());
    if response.hovered() {
        ui.painter().rect_filled(rect, 8, soft(colors));
    }
    if response.has_focus() {
        let ring = Stroke::new(1_f32, colors.accent);
        ui.painter().rect_stroke(rect, 8, ring, StrokeKind::Inside);
    }
}
