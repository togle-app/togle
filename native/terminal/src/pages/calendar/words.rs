//! How the Calendar names days, times and lengths.
use chrono::{Datelike, NaiveDate, Timelike};
use togle_session::planner::agenda::Clock;

/// "Berlin" for "Europe/Berlin".
pub fn place(clock: &Clock) -> String {
    let name = clock.zone.name();
    let name = name.rsplit('/').next().unwrap_or(name);
    name.replace('_', " ")
}

/// "Tuesday, September 15", with the year when it is another one.
pub fn date(day: NaiveDate, clock: &Clock) -> String {
    let form = if day.year() == clock.today().year() {
        "%A, %B %-d"
    } else {
        "%A, %B %-d, %Y"
    };
    day.format(form).to_string()
}

/// "Wed, Sep 16"
pub fn short_date(day: NaiveDate) -> String {
    day.format("%a, %b %-d").to_string()
}

/// "9:30" and "AM".
pub fn halves(clock: &Clock, at: i64) -> [String; 2] {
    let time = clock.time(at);
    match time.split_once(' ') {
        Some((time, half)) => [time.to_owned(), half.to_owned()],
        None => [time, String::new()],
    }
}

/// "9:30 – 9:45 AM", or "11:30 AM – 12:15 PM".
pub fn range(clock: &Clock, start: i64, minutes: u32) -> String {
    let end = start + i64::from(minutes) * 60;
    let [from, half] = halves(clock, start);
    let to = clock.time(end);
    let same = clock.day(start) == clock.day(end) && halves(clock, end)[1] == half;
    let from = if same { from } else { format!("{from} {half}") };
    // Midnight is still the end of the same day.
    let next = clock.day(start) != clock.day(end - 1);
    format!("{from} – {to}{}", if next { " (+1 day)" } else { "" })
}

/// How many minutes of its day are over at this time.
pub fn minute(clock: &Clock, at: i64) -> u32 {
    let local = clock.local(at);
    local.map_or(0, |local| local.time().num_seconds_from_midnight() / 60)
}

/// "45 min", "3 h" or "2 h 30 min".
pub fn length(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (hours, 0) if hours >= 2 => format!("{hours} h"),
        (hours, rest) if hours >= 2 => format!("{hours} h {rest} min"),
        _ => format!("{minutes} min"),
    }
}

/// "8 AM"
pub fn hour(hour: u32) -> String {
    let half = if hour < 12 { "AM" } else { "PM" };
    let hour = match hour % 12 {
        0 => 12,
        hour => hour,
    };
    format!("{hour} {half}")
}

/// "Maya" for "maya.chen@northstar.example".
pub fn first_name(address: &str) -> String {
    let name = address.split('@').next().unwrap_or(address);
    let parts = |sign: char| matches!(sign, '.' | '_' | '-' | '+') || sign.is_ascii_digit();
    let first = name.split(parts).find(|part| !part.is_empty());
    let first = first.unwrap_or(name);
    let mut letters = first.chars();
    let big = letters.next().into_iter().flat_map(char::to_uppercase);
    big.chain(letters).collect()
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

    #[test]
    fn times_name_each_half_of_the_day_once() {
        let clock = clock();
        let at = |hour: i64, minute: i64| clock.now + ((hour - 9) * 60 + minute - 15) * 60;
        assert_eq!(clock.time(clock.now), "9:15 AM");
        for (start, minutes, words) in [
            (at(9, 30), 15, "9:30 – 9:45 AM"),
            (at(11, 30), 45, "11:30 AM – 12:15 PM"),
            (at(23, 0), 60, "11:00 PM – 12:00 AM"),
            (at(23, 30), 60, "11:30 PM – 12:30 AM (+1 day)"),
        ] {
            assert_eq!(range(&clock, start, minutes), words);
        }
        assert_eq!(place(&clock), "Berlin");
        let day = clock.today();
        assert_eq!(date(day, &clock), "Tuesday, September 15");
        let next = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
        assert_eq!(date(next, &clock), "Monday, January 4, 2027");
    }

    #[test]
    fn lengths_and_names_stay_short() {
        let lengths = [15, 60, 90, 120, 150].map(length);
        assert_eq!(lengths, ["15 min", "60 min", "90 min", "2 h", "2 h 30 min"]);
        assert_eq!([0, 8, 12, 17].map(hour), ["12 AM", "8 AM", "12 PM", "5 PM"]);
        for (address, name) in [
            ("maya.chen@northstar.example", "Maya"),
            ("leo@northstar.example", "Leo"),
            ("_team-7@example.com", "Team"),
            ("42@example.com", "42"),
        ] {
            assert_eq!(first_name(address), name);
        }
    }
}
