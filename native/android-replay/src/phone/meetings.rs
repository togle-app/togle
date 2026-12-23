//! Phone calendar navigation. Keep only selection and filters here. Meeting
//! content and permissions always come from the current host report.
use eframe::egui::{self, Align, Layout, RichText, Ui};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};
use togle_native_reach::ProjectEvent;
use togle_native_terminal::ui::group::{Calendar, CalendarKey, Event, EventKey};
use togle_native_terminal::{
    theme::{self, palette, semibold},
    ui::{
        self as components, Density, Icon, ToolbarIcon,
        agenda::{AgendaDates, MeetingGroup, MeetingRow, NaiveDate, scope_color, utc_today},
    },
};
use togle_session::group_reports::{Page, Preparation};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Effect {
    Setup(components::assistant::setup::Suggestion),
    Prepare(String, Preparation),
}

const TOUCH: Density = Density::Touch;

#[derive(Default)]
pub(super) struct Agenda {
    requested: Option<(Preparation, Instant)>,
    notice: Option<String>,
    dates: AgendaDates,
    search: bool,
    query: String,
    calendars: bool,
    hidden: BTreeSet<CalendarKey>,
    selected: Option<EventKey>,
}

fn name(event: &ProjectEvent) -> &str {
    event
        .source
        .strip_prefix("Calendar · ")
        .unwrap_or(&event.source)
}

fn subtitle(event: &ProjectEvent) -> String {
    let source = name(event);
    if event.preparation.is_some() {
        format!("{source} · Brief ready")
    } else if event.prepare.as_ref().is_some_and(|state| state.working) {
        format!("{source} · Preparing…")
    } else if let Some(minutes) = event.minutes.filter(|n| *n > 0) {
        format!("{source} · {minutes} min")
    } else if event.time.is_empty() {
        format!("{source} · {}", event.when)
    } else {
        source.to_owned()
    }
}

fn day(event: &ProjectEvent) -> Option<NaiveDate> {
    event.day.parse().ok()
}

impl Agenda {
    pub(super) fn clear_selection(&mut self) {
        self.selected = None;
        self.notice = None;
        self.requested = None;
    }

    pub(super) fn preparation_error(&mut self, error: String) {
        self.notice = Some(error);
    }

    #[cfg(target_os = "android")]
    pub(super) fn has_input(&self) -> bool {
        !self.query.is_empty() || self.requested.is_some()
    }

