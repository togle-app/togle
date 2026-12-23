//! One calendar strip and event row for desktop and the paired phone.
//! The host chooses the timezone. Clients filter the dates they receive
//! without interpreting them in a second, possibly different, timezone.
use super::{Density, agent_row::single_line};
use crate::theme;
pub use chrono::NaiveDate;
use chrono::{DateTime, Datelike, Days, Utc};
use egui::{
    self, Align, Align2, FontId, Layout, Response, RichText, Sense, Stroke, Ui, WidgetInfo,
    WidgetType, pos2, vec2,
};
use std::collections::BTreeSet;
use std::time::SystemTime;

pub fn utc_today() -> NaiveDate {
    DateTime::<Utc>::from(SystemTime::now()).date_naive()
}

#[derive(Default, Debug, Clone, Copy)]
pub struct AgendaDates {
    pub week: Option<NaiveDate>,
    pub day: Option<NaiveDate>,
}

impl AgendaDates {
    pub fn includes(&self, date: Option<NaiveDate>) -> bool {
        if let Some(day) = self.day {
            date == Some(day)
        } else {
            self.week.is_none_or(|week| {
                date.is_some_and(|date| (0..7).contains(&(date - week).num_days()))
            })
        }
    }
    fn monday(&self, today: NaiveDate) -> NaiveDate {
        self.week.unwrap_or_else(|| {
            let anchor = self.day.unwrap_or(today);
            anchor
                .checked_sub_days(Days::new(anchor.weekday().num_days_from_monday().into()))
                .unwrap_or(anchor)
        })
    }
    fn navigate(&mut self, today: NaiveDate, forward: bool) {
        let week = self.monday(today);
        let step = Days::new(7);
        let target = if forward {
            week.checked_add_days(step)
        } else {
            week.checked_sub_days(step)
        };
        if let Some(target) = target {
            self.week = Some(target);
            self.day = None;
        }
    }

    pub fn show_week(
        &mut self,
        ui: &mut Ui,
        density: Density,
        today: NaiveDate,
        marked: &BTreeSet<NaiveDate>,
    ) {
        let touch = density == Density::Touch;
        let side = if touch { 42. } else { 30. };
        let colors = theme::palette(ui.visuals());
        let header = self.day.or(self.week).unwrap_or(today);
        ui.horizontal(|ui| {
            ui.set_min_height(side);
            ui.spacing_mut().item_spacing.x = 1.;
            let title_width = (ui.available_width() - side * 2. - 62.).max(1.);
            let month = if title_width < 118. { "%b %Y" } else { "%B %Y" };
            ui.add_sized(
                [title_width, side],
                egui::Label::new(
                    RichText::new(header.format(month).to_string()).font(theme::semibold(14.)),
                )
                .truncate()
                .halign(Align::Min),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if arrow(ui, side, true).clicked() {
                    self.navigate(today, true);
                }
                if arrow(ui, side, false).clicked() {
                    self.navigate(today, false);
                }
                let active = self.day == Some(today);
                let (rect, button) = ui.allocate_exact_size(vec2(54., side), Sense::click());
                button.widget_info(|| {
                    WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), active, "Today")
                });
                let shape =
                    egui::Rect::from_center_size(rect.center(), vec2(rect.width() - 2., 27.));
                ui.painter().rect(
                    shape,
                    8.,
                    if active || button.hovered() {
                        colors.accent_soft
                    } else {
                        colors.surface
                    },
                    Stroke::new(
                        1.0_f32,
                        if button.has_focus() {
                            colors.accent
                        } else {
                            colors.line
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "Today",
                    theme::semibold(12.),
                    if active { colors.accent } else { colors.ink },
                );
                if button.clicked() {
                    self.week = None;
                    self.day = (!active).then_some(today);
                }
            });
        });
        let week = self.monday(today);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            let width = (ui.available_width() / 7.).floor().max(1.);
            for offset in 0..7 {
                let Some(date) = week.checked_add_days(Days::new(offset)) else {
                    continue;
                };
                let selected = self.day == Some(date);
                if day_button(
                    ui,
                    date,
                    width,
                    selected,
                    self.day.is_none() && date == today,
                    marked.contains(&date),
                    touch,
                )
                .clicked()
                {
                    self.day = (!selected).then_some(date);
                }
            }
        });
        if (self.day.is_some() || self.week.is_some()) && ui.link("All dates").clicked() {
            *self = Self::default();
        }
        ui.add_space(3.);
        ui.separator();
    }
}

