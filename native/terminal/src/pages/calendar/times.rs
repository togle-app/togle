//! Which times a meeting can have, and which ones to offer to someone who
//! asks for one.
use super::words;
use chrono::{Datelike, Days, NaiveDate, NaiveTime, Weekday};
use togle_session::planner::{Busy, MeetingRequest, USUAL_MINUTES, agenda::Clock, conflicts};

/// Meetings start and end between these minutes of the day.
pub const FROM: u32 = 8 * 60 + 30;
pub const TO: u32 = 18 * 60;
/// The lengths that someone can choose.
pub const LENGTHS: [u32; 4] = [15, 30, 45, 60];
/// The design offers the afternoon first.
pub const AFTERNOON: u32 = 14 * 60;
/// How many times a request gets.
const OFFERED: usize = 2;
/// How far ahead a free time is looked for.
const AHEAD: u64 = 14;

/// The clock of this device. A zone without a known name counts as UTC.
pub fn here() -> Clock {
    let zone = iana_time_zone::get_timezone().ok();
    let zone = zone.and_then(|name| name.parse().ok());
    let since = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    Clock {
        now: i64::try_from(since.as_secs()).unwrap_or_default(),
        zone: zone.unwrap_or(chrono_tz::UTC),
    }
}

/// The half hours in which a meeting of this length fits.
pub fn half_hours(minutes: u32) -> impl Iterator<Item = u32> {
    (FROM..TO).step_by(30).filter(move |at| at + minutes <= TO)
}

/// The moment of a minute of a day, unless the clocks skip it.
pub fn moment(clock: &Clock, day: NaiveDate, minute: u32) -> Option<i64> {
    let time = NaiveTime::from_num_seconds_from_midnight_opt(minute * 60, 0)?;
    clock.at(day, time)
}

/// The first day with a free time for the request, and up to two such times.
/// A message that names no time gets one from tomorrow on, on a weekday.
pub fn free<K: PartialEq>(
    request: &MeetingRequest,
    taken: &[Busy<K>],
    clock: &Clock,
) -> (NaiveDate, Vec<i64>) {
    let minutes = request.minutes.unwrap_or(USUAL_MINUTES);
    let length = i64::from(minutes) * 60;
    let tomorrow = clock.today() + Days::new(1);
    let from = request.from;
    // One exact time leaves room for the meeting itself.
    let until = request
        .until
        .map(|until| until.max(from.map_or(until, |from| from + length)));
    let first = from.map_or(tomorrow, |at| clock.day(at.max(clock.now)));
    let furthest = first + Days::new(AHEAD);
    let last = until.map_or(furthest, |at| clock.day(at).clamp(first, furthest));
    for day in first.iter_days().take_while(|day| *day <= last) {
        if from.is_none() && matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
            continue;
        }
        let open: Vec<_> = half_hours(minutes)
            .filter_map(|at| Some((at, moment(clock, day, at)?)))
            .filter(|(_, start)| {
                *start > clock.now
                    && from.is_none_or(|from| *start >= from)
                    && until.is_none_or(|until| start + length <= until)
                    && conflicts(*start, minutes, taken, None).is_empty()
            })
            .collect();
        // Full hours read best, and the afternoon comes first.
        let liked = |keep: &dyn Fn(u32) -> bool, from: &[(u32, i64)]| {
            let some: Vec<_> = from.iter().filter(|(at, _)| keep(*at)).copied().collect();
            if some.is_empty() { from.to_vec() } else { some }
        };
        let open = liked(&|at| at % 60 == 0, &open);
        let open = liked(&|at| at >= AFTERNOON, &open);
        if !open.is_empty() {
            let starts = open.into_iter().map(|(_, start)| start);
            return (day, starts.take(OFFERED).collect());
        }
    }
    (first, Vec::new())
}

/// "Available tomorrow afternoon"
pub fn heading(day: NaiveDate, starts: &[i64], clock: &Clock) -> String {
    if starts.is_empty() {
        return "Let’s check another time".into();
    }
    let morning = starts.iter().map(|at| words::minute(clock, *at) < 12 * 60);
    let part = if morning.clone().all(|early| early) {
        Some("morning")
    } else if morning.clone().all(|early| !early) {
        Some("afternoon")
    } else {
        None
    };
    let days = (day - clock.today()).num_days();
    let day = match days {
        0 => {
            return part.map_or("Available today".into(), |part| {
                format!("Available this {part}")
            });
        }
        1 => "tomorrow".into(),
        2..=6 => day.format("%A").to_string(),
        _ => format!("on {}", day.format("%b %-d")),
    };
    match part {
        Some(part) => format!("Available {day} {part}"),
        None => format!("Available {day}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tuesday, 2026-09-15, 9:15 in Berlin.
    fn clock() -> Clock {
        Clock {
            now: 1_789_456_500,
            zone: chrono_tz::Europe::Berlin,
        }
    }

    /// A time of the day that many days from now.
    fn at(days: u64, hour: u32, minute: u32) -> i64 {
        let clock = clock();
        let day = clock.today() + Days::new(days);
        moment(&clock, day, hour * 60 + minute).unwrap()
    }

    fn taken(start: i64, minutes: u32) -> Busy<u8> {
        Busy {
            key: 1,
            title: "Private title".into(),
            start,
            minutes,
            calendar: "Work".into(),
        }
    }

    fn times(request: &MeetingRequest, busy: &[Busy<u8>]) -> (String, Vec<String>) {
        let clock = clock();
        let (day, starts) = free(request, busy, &clock);
        let shown = starts.iter().map(|at| clock.time(*at)).collect();
        (heading(day, &starts, &clock), shown)
    }

    #[test]
    fn a_request_without_a_time_gets_free_afternoon_hours_of_a_weekday() {
        let request = MeetingRequest::default();
        let (title, shown) = times(&request, &[]);
        assert_eq!(title, "Available tomorrow afternoon");
        assert_eq!(shown, ["2:00 PM", "3:00 PM"]);
        let (title, shown) = times(&request, &[taken(at(1, 14, 0), 90)]);
        assert_eq!(title, "Available tomorrow afternoon");
        assert_eq!(shown[0], "4:00 PM");
        // Wednesday to Friday are full, and nobody meets on the weekend.
        let full: Vec<_> = (1..=3).map(|day| taken(at(day, 8, 30), 570)).collect();
        assert_eq!(times(&request, &full).0, "Available Monday afternoon");
    }

    #[test]
    fn a_request_keeps_to_the_times_that_the_message_names() {
        let morning = MeetingRequest {
            from: Some(at(2, 9, 0)),
            until: Some(at(2, 12, 0)),
            ..MeetingRequest::default()
        };
        let (title, shown) = times(&morning, &[]);
        assert_eq!(title, "Available Thursday morning");
        assert_eq!(shown, ["9:00 AM", "10:00 AM"]);
        // One exact time, at half past.
        let exact = MeetingRequest {
            from: Some(at(1, 15, 30)),
            until: Some(at(1, 15, 30)),
            ..MeetingRequest::default()
        };
        assert_eq!(times(&exact, &[]).1, ["3:30 PM"]);
        let (title, shown) = times(&exact, &[taken(at(1, 15, 0), 60)]);
        assert_eq!(title, "Let’s check another time");
        assert!(shown.is_empty());
    }
}
