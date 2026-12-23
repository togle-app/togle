//! Inbox rows for the desktop list and the phone. The caller supplies
//! the exact action target and controls access to the private conversation.
use crate::ui::glyph::Glyph;
use crate::{
    theme,
    ui::{Density, Icon, compact_count, lines},
};
use chrono::{DateTime, Days, Local, NaiveDate, NaiveDateTime};
use chrono_tz::Tz;
use egui::text::{LayoutJob, TextFormat};
use togle_session::{InboxAccess, Service};

/// A click can span a report refresh. Bind both ends to the same target.
pub fn access_id(device: &str, access: &InboxAccess) -> egui::Id {
    let target = access.target;
    egui::Id::new((
        device,
        &access.grant,
        target.job,
        target.version,
        target
            .update
            .map(|u| (u.job, u.checked_at, u.published_run, u.index, u.version)),
    ))
}

/// A moment on the viewer's clock. The desktop supplies its configured zone.
/// The phone uses its own.
#[derive(Clone, Copy)]
pub struct LocalTime {
    at: NaiveDateTime,
    today: Option<NaiveDate>,
}

pub fn local_time(at: i64, zone: Option<Tz>) -> Option<LocalTime> {
    let read = |at: DateTime<chrono::Utc>| {
        let at = match zone {
            Some(zone) => at.with_timezone(&zone).fixed_offset(),
            None => at.with_timezone(&Local).fixed_offset(),
        };
        at.naive_utc().checked_add_offset(*at.offset())
    };
    Some(LocalTime {
        at: read(DateTime::from_timestamp(at, 0)?)?,
        today: read(chrono::Utc::now()).map(|now| now.date()),
    })
}

impl LocalTime {
    pub fn time(self) -> String {
        self.at.format("%-I:%M %p").to_string()
    }

    /// Today, Yesterday or the date.
    pub fn day(self) -> String {
        let day = self.at.date();
        if self.today == Some(day) {
            "Today".into()
        } else if self
            .today
            .and_then(|today| today.checked_sub_days(Days::new(1)))
            == Some(day)
        {
            "Yesterday".into()
        } else {
            day.format("%b %-d").to_string()
        }
    }

    /// Leaves out the date for something that happened today.
    pub fn short(self) -> String {
        if self.today == Some(self.at.date()) {
            self.time()
        } else {
            self.at.format("%b %-d at %-I:%M %p").to_string()
        }
    }
}

/// Section names are set in capitals. Screen readers get the plain words.
pub fn section_label(ui: &mut egui::Ui, density: Density, title: &str) {
    headings(ui, density, &[title]);
}

fn headings(ui: &mut egui::Ui, density: Density, titles: &[&str]) {
    let desktop = density == Density::Desktop;
    let size = if desktop { 11.0 } else { 12.0 };
    let format = TextFormat {
        extra_letter_spacing: size * 0.07,
        ..TextFormat::simple(theme::semibold(size), theme::palette(ui.visuals()).muted)
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.add_space(if desktop { 7.0 } else { 0.0 });
        for (index, title) in titles.iter().enumerate() {
            if index > 0 {
                ui.label(LayoutJob::single_section("·".into(), format.clone()));
            }
            let label = ui.label(LayoutJob::single_section(
                title.to_uppercase(),
                format.clone(),
            ));
            #[cfg(feature = "terminal-accessibility")]
            ui.ctx().accesskit_node_builder(label.id, |node| {
                node.set_role(egui::accesskit::Role::Heading);
                node.set_label(*title);
                node.set_value(*title);
            });
            let _ = label;
        }
    });
    ui.add_space(if desktop { 5.0 } else { 4.0 });
}

#[derive(Default)]
pub struct Sections {
    section: Option<&'static str>,
    day: Option<NaiveDate>,
}

impl Sections {
    /// The desktop supplies its configured zone. The phone uses its local clock.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        handled: bool,
        urgent: bool,
        checked_at: Option<i64>,
        zone: Option<Tz>,
    ) -> Option<String> {
        let density = if zone.is_some() {
            Density::Desktop
        } else {
            Density::Touch
        };
        let section = if handled {
            "Handled"
        } else if urgent {
            "Urgent"
        } else {
            "Updates"
        };
        let at = checked_at.and_then(|at| local_time(at, zone));
        let day = at.map(|at| at.at.date());
        let next = self.section != Some(section);
        if next || self.day != day {
            let date = at.map_or_else(|| "Time unknown".into(), LocalTime::day);
            ui.add_space(if self.section.is_some() { 14.0 } else { 6.0 });
            if next {
                headings(ui, density, &[section, &date]);
            } else {
                headings(ui, density, &[&date]);
            }
            self.section = Some(section);
            self.day = day;
        }
        at.map(LocalTime::time)
    }
}

