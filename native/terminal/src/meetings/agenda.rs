//! What the page lists: saved meetings, events of connected calendars, events that an agent read, and events that paired
//! computers share. One meeting never comes twice, and an event without a saved meeting is shown as it is.
use crate::services::{Calendars, SharedEvent, short_label};
use chrono::Timelike;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use togle_session::{
    Meeting, MeetingCalendar,
    calls::{CallRow, CallStatus},
    planner::{
        Busy, Keeper,
        agenda::{Clock, Row},
        direct::{DirectCalendar, DirectLink},
    },
};

/// The minutes of a day.
pub(super) const DAY: u32 = 24 * 60;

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

impl Key {
    pub fn saved(&self) -> Option<u64> {
        match self {
            Self::Saved(id) => Some(*id),
            _ => None,
        }
    }
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Saved(id) => id.hash(state),
            Self::Direct(link) => (link.keeper, &link.event).hash(state),
            Self::Event(link) => (link.job, &link.event).hash(state),
            Self::Shared(event) => event.hash(state),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    pub key: Key,
    pub label: String,
}

/// What there is to say about a meeting beside its time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    Live,
    /// Its guests got an invitation from this window.
    Sent,
    /// It left its calendar.
    Off,
    /// It is over and has a recap.
    Notes,
    /// A source says something else than when the brief was written.
    Review,
    Ready,
}

