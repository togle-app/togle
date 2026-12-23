//! What the page lists: saved meetings, events of connected calendars, events that an agent read, and events that paired
//! computers share. One meeting never comes twice, and an event without a saved meeting is shown as it is.
use crate::services::{Calendars, SharedEvent};
use std::collections::BTreeSet;
use togle_native_terminal::ui::meetings::{AgendaGroup, AgendaRow, Tint};
use togle_session::{
    Meeting, MeetingCalendar,
    calls::{CallRow, CallStatus},
    planner::{
        Busy, Keeper,
        agenda::{self, Clock, Row},
        direct::{DirectCalendar, DirectLink},
    },
};

/// What a row of the agenda stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Saved(u64),
    /// An event of a calendar that this computer is signed in to.
    Direct(DirectLink),
    /// An event that an agent read.
    Event(MeetingCalendar),
    /// An event that a paired computer shares.
    Shared(SharedEvent),
}

#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub key: Key,
    pub title: String,
    /// The calendar with its account.
    pub calendar: String,
    /// The calendar as the head of the meeting names it.
    pub name: String,
    pub tint: Tint,
    /// Its calendar is switched off under Calendars. Its time still counts as taken.
    pub hidden: bool,
    pub guests: Vec<String>,
    /// It can only change in its own calendar.
    pub elsewhere: Option<&'static str>,
    pub status: String,
    pub row: Row,
}

impl Entry {
    pub fn saved(&self) -> Option<u64> {
        match self.key {
            Key::Saved(id) => Some(id),
            _ => None,
        }
    }

    /// Whether the page opens it by itself when nothing is selected.
    pub fn current(&self, now: i64) -> bool {
        !self.row.cancelled && (self.row.live || !self.past(now))
    }

    pub fn past(&self, now: i64) -> bool {
        let end = self
            .row
            .start
            .map(|start| start + i64::from(self.row.minutes) * 60);
        self.row.over || end.is_some_and(|end| end <= now)
    }
}

/// The name of a calendar that this computer keeps or is signed in to, with its account.
pub(super) fn keeper_label(keeper: Keeper, direct: &[DirectCalendar]) -> String {
    let account = direct
        .iter()
        .find(|calendar| calendar.keeper == keeper)
        .and_then(|calendar| calendar.account.as_deref());
    match (keeper, account) {
        (Keeper::Togle, _) => "Togle · This device".into(),
        (_, Some(account)) => format!("{} · {account}", keeper.label()),
        (_, None) => keeper.label().into(),
    }
}

/// How far the calls of a meeting are.
#[derive(Clone, Copy, Default)]
struct Called {
    live: bool,
    over: bool,
}

fn called(calls: &[CallRow], recording: Option<u64>, meeting: u64) -> Called {
    let of = |live: bool| {
        calls
            .iter()
            .any(|call| call.meeting == Some(meeting) && (call.status == CallStatus::Live) == live)
    };
    let live = of(true) || recording == Some(meeting);
    Called {
        live,
        over: !live && of(false),
    }
}

fn status(row: &Row, notes: bool, brief: Option<bool>) -> String {
    match brief {
        _ if row.live => "Live".into(),
        _ if row.cancelled => "Off calendar".into(),
        _ if notes => "Notes".into(),
        Some(true) => "Brief needs review".into(),
        Some(false) => "Brief ready".into(),
        None => format!("{} min", row.minutes),
    }
}

