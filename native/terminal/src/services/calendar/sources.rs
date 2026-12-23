//! A read-only snapshot of calendar data. The host owns account tokens,
//! and the pairing scope stays attached to every shared calendar.
use super::{
    CalendarVisibility, ServicePanel, SharedRow, calendar_job, calendar_label, calendar_report,
};
use chrono::Utc;
use eframe::egui;
use std::time::Instant;
use togle_native_terminal::{
    theme,
    ui::{Density, group::CheckList},
};
use togle_session::{
    CalendarEvent,
    planner::{
        Keeper,
        agenda::Clock,
        direct::{DirectCalendar, DirectEvent},
    },
};

pub(crate) struct AgentCalendar<'a> {
    pub(crate) job: u64,
    pub(crate) label: String,
    pub(crate) hidden: bool,
    pub(crate) events: &'a [CalendarEvent],
}

pub(crate) struct Calendars<'a> {
    pub(crate) clock: Clock,
    pub(crate) agents: Vec<AgentCalendar<'a>>,
    pub(crate) direct: &'a [DirectCalendar],
    pub(crate) events: &'a [DirectEvent],
    pub(crate) shared: Vec<SharedRow>,
    pub(crate) hides: &'a CalendarVisibility,
}

impl Calendars<'_> {
    pub(crate) fn hides_direct(&self, keeper: Keeper) -> bool {
        self.hides.direct.contains(&keeper)
    }

    pub(crate) fn hides_local(&self) -> bool {
        self.hides.hide_local
    }

    pub(crate) fn hides_shared(&self, row: &SharedRow) -> bool {
        row.calendar.is_some_and(|(id, _)| {
            self.hides
                .shared
                .get(row.event.scope())
                .is_some_and(|hidden| hidden.contains(&id))
        })
    }
}

impl ServicePanel {
    pub(crate) fn calendars(&mut self) -> Calendars<'_> {
        let shared = self.shared_rows();
        let hides = self
            .calendar
            .visibility
            .get_or_insert_with(CalendarVisibility::load);
        let jobs = self.jobs.as_ref();
        let zone = jobs
            .and_then(|jobs| jobs.timezone.parse().ok())
            .unwrap_or(chrono_tz::UTC);
        let agents = jobs
            .into_iter()
            .flat_map(|snapshot| &snapshot.jobs)
            .filter(|job| calendar_job(job))
            .map(|job| AgentCalendar {
                job: job.id,
                label: calendar_label(job).to_owned(),
                hidden: hides.hides_agent(job.id),
                events: self
                    .calendar
                    .reports
                    .get(&job.id)
                    .and_then(calendar_report)
                    .map_or(&[][..], |(events, _)| events),
            })
            .collect();
        Calendars {
            clock: Clock {
                now: Utc::now().timestamp(),
                zone,
            },
            agents,
            direct: &self.calendar.direct.calendars,
            events: &self.calendar.direct.events,
            shared,
            hides,
        }
    }

    pub(crate) fn agenda_checks(&mut self, ui: &mut egui::Ui, remote: bool, empty: bool) {
        let empty = empty
            && !self
                .calendar
                .direct
                .calendars
                .iter()
                .any(|c| c.state.connected())
            && self
                .group
                .feed
                .calendars(Instant::now())
                .all(|(_, report)| report.items.is_empty())
            && !self
                .jobs
                .iter()
                .flat_map(|jobs| &jobs.jobs)
                .any(calendar_job);
        let mut checks = CheckList::default();
        for (origin, report) in self.group.feed.calendars(Instant::now()) {
            checks.shared(origin, &report.checks);
        }
        for job in self
            .jobs
            .iter()
            .flat_map(|jobs| &jobs.jobs)
            .filter(|job| calendar_job(job))
        {
            checks.local(
                job,
                self.calendar
                    .reports
                    .get(&job.id)
                    .and_then(|cache| cache.report.as_ref()),
            );
        }
        if let Some(prompt) = checks.show(ui, Density::Desktop, true) {
            self.calendar.ask_geni = Some(prompt);
        }
        if let Some(name) = self.group.feed.unavailable(Instant::now()).next() {
            ui.weak(format!("Couldn’t refresh {name}. Checking again…"));
        } else if empty && self.group.feed.checking() {
            ui.weak("Checking shared calendars…");
        }
        if let Some(error) = self.group.error.as_ref().filter(|_| !remote) {
            ui.colored_label(theme::palette(ui.visuals()).danger, error);
        }
        if self.calendar.unavailable || self.calendar.direct_unavailable {
            ui.weak("Could not read all calendars.");
        } else if self.calendar.reports.iter().any(|(job, cache)| {
            !self
                .calendar
                .visibility
                .as_ref()
                .is_some_and(|v| v.hides_agent(*job))
                && calendar_report(cache).is_some_and(|(_, complete)| !complete)
        }) {
            ui.weak("A calendar check returned a partial list.");
        } else if empty
            && checks.is_empty()
            && !self.group.feed.checking()
            && togle_native_terminal::ui::assistant::setup::suggest(
                ui,
                Density::Desktop,
                togle_session::group_reports::Page::Meetings,
            )
        {
            self.calendar.ask_geni = Some(togle_session::group_reports::Page::Meetings.into());
        }
    }
}
