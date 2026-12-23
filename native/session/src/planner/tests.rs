use super::*;

const HOUR: i64 = 3_600;

fn draft(title: &str, start: Option<i64>, minutes: u32) -> Draft {
    Draft {
        title: title.into(),
        start,
        minutes,
        ..Default::default()
    }
}

fn busy(key: u8, title: &str, start: i64, minutes: u32) -> Busy<u8> {
    Busy {
        key,
        title: title.into(),
        start,
        minutes,
        calendar: "Togle".into(),
    }
}

#[test]
fn a_draft_says_what_is_missing() {
    let now = 100 * HOUR;
    let problem = |draft: &Draft| draft.problem(now).unwrap_or_default();
    assert_eq!(problem(&draft("Review", Some(now + HOUR), 30)), "");
    // A private preparation needs no time.
    assert_eq!(problem(&draft("Review", None, 30)), "");
    assert!(problem(&draft("  ", None, 30)).contains("title"));
    assert!(problem(&draft(&"x".repeat(161), None, 30)).contains("160"));
    assert!(problem(&draft("Two\nlines", None, 30)).contains("title"));
    assert!(problem(&draft("Review", None, 4)).contains("5 minutes"));
    assert!(problem(&draft("Review", None, 1_441)).contains("5 minutes"));
    // A meeting that runs now can still be changed.
    assert_eq!(problem(&draft("Review", Some(now - 1_200), 30)), "");
    assert!(problem(&draft("Review", Some(now - 1_800), 30)).contains("passed"));

    let mut invited = Draft {
        guests: vec!["dana@example.com".into()],
        ..draft("Review", Some(now + HOUR), 30)
    };
    assert!(problem(&invited).contains("connected calendar"));
    invited.keeper = Keeper::Google;
    assert_eq!(problem(&invited), "");
    invited.guests.push("dana@example".into());
    assert!(problem(&invited).contains("complete guest email"));
    invited.guests = vec!["dana@example.com".into(); 51];
    assert!(problem(&invited).contains("50"));
    invited.guests.clear();
    invited.start = None;
    assert_eq!(problem(&invited), "Choose a date and time.");
}

#[test]
fn guests_come_from_any_list_that_a_person_pastes() {
    assert_eq!(
        addresses(" Dana@Example.com; lee@example.com,dana@example.com\nkim@example.org "),
        ["dana@example.com", "lee@example.com", "kim@example.org"]
    );
    assert!(addresses(" ;, ").is_empty());
    for wrong in [
        "dana",
        "@example.com",
        "a b@example.com",
        "a@b@c.com",
        "a@.com",
        "a@b.",
    ] {
        assert!(!is_address(wrong), "{wrong}");
    }
    let review = guest_review(
        &["dana@example.com".into(), "lee@example.com".into()],
        &["lee@example.com".into(), "kim@example.com".into()],
    );
    assert_eq!(review.invite, ["kim@example.com"]);
    assert_eq!(review.update, ["lee@example.com"]);
    assert_eq!(review.remove, ["dana@example.com"]);
    assert!(guest_review(&[], &[]).is_empty());
}

#[test]
fn an_overlap_names_only_meetings_of_the_same_calendar() {
    let mut rows = vec![
        busy(1, "Standup", 10 * HOUR, 30),
        busy(2, "Dentist", 10 * HOUR + 600, 60),
        busy(3, "Lunch", 12 * HOUR, 60),
    ];
    rows[1].calendar = "Google Calendar".into();
    let clashes = conflicts(10 * HOUR, 60, &rows, None);
    assert_eq!(
        overlap(&clashes, "Togle").unwrap(),
        "Overlaps Standup, a busy time on another calendar."
    );
    // Meetings that only touch do not overlap, and a meeting never overlaps itself.
    assert!(conflicts(11 * HOUR + 600, 50, &rows, None).is_empty());
    assert_eq!(conflicts(10 * HOUR, 60, &rows, Some(&1)).len(), 1);
    assert_eq!(overlap::<u8>(&[], "Togle"), None);
}