/// Everything that has a place on the page. `recording` is the meeting whose microphone is on, and `found` are the
/// meetings whose private texts have the words of the search.
pub(super) fn entries(
    meetings: &[Meeting],
    calendars: &Calendars<'_>,
    calls: &[CallRow],
    recording: Option<u64>,
    found: Option<(&str, &[u64])>,
) -> Vec<Entry> {
    let mut used = BTreeSet::new();
    let mut entries = Vec::new();
    let add = |entry: Draft<'_>, entries: &mut Vec<Entry>| {
        entries.push(entry.finish(calls, recording, found));
    };
    for event in calendars.events {
        let link = DirectLink {
            keeper: event.keeper,
            event: event.id.clone(),
        };
        let meeting = meetings
            .iter()
            .find(|meeting| meeting.direct.as_ref() == Some(&link));
        used.extend(meeting.map(|meeting| meeting.id));
        let draft = Draft {
            meeting,
            key: Key::Direct(link),
            title: &event.title,
            calendar: keeper_label(event.keeper, calendars.direct),
            name: event.keeper.label().into(),
            tint: event.keeper.into(),
            hidden: calendars.hides_direct(event.keeper),
            guests: &event.guests,
            start: Some(event.start),
            minutes: event.minutes,
            elsewhere: event.read_only.then_some("Managed by the organizer"),
            ready: false,
        };
        add(draft, &mut entries);
    }
    for calendar in &calendars.agents {
        for event in calendar.events {
            let link = MeetingCalendar {
                job: calendar.job,
                event: event.remote.clone(),
            };
            let meeting = meetings
                .iter()
                .find(|meeting| meeting.calendar.as_ref() == Some(&link));
            used.extend(meeting.map(|meeting| meeting.id));
            let minutes = event.end.saturating_sub(event.start).div_euclid(60).max(1);
            let draft = Draft {
                meeting,
                key: Key::Event(link),
                title: &event.title,
                calendar: calendar.label.clone(),
                name: calendar.label.clone(),
                tint: Tint::Agent,
                hidden: calendar.hidden,
                guests: &[],
                start: Some(event.start),
                minutes: u32::try_from(minutes).unwrap_or(u32::MAX),
                elsewhere: Some("Read only · Edit in your calendar"),
                ready: false,
            };
            add(draft, &mut entries);
        }
    }
    for meeting in meetings.iter().filter(|row| !used.contains(&row.id)) {
        let (calendar, name, tint, hidden) = match (&meeting.direct, &meeting.calendar) {
            (Some(link), _) => (
                keeper_label(link.keeper, calendars.direct),
                link.keeper.label().to_owned(),
                link.keeper.into(),
                calendars.hides_direct(link.keeper),
            ),
            (None, Some(link)) => {
                let agent = calendars.agents.iter().find(|row| row.job == link.job);
                let label = agent.map_or("Calendar event", |row| &row.label);
                let hidden = agent.is_some_and(|row| row.hidden);
                (label.to_owned(), label.to_owned(), Tint::Agent, hidden)
            }
            (None, None) => (
                keeper_label(Keeper::Togle, calendars.direct),
                "Togle · This device".to_owned(),
                Tint::Togle,
                calendars.hides_local(),
            ),
        };
        let draft = Draft {
            meeting: Some(meeting),
            key: Key::Saved(meeting.id),
            title: &meeting.title,
            calendar,
            name,
            tint,
            hidden,
            guests: &meeting.guests,
            start: meeting.starts_at,
            minutes: meeting.length(),
            elsewhere: meeting
                .calendar
                .as_ref()
                .map(|_| "Read only · Edit in your calendar"),
            ready: false,
        };
        add(draft, &mut entries);
    }
    for row in &calendars.shared {
        let draft = Draft {
            meeting: None,
            key: Key::Shared(row.event.clone()),
            title: &row.title,
            calendar: row.label.clone(),
            name: row.label.clone(),
            tint: Tint::Agent,
            hidden: calendars.hides_shared(row),
            guests: &[],
            start: row.start,
            minutes: row
                .minutes
                .and_then(|minutes| u32::try_from(minutes).ok())
                .unwrap_or(togle_session::planner::USUAL_MINUTES),
            elsewhere: Some("Shared by a paired computer"),
            ready: row.ready,
        };
        add(draft, &mut entries);
    }
    entries
}

/// One row before what is saved about it is known.
struct Draft<'a> {
    meeting: Option<&'a Meeting>,
    key: Key,
    title: &'a str,
    calendar: String,
    name: String,
    tint: Tint,
    hidden: bool,
    guests: &'a [String],
    start: Option<i64>,
    minutes: u32,
    elsewhere: Option<&'static str>,
    /// A shared brief exists.
    ready: bool,
}

impl Draft<'_> {
    fn finish(
        self,
        calls: &[CallRow],
        recording: Option<u64>,
        found: Option<(&str, &[u64])>,
    ) -> Entry {
        let id = self.meeting.map(|meeting| meeting.id);
        let Called { live, over } =
            id.map_or_else(Called::default, |id| called(calls, recording, id));
        let holds = self.meeting.map(Meeting::holds).unwrap_or_default();
        let title = self
            .meeting
            .map_or(self.title, |meeting| meeting.title.as_str());
        let mut text = format!("{title} {} {}", self.calendar, self.guests.join(" "));
        // The host found the words in the brief, the recap or the chat, which this list does not have.
        if let Some((query, ids)) = found
            && id.is_some_and(|id| ids.contains(&id))
        {
            text = format!("{text} {query}");
        }
        let row = Row {
            start: self.start,
            minutes: self.minutes,
            cancelled: self.meeting.is_some_and(|meeting| meeting.cancelled),
            live,
            over: over || holds.recap && !live,
            kept: self.meeting.is_some_and(Meeting::has_private) || over || live,
            text,
        };
        let brief = if holds.brief {
            Some(self.meeting.is_some_and(|meeting| meeting.brief_outdated))
        } else {
            self.ready.then_some(false)
        };
        Entry {
            key: id.map_or(self.key, Key::Saved),
            title: title.to_owned(),
            calendar: self.calendar,
            name: self.name,
            tint: self.tint,
            hidden: self.hidden,
            guests: self.guests.to_vec(),
            elsewhere: self.elsewhere,
            status: status(&row, over || holds.recap, brief),
            row,
        }
    }
}

