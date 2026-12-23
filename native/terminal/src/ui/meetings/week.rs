//! The week over the list of meetings, and the month that opens from it.
use super::parts::{Sign, at, choice, press, ring, shade};
use crate::{
    theme::{palette, semibold},
    ui::{
        Density, Icon, ToolbarIcon,
        lines::Passage,
        page::{Compact, Face},
        show_menu,
    },
};
use chrono::{Datelike, Days, Months, NaiveDate};
use egui::{
    Align, Align2, FontId, Id, Key, Layout, Modifiers, Popup, PopupCloseBehavior, Rect, Response,
    Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use togle_session::planner::agenda::week;

const LETTERS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];

/// The week around the chosen day. Every way to another date is here.
pub struct WeekStrip<'a> {
    pub day: NaiveDate,
    pub today: NaiveDate,
    /// Whether something is planned on a day.
    pub busy: &'a dyn Fn(NaiveDate) -> bool,
}

impl WeekStrip<'_> {
    /// Returns the day that someone chose.
    pub fn show(self, ui: &mut Ui) -> Option<NaiveDate> {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let moved = self.month_row(ui);
            ui.add_space(9.);
            moved.or(self.days(ui))
        })
        .inner
    }

    fn month_row(&self, ui: &mut Ui) -> Option<NaiveDate> {
        let mut chosen = None;
        let size = vec2(ui.available_width(), 31.);
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let row_layout = Layout::right_to_left(Align::Center);
        let mut end = ui.new_child(UiBuilder::new().max_rect(row).layout(row_layout));
        end.spacing_mut().item_spacing.x = 1.;
        for (icon, label, days) in [
            (ToolbarIcon::Next, "Next week", 7),
            (ToolbarIcon::Previous, "Previous week", -7),
        ] {
            let button = icon.show(&mut end, Density::Desktop, false, label);
            if button.clicked() {
                chosen = Some(moved(self.day, days));
            }
        }
        end.add_space(3.);
        let today = Face::compact(&end, "Today", Compact::Plain);
        if today.show(&mut end, true).clicked() {
            chosen = Some(self.today);
        }
        let room = Rect::from_min_max(row.min, pos2(end.min_rect().left() - 4., row.max.y));
        let button = month_button(ui, room, self.day);
        chosen.or_else(|| month_popup(&button, self.day, self.today))
    }

    fn days(&self, ui: &mut Ui) -> Option<NaiveDate> {
        let colors = palette(ui.visuals());
        let size = vec2(ui.available_width(), 60.);
        let (row, response) = ui.allocate_exact_size(size, Sense::hover());
        let width = row.width() / 7.;
        let mut chosen = None;
        for (index, day) in week(self.day).into_iter().enumerate() {
            let left = row.left() + width * index as f32;
            let cell = Rect::from_min_size(pos2(left, row.top()), vec2(width, size.y));
            let title = day.format("%A, %B %-d").to_string();
            let id = response.id.with(day);
            let press = choice(ui, cell, id, &title, day == self.day).on_hover_text(&title);
            let painter = ui.painter();
            let letter = pos2(cell.center().x, cell.top() + 7.7);
            let small = FontId::proportional(11.);
            painter.text(
                letter,
                Align2::CENTER_CENTER,
                LETTERS[index],
                small,
                colors.muted,
            );
            let center = pos2(cell.center().x, cell.top() + 35.4);
            let (fill, ink, font) = if day == self.day {
                (Some(colors.accent), colors.surface, semibold(13.))
            } else if day == self.today {
                (Some(colors.accent_soft), colors.accent, semibold(13.))
            } else {
                let fill = press.hovered().then_some(colors.bg);
                (fill, colors.ink, FontId::proportional(13.))
            };
            if let Some(fill) = fill {
                painter.circle_filled(center, 15., fill);
            }
            if press.has_focus() {
                let line = Stroke::new(1.5_f32, colors.accent);
                painter.circle_stroke(center, 16.5, line);
            }
            let number = day.day().to_string();
            painter.text(center, Align2::CENTER_CENTER, number, font, ink);
            if (self.busy)(day) {
                let dot = pos2(center.x, cell.bottom() - 2.);
                painter.circle_filled(dot, 2., colors.accent);
            }
            if press.clicked() {
                chosen = Some(day);
            }
        }
        chosen
    }
}

fn moved(day: NaiveDate, days: i64) -> NaiveDate {
    let step = Days::new(days.unsigned_abs());
    let next = if days < 0 {
        day.checked_sub_days(step)
    } else {
        day.checked_add_days(step)
    };
    next.unwrap_or(day)
}

fn month_button(ui: &mut Ui, room: Rect, day: NaiveDate) -> Response {
    let colors = palette(ui.visuals());
    let text = day.format("%B %Y").to_string();
    let least = (room.width() - 27.).max(1.);
    let words = Passage::clamped(ui, text, semibold(14.), colors.ink, 20.3, least, 1);
    let size = vec2(words.width() + 27., 30.);
    let place = Rect::from_min_size(pos2(room.left(), room.center().y - 15.), size);
    let id = ui.id().with("month");
    let button = press(ui, place, id, "Go to date");
    if button.hovered() {
        ui.painter().rect_filled(place, 7, shade(colors, 0.06));
    }
    ring(ui, place, 7, &button);
    let arrow = place.left_center() + vec2(5. + words.width() + 4. + 6.5, 0.);
    Sign::Icon(Icon::Down).paint(ui, arrow, 13., colors.muted);
    words.paint(ui, place.min + vec2(5., 4.8));
    button
}