#[cfg(feature = "schedule-time")]
mod days {
    use super::super::agenda::*;
    use super::*;
    use chrono::{NaiveDate, NaiveTime};
    use chrono_tz::{Europe::Vienna, Tz};

    fn clock(zone: Tz, day: &str, time: &str) -> Clock {
        let clock = Clock { now: 0, zone };
        Clock {
            now: at(&clock, day, time),
            zone,
        }
    }

    fn date(day: &str) -> NaiveDate {
        day.parse().unwrap()
    }

    fn time(text: &str) -> NaiveTime {
        NaiveTime::parse_from_str(text, "%H:%M").unwrap()
    }

    fn at(clock: &Clock, day: &str, text: &str) -> i64 {
        clock.at(date(day), time(text)).unwrap()
    }

    #[test]
    fn times_follow_the_clock_of_the_computer_that_owns_the_calendar() {
        let clock = clock(Vienna, "2026-12-15", "12:00");
        let start = at(&clock, "2026-12-15", "13:30");
        assert_eq!(clock.range(Some(start), 30), "1:30 PM – 2:00 PM");
        let late = at(&clock, "2026-12-15", "23:45");
        assert_eq!(clock.range(Some(late), 30), "11:45 PM – 12:15 AM (+1 day)");
        assert_eq!(clock.range(None, 30), "Off calendar");
        let names = ["2026-12-14", "2026-12-15", "2026-12-16", "2026-12-23"]
            .map(|day| clock.day_name(date(day)));
        assert_eq!(names, ["Yesterday", "Today", "Tomorrow", "Wed, Dec 23"]);
        // The clocks skip this hour in spring and repeat this one in autumn.
        assert_eq!(clock.at(date("2026-03-29"), time("02:30")), None);
        let first = at(&clock, "2026-10-25", "02:30");
        assert_eq!(first, at(&clock, "2026-10-25", "01:30") + HOUR);
        let week = week(date("2026-12-20"));
        assert_eq!((week[0], week[6]), (date("2026-12-14"), date("2026-12-20")));
    }

    #[test]
    fn a_free_time_is_on_the_same_day_after_everything_that_overlaps() {
        let clock = clock(Vienna, "2026-12-15", "08:12");
        let day = "2026-12-16";
        let rows = vec![
            busy(1, "Standup", at(&clock, day, "09:00"), 45),
            busy(2, "Interview", at(&clock, day, "09:30"), 40),
            busy(3, "Lunch", at(&clock, day, "11:00"), 60),
        ];
        let nine = at(&clock, day, "09:00");
        assert_eq!(
            clock.free_time(nine, 30, &rows, None),
            Some(at(&clock, day, "10:15"))
        );
        assert_eq!(
            clock.free_time(nine, 60, &rows, None),
            Some(at(&clock, day, "12:00"))
        );
        assert_eq!(clock.free_time(nine, 30, &rows[..1], Some(&1)), Some(nine));
        let night = vec![busy(1, "Release", at(&clock, day, "20:00"), 300)];
        let evening = at(&clock, day, "21:00");
        assert_eq!(clock.free_time(evening, 30, &night, None), None);

        let new = clock.new_meeting(date(day), Keeper::Togle, &rows);
        assert_eq!(
            (new.start, new.minutes),
            (Some(at(&clock, day, "10:15")), 30)
        );
        // Today a new meeting starts in the next quarter that is ten minutes away.
        let empty: [Busy<u8>; 0] = [];
        let late = Clock {
            now: at(&clock, "2026-12-15", "14:07"),
            ..clock
        };
        let new = late.new_meeting(late.today(), Keeper::Togle, &empty);
        assert_eq!(new.start, Some(at(&clock, "2026-12-15", "14:30")));
    }

    fn row(clock: &Clock, day: &str, time: &str, minutes: u32) -> Row {
        Row {
            start: Some(at(clock, day, time)),
            minutes,
            ..Default::default()
        }
    }

