//! Resolve Geni's clock time on the computer that will actually run the job.
//! Neither the phone's time zone nor the Geni host's zone determines the date.
use super::{Repeat, chat::Timing};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeZone, Weekday};
use chrono_tz::Tz;

const FUTURE: &str = "Choose a future time on the computer, for example tomorrow at 10 AM.";

pub fn first_day(
    when: &Timing,
    timezone: &str,
    repeat: Repeat,
    preserve: Option<&str>,
    now: i64,
) -> Result<String, &'static str> {
    let zone = timezone
        .parse::<Tz>()
        .map_err(|_| "Check the computer’s time zone.")?;
    let today = DateTime::from_timestamp(now, 0)
        .ok_or(FUTURE)?
        .with_timezone(&zone)
        .date_naive();
    if repeat == Repeat::Every30Minutes {
        return Err("Edit this schedule in Tasks.");
    }
    // A weekly schedule keeps its weekday when only the time moves.
    if repeat == Repeat::Weekly && when.day.is_none() {
        let weekday = preserve
            .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
            .map_or(today.weekday(), |date| date.weekday());
        let clock = NaiveTime::parse_from_str(&when.time, "%H:%M").map_err(|_| FUTURE)?;
        let mut days = today.iter_days().take(15);
        return days
            .find(|date| {
                date.weekday() == weekday
                    && zone
                        .from_local_datetime(&date.and_time(clock))
                        .earliest()
                        .is_some_and(|value| value.timestamp() > now)
            })
            .map(|date| date.to_string())
            .ok_or(FUTURE);
    }
    let mut day = match when.day.as_deref().or(preserve) {
        Some("today") => today,
        Some("tomorrow") => today.succ_opt().ok_or(FUTURE)?,
        Some(date) => NaiveDate::parse_from_str(date, "%Y-%m-%d").map_err(|_| FUTURE)?,
        None => today,
    };
    let clock = NaiveTime::parse_from_str(&when.time, "%H:%M").map_err(|_| FUTURE)?;
    let timestamp = |date: NaiveDate| {
        zone.from_local_datetime(&date.and_time(clock))
            .earliest()
            .map(|value| value.timestamp())
            .ok_or(FUTURE)
    };
    if when.day.is_none() && preserve.is_none() && timestamp(day)? <= now {
        day = day.succ_opt().ok_or(FUTURE)?;
    }
    if repeat == Repeat::Weekly && timestamp(day)? <= now {
        day = day.checked_add_days(chrono::Days::new(7)).ok_or(FUTURE)?;
    }
    if repeat == Repeat::Weekdays {
        while matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
            day = day.succ_opt().ok_or(FUTURE)?;
        }
    }
    if timestamp(day)? <= now {
        return Err(FUTURE);
    }
    Ok(day.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_same_request_uses_the_chosen_workers_clock() {
        let now = DateTime::parse_from_rfc3339("2026-12-18T08:30:00Z")
            .unwrap()
            .timestamp();
        let when = Timing {
            day: None,
            time: "09:00".into(),
            repeat: Some(Repeat::Weekdays),
        };
        assert_eq!(
            first_day(&when, "UTC", Repeat::Weekdays, None, now),
            Ok("2026-12-18".into())
        );
        assert_eq!(
            first_day(&when, "Europe/Berlin", Repeat::Weekdays, None, now),
            Ok("2026-12-21".into())
        );
        assert!(first_day(&when, "Invalid", Repeat::Weekdays, None, now).is_err());
    }
}