fn arrow(ui: &mut Ui, side: f32, forward: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    let name = if forward {
        "Next week"
    } else {
        "Previous week"
    };
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
    let colors = theme::palette(ui.visuals());
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect.shrink(3.), 8., colors.accent_soft);
    }
    let d = if forward { 2.5 } else { -2.5 };
    let center = rect.center();
    ui.painter().add(egui::Shape::line(
        vec![
            center + vec2(-d, -5.),
            center + vec2(d, 0.),
            center + vec2(-d, 5.),
        ],
        Stroke::new(1.6_f32, colors.muted),
    ));
    response.on_hover_text(name)
}

fn day_button(
    ui: &mut Ui,
    date: NaiveDate,
    width: f32,
    selected: bool,
    today: bool,
    marked: bool,
    touch: bool,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, if touch { 69. } else { 58. }), Sense::click());
    let mut name = date.format("%A, %B %-d").to_string();
    if marked {
        name.push_str(", has meetings");
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, &name));
    let colors = theme::palette(ui.visuals());
    let painter = ui.painter();
    let center = pos2(rect.center().x, rect.top() + if touch { 39. } else { 32. });
    let radius = (width * 0.45).min(if touch { 17. } else { 14. });
    if selected || today || response.hovered() {
        painter.circle_filled(
            center,
            radius,
            if selected || today {
                colors.accent
            } else {
                colors.raised
            },
        );
    }
    if response.has_focus() {
        painter.circle_stroke(center, radius + 1.5, Stroke::new(1.0_f32, colors.accent));
    }
    painter.text(
        pos2(center.x, rect.top() + 9.),
        Align2::CENTER_CENTER,
        ["M", "T", "W", "T", "F", "S", "S"][date.weekday().num_days_from_monday() as usize],
        FontId::proportional(11.),
        colors.muted,
    );
    painter.text(
        center,
        Align2::CENTER_CENTER,
        date.day().to_string(),
        theme::semibold(if touch { 14. } else { 13. }),
        if selected || today {
            egui::Color32::WHITE
        } else {
            colors.ink
        },
    );
    if marked {
        painter.circle_filled(pos2(center.x, rect.bottom() - 6.), 2., colors.accent);
    }
    response.on_hover_text(name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MeetingGroup {
    Today,
    Tomorrow,
    Upcoming,
    Recent,
    Unscheduled,
}

impl MeetingGroup {
    pub fn new(date: Option<NaiveDate>, today: NaiveDate) -> Self {
        match date {
            None => Self::Unscheduled,
            Some(date) if date < today => Self::Recent,
            Some(date) if date == today => Self::Today,
            Some(date) if Some(date) == today.succ_opt() => Self::Tomorrow,
            Some(_) => Self::Upcoming,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "TODAY",
            Self::Tomorrow => "TOMORROW",
            Self::Upcoming => "UPCOMING",
            Self::Recent => "RECENT",
            Self::Unscheduled => "UNSCHEDULED",
        }
    }
}

pub fn scope_color(colors: &theme::Palette, source: Option<u64>) -> egui::Color32 {
    source.map_or(colors.muted, |id| {
        [colors.accent, colors.ok, colors.wait, colors.danger][(id.saturating_sub(1) % 4) as usize]
    })
}

pub struct MeetingRow<'a> {
    pub title: &'a str,
    pub summary: &'a str,
    pub time: &'a str,
    pub source: Option<u64>,
}

