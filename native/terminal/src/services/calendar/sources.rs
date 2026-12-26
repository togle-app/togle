//! A read-only snapshot of calendar data. The host owns account tokens,
//! and the pairing scope stays attached to every shared calendar.
use super::{CalendarVisibility, ServicePanel, SharedRow, calendar_label, listed, zone};
use chrono::Utc;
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
    /// Its short name, as beside each of its meetings.
    pub(crate) account: String,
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
        let hidden = self.hides.shared.get(row.event.scope());
        row.calendar
            .is_some_and(|id| hidden.is_some_and(|hidden| hidden.contains(&id)))
    }
}

impl ServicePanel {
    pub(crate) fn calendars(&mut self) -> Calendars<'_> {
        let shared = self.shared_rows();
        self.calendar
            .visibility
            .get_or_insert_with(CalendarVisibility::load);
        let this = &*self;
        let names = listed::names(this.calendar_jobs());
        static ALL: CalendarVisibility = CalendarVisibility::ALL;
        let hides = this.calendar.visibility.as_ref().unwrap_or(&ALL);
        let agents = this.calendar_jobs().map(|job| AgentCalendar {
            job: job.id,
            label: calendar_label(job).to_owned(),
            account: names.get(&job.id).cloned().unwrap_or_default(),
            hidden: hides.hides_agent(job.id),
            events: this.agent_events(job.id),
        });
        Calendars {
            clock: Clock {
                now: Utc::now().timestamp(),
                zone: zone(this.jobs.as_ref()),
            },
            agents: agents.collect(),
            direct: &this.calendar.direct.calendars,
            events: &this.calendar.direct.events,
            shared,
            hides,
        }
    }
}
