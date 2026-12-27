//! The day on the Today page: its date, its meetings and what runs where.
use super::{
    Event, Machine, Running, Today,
    attention::{self, Entry},
};
use crate::{
    pages::computers::{Agent, Computer},
    theme::Palette,
    view::{State, account_color, phase},
};
use chrono::{DateTime, NaiveTime, Timelike, Utc};
use togle_session::planner::agenda::Clock;

/// A meeting of today that has not ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coming {
    pub title: String,
    /// In seconds.
    pub start: i64,
    pub minutes: u32,
    /// The short name of its calendar.
    pub account: String,
}

/// Everything that the page shows about this day.
pub struct Day<'a, T, L> {
    pub clock: Clock,
    /// The first name of the person, empty when nobody says it.
    pub name: &'a str,
    pub entries: &'a [Entry<T, L>],
    /// The key of the request that shows its text.
    pub open: Option<String>,
    /// What is done since midnight.
    pub finished: Vec<String>,
    pub events: &'a [Coming],
    pub computers: &'a [Computer],
    /// Who is asked right now, as long as nobody can say that nothing waits.
    pub checking: Option<String>,
    /// The window has no sidebar, because it is narrow or a phone.
    pub narrow: bool,
    pub phone: bool,
}

impl<T, L> Day<'_, T, L> {
    pub fn page(self, p: &'static Palette) -> Today {
        let clock = &self.clock;
        let count = self.entries.len();
        let count = match self.checking {
            Some(words) if count == 0 => words,
            _ => attention::title(count),
        };
        let next = next_after(self.events, clock);
        let next = next.map(|(index, words)| (words, index.to_string()));
        let working: usize = self.computers.iter().map(working).sum();
        Today {
            date: date(clock, self.narrow),
            clock: attention::time_and_place(clock),
            greeting: greeting(clock, self.name),
            count,
            next,
            // The window says whether there is a box to write in, which goals
            // run and whether the list of what runs is open.
            composer: None,
            goals: Vec::new(),
            open: self.open,
            requests: self
                .entries
                .iter()
                // A goal's card shows its own steps.
                .filter(|entry| !entry.carded)
                .map(|entry| entry.request.clone())
                .collect(),
            finished: self.finished,
            earlier: None,
            events: rows(p, self.events, clock),
            machines: self.computers.iter().map(machine).collect(),
            active: format!("{working} active"),
            runs: false,
            narrow: self.narrow,
            phone: self.phone,
            short: false,
        }
    }
}

/// "Checking Studio PC and VEGA…"
pub fn checking<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let names: Vec<_> = names.into_iter().collect();
    let words = match names.as_slice() {
        [] => return None,
        [only] => (*only).to_owned(),
        [first, second] => format!("{first} and {second}"),
        _ => "your computers".to_owned(),
    };
    Some(format!("Checking {words}…"))
}

/// The time at the place of this device.
pub fn clock_here() -> Clock {
    let zone = iana_time_zone::get_timezone().ok();
    let zone = zone.and_then(|name| name.parse().ok());
    Clock {
        now: Utc::now().timestamp(),
        zone: zone.unwrap_or(chrono_tz::UTC),
    }
}

/// "Tuesday, September 15"
fn date(clock: &Clock, narrow: bool) -> String {
    let form = if narrow { "%a, %b %-d" } else { "%A, %B %-d" };
    clock.today().format(form).to_string()
}

/// When this day began, in milliseconds.
pub fn midnight(clock: &Clock) -> u64 {
    let at = |hour| clock.at(clock.today(), NaiveTime::from_hms_opt(hour, 0, 0)?);
    // In some places the clocks skip midnight in spring.
    let start = at(0).or_else(|| at(1)).unwrap_or(clock.now);
    u64::try_from(start).unwrap_or_default() * 1000
}

/// "Good morning, Alex"
fn greeting(clock: &Clock, name: &str) -> String {
    let at = DateTime::from_timestamp(clock.now, 0).unwrap_or_default();
    let words = match at.with_timezone(&clock.zone).hour() {
        5..12 => "Good morning",
        12..18 => "Good afternoon",
        _ => "Good evening",
    };
    match name.trim() {
        "" => words.to_owned(),
        name => format!("{words}, {name}"),
    }
}