pub fn inbox_rule(ui: &mut egui::Ui) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    let line = theme::palette(ui.visuals()).line;
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        egui::Stroke::new(1.0_f32, line),
    );
}

fn inbox_row_response(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    response: &egui::Response,
    selected: bool,
) {
    let colors = theme::palette(ui.visuals());
    if selected || response.hovered() {
        ui.painter().rect_filled(
            rect,
            8,
            if selected {
                colors.accent_soft
            } else {
                colors.raised
            },
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            8,
            egui::Stroke::new(1.0_f32, colors.accent),
            egui::StrokeKind::Inside,
        );
    }
}

pub fn source_row(
    ui: &mut egui::Ui,
    density: Density,
    title: &str,
    service: Option<Service>,
    count: usize,
    selected: bool,
) -> egui::Response {
    let touch = density == Density::Touch;
    let colors = theme::palette(ui.visuals());
    let trailing = if count > 0 { 33.0 } else { 6.0 };
    let size = if touch { 15.0 } else { 13.0 };
    let (name, profile) = title.split_at(title.find(" · ").unwrap_or(title.len()));
    let mut job = LayoutJob::default();
    let ink = if selected && !touch {
        colors.accent
    } else {
        colors.ink
    };
    job.append(name, 0., TextFormat::simple(theme::semibold(size), ink));
    job.append(
        profile,
        0.,
        TextFormat::simple(egui::FontId::proportional(size), colors.muted),
    );
    job.wrap.max_width = (ui.available_width() - 44.0 - trailing).max(1.0);
    let label = ui.painter().layout_job(job);
    let height = (label.size().y + 12.0).max(if touch { 44.0 } else { 38.0 });
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            selected,
            match count {
                0 => title.to_owned(),
                1 => format!("{title}, 1 update"),
                _ => format!("{title}, {count} updates"),
            },
        )
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    inbox_row_response(ui, rect, &response, selected);
    let badge = egui::Rect::from_center_size(
        egui::pos2(
            rect.left() + if touch { 14.0 } else { 20.0 },
            rect.center().y,
        ),
        egui::Vec2::splat(26.0),
    );
    if let Some(service) = service {
        service_mark(ui, badge, service, title)
    } else {
        ui.painter()
            .circle_filled(badge.center(), 5.0, colors.accent);
    }
    let painter = ui.painter_at(rect);
    if count > 0 {
        let pill = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 16.0, rect.center().y),
            egui::vec2(23.0, 18.0),
        );
        painter.rect_filled(pill, 9, colors.bg);
        painter.text(
            pill.center(),
            egui::Align2::CENTER_CENTER,
            compact_count(count),
            theme::semibold(11.0),
            colors.muted,
        );
    }
    painter.galley(
        egui::pos2(badge.right() + 10.0, rect.center().y - label.size().y / 2.),
        label,
        colors.ink,
    );
    response
}

/// The service's icon on its own tint, as in inbox.css. A connection called
/// Personal is green, so it is not taken for the work account.
pub fn service_mark(ui: &egui::Ui, rect: egui::Rect, service: Service, title: &str) {
    use egui::Color32;
    let colors = theme::palette(ui.visuals());
    let mix = |base: Color32, color: Color32, part: f32| base.lerp_to_gamma(color, part);
    let personal = title.split(" · ").nth(1) == Some("Personal");
    let (ink, fill) = match service {
        _ if personal => (colors.ok, colors.ok_soft),
        Service::Github => (colors.ink, colors.raised),
        Service::Slack => (
            mix(colors.ink, Color32::from_rgb(0xbc, 0x5b, 0xef), 0.70),
            mix(colors.surface, Color32::from_rgb(0xbd, 0x64, 0xec), 0.15),
        ),
        Service::Jira => (
            mix(colors.ink, Color32::from_rgb(0x3d, 0x92, 0xfa), 0.72),
            mix(colors.surface, Color32::from_rgb(0x45, 0x9a, 0xff), 0.15),
        ),
        _ => (colors.accent, colors.accent_soft),
    };
    ui.painter().rect_filled(rect, rect.width() * 0.3, fill);
    let glyph = egui::Rect::from_center_size(rect.center(), rect.size() * 0.65);
    match service {
        Service::Slack => Icon::Slack.paint(ui, glyph, ink),
        Service::Jira => Icon::Jira.paint(ui, glyph, ink),
        Service::Github => Glyph::Branch.paint(ui.painter(), glyph, ink),
        Service::Calendar => Icon::Calendar.paint(ui, glyph, ink),
        _ => Icon::Email.paint(ui, glyph, ink),
    }
}