impl Mark {
    pub fn words(self) -> &'static str {
        match self {
            Self::Live => "Live",
            Self::Sent => "Invite sent",
            Self::Off => "Off calendar",
            Self::Notes => "Notes",
            Self::Review => "Brief needs review",
            Self::Ready => "Brief ready",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Entry {
    /// Display grouping only. Opening always uses the chosen owner's own key.
    occurrence: Option<String>,
    pub owners: Vec<Owner>,
    pub key: Key,
    pub title: String,
    /// The calendar with its account.
    pub calendar: String,
    /// The short name of its calendar, such as "Work" or "Google".
    pub account: String,
    /// Its calendar is switched off under Calendars. Its time still counts as taken.
    pub hidden: bool,
    pub guests: Vec<String>,
    /// It can only change in its own calendar.
    pub elsewhere: Option<&'static str>,
    pub mark: Option<Mark>,
    pub row: Row,
}

impl Entry {
    /// Its first and its last minute on this day, or nothing when it is on
    /// another one.
    pub fn on(&self, day: chrono::NaiveDate, clock: &Clock) -> Option<(u32, u32)> {
        if !self.row.on(day, clock) {
            return None;
        }
        let start = self.row.start?;
        let end = start + i64::from(self.row.minutes) * 60;
        let minute = |at: i64| {
            let time = clock.local(at)?.time();
            Some(time.num_seconds_from_midnight() / 60)
        };
        let from = if clock.day(start) < day {
            0
        } else {
            minute(start)?
        };
        let to = if clock.day(end) > day {
            DAY
        } else {
            minute(end)?
        };
        Some((from, to.max(from + 1).min(DAY)))
    }

    /// It takes whole days, not hours.
    pub fn whole(&self, clock: &Clock) -> bool {
        let Some(start) = self.row.start.and_then(|at| clock.local(at)) else {
            return false;
        };
        // A day in spring has an hour less.
        self.row.minutes >= DAY - 60 && start.time() == chrono::NaiveTime::MIN
    }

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

fn mark(row: &Row, notes: bool, brief: Option<bool>) -> Option<Mark> {
    match brief {
        _ if row.live => Some(Mark::Live),
        _ if row.cancelled => Some(Mark::Off),
        _ if notes => Some(Mark::Notes),
        Some(true) => Some(Mark::Review),
        Some(false) => Some(Mark::Ready),
        None => None,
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
    let direct: BTreeMap<_, _> = meetings
        .iter()
        .filter_map(|meeting| {
            let link = meeting.direct.as_ref()?;
            Some(((link.keeper, link.event.as_str()), meeting))
        })
        .collect();
    let agents: BTreeMap<_, _> = meetings
        .iter()
        .filter_map(|meeting| {
            let link = meeting.calendar.as_ref()?;
            Some(((link.job, link.event.as_str()), meeting))
        })
        .collect();
    let mut used = BTreeSet::new();
    let mut seen_direct = BTreeSet::new();
    let mut seen_agent = BTreeSet::new();
    let mut seen_shared = BTreeSet::new();
    let local_occurrence = |job, event: &str| {
        (!calendars.shared.is_empty())
            .then(|| togle_native_host::shared_calendar_event_key(job, event))
    };
    let mut entries = Vec::new();
    let mut add = |entry: Draft<'_>, occurrence: Option<String>| {
        let mut entry = entry.finish(calls, recording, found);
        entry.occurrence = occurrence;
        entries.push(entry);
    };
    for event in calendars.events {
        if !seen_direct.insert((event.keeper, &event.id)) {
            continue;
        }
        let link = DirectLink {
            keeper: event.keeper,
            event: event.id.clone(),
        };
        let meeting = direct.get(&(event.keeper, event.id.as_str())).copied();
        if let Some(meeting) = meeting
            && !used.insert(meeting.id)
        {
            continue;
        }
        let draft = Draft {
            meeting,
            key: Key::Direct(link),
            title: &event.title,
            calendar: keeper_label(event.keeper, calendars.direct),
            account: short_label(event.keeper).into(),
            hidden: calendars.hides_direct(event.keeper),
            guests: &event.guests,
            start: Some(event.start),
            minutes: event.minutes,
            elsewhere: event.read_only.then_some("Managed by the organizer"),
            ready: false,
        };
        add(draft, None);
    }
    for calendar in &calendars.agents {
        for event in calendar.events {
            if !seen_agent.insert((calendar.job, &event.remote)) {
                continue;
            }
            let link = MeetingCalendar {
                job: calendar.job,
                event: event.remote.clone(),
            };
            let meeting = agents.get(&(calendar.job, event.remote.as_str())).copied();
            if let Some(meeting) = meeting
                && !used.insert(meeting.id)
            {
                continue;
            }
            let minutes = event.end.saturating_sub(event.start).div_euclid(60).max(1);
            let draft = Draft {
                meeting,
                key: Key::Event(link),
                title: &event.title,
                calendar: calendar.label.clone(),
                account: calendar.account.clone(),
                hidden: calendar.hidden,
                guests: &[],
                start: Some(event.start),
                minutes: u32::try_from(minutes).unwrap_or(u32::MAX),
                elsewhere: Some("Read only · Edit in your calendar"),
                ready: false,
            };
            add(draft, local_occurrence(calendar.job, &event.remote));
        }
    }
    for meeting in meetings {
        if !used.insert(meeting.id) {
            continue;
        }
        let (calendar, account, hidden) = match (&meeting.direct, &meeting.calendar) {
            (Some(link), _) => (
                keeper_label(link.keeper, calendars.direct),
                short_label(link.keeper).to_owned(),
                calendars.hides_direct(link.keeper),
            ),
            (None, Some(link)) => {
                let agent = calendars.agents.iter().find(|row| row.job == link.job);
                let label = agent.map_or("Calendar event", |row| &row.label);
                let account = agent.map_or("Calendar", |row| &row.account);
                let hidden = calendars.hides.hides_agent(link.job);
                (label.to_owned(), account.to_owned(), hidden)
            }
            (None, None) => (
                keeper_label(Keeper::Togle, calendars.direct),
                short_label(Keeper::Togle).to_owned(),
                calendars.hides_local(),
            ),
        };
        let draft = Draft {
            meeting: Some(meeting),
            key: Key::Saved(meeting.id),
            title: &meeting.title,
            calendar,
            account,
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
        let occurrence = meeting
            .calendar
            .as_ref()
            .and_then(|link| local_occurrence(link.job, &link.event));
        add(draft, occurrence);
    }
    for row in &calendars.shared {
        if !seen_shared.insert(&row.event) {
            continue;
        }
        let draft = Draft {
            meeting: None,
            key: Key::Shared(row.event.clone()),
            title: &row.title,
            calendar: row.label.clone(),
            account: row.account.clone(),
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
        add(draft, row.occurrence.clone());
    }
    entries
}

/// A calendar can be reported by two paired computers. The shared occurrence
/// identifies a single row, never the destination of a click. Older hosts
/// lacking this ID remain separate, even when titles and times coincide.
pub(super) fn visible(entries: Vec<Entry>) -> Vec<Entry> {
    let mut occurrences: BTreeMap<(String, i64), usize> = BTreeMap::new();
    let mut shown: Vec<Entry> = Vec::new();
    for mut entry in entries.into_iter().filter(|entry| !entry.hidden) {
        if let (Some(id), Some(start)) = (entry.occurrence.take(), entry.row.start) {
            let index = *occurrences.entry((id, start)).or_insert(shown.len());
            if let Some(other) = shown.get_mut(index) {
                if other.owners.len() == 1 && !matches!(other.key, Key::Shared(_)) {
                    other.owners[0].label.push_str(" · This device");
                }
                other.row.text.push(' ');
                other.row.text.push_str(&entry.row.text);
                other.owners.append(&mut entry.owners);
                continue;
            }
        }
        shown.push(entry);
    }
    shown
}

/// One row before what is saved about it is known.
struct Draft<'a> {
    meeting: Option<&'a Meeting>,
    key: Key,
    title: &'a str,
    calendar: String,
    account: String,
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
        if self.title != title {
            text.push(' ');
            text.push_str(self.title);
        }
        // The host found the words in the brief, the recap or the chat, which this list does not have.
        if let Some((query, ids)) = found
            && id.is_some_and(|id| ids.contains(&id))
        {
            text = format!("{text} {query}");
        }
        let row = Row {
            start: self
                .start
                .filter(|at| chrono::DateTime::from_timestamp(*at, 0).is_some()),
            minutes: self.minutes.max(1),
            cancelled: self.meeting.is_some_and(|meeting| meeting.cancelled),
            live,
            over: over || holds.recap && !live,
            kept: self.meeting.is_some_and(Meeting::has_private) || over || live,
            text,
        };
        let brief = if holds.brief {
            Some(self.meeting.is_some_and(|meeting| meeting.brief_outdated))
        } else {
            (self.ready
                || self
                    .meeting
                    .is_some_and(|meeting| meeting.preparation_current))
            .then_some(false)
        };
        let key = id.map_or(self.key, Key::Saved);
        Entry {
            occurrence: None,
            owners: vec![Owner {
                key: key.clone(),
                label: self.calendar.clone(),
            }],
            key,
            title: title.to_owned(),
            calendar: self.calendar,
            account: self.account,
            hidden: self.hidden,
            guests: self.guests.to_vec(),
            elsewhere: self.elsewhere,
            mark: mark(&row, over || holds.recap, brief),
            row,
        }
    }
}

/// The meetings of some days, or the ones with the words of a search, as
/// titled lists of places in `entries`. Today also has what has no time.
pub(super) fn sections(
    entries: &[Entry],
    days: &[chrono::NaiveDate],
    query: &str,
    clock: &Clock,
) -> Vec<(String, Vec<usize>)> {
    let mut all: Vec<usize> = (0..entries.len()).collect();
    all.sort_by_key(|&at| entries[at].row.start.unwrap_or(i64::MAX));
    let pick = |keep: &dyn Fn(&Entry) -> bool| -> Vec<usize> {
        let all = all.iter().copied();
        all.filter(|&at| keep(&entries[at])).collect()
    };
    let query = query.trim().to_lowercase();
    let mut sections = Vec::new();
    if query.is_empty() {
        for day in days {
            let rows = pick(&|entry| entry.row.on(*day, clock));
            sections.push((clock.day_name(*day), rows));
        }
        if days.contains(&clock.today()) {
            let waits = |row: &Row| row.start.is_none() && !row.cancelled;
            sections.push(("Unscheduled".into(), pick(&|entry| waits(&entry.row))));
            let kept = |row: &Row| row.cancelled && row.kept;
            sections.push(("Saved".into(), pick(&|entry| kept(&entry.row))));
        }
    } else {
        let found = |entry: &Entry| entry.row.text.to_lowercase().contains(&query);
        let planned = pick(&|entry| found(entry) && !entry.row.cancelled);
        sections.push(("Meetings".into(), planned));
        let kept = pick(&|entry| found(entry) && entry.row.cancelled);
        sections.push(("Saved".into(), kept));
    }
    sections.retain(|(_, rows)| !rows.is_empty());
    sections
}

/// Time that is taken, also by meetings of hidden calendars. What takes a
/// whole day leaves its hours free, as in other calendars.
pub(super) fn busy(entries: &[Entry], clock: &Clock) -> Vec<Busy<Key>> {
    entries
        .iter()
        .filter(|entry| !entry.row.cancelled && !entry.whole(clock))
        .filter_map(|entry| {
            Some(Busy {
                key: entry.key.clone(),
                title: entry.title.clone(),
                start: entry.row.start?,
                minutes: entry.row.minutes,
                calendar: entry.account.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        meetings::page::{Scene, View},
        services::{AgentCalendar, CalendarVisibility, SharedRow},
    };
    use chrono::NaiveDate;
    use togle_native_terminal::pages::calendar::{CalendarAction, Form, Room, calendar};
    use togle_session::{
        CalendarEvent, MeetingRecap,
        planner::{
            Holds,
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
                    account: "Work".into(),
                    hidden: self.hides.hides_agent(5),
                    events: &self.read,
                }],
                direct: &self.direct,
                events: &self.events,
                shared: Vec::<SharedRow>::new(),
                hides: &self.hides,
            };
            entries(&self.meetings, &calendars, &self.calls, None, found)
        }
    }

    fn shared(host: &str, scope: &str, key: Option<&str>, start: i64) -> SharedRow {
        let event: togle_session::group_reports::ProjectEvent = serde_json::from_value(serde_json::json!({
            "key": key, "title": "Weekly plan", "source": "Work", "when": "Tuesday", "calendar": 5,
            "start": start, "minutes": 60
        })).unwrap();
        SharedRow {
            event: SharedEvent::sample(host, scope, &event),
            occurrence: event.key,
            title: event.title,
            label: format!("Work · {host}"),
            account: format!("Work · {host}"),
            host: host.into(),
            calendar: Some(5),
            start: Some(start),
            minutes: Some(60),
            ready: false,
        }
    }

    fn paired_rows(shared: Vec<SharedRow>, hidden: &CalendarVisibility) -> Vec<Entry> {
        let calendars = Calendars {
            clock: clock(),
            agents: Vec::new(),
            direct: &[],
            events: &[],
            shared,
            hides: hidden,
        };
        visible(entries(&[], &calendars, &[], None, None))
    }

    /// The meeting of today that shows before someone opens one.
    fn first(rows: &[Entry]) -> Option<&Entry> {
        let clock = clock();
        View::sample(Form::Agenda).first(rows, &[clock.today()], &clock)
    }

    /// The days and the titles that the list has.
    fn titles(
        entries: &[Entry],
        days: &[NaiveDate],
        query: &str,
        clock: &Clock,
    ) -> Vec<(String, Vec<String>)> {
        let sections = sections(entries, days, query, clock).into_iter();
        let title = |at: usize| entries[at].title.clone();
        sections
            .map(|(day, rows)| (day, rows.into_iter().map(title).collect()))
            .collect()
    }

    /// The page would open at midnight, with the day out of sight.
    #[test]
    fn a_meeting_past_midnight_does_not_move_the_start_of_the_week() {
        let ctx = eframe::egui::Context::default();
        let mut world = World::new();
        // 11:30 PM on Monday, 9 AM is `now`.
        let night = clock().now + 14 * HOUR + HOUR / 2;
        let mut show = |minutes: u32| {
            let mut late = event("late", "Night shift", night);
            late.minutes = minutes;
            world.events = vec![late, event("day", "Review", clock().now + 24 * HOUR)];
            let rows = world.entries(None);
            let scene = Scene {
                p: togle_native_terminal::theme::palette(&ctx.style().visuals),
                clock: clock(),
                room: Room {
                    width: 1_000.,
                    window: [1_440., 900.],
                    narrow: false,
                    geni: false,
                },
                rows: &rows,
                listed: &[],
                notes: &[],
                connected: true,
            };
            let page = View::sample(Form::Week).calendar(&scene, None, &[], None);
            let tiles = page.tiles.iter();
            let tiles = tiles.map(|tile| (tile.day, tile.start as u32, tile.minutes as u32));
            (page.hours.first, tiles.collect::<Vec<_>>())
        };
        // Its end shows on the day that it begins.
        assert_eq!(show(60), (8, vec![(0, 1_410, 30), (1, 540, 45)]));
        // A part of the working day is on the page.
        let (first, tiles) = show(10 * 60);
        assert_eq!(first, 8);
        assert!(tiles.contains(&(1, 480, 90)), "{tiles:?}");
    }

    #[test]
    fn paired_occurrences_group_once_with_each_device_and_grant_preserved() {
        let now = clock().now;
        let reports = || {
            vec![
                shared("Studio", "first", Some("same"), now),
                shared("Studio", "first", Some("same"), now),
                shared("Laptop", "second", Some("same"), now),
                shared("Office", "third", Some("different"), now),
                shared("Laptop", "second", Some("same"), now + HOUR),
                shared("Old host", "fourth", None, now),
                shared("Legacy", "fifth", None, now),
            ]
        };
        let mut hidden = CalendarVisibility::default();
        let list = paired_rows(reports(), &hidden);
        assert_eq!(list.len(), 5);
        assert_eq!(list[0].owners.len(), 2);
        assert_eq!(
            list[0].owners[0].key,
            Key::Shared(reports().remove(0).event)
        );
        assert_eq!(
            list[0].owners[1].key,
            Key::Shared(reports().remove(2).event)
        );
        assert!(list[0].row.text.contains("Laptop"));
        hidden.hide_shared("first", 5, true);
        let list = paired_rows(reports(), &hidden);
        assert_eq!(list[0].owners.len(), 1);
        assert_eq!(list[0].key, Key::Shared(reports().remove(2).event));
        let rotated = paired_rows(vec![shared("Studio", "fresh", Some("same"), now)], &hidden);
        assert_eq!(rotated.len(), 1);
        assert_ne!(rotated[0].key, Key::Shared(reports().remove(0).event));
    }

    #[test]
    fn a_saved_local_copy_and_its_paired_occurrence_share_one_row_with_separate_owners() {
        let now = clock().now;
        let event = CalendarEvent {
            remote: "opaque-calendar-event".into(),
            title: "Weekly plan".into(),
            start: now,
            end: now + HOUR,
        };
        let opaque = togle_native_host::shared_calendar_event_key(5, &event.remote);
        let mut saved = Meeting::new(7, "Private preparation".into(), Some(now));
        saved.calendar = Some(MeetingCalendar {
            job: 5,
            event: event.remote.clone(),
        });
        let hidden = CalendarVisibility::default();
        let paired = shared("Laptop", "paired", Some(&opaque), now);
        let remote_key = Key::Shared(paired.event.clone());
        let events = [event];
        let calendars = Calendars {
            clock: clock(),
            agents: vec![AgentCalendar {
                job: 5,
                label: "Work".into(),
                account: "Work".into(),
                hidden: false,
                events: &events,
            }],
            direct: &[],
            events: &[],
            shared: vec![paired],
            hides: &hidden,
        };
        let shown = visible(entries(&[saved], &calendars, &[], None, None));
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].owners[0].key, Key::Saved(7));
        assert!(shown[0].owners[0].label.contains("This device"));
        assert_eq!(shown[0].owners[1].key, remote_key);
        // Nobody chose one of the two yet.
        assert!(first(&shown).is_none());
    }

    #[test]
    fn repeated_reports_do_not_duplicate_a_linked_meeting_or_merge_independent_calendars() {
        let mut world = World::new();
        let start = clock().now;
        world.events = vec![event("a", "Planning", start), event("a", "Planning", start)];
        let mut saved = Meeting::new(1, "Preparation".into(), Some(start));
        saved.direct = Some(DirectLink {
            keeper: Keeper::Google,
            event: "a".into(),
        });
        world.meetings.push(saved);
        world.read = (0..2)
            .map(|_| CalendarEvent {
                remote: "a".into(),
                title: "Planning".into(),
                start,
                end: start + HOUR,
            })
            .collect();
        let rows = world.entries(None);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].saved(), Some(1));
        assert!(matches!(&rows[1].key, Key::Event(link) if link.job == 5));
    }

    #[test]
    fn agenda_groups_and_filters_meetings_in_host_time() {
        let mut world = World::new();
        let local = clock();
        let evening = chrono::DateTime::parse_from_rfc3339("2026-12-22T00:15:00Z")
            .unwrap()
            .timestamp();
        world.meetings = vec![
            Meeting::new(2, "Evening review".into(), Some(evening)),
            Meeting::new(3, "Review tomorrow".into(), Some(evening + 24 * HOUR)),
            Meeting::new(6, "Unscheduled review".into(), None),
        ];
        let list = world.entries(None);
        let today = local.today();
        let days = [today, today.succ_opt().unwrap()];
        let shown = titles(&list, &days, "", &local);
        let names: Vec<_> = shown.iter().map(|(day, _)| day.as_str()).collect();
        assert_eq!(names, ["Today", "Tomorrow", "Unscheduled"]);
        assert_eq!(shown[0].1, ["Evening review"]);
        let found = titles(&list, &days, "REVIEW", &local);
        assert_eq!((found.len(), found[0].1.len()), (1, 3));
        assert_eq!(first(&list).and_then(Entry::saved), Some(2));
    }

    #[test]
    fn choosing_a_paired_calendar_opens_its_own_record_or_nothing_after_revocation() {
        use eframe::egui::{self, Event, PointerButton, Pos2, RawInput, Rect};
        use togle_native_terminal::{theme, view};

        let ctx = egui::Context::default();
        theme::register_fonts(&ctx);
        ctx.enable_accesskit();
        let clock = clock();
        let hidden = CalendarVisibility::default();
        let both = || {
            let paired = |host, scope| shared(host, scope, Some("same"), clock.now);
            paired_rows(vec![paired("Studio", "a"), paired("Laptop", "b")], &hidden)
        };
        let mut page = View::sample(Form::Agenda);
        // The page as someone sees it, and what a press on it opens.
        let draw = |page: &mut View, rows: &[Entry], events| {
            let mut opened = None;
            let input = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 645.))),
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                let p = theme::palette(&ctx.style().visuals);
                view::page(ctx, |ui| {
                    let rect = ui.max_rect();
                    let scene = Scene {
                        p,
                        clock,
                        room: Room {
                            width: rect.width(),
                            window: rect.size().into(),
                            narrow: false,
                            geni: false,
                        },
                        rows,
                        listed: &[],
                        notes: &[],
                        connected: true,
                    };
                    let one = page.calendar(&scene, None, &[], None);
                    let mut typed = std::mem::take(&mut page.typed);
                    let seen = view::show(ui, rect, calendar(p, &one, &mut typed, None));
                    page.typed = typed;
                    for action in seen.actions {
                        if let CalendarAction::Open(at) = action {
                            opened = page.press(&rows[at]).or(opened.take());
                        }
                    }
                });
                let owner = page.pick_owner(ctx, rows);
                opened = owner.map(|(key, _)| key).or(opened.take());
            });
            (out.platform_output.accesskit_update.unwrap().nodes, opened)
        };
        let tap = |page: &mut View, rows: &[Entry], label: &str| {
            draw(page, rows, Vec::new());
            let (nodes, _) = draw(page, rows, Vec::new());
            let node = nodes
                .iter()
                .find(|(_, node)| {
                    let named = node.label().is_some_and(|name| name.starts_with(label));
                    named && !node.is_disabled()
                })
                .unwrap_or_else(|| panic!("{label} is not there"));
            let rect = node.1.bounds().unwrap();
            let at = egui::pos2(
                (rect.x0 + rect.x1) as f32 / 2.,
                (rect.y0 + rect.y1) as f32 / 2.,
            );
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
                pressed,
            };
            let down = vec![Event::PointerMoved(at), press(true)];
            assert!(draw(page, rows, down).1.is_none());
            draw(page, rows, vec![press(false)]).1
        };
        let rows = both();
        let laptop = rows[0].owners[1].key.clone();
        assert!(tap(&mut page, &rows, "Weekly plan").is_none());
        assert_eq!(tap(&mut page, &rows, "Work · Laptop"), Some(laptop));
        assert!(page.choosing.is_none());
        assert!(tap(&mut page, &rows, "Weekly plan").is_none());
        assert!(page.choosing.is_some());
        // The laptop stops sharing while the question is open.
        let left = paired_rows(
            vec![shared("Studio", "a", Some("same"), clock.now)],
            &hidden,
        );
        let (nodes, opened) = draw(&mut page, &left, Vec::new());
        assert!(opened.is_none() && page.choosing.is_none());
        assert!(
            nodes
                .iter()
                .all(|(_, node)| node.label() != Some("Work · Laptop"))
        );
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
                    entry.mark.map(Mark::words),
                    entry.row.minutes,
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
                (Key::Saved(1), "Planning", Some("Brief ready"), 45),
                (Key::Direct(link), "Review", None, 45),
                (Key::Saved(2), "Interview prep", None, 60),
                (Key::Saved(3), "Ideas", None, 30),
            ]
        );
        // The event says when it is, not the copy from the day it was saved.
        assert_eq!(entries[2].row.start, Some(now + 3 * HOUR));
        assert_eq!(entries[0].calendar, "Google Calendar · work@example.com");
        let accounts: Vec<_> = entries.iter().map(|entry| entry.account.as_str()).collect();
        assert_eq!(accounts, ["Google", "Google", "Work", "Togle"]);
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
        let busy = busy(&entries, &clock());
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
            ..MeetingRecap::default()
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
        let list = |entries: &[Entry], query: &str| titles(entries, &[today], query, &clock);
        assert_eq!(
            list(&entries, ""),
            [
                (
                    "Today".to_owned(),
                    vec![
                        "Early".to_owned(),
                        "Release planning".into(),
                        "Kickoff".into()
                    ]
                ),
                ("Unscheduled".into(), vec!["Ideas".into()]),
                ("Saved".into(), vec!["Old plan".into()]),
            ]
        );
        assert_eq!(
            list(&entries, "planning"),
            [("Meetings".to_owned(), vec!["Release planning".to_owned()])]
        );
        // The host found the word in the private chat of another meeting.
        assert_eq!(
            list(&world.entries(Some(("budget", &[6]))), "budget"),
            [("Meetings".to_owned(), vec!["Ideas".to_owned()])]
        );
        // The early one and the one with a recap are over.
        let next = first(&entries).unwrap();
        assert_eq!(next.title, "Release planning");
        assert_eq!(next.calendar, "Google Calendar · work@example.com");
        assert_eq!(next.on(today, &clock), Some((600, 645)));
        let marks: Vec<_> = entries
            .iter()
            .filter_map(|entry| Some((entry.title.as_str(), entry.mark?.words())))
            .collect();
        assert_eq!(marks, [("Kickoff", "Notes"), ("Old plan", "Off calendar")]);
    }
}