    fn titles(groups: &[(String, Vec<usize>)]) -> Vec<&str> {
        groups.iter().map(|(title, _)| title.as_str()).collect()
    }

    #[test]
    fn today_also_shows_what_comes_next_and_what_was() {
        let clock = clock(Vienna, "2026-12-15", "12:00");
        let today = "2026-12-15";
        let mut rows = vec![
            row(&clock, today, "15:00", 30),
            row(&clock, today, "13:00", 30),
            row(&clock, today, "09:00", 30),
            row(&clock, "2026-12-14", "09:00", 30),
            row(&clock, "2026-12-16", "10:00", 30),
            row(&clock, today, "23:30", 60),
            Row {
                minutes: 30,
                text: "Pricing Dana@example.com".into(),
                ..Default::default()
            },
            Row {
                cancelled: true,
                kept: true,
                text: "Old pricing".into(),
                ..Default::default()
            },
            Row {
                cancelled: true,
                ..row(&clock, today, "16:00", 30)
            },
        ];
        let shown = groups(&rows, clock.today(), " ", &clock);
        assert_eq!(
            titles(&shown),
            ["Today", "Tomorrow", "Recent", "Unscheduled", "Saved"]
        );
        assert_eq!(shown[0].1, [1, 0, 5]);
        // The meeting over midnight is listed once, under today.
        assert_eq!(shown[1].1, [4]);
        assert_eq!(shown[2].1, [2, 3]);
        assert_eq!((&shown[3].1[..], &shown[4].1[..]), (&[6][..], &[7][..]));

        // A running call keeps its meeting under today, and an ended one leaves it.
        rows[2].live = true;
        rows[1].over = true;
        let shown = groups(&rows, clock.today(), "", &clock);
        assert_eq!(shown[0].1, [2, 0, 5]);
        assert_eq!(shown[2].1, [1, 3]);

        let other = groups(&rows, date("2026-12-16"), "", &clock);
        assert_eq!(titles(&other), ["Tomorrow"]);
        assert_eq!(other[0].1, [5, 4]);
        let past = groups(&rows, date("2026-12-14"), "", &clock);
        assert_eq!(titles(&past), ["Recent"]);
        assert!(groups(&rows, date("2026-12-20"), "", &clock).is_empty());

        let found = groups(&rows, clock.today(), "PRICING", &clock);
        assert_eq!(titles(&found), ["Meetings", "Saved"]);
        assert_eq!(groups(&rows, clock.today(), "dana@", &clock)[0].1, [6]);
    }

    #[test]
    fn an_empty_day_says_when_its_calendar_was_not_checked() {
        let clock = clock(Vienna, "2026-12-15", "12:00");
        let checked = Checked {
            agent: true,
            connected: true,
            synced_at: Some(clock.now - 600),
            through: Some(clock.now + 7 * 86_400),
            ..Default::default()
        };
        let today = Some(clock.today());
        let say = |row: Checked, day| notice(&[row], day, &clock).unwrap_or_default();
        assert_eq!(say(checked, today), "");
        assert_eq!(notice(&[], today, &clock), None);
        let checking = Checked {
            checking: true,
            ..checked
        };
        assert_eq!(say(checking, today), "Checking calendar…");
        let never = Checked {
            synced_at: None,
            ..checked
        };
        assert!(say(never, today).starts_with("Some meetings may be missing"));
        let direct = Checked {
            connected: true,
            failed: true,
            ..Default::default()
        };
        assert!(say(direct, today).starts_with("Some meetings may be missing"));
        assert!(say(checked, Some(date("2026-12-30"))).contains("did not cover"));
        assert!(say(checked, Some(date("2026-12-14"))).contains("did not cover"));
        // A search looks at every day.
        assert_eq!(say(checked, None), "");
        let old = Checked {
            synced_at: Some(clock.now - 2 * HOUR),
            ..checked
        };
        assert!(say(old, today).contains("out of date"));
    }
}