    fn rows<'a, 'b>(&self, report: &'a Calendar<'b>) -> Vec<&'a Event<'b>> {
        let query = self.query.trim().to_lowercase();
        report
            .items
            .iter()
            .filter(|row| {
                let event = &row.data;
                if row.calendar().is_some_and(|id| self.hidden.contains(&id)) {
                    return false;
                }
                if query.is_empty() {
                    return self.dates.includes(day(event));
                }
                [
                    event.title.as_str(),
                    event.source.as_str(),
                    event.when.as_str(),
                    row.host.name,
                ]
                .into_iter()
                .any(|value| value.to_lowercase().contains(&query))
                    || event
                        .preparation
                        .as_ref()
                        .is_some_and(|text| text.to_lowercase().contains(&query))
            })
            .collect()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        report: &Calendar<'_>,
        ready: bool,
        offer_setup: bool,
    ) -> Option<Effect> {
        egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(9, 10))
            .show(ui, |ui| {
                if let Some(selected) = &self.selected {
                    if let Some(row) = selected.resolve(report) {
                        return self
                            .detail(ui, &row.data, row.host.name, row.host.preparation, ready)
                            .map(|id| Effect::Prepare(row.host.id.to_owned(), id));
                    }
                    self.selected = None;
                    self.notice = None;
                }
                self.requested = None;
                let sources: BTreeMap<_, _> = report
                    .items
                    .iter()
                    .filter_map(|row| {
                        let label = if report.sources > 1 {
                            format!("{} · {}", name(&row.data), row.host.name)
                        } else {
                            name(&row.data).to_owned()
                        };
                        Some((row.calendar()?, label))
                    })
                    .collect();
                if self.calendars {
                    self.sources(ui, &sources);
                    return None;
                }
                self.agenda(ui, report, &sources, offer_setup)
                    .map(Effect::Setup)
            })
            .inner
    }

    fn heading(&mut self, ui: &mut Ui) -> bool {
        let mut focus = false;
        ui.horizontal(|ui| {
            ui.set_min_height(46.);
            ui.label(RichText::new("Meetings").font(theme::display(23.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                if ToolbarIcon::Calendar
                    .show(ui, TOUCH, false, "Manage calendars")
                    .clicked()
                {
                    self.calendars = true;
                }
                if ToolbarIcon::search(ui, TOUCH, self.search, "Search meetings").clicked() {
                    self.search = !self.search;
                    self.query.clear();
                    focus = self.search;
                }
            });
        });
        focus
    }

    fn agenda(
        &mut self,
        ui: &mut Ui,
        report: &Calendar<'_>,
        sources: &BTreeMap<CalendarKey, String>,
        offer_setup: bool,
    ) -> Option<components::assistant::setup::Suggestion> {
        let mut setup = None;
        let today = report.today.parse().unwrap_or_else(|_| utc_today());
        let colors = palette(ui.visuals());
        let focus = self.heading(ui);
        if self.search {
            let field = components::search_field(
                ui,
                TOUCH,
                egui::TextEdit::singleline(&mut self.query)
                    .id_salt("meeting-query")
                    .char_limit(256),
                "Meeting, calendar or brief",
            );
            if focus {
                field.request_focus();
            }
            ui.add_space(6.);
        } else if !report.today.is_empty() {
            let marked = report
                .items
                .iter()
                .filter(|row| !row.calendar().is_some_and(|id| self.hidden.contains(&id)))
                .filter_map(|row| day(&row.data))
                .collect();
            self.dates.show_week(ui, TOUCH, today, &marked);
        }
        let host_name = if report.sources == 1 {
            report
                .items
                .first()
                .map_or("Shared calendar", |row| row.host.name)
        } else {
            "All calendars"
        };
        let place = if report.timezone.is_empty() {
            host_name.into()
        } else {
            format!("{host_name} · {}", report.timezone)
        };
        ui.add(egui::Label::new(RichText::new(place).size(12.).color(colors.muted)).truncate());
        ui.add_space(5.);
        if let Some(prompt) = report.checks.show(ui, TOUCH, offer_setup) {
            setup = Some(prompt);
        }
        let rows = self.rows(report);
        let available = ui.available_height();
        let footer = !sources.is_empty() && available >= 174.;
        let list_height = (available - if footer { 58. } else { 0. }).max(42.);
        egui::ScrollArea::vertical()
            .max_height(list_height)
            .auto_shrink([false, false])
            .id_salt((
                "calendar-list",
                self.dates.week,
                self.dates.day,
                self.search,
            ))
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.add_space(12.);
                    ui.weak(if !self.query.trim().is_empty() {
                        "No matching meetings."
                    } else if report.items.is_empty() {
                        "No upcoming events on the shared calendars."
                    } else if !sources.is_empty()
                        && sources.keys().all(|id| self.hidden.contains(id))
                    {
                        "Show a calendar to see its meetings."
                    } else {
                        "No meetings on the selected dates."
                    });
                    if report.items.is_empty()
                        && report.checks.is_empty()
                        && offer_setup
                        && !self.search
                    {
                        ui.add_space(12.);
                        if components::assistant::setup::suggest(ui, TOUCH, Page::Meetings) {
                            setup = Some(Page::Meetings.into());
                        }
                    }
                }
                let mut previous = None;
                for (index, entry) in rows.into_iter().enumerate() {
                    let event = &entry.data;
                    let date = day(event);
                    let group = MeetingGroup::new(date, today);
                    if previous != Some(group) {
                        ui.add_space(9.);
                        let label = if date.is_some() {
                            group.label()
                        } else {
                            "UPCOMING"
                        };
                        ui.label(RichText::new(label).size(11.).color(colors.muted));
                        ui.add_space(3.);
                        previous = Some(group);
                    }
                    let time = if self.dates.day.is_some() && self.query.is_empty()
                        || matches!(group, MeetingGroup::Today | MeetingGroup::Tomorrow)
                    {
                        event.time.clone()
                    } else {
                        date.map(|date| date.format("%b %-d").to_string())
                            .unwrap_or_default()
                    };
                    let description = if report.sources > 1 {
                        format!("{} · {}", subtitle(event), entry.host.name)
                    } else {
                        subtitle(event)
                    };
                    let row = MeetingRow {
                        title: &event.title,
                        summary: &description,
                        time: &time,
                        source: entry.calendar().map(|id| id.color_id()),
                    };
                    let key = (
                        entry.host.id,
                        &event.key,
                        event.key.is_none().then_some(index),
                        event.calendar,
                        event.start,
                        &event.title,
                        &event.source,
                        event.prepare.as_ref().map(|p| p.meeting),
                    );
                    if ui
                        .push_id(key, |ui| row.show(ui, TOUCH, false))
                        .inner
                        .clicked()
                    {
                        self.notice = None;
                        self.selected = Some(EventKey::for_event(entry.host.id, event));
                    }
                }
            });
        if footer {
            ui.separator();
            ui.horizontal(|ui| {
                Icon::Calendar.show(ui, 16., false);
                let link =
                    egui::Button::new(RichText::new("Calendars").size(13.).color(colors.muted))
                        .frame(false);
                if ui.add_sized([84., 42.], link).clicked() {
                    self.calendars = true;
                }
                for id in sources
                    .keys()
                    .filter(|id| !self.hidden.contains(id))
                    .take(6)
                {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(7., 12.), egui::Sense::hover());
                    ui.painter().circle_filled(
                        r.center(),
                        3.5,
                        scope_color(colors, Some(id.color_id())),
                    );
                }
            });
        }
        setup
    }

    fn sources(&mut self, ui: &mut Ui, sources: &BTreeMap<CalendarKey, String>) {
        ui.horizontal(|ui| {
            if ToolbarIcon::Back
                .show(ui, TOUCH, false, "Back to Meetings")
                .clicked()
            {
                self.calendars = false;
            }
            ui.label(RichText::new("Calendars").font(theme::display(21.)));
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("calendar-sources")
            .show(ui, |ui| {
                if sources.is_empty() {
                    ui.weak("No upcoming events on the shared calendars.");
                }
                for (id, label) in sources {
                    ui.push_id(id, |ui| {
                        ui.horizontal(|ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(egui::vec2(9., 44.), egui::Sense::hover());
                            ui.painter().circle_filled(
                                dot.center(),
                                4.,
                                scope_color(palette(ui.visuals()), Some(id.color_id())),
                            );
                            let mut visible = !self.hidden.contains(id);
                            if ui
                                .add_sized(
                                    [ui.available_width(), 44.],
                                    egui::Checkbox::new(&mut visible, label),
                                )
                                .changed()
                            {
                                if visible {
                                    self.hidden.remove(id);
                                } else {
                                    self.hidden.insert(id.clone());
                                }
                            }
                        });
                    });
                }
            });
    }

    fn detail(
        &mut self,
        ui: &mut Ui,
        event: &ProjectEvent,
        owner: &str,
        can_prepare: bool,
        ready: bool,
    ) -> Option<Preparation> {
        ui.horizontal(|ui| {
            if ToolbarIcon::Back
                .show(ui, TOUCH, false, "Back to Meetings")
                .clicked()
            {
                self.selected = None;
            }
            ui.label(RichText::new("Meeting").font(theme::display(20.)));
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("meeting-detail")
            .show(ui, |ui| {
                ui.add_space(12.);
                ui.label(RichText::new(&event.title).font(theme::display(22.)));
                ui.add_space(4.);
                ui.label(&event.when);
                ui.weak(format!("{} · {owner}", subtitle(event)));
                ui.add_space(16.);
                ui.separator();
                if let Some(text) = &event.preparation {
                    ui.add_space(10.);
                    ui.label(RichText::new("Preparation").font(semibold(16.)));
                    ui.add_space(5.);
                    ui.label(text);
                }
                if let Some(error) = &self.notice {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if can_prepare
                    && let Some(target) = components::group::prepare_event(
                        ui,
                        TOUCH,
                        owner,
                        event,
                        true,
                        self.requested.is_some(),
                    )
                {
                    self.notice = None;
                    self.requested = Some((target, Instant::now()));
                }
            });
        // A five-second refresh can fall between touch-down and touch-up.
        // Dispatch once after it completes and only for the same granted event.
        let (target, at) = self.requested.as_ref()?;
        if self.selected.is_none()
            || !can_prepare
            || at.elapsed() >= Duration::from_secs(10)
            || !event
                .prepare
                .as_ref()
                .is_some_and(|action| action.target().as_ref() == Some(target) && !action.working)
        {
            self.requested = None;
            return None;
        }
        if !ready {
            return None;
        }
        self.requested.take().map(|(id, _)| id)
    }
}

#[cfg(test)]
mod tests;