/// The first one that has not started.
fn next<'a>(events: &'a [Coming], clock: &Clock) -> Option<&'a Coming> {
    events.iter().find(|event| event.start > clock.now)
}

/// The place in the list of the next meeting, and what the line says about it:
/// "Team standup in 15 min". One that starts this minute starts "now".
fn next_after(events: &[Coming], clock: &Clock) -> Option<(usize, String)> {
    let minute = clock.now.div_euclid(60);
    let found = events
        .iter()
        .enumerate()
        .find(|(_, event)| event.start.div_euclid(60) >= minute)?;
    let (index, event) = found;
    let words = match event.start.div_euclid(60) - minute {
        0 => "now".to_owned(),
        left => format!("in {left} min"),
    };
    Some((index, format!("{} {words}", event.title)))
}

fn rows(p: &'static Palette, events: &[Coming], clock: &Clock) -> Vec<Event> {
    let rows = events.iter().enumerate();
    rows.map(|(index, event)| Event {
        key: index.to_string(),
        time: clock.time(event.start),
        title: event.title.clone(),
        detail: format!("{} min · {}", event.minutes, event.account),
        color: account_color(p, &event.account),
    })
    .collect()
}

/// The agents that work now on a computer that answers, or have a command
/// running there.
fn working(computer: &Computer) -> usize {
    let agents = computer.agents.iter().filter(|_| computer.online);
    let runs = |agent: &&Agent| matches!(agent.state, State::Working | State::Watching);
    agents.filter(runs).count()
}

fn machine(computer: &Computer) -> Machine {
    let listed = computer.agents.iter().filter(|agent| {
        if computer.online {
            agent.active() || agent.state == State::Paused
        } else {
            agent.active()
        }
    });
    Machine {
        key: computer.key(),
        symbol: computer.symbol(),
        name: computer.name.clone(),
        detail: match computer {
            Computer { online: true, .. } => format!("{} active", working(computer)),
            Computer { connects: true, .. } => "Connecting…".into(),
            _ => "Offline".into(),
        },
        sessions: listed
            .map(|agent| Running {
                key: agent.place.name(),
                title: agent.title.clone(),
                state: agent.state,
                phase: phase(&agent.place),
            })
            .collect(),
    }
}

/// What Geni gets asked below the calendar.
pub fn prepare(events: &[Coming], clock: &Clock) -> String {
    match next(events, clock) {
        Some(event) => format!(
            "Prepare me for “{}” at {} today.",
            event.title,
            clock.time(event.start)
        ),
        None => "Show today’s agenda.".into(),
    }
}

/// The request that shows its text. One is always open unless someone closed
/// it. The first one takes over when it is gone, and a new one never moves in
/// front of it.
#[derive(Default)]
pub struct Opened(Option<String>);

impl Opened {
    pub fn among<T, L>(&mut self, entries: &[Entry<T, L>]) -> Option<String> {
        // An empty key means that someone closed it.
        let listed = || entries.iter().filter(|entry| !entry.carded);
        let there = |key: &String| {
            let mut rows = listed();
            key.is_empty() || rows.any(|entry| entry.request.key == *key)
        };
        if !self.0.as_ref().is_some_and(there) {
            self.0 = listed().next().map(|entry| entry.request.key.clone());
        }
        self.0.clone().filter(|key| !key.is_empty())
    }

    pub fn toggle(&mut self, key: String) {
        let closes = self.0.as_ref() == Some(&key);
        self.0 = Some(if closes { String::new() } else { key });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        pages::today::{Mark, Request},
        view::State,
    };

    fn entry(key: &str) -> Entry<u64, u64> {
        Entry {
            request: Request {
                key: key.into(),
                mark: Mark::State(State::Waiting),
                title: key.into(),
                detail: String::new(),
                check: None,
                text: String::new(),
                problem: None,
                proof: None,
                buttons: Vec::new(),
            },
            presses: Vec::new(),
            place: None,
            waits: true,
            carded: false,
        }
    }