/// The groups of a day or a search, ready to draw.
pub(super) fn groups(
    entries: &[&Entry],
    day: chrono::NaiveDate,
    query: &str,
    clock: &Clock,
) -> Vec<AgendaGroup<Key>> {
    let rows: Vec<_> = entries.iter().map(|entry| entry.row.clone()).collect();
    let time = |entry: &Entry| match entry.row.start {
        None => String::new(),
        Some(start) if !query.trim().is_empty() || entry.past(clock.now) => {
            clock.day_name(clock.day(start))
        }
        Some(start) => clock.time(start),
    };
    agenda::groups(&rows, day, query, clock)
        .into_iter()
        .map(|(title, rows)| AgendaGroup {
            title,
            rows: rows
                .into_iter()
                .map(|index| {
                    let entry = entries[index];
                    AgendaRow {
                        key: entry.key.clone(),
                        title: entry.title.clone(),
                        detail: format!("{} · {}", entry.calendar, entry.status),
                        time: time(entry),
                        tint: entry.tint,
                    }
                })
                .collect(),
        })
        .collect()
}

/// Time that is taken, also by meetings of hidden calendars.
pub(super) fn busy(entries: &[Entry]) -> Vec<Busy<Key>> {
    entries
        .iter()
        .filter(|entry| !entry.row.cancelled)
        .filter_map(|entry| {
            Some(Busy {
                key: entry.key.clone(),
                title: entry.title.clone(),
                start: entry.row.start?,
                minutes: entry.row.minutes,
                calendar: entry.calendar.clone(),
            })
        })
        .collect()
}

