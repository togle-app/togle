//! A read-only snapshot of calendar data. The host owns account tokens,
//! and the pairing scope stays attached to every shared calendar.
use super::{
    CalendarVisibility, ServicePanel, SharedRow, calendar_job, calendar_label, calendar_report,
};
use chrono::Utc;
use eframe::egui;
use std::time::Instant;
use togle_native_terminal::ui::{
    Density,
    assistant::setup::{Suggestion, suggest},
    group::CheckList,
    page::Words,
};
use togle_session::{
    CalendarEvent,
    group_reports::Page,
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

    /// What someone has to know about the checks of the calendars. `remote`
    /// says that a shared event is open, whose page has its own errors.
    pub(crate) fn agenda_checks(&self, remote: bool, meetings: bool) -> AgendaChecks {
        let feed = &self.group.feed;
        let now = Instant::now();
        let agents = || {
            let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
            jobs.filter(|job| calendar_job(job))
        };
        let empty = !meetings
            && !self
                .calendar
                .direct
                .calendars
                .iter()
                .any(|calendar| calendar.state.connected())
            && feed
                .calendars(now)
                .all(|(_, report)| report.items.is_empty())
            && agents().next().is_none();
        let mut checks = CheckList::default();
        for (origin, report) in feed.calendars(now) {
            checks.shared(origin, &report.checks);
        }
        for job in agents() {
            let cached = self.calendar.reports.get(&job.id);
            checks.local(job, cached.and_then(|cache| cache.report.as_ref()));
        }
        let mut notes = Vec::new();
        if let Some(name) = feed.unavailable(now).next() {
            notes.push(format!("Couldn’t refresh {name}. Checking again…"));
        } else if empty && feed.checking() {
            notes.push("Checking shared calendars…".into());
        }
        let partial = || {
            let hides = self.calendar.visibility.as_ref();
            self.calendar.reports.iter().any(|(job, cache)| {
                !hides.is_some_and(|hides| hides.hides_agent(*job))
                    && calendar_report(cache).is_some_and(|(_, complete)| !complete)
            })
        };
        if self.calendar.unavailable || self.calendar.direct_unavailable {
            notes.push("Could not read all calendars.".into());
        } else if partial() {
            notes.push("A calendar check returned a partial list.".into());
        }
        AgendaChecks {
            problem: self.group.error.clone().filter(|_| !remote),
            start: empty && checks.is_empty() && notes.is_empty(),
            checks,
            notes,
        }
    }

    pub(crate) fn ask_geni(&mut self, prompt: Suggestion) {
        self.calendar.ask_geni = Some(prompt);
    }
}

/// The first lines over the rows of the agenda. They scroll with the rows,
/// so the name of the page never moves.
pub(crate) struct AgendaChecks {
    checks: CheckList,
    notes: Vec<String>,
    problem: Option<String>,
    /// Nothing is connected, so Geni offers help.
    start: bool,
}

impl AgendaChecks {
    /// Returns what someone wants to ask Geni.
    pub(crate) fn show(&self, ui: &mut egui::Ui) -> Option<Suggestion> {
        ui.add_space(6.);
        let mut asked = crate::services::check_status(ui, &self.checks);
        let inset = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 0));
        inset.show(ui, |ui| {
            for note in &self.notes {
                Words::Note.show(ui, Density::Desktop, note);
                ui.add_space(6.);
            }
            if let Some(problem) = &self.problem {
                Words::Problem.show(ui, Density::Desktop, problem);
                ui.add_space(6.);
            }
            if self.start {
                ui.add_space(8.);
                if suggest(ui, Density::Desktop, Page::Meetings) {
                    asked = Some(Page::Meetings.into());
                }
            }
        });
        asked
    }
}