    #[test]
    fn a_new_request_never_closes_the_open_one() {
        let mut open = Opened::default();
        let mut rows = vec![entry("one"), entry("two")];
        assert_eq!(open.among(&rows).as_deref(), Some("one"));
        rows.insert(0, entry("new"));
        assert_eq!(open.among(&rows).as_deref(), Some("one"));
        // The first one takes over when it is gone.
        rows.remove(1);
        assert_eq!(open.among(&rows).as_deref(), Some("new"));
        open.toggle("two".into());
        assert_eq!(open.among(&rows).as_deref(), Some("two"));
        open.toggle("two".into());
        assert_eq!(open.among(&rows), None);
        rows.insert(0, entry("newer"));
        assert_eq!(open.among(&rows), None);
        open.toggle("new".into());
        assert_eq!(open.among(&rows).as_deref(), Some("new"));
        assert_eq!(open.among::<u64, u64>(&[]), None);
    }

    /// 9:15 in the morning in Berlin.
    fn berlin() -> Clock {
        Clock {
            now: 1_789_456_500,
            zone: chrono_tz::Europe::Berlin,
        }
    }

    #[test]
    fn the_day_starts_at_midnight_of_this_place() {
        let clock = berlin();
        assert_eq!(date(&clock, false), "Tuesday, September 15");
        assert_eq!(date(&clock, true), "Tue, Sep 15");
        assert_eq!(
            midnight(&clock),
            (1_789_456_500 - (9 * 60 + 15) * 60) * 1000
        );
        // Cairo went from midnight to one o’clock on this day.
        let clock = Clock {
            now: 1_777_034_400,
            zone: chrono_tz::Africa::Cairo,
        };
        assert_eq!(date(&clock, true), "Fri, Apr 24");
        let start = i64::try_from(midnight(&clock) / 1000).unwrap();
        assert_eq!(clock.time(start), "1:00 AM");
    }

    #[test]
    fn the_greeting_and_the_next_meeting_follow_the_time() {
        let clock = berlin();
        assert_eq!(greeting(&clock, "Alex"), "Good morning, Alex");
        assert_eq!(greeting(&clock, ""), "Good morning");
        let at = |hours: i64| Clock {
            now: clock.now + hours * 3600,
            zone: clock.zone,
        };
        assert_eq!(greeting(&at(3), "Alex"), "Good afternoon, Alex");
        assert_eq!(greeting(&at(9), "Alex"), "Good evening, Alex");
        let event = |title: &str, seconds: i64| Coming {
            title: title.into(),
            start: clock.now + seconds,
            minutes: 15,
            account: "Work".into(),
        };
        let events = [event("Planning", -90), event("Team standup", 15 * 60)];
        assert_eq!(
            next_after(&events, &clock),
            Some((1, "Team standup in 15 min".into()))
        );
        let events = [event("Team standup", 20)];
        assert_eq!(
            next_after(&events, &clock),
            Some((0, "Team standup now".into()))
        );
        assert_eq!(next_after(&[event("Over", -61)], &clock), None);
    }

    #[test]
    fn a_step_on_the_card_of_a_goal_is_counted_and_not_listed() {
        let mut rows = [entry("implement"), entry("letter")];
        rows[0].carded = true;
        let mut open = Opened::default();
        assert_eq!(open.among(&rows), Some("letter".into()));
    }

    #[test]
    fn geni_prepares_the_meeting_that_comes_next() {
        let clock = berlin();
        let event = |title: &str, minutes: i64| Coming {
            title: title.into(),
            start: clock.now + minutes * 60,
            minutes: 15,
            account: "Work".into(),
        };
        let events = [event("Planning", -5), event("Team standup", 15)];
        assert_eq!(
            prepare(&events, &clock),
            "Prepare me for “Team standup” at 9:30 AM today."
        );
        assert_eq!(prepare(&events[..1], &clock), "Show today’s agenda.");
        let p = crate::theme::palette(&egui::Visuals::dark());
        let shown = rows(p, &events, &clock);
        assert_eq!(
            (&*shown[1].time, &*shown[1].detail),
            ("9:30 AM", "15 min · Work")
        );
    }
}
