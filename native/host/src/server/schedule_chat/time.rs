//! Interpret a reviewed clock time in the owning host's time zone.
//! Reject missing local times and keep an existing one-off date on moves.
use anyhow::Result;
use togle_session::{
    Repeat, Schedule,
    schedules::{chat::Timing, timing::first_day},
};

pub(super) fn apply(
    schedule: &mut Schedule,
    when: &Timing,
    existing: bool,
    now: i64,
) -> Result<()> {
    let repeat = when.repeat.unwrap_or(schedule.repeat);
    let keeps = |repeat| matches!(repeat, Repeat::Once | Repeat::Weekly);
    let preserve = (existing && keeps(repeat) && repeat == schedule.repeat)
        .then_some(schedule.first_day.as_str());
    schedule.first_day =
        first_day(when, &schedule.timezone, repeat, preserve, now).map_err(anyhow::Error::msg)?;
    schedule.repeat = repeat;
    schedule.time.clone_from(&when.time);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    fn schedule() -> Schedule {
        Schedule {
            title: "Review".into(),
            instructions: "Check results.".into(),
            profile: "profile-1".into(),
            folder: ".".into(),
            first_day: "2026-12-25".into(),
            time: "10:00".into(),
            timezone: "Europe/Berlin".into(),
            repeat: Repeat::Once,
            service: None,
            meeting: None,
        }
    }
    #[test]
    fn friday_evening_moves_to_monday_in_the_selected_zone() {
        let now = DateTime::parse_from_rfc3339("2026-12-18T21:30:00Z")
            .unwrap()
            .timestamp();
        let mut row = schedule();
        let mut when = Timing {
            time: "08:00".into(),
            day: None,
            repeat: None,
        };
        apply(&mut row, &when, true, now).unwrap();
        assert_eq!(row.first_day, "2026-12-25");
        when.repeat = Some(Repeat::Weekdays);
        apply(&mut row, &when, false, now).unwrap();
        assert_eq!(row.first_day, "2026-12-21");
        when.day = Some("today".into());
        assert!(apply(&mut row, &when, false, now).is_err());
        when.repeat = Some(Repeat::Once);
        when.day = Some("2027-03-28".into());
        when.time = "02:15".into();
        assert!(apply(&mut row, &when, false, now).is_err());
    }
}