pub struct UpdateRow<'a> {
    pub source: &'a str,
    pub title: &'a str,
    pub handled: bool,
    pub urgent: bool,
    pub time: Option<&'a str>,
}

impl UpdateRow<'_> {
    pub fn desktop(&self, ui: &mut egui::Ui, selected: bool) -> egui::Response {
        self.show(ui, selected, None, true)
    }
    /// Summary-only reports have no private action. The next step remains
    /// visible on the list even when the user cannot open a conversation.
    pub fn touch(&self, ui: &mut egui::Ui, next: &str, can_open: bool) -> egui::Response {
        self.show(ui, false, Some(next), can_open)
    }
    fn show(
        &self,
        ui: &mut egui::Ui,
        selected: bool,
        next: Option<&str>,
        can_open: bool,
    ) -> egui::Response {
        let touch = next.is_some();
        let chevron = touch && can_open;
        let colors = theme::palette(ui.visuals());
        let width = ui.available_width();
        // inbox.css insets the text by 22 and the right edge by 10.
        let (inset, pad) = if touch { (16., 4.) } else { (22., 10.) };
        let content = (width - inset - pad).max(1.);
        let quiet = if selected {
            colors.accent
        } else {
            colors.muted
        };
        let time = self.time.map(|time| {
            ui.painter().layout_no_wrap(
                time.into(),
                egui::FontId::proportional(if touch { 12.0 } else { 11.0 }),
                quiet,
            )
        });
        let time_span = time.as_ref().map_or(0., |t| t.size().x + 7.0);
        let meta = ui.painter().layout(
            self.source.into(),
            egui::FontId::proportional(12.0),
            quiet,
            (content - time_span).max(1.0),
        );
        let text_width = (content - if chevron { 20.0 } else { 0.0 }).max(1.);
        let size = if touch { 14.0 } else { 13.0 };
        let (title_font, title_ink) = if self.handled {
            (egui::FontId::proportional(size), colors.muted)
        } else {
            (theme::semibold(size), colors.ink)
        };
        let title = LayoutJob::single_section(
            self.title.into(),
            lines::format(title_font.clone(), title_ink, size * 1.4),
        );
        let title = ui.painter().layout_job(LayoutJob {
            wrap: egui::text::TextWrapping::wrap_at_width(text_width),
            ..title
        });
        let detail = next.filter(|s| !s.is_empty()).map(|s| {
            ui.painter().layout(
                s.into(),
                egui::FontId::proportional(13.0),
                colors.muted,
                text_width,
            )
        });
        let handled = self.handled.then(|| {
            ui.painter().layout_no_wrap(
                "Handled".into(),
                egui::FontId::proportional(11.0),
                colors.ok,
            )
        });
        let top = if touch { 8.0 } else { 10.0 };
        let heading = top + meta.size().y.max(time.as_ref().map_or(0., |t| t.size().y)) + 3.0;
        let lower = heading + title.size().y;
        let state = lower + detail.as_ref().map_or(0., |d| d.size().y + 2.);
        let height = (state + handled.as_ref().map_or(0., |h| h.size().y + 4.) + top)
            .max(if touch { 48. } else { 38. });
        let sense = if can_open {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), sense);
        response.widget_info(|| {
            if touch {
                let kind = if can_open {
                    egui::WidgetType::Button
                } else {
                    egui::WidgetType::Label
                };
                egui::WidgetInfo::labeled(kind, ui.is_enabled(), self.title)
            } else {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Button,
                    ui.is_enabled(),
                    selected,
                    format!(
                        "{}: {}, {}",
                        self.source,
                        self.title,
                        if self.handled { "handled" } else { "open" }
                    ),
                )
            }
        });
        #[cfg(feature = "terminal-accessibility")]
        if touch {
            let description = [
                Some(self.source),
                self.time,
                next,
                can_open.then_some("Open conversation"),
            ]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(description.as_str())
            });
        }
        if !ui.is_rect_visible(rect) {
            return response;
        }
        if can_open {
            inbox_row_response(ui, rect, &response, selected);
        }
        let painter = ui.painter_at(rect);
        if !self.handled {
            let dot = if self.urgent {
                colors.wait
            } else {
                colors.accent
            };
            let center = egui::vec2(if touch { 5. } else { 11. }, top + meta.size().y / 2.);
            painter.circle_filled(rect.left_top() + center, 3., dot);
        }
        let line = |y| rect.left_top() + egui::vec2(inset, y);
        if let Some(time) = time {
            painter.galley(
                rect.right_top() + egui::vec2(-pad - time.size().x, top + 0.5),
                time,
                colors.muted,
            );
        }
        painter.galley(line(top), meta, colors.muted);
        let title = lines::settle(ui, line(heading), title, &title_font);
        painter.galley(line(heading), title, colors.ink);
        if let Some(detail) = detail {
            painter.galley(line(lower + 2.), detail, colors.muted);
        }
        if let Some(handled) = handled {
            let at = line(state + 4.);
            let mark = egui::Rect::from_center_size(
                at + egui::vec2(6., handled.size().y / 2.),
                egui::Vec2::splat(12.),
            );
            Icon::Check.paint(ui, mark, colors.ok);
            painter.galley(at + egui::vec2(16., 0.), handled, colors.ok);
        }
        if chevron {
            let center = egui::pos2(
                rect.right() - pad - 6.,
                rect.top() + heading + (lower - heading) / 2.,
            );
            Icon::Right.paint(
                ui,
                egui::Rect::from_center_size(center, egui::Vec2::splat(15.)),
                colors.muted,
            );
        }
        response
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_sources_wrap_clear_of_time_and_badge_on_small_screens() {
        let source = "Email · Project correspondence · Very long computer name";
        let title = "Confirm a deadline for the next stage of the project";
        for density in [Density::Touch, Density::Desktop] {
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(255.0, 850.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let edge = ui.max_rect().right();
                        let source_row =
                            source_row(ui, density, source, Some(Service::Email), 24, false);
                        let update = UpdateRow {
                            source,
                            title,
                            handled: false,
                            urgent: true,
                            time: Some("11:59 PM"),
                        };
                        let item = match density {
                            Density::Touch => update.touch(ui, "Review the dates", true),
                            Density::Desktop => update.desktop(ui, false),
                        };
                        assert!(item.rect.top() >= source_row.rect.bottom());
                        assert!(item.rect.right() <= edge + 1.);
                        assert!(item.rect.height() >= 48.);
                        assert!(ui.min_rect().right() <= edge + 1.);
                        if density == Density::Touch {
                            let summary = update.touch(ui, "", false);
                            assert!(!summary.sense.senses_click());
                        }
                    });
                },
            );
            let bounds = |label: &str| {
                output
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(t.visual_bounding_rect())
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            let labels = bounds(source);
            assert!(labels[0].right() < bounds("9+")[0].left());
            assert!(labels[1].right() < bounds("11:59 PM")[0].left());
            assert!(labels[1].bottom() < bounds(title)[0].top());
        }
    }

    #[test]
    fn section_dates_use_the_viewers_clock_and_unknown_times_never_borrow_a_date() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut sections = Sections::default();
                let west = Some(chrono_tz::America::New_York);
                let date = NaiveDate::from_ymd_opt(1969, 12, 31);
                assert_eq!(
                    sections.show(ui, false, true, Some(0), west).as_deref(),
                    Some("7:00 PM")
                );
                assert_eq!(sections.day, date);
                assert_eq!(sections.section, Some("Urgent"));
                assert_eq!(sections.show(ui, false, true, None, west), None);
                assert_eq!(sections.day, None);
                assert_eq!(sections.show(ui, true, true, Some(i64::MAX), west), None);
                assert_eq!(sections.day, None);
                assert_eq!(sections.section, Some("Handled"));
                let local = DateTime::from_timestamp(15, 0)
                    .unwrap()
                    .with_timezone(&Local);
                assert_eq!(
                    sections.show(ui, false, false, Some(15), None),
                    Some(local.format("%-I:%M %p").to_string())
                );
                assert_eq!(sections.day, Some(local.date_naive()));
            });
        });
    }
}