/// The month under a button that names a date.
pub(super) fn month_popup(
    button: &Response,
    day: NaiveDate,
    today: NaiveDate,
) -> Option<NaiveDate> {
    let state = button.id.with("month-cursor");
    let popup = Popup::menu(button)
        .gap(4.)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let shown = show_menu(popup, button, |ui| {
        let cursor = ui.data(|data| data.get_temp::<NaiveDate>(state));
        let mut month = Month {
            day,
            today,
            cursor: cursor.unwrap_or(day),
        };
        let chosen = month.show(ui);
        ui.data_mut(|data| data.insert_temp(state, month.cursor));
        if chosen.is_some() {
            ui.close();
        }
        chosen
    });
    if shown.is_none() || shown.is_some_and(|chosen| chosen.is_some()) {
        // The next time it opens at the chosen day again.
        button.ctx.data_mut(|data| data.remove::<NaiveDate>(state));
    }
    shown.flatten()
}

/// Six weeks around the month of the cursor.
struct Month {
    day: NaiveDate,
    today: NaiveDate,
    /// Where the arrow keys are.
    cursor: NaiveDate,
}

const CELL: egui::Vec2 = vec2(33., 31.);

impl Month {
    fn show(&mut self, ui: &mut Ui) -> Option<NaiveDate> {
        let colors = palette(ui.visuals());
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let mut chosen = self.keys(ui);
        let width = CELL.x * 7.;
        ui.set_min_width(width);
        let (head, _) = ui.allocate_exact_size(vec2(width, 32.), Sense::hover());
        let title = self.cursor.format("%B %Y").to_string();
        let words = Passage::new(ui, title, semibold(13.), colors.ink, 18.2, f32::INFINITY);
        words.show(ui, head.min + vec2(9., 6.9), ui.id().with("month-title"));
        let side = vec2(30., 30.);
        for (icon, label, right, months) in [
            (ToolbarIcon::Next, "Next month", 0., 1),
            (ToolbarIcon::Previous, "Previous month", 31., -1),
        ] {
            let corner = pos2(head.right() - right - side.x, head.top() + 1.);
            let place = Rect::from_min_size(corner, side);
            let button = at(ui, place, |ui| {
                icon.show(ui, Density::Desktop, false, label)
            });
            if button.clicked() {
                self.cursor = later(self.cursor, months);
            }
        }
        let (row, _) = ui.allocate_exact_size(vec2(width, 22.), Sense::hover());
        for (index, letter) in LETTERS.into_iter().enumerate() {
            let center = pos2(row.left() + CELL.x * (index as f32 + 0.5), row.center().y);
            let font = FontId::proportional(11.);
            ui.painter()
                .text(center, Align2::CENTER_CENTER, letter, font, colors.muted);
        }
        let first = self.cursor.with_day(1).unwrap_or(self.cursor);
        let start = week(first)[0];
        let (grid, response) = ui.allocate_exact_size(vec2(width, CELL.y * 6.), Sense::hover());
        for index in 0..42_u64 {
            let Some(day) = start.checked_add_days(Days::new(index)) else {
                continue;
            };
            let corner = grid.min + vec2(CELL.x * (index % 7) as f32, CELL.y * (index / 7) as f32);
            let cell = Rect::from_min_size(corner, CELL);
            if self.cell(ui, cell, response.id.with(day), day).clicked() {
                chosen = Some(day);
            }
        }
        chosen
    }

    fn cell(&self, ui: &Ui, cell: Rect, id: Id, day: NaiveDate) -> Response {
        let colors = palette(ui.visuals());
        let title = day.format("%A, %B %-d, %Y").to_string();
        let press = choice(ui, cell, id, &title, day == self.day);
        let inside = day.month() == self.cursor.month();
        let (fill, ink, font) = if day == self.day {
            (Some(colors.accent), colors.surface, semibold(13.))
        } else if day == self.today {
            (Some(colors.accent_soft), colors.accent, semibold(13.))
        } else {
            let ink = if inside { colors.ink } else { colors.muted };
            let fill = press.hovered().then_some(colors.bg);
            (fill, ink, FontId::proportional(13.))
        };
        let center = cell.center();
        if let Some(fill) = fill {
            ui.painter().circle_filled(center, 14.5, fill);
        }
        if day == self.cursor && day != self.day {
            let line = Stroke::new(1_f32, colors.muted);
            ui.painter().circle_stroke(center, 14.5, line);
        }
        let number = day.day().to_string();
        ui.painter()
            .text(center, Align2::CENTER_CENTER, number, font, ink);
        press
    }

    /// The arrows move through the days, Page Up and Page Down through the months, and Enter takes the day.
    fn keys(&mut self, ui: &mut Ui) -> Option<NaiveDate> {
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        for (key, days) in [
            (Key::ArrowLeft, -1),
            (Key::ArrowRight, 1),
            (Key::ArrowUp, -7),
            (Key::ArrowDown, 7),
        ] {
            if pressed(key) {
                self.cursor = moved(self.cursor, days);
            }
        }
        for (key, months) in [(Key::PageUp, -1), (Key::PageDown, 1)] {
            if pressed(key) {
                self.cursor = later(self.cursor, months);
            }
        }
        // The button that opened the month still has the focus. Its own Enter would close it again.
        (self.cursor != self.day && pressed(Key::Enter)).then_some(self.cursor)
    }
}

fn later(day: NaiveDate, months: i32) -> NaiveDate {
    let step = Months::new(months.unsigned_abs());
    let next = if months < 0 {
        day.checked_sub_months(step)
    } else {
        day.checked_add_months(step)
    };
    next.unwrap_or(day)
}