/// The line under the title of a meeting.
pub(super) fn detail(entry: &Entry, clock: &Clock) -> String {
    match entry.row.start {
        _ if entry.row.cancelled => "Saved in Togle · Off calendar".into(),
        Some(start) => format!(
            "{} · {} · {}",
            entry.name,
            clock.day_name(clock.day(start)),
            clock.range(Some(start), entry.row.minutes)
        ),
        None => format!("{} · Unscheduled", entry.name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{AgentCalendar, CalendarVisibility, SharedRow};
    use chrono::NaiveDate;
    use togle_session::{
        CalendarEvent, MeetingRecap,
        planner::{
            Holds,
            agenda::Checked,
            direct::{DirectEvent, DirectState},
        },
    };

    const HOUR: i64 = 3_600;

    /// Monday, 2026-12-21, 9:00 in Los Angeles.
    fn clock() -> Clock {
        Clock {
            now: 1_797_872_400,
            zone: chrono_tz::America::Los_Angeles,
        }
    }

    fn event(id: &str, title: &str, start: i64) -> DirectEvent {
        DirectEvent {
            id: id.into(),
            keeper: Keeper::Google,
            revision: "1".into(),
            title: title.into(),
            start,
            minutes: 45,
            guests: vec!["guest@example.com".into()],
            read_only: false,
        }
    }

    struct World {
        meetings: Vec<Meeting>,
        direct: Vec<DirectCalendar>,
        events: Vec<DirectEvent>,
        read: Vec<CalendarEvent>,
        hides: CalendarVisibility,
        calls: Vec<CallRow>,
    }

    impl World {
        fn new() -> Self {
            Self {
                meetings: Vec::new(),
                direct: vec![DirectCalendar {
                    keeper: Keeper::Google,
                    state: DirectState::Connected,
                    configured: true,
                    account: Some("work@example.com".into()),
                    synced_at: None,
                    problem: None,
                }],
                events: Vec::new(),
                read: Vec::new(),
                hides: CalendarVisibility::default(),
                calls: Vec::new(),
            }
        }

        fn entries(&self, found: Option<(&str, &[u64])>) -> Vec<Entry> {
            let calendars = Calendars {
                clock: clock(),
                agents: vec![AgentCalendar {
                    job: 5,
                    label: "Work · Codex".into(),
                    hidden: self.hides.hides_agent(5),
                    events: &self.read,
                    checked: Checked::default(),
                }],
                direct: &self.direct,
                events: &self.events,
                shared: Vec::<SharedRow>::new(),
                hides: &self.hides,
            };
            entries(&self.meetings, &calendars, &self.calls, None, found)
        }
    }

    #[test]
    fn a_saved_meeting_takes_the_place_of_its_event_and_keeps_its_own_title() {
        let now = clock().now;
        let mut world = World::new();
        world.events = vec![
            event("a", "Planning", now + HOUR),
            event("b", "Review", now + 2 * HOUR),
        ];
        world.read = vec![CalendarEvent {
            remote: "x".into(),
            title: "Interview".into(),
            start: now + 3 * HOUR,
            end: now + 4 * HOUR,
        }];
        let mut direct = Meeting::new(1, "Planning".into(), Some(now + HOUR));
        direct.direct = Some(DirectLink {
            keeper: Keeper::Google,
            event: "a".into(),
        });
        direct.holds = Some(Holds {
            brief: true,
            ..Holds::default()
        });
        let mut read = Meeting::new(2, "Interview prep".into(), Some(now));
        read.calendar = Some(MeetingCalendar {
            job: 5,
            event: "x".into(),
        });
        world.meetings = vec![direct, read, Meeting::new(3, "Ideas".into(), None)];
        let entries = world.entries(None);
        let shown: Vec<_> = entries
            .iter()
            .map(|entry| {
                (
                    entry.key.clone(),
                    entry.title.as_str(),
                    entry.status.as_str(),
                )
            })
            .collect();
        let link = DirectLink {
            keeper: Keeper::Google,
            event: "b".into(),
        };
        assert_eq!(
            shown,
            [
                (Key::Saved(1), "Planning", "Brief ready"),
                (Key::Direct(link), "Review", "45 min"),
                (Key::Saved(2), "Interview prep", "60 min"),
                (Key::Saved(3), "Ideas", "30 min"),
            ]
        );
        // The event says when it is, not the copy from the day it was saved.
        assert_eq!(entries[2].row.start, Some(now + 3 * HOUR));
        assert_eq!(entries[0].calendar, "Google Calendar · work@example.com");
        assert_eq!(entries[0].guests, ["guest@example.com"]);
        assert!(entries[2].elsewhere.is_some() && entries[0].elsewhere.is_none());
    }

    #[test]
    fn hidden_calendars_leave_the_list_and_still_take_time() {
        let now = clock().now;
        let mut world = World::new();
        world.events = vec![event("a", "Planning", now + HOUR)];
        world.meetings = vec![Meeting::new(3, "Ideas".into(), Some(now + 2 * HOUR))];
        world.hides.hide_direct(Keeper::Google, true);
        let entries = world.entries(None);
        let visible: Vec<_> = entries.iter().filter(|entry| !entry.hidden).collect();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].title, "Ideas");
        let busy = busy(&entries);
        let titles: Vec<_> = busy.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["Planning", "Ideas"]);
    }

    #[test]
    fn days_searches_and_calls_sort_the_rows() {
        let clock = clock();
        let (now, today) = (clock.now, NaiveDate::from_ymd_opt(2026, 12, 21).unwrap());
        assert_eq!(clock.today(), today);
        let mut world = World::new();
        world.events = vec![event("a", "Release planning", now + HOUR)];
        let mut over = Meeting::new(4, "Kickoff".into(), Some(now + 2 * HOUR));
        over.recap = Some(MeetingRecap {
            text: "Agreed.".into(),
            at: now,
            follow_ups: Vec::new(),
        });
        let mut cancelled = Meeting::new(5, "Old plan".into(), Some(now + HOUR));
        cancelled.cancelled = true;
        cancelled.preparation = Some("Brief".into());
        world.meetings = vec![
            over,
            cancelled,
            Meeting::new(6, "Ideas".into(), None),
            Meeting::new(7, "Early".into(), Some(now - 3 * HOUR)),
        ];
        let entries = world.entries(None);
        let all: Vec<_> = entries.iter().collect();
        let titles = |groups: Vec<AgendaGroup<Key>>| -> Vec<(String, Vec<String>)> {
            groups
                .into_iter()
                .map(|group| {
                    let rows = group.rows.into_iter().map(|row| row.title).collect();
                    (group.title, rows)
                })
                .collect()
        };
        assert_eq!(
            titles(groups(&all, today, "", &clock)),
            [
                ("Today".to_owned(), vec!["Release planning".to_owned()]),
                ("Recent".into(), vec!["Kickoff".into(), "Early".into()]),
                ("Unscheduled".into(), vec!["Ideas".into()]),
                ("Saved".into(), vec!["Old plan".into()]),
            ]
        );
        assert_eq!(
            titles(groups(&all, today, "planning", &clock)),
            [("Meetings".to_owned(), vec!["Release planning".to_owned()])]
        );
        // The host found the word in the private chat of another meeting.
        let entries = world.entries(Some(("budget", &[6])));
        let all: Vec<_> = entries.iter().collect();
        assert_eq!(
            titles(groups(&all, today, "budget", &clock)),
            [("Meetings".to_owned(), vec!["Ideas".to_owned()])]
        );
        let first = all.iter().find(|entry| entry.current(now)).unwrap();
        assert_eq!(first.title, "Release planning");
        assert_eq!(
            detail(first, &clock),
            "Google Calendar · Today · 10:00 AM – 10:45 AM"
        );
    }
}
