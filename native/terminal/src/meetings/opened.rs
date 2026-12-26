//! The meeting that the Calendar shows, for Geni beside it.
use super::{Around, Preparation, agenda::Key, upcoming::UpcomingKey};
use crate::services::{Calendars, short_label};
use togle_native_host::shared_calendar_event_key;
use togle_session::{
    Meeting, MeetingCalendar,
    planner::{Keeper, direct::DirectLink},
};

/// A meeting of any calendar.
pub(crate) struct OpenEvent {
    pub key: UpcomingKey,
    pub title: String,
    /// In seconds.
    pub start: Option<i64>,
    /// The name of its calendar.
    pub account: String,
    /// The names or addresses of the guests.
    pub guests: Vec<String>,
    /// What was prepared for it.
    pub brief: Option<String>,
}

impl UpcomingKey {
    /// Its name in a saved conversation. An event has one name, whether it
    /// was opened from its calendar or as a saved meeting.
    pub(crate) fn id(&self) -> String {
        match &self.0 {
            Key::Saved(id) => format!("meeting/{id}"),
            Key::Direct(link) => format!("event/{:?}/{}", link.keeper, link.event),
            Key::Event(link) => format!("agent/{}/{}", link.job, link.event),
            Key::Shared(event) => {
                format!("shared/{}", shared_calendar_event_key(0, &event.name()))
            }
        }
    }
}

/// A saved meeting goes by the event that it belongs to.
fn key(meeting: &Meeting) -> UpcomingKey {
    UpcomingKey(match (&meeting.direct, &meeting.calendar) {
        (Some(link), _) => Key::Direct(link.clone()),
        (None, Some(link)) => Key::Event(link.clone()),
        (None, None) => Key::Saved(meeting.id),
    })
}

impl Preparation {
    /// The event with this name, while a calendar still has it.
    pub(crate) fn event_named(&self, calendars: &Calendars<'_>, id: &str) -> Option<UpcomingKey> {
        let direct = calendars.events.iter().map(|row| {
            Key::Direct(DirectLink {
                keeper: row.keeper,
                event: row.id.clone(),
            })
        });
        let agents = calendars.agents.iter().flat_map(|calendar| {
            calendar.events.iter().map(|row| {
                Key::Event(MeetingCalendar {
                    job: calendar.job,
                    event: row.remote.clone(),
                })
            })
        });
        let shared = calendars.shared.iter();
        let shared = shared.map(|row| Key::Shared(row.event.clone()));
        let saved = self.meetings.iter().map(key);
        let others = direct.chain(agents).chain(shared).map(UpcomingKey);
        saved.chain(others).find(|key| key.id() == id)
    }

    /// The one that stands on the page.
    pub(crate) fn opened(&self, calendars: &Calendars<'_>) -> Option<OpenEvent> {
        let shown = self.view.shown.clone()?;
        self.event(calendars, &UpcomingKey(shown))
    }

    /// Whether there is a conversation about it already.
    pub(super) fn talked(&self, around: &Around<'_>, one: &Key) -> bool {
        let saved = match one {
            Key::Saved(id) => self.meeting(*id),
            _ => None,
        };
        let id = saved.map_or_else(|| UpcomingKey(one.clone()).id(), |one| key(one).id());
        let mut talks = around.talks.iter();
        talks.any(|talk| talk.turns > 0 && talk.topic.id == id)
    }

    /// The one with this key, while its calendar still has it.
    pub(crate) fn event(
        &self,
        calendars: &Calendars<'_>,
        wanted: &UpcomingKey,
    ) -> Option<OpenEvent> {
        let id = wanted.id();
        let of = |meeting: &&Meeting| wanted.0 == Key::Saved(meeting.id) || key(meeting).id() == id;
        if let Some(meeting) = self.meetings.iter().find(of) {
            let calendar = match (&meeting.direct, &meeting.calendar) {
                (Some(link), _) => short_label(link.keeper).to_owned(),
                (None, Some(link)) => agent(calendars, link.job),
                (None, None) => short_label(Keeper::Togle).to_owned(),
            };
            return Some(OpenEvent {
                key: key(meeting),
                title: meeting.title.clone(),
                start: meeting.starts_at,
                account: calendar,
                guests: meeting.guests.clone(),
                brief: meeting.preparation.clone(),
            });
        }
        let found = |title: &str, start, account| OpenEvent {
            key: wanted.clone(),
            title: title.to_owned(),
            start,
            account,
            guests: Vec::new(),
            brief: None,
        };
        match &wanted.0 {
            Key::Saved(_) => None,
            Key::Direct(link) => {
                let mut events = calendars.events.iter();
                let event = events.find(|row| row.keeper == link.keeper && row.id == link.event)?;
                let account = short_label(link.keeper).to_owned();
                Some(OpenEvent {
                    guests: event.guests.clone(),
                    ..found(&event.title, Some(event.start), account)
                })
            }
            Key::Event(link) => {
                let mut agents = calendars.agents.iter();
                let row = agents.find(|row| row.job == link.job)?;
                let event = row.events.iter().find(|row| row.remote == link.event)?;
                Some(found(&event.title, Some(event.start), row.label.clone()))
            }
            Key::Shared(event) => {
                let mut rows = calendars.shared.iter();
                let row = rows.find(|row| row.event == *event)?;
                Some(found(&row.title, row.start, row.label.clone()))
            }
        }
    }
}

fn agent(calendars: &Calendars<'_>, job: u64) -> String {
    let mut agents = calendars.agents.iter();
    let label = agents
        .find(|row| row.job == job)
        .map(|row| row.label.clone());
    label.unwrap_or_else(|| "Calendar".to_owned())
}
