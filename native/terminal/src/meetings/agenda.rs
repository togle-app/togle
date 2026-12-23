//! What the page lists: saved meetings, events of connected calendars, events that an agent read, and events that paired
//! computers share. One meeting never comes twice, and an event without a saved meeting is shown as it is.
use crate::services::{Calendars, SharedEvent};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

mod browser;
pub(super) use browser::Browser;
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
struct Owner {
    key: Key,
    label: String,
}

#[derive(Clone, Debug)]
pub(super) struct Entry {
    /// Display grouping only. Opening always uses the chosen owner's own key.
    occurrence: Option<String>,
    owners: Vec<Owner>,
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
            name: event.keeper.label().into(),
            tint: event.keeper.into(),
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
                name: calendar.label.clone(),
                tint: Tint::Agent,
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
                let hidden = calendars.hides.hides_agent(link.job);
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
        add(draft, row.occurrence.clone());
    }
    entries
}

/// A calendar can be reported by two paired computers. The shared occurrence
/// identifies a single row, never the destination of a click. Older hosts
/// lacking this ID remain separate, even when titles and times coincide.
fn visible(entries: Vec<Entry>) -> Vec<Entry> {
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
                        detail: if entry.owners.len() > 1 {
                            format!("{} calendars · {}", entry.owners.len(), entry.status)
                        } else {
                            format!("{} · {}", entry.calendar, entry.status)
                        },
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
            calendar: Some((5, 5)),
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
        hidden.hide_shared("first", 5);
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
        assert_eq!(Browser::default().initial(&shown, clock()), None);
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
        let all = list.iter().collect::<Vec<_>>();
        let shown = groups(&all, local.today(), "", &local);
        let titles = shown
            .iter()
            .map(|group| group.title.as_str())
            .collect::<Vec<_>>();
        assert_eq!(titles, ["Today", "Tomorrow", "Unscheduled"]);
        assert_eq!(shown[0].rows[0].title, "Evening review");
        let found = groups(&all, local.today(), "REVIEW", &local);
        assert_eq!(found[0].rows.len(), 3);
        assert_eq!(Browser::default().initial(&list, local), Some(2));
    }

    #[test]
    fn choosing_a_paired_calendar_opens_its_own_record_or_nothing_after_revocation() {
        use eframe::egui::{self, Event, PointerButton, Pos2, RawInput, Rect};
        use togle_native_terminal::ui::meetings::AgendaEvent;

        let ctx = egui::Context::default();
        togle_native_terminal::theme::register_fonts(&ctx);
        ctx.enable_accesskit();
        let hidden = CalendarVisibility::default();
        let mut calendars = Calendars {
            clock: clock(),
            agents: Vec::new(),
            direct: &[],
            events: &[],
            shared: vec![
                shared("Studio", "a", Some("same"), clock().now),
                shared("Laptop", "b", Some("same"), clock().now),
            ],
            hides: &hidden,
        };
        let mut browser = Browser::default();
        let draw = |browser: &mut Browser, calendars: &Calendars<'_>, events| {
            let mut action = None;
            let input = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(336., 645.))),
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rows = browser.prepare(&[], calendars, None);
                    action = browser
                        .show(ui, &rows, calendars, None, |_| ())
                        .or(action.take());
                });
            });
            (out.platform_output.accesskit_update.unwrap().nodes, action)
        };
        let tap = |browser: &mut Browser, calendars: &Calendars<'_>, label: &str| {
            draw(browser, calendars, Vec::new());
            let (nodes, _) = draw(browser, calendars, Vec::new());
            let node = nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label) && !n.is_disabled())
                .expect(label);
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
            assert!(
                draw(
                    browser,
                    calendars,
                    vec![Event::PointerMoved(at), press(true)]
                )
                .1
                .is_none()
            );
            draw(browser, calendars, vec![press(false)]).1
        };
        assert!(tap(&mut browser, &calendars, "Weekly plan").is_none());
        let chosen = tap(&mut browser, &calendars, "Work · Laptop");
        assert_eq!(
            chosen,
            Some(AgendaEvent::Open(Key::Shared(
                calendars.shared[1].event.clone()
            )))
        );
        assert!(tap(&mut browser, &calendars, "Weekly plan").is_none());
        calendars.shared.pop();
        let (nodes, chosen) = draw(&mut browser, &calendars, Vec::new());
        assert!(chosen.is_none());
        assert!(
            nodes
                .iter()
                .all(|(_, n)| n.label() != Some("Work · Laptop"))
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