impl MeetingRow<'_> {
    pub fn show(&self, ui: &mut Ui, density: Density, selected: bool) -> Response {
        let touch = density == Density::Touch;
        let height = if touch { 64. } else { 54. };
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let name = format!("{}, {} {}", self.title, self.summary, self.time);
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, &name)
        });
        let colors = theme::palette(ui.visuals());
        let painter = ui.painter().with_clip_rect(rect);
        if selected || response.hovered() {
            painter.rect_filled(
                rect,
                10.,
                if selected {
                    colors.accent_soft
                } else {
                    colors.raised
                },
            );
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                10.,
                Stroke::new(1.0_f32, colors.accent),
                egui::StrokeKind::Inside,
            );
        }
        let x = rect.left() + if touch { 4. } else { 9. };
        let y = rect.top() + height * 0.33;
        painter.rect_filled(
            egui::Rect::from_min_max(
                pos2(x, rect.top() + height * 0.20),
                pos2(x + 3., rect.bottom() - height * 0.20),
            ),
            1.5,
            scope_color(colors, self.source),
        );
        let font = FontId::proportional(if touch { 12. } else { 11. });
        let ink = if selected {
            colors.accent
        } else {
            colors.muted
        };
        let time_width = painter
            .layout_no_wrap(self.time.to_owned(), font.clone(), ink)
            .size()
            .x
            .min(rect.width() * 0.39);
        let end = rect.right() - 8.;
        let time_x = end - time_width;
        single_line(ui, pos2(time_x, y), time_width + 1., self.time, font, ink);
        let x = x + 13.;
        single_line(
            ui,
            pos2(x, y),
            time_x - x - 6.,
            self.title,
            theme::semibold(if touch { 15. } else { 13. }),
            colors.ink,
        );
        single_line(
            ui,
            pos2(x, rect.top() + height * 0.69),
            end - x,
            self.summary,
            FontId::proportional(12.),
            colors.muted,
        );
        response.on_hover_text(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks_and_days_filter_across_a_year_boundary() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let tomorrow = today.succ_opt().unwrap();
        let mut dates = AgendaDates::default();
        assert!(dates.includes(None));
        assert!(dates.includes(Some(tomorrow)));
        dates.navigate(today, true);
        let first = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
        assert_eq!(dates.week, Some(first));
        assert!(!dates.includes(Some(tomorrow)));
        assert!(dates.includes(Some(first + Days::new(6))));
        assert!(!dates.includes(Some(first + Days::new(7))));
        dates.navigate(today, false);
        assert!(dates.includes(Some(tomorrow)));
        dates.day = Some(tomorrow);
        assert!(!dates.includes(Some(today)));
        assert!(dates.includes(Some(tomorrow)));
        assert_eq!(
            MeetingGroup::new(Some(tomorrow), today),
            MeetingGroup::Tomorrow
        );
    }

    #[test]
    fn long_meeting_titles_and_week_controls_fit_compact_windows() {
        for density in [Density::Desktop, Density::Touch] {
            let ctx = egui::Context::default();
            crate::theme::register_fonts(&ctx);
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(280., 400.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let end = ui.max_rect().right();
                        let mut dates = AgendaDates::default();
                        dates.show_week(
                            ui,
                            density,
                            NaiveDate::from_ymd_opt(2026, 9, 25).unwrap(),
                            &BTreeSet::new(),
                        );
                        let row = MeetingRow {
                            title: &"Design ".repeat(90),
                            summary: &"Calendar ".repeat(40),
                            time: "11:55 PM",
                            source: Some(1),
                        }
                        .show(ui, density, false);
                        assert!(row.rect.right() <= end + 1.);
                        assert!(ui.min_rect().right() <= end + 1.);
                    });
                },
            );
        }
    }
}
