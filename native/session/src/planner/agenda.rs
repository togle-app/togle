//! The days of the Meetings page. The computer that owns the calendar gives the clock and the time zone.
use super::{Busy, Draft, Keeper, USUAL_MINUTES, conflicts};
use chrono::{DateTime, Datelike, Days, MappedLocalTime, NaiveDate, NaiveTime, TimeZone};
use chrono_tz::Tz;

const QUARTER: i64 = 900;

/// A clock with its place.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    pub now: i64,
    pub zone: Tz,
}

impl Clock {
    pub fn local(&self, at: i64) -> Option<DateTime<Tz>> {
        Some(DateTime::from_timestamp(at, 0)?.with_timezone(&self.zone))
    }

    pub fn day(&self, at: i64) -> NaiveDate {
        self.local(at)
            .map_or(NaiveDate::MIN, |local| local.date_naive())
    }

    pub fn today(&self) -> NaiveDate {
        self.day(self.now)
    }

    /// A wall time on this computer. An hour that the clocks skip in spring does not exist, and the hour that repeats in
    /// autumn is its first one.
    pub fn at(&self, day: NaiveDate, time: NaiveTime) -> Option<i64> {
        match self.zone.from_local_datetime(&day.and_time(time)) {
            MappedLocalTime::Single(at) | MappedLocalTime::Ambiguous(at, _) => Some(at.timestamp()),
            MappedLocalTime::None => None,
        }
    }

    /// Today, Tomorrow, Yesterday or a short date such as `Wed, Dec 23`.
    pub fn day_name(&self, day: NaiveDate) -> String {
        let today = self.today();
        if day == today {
            "Today".into()
        } else if Some(day) == today.succ_opt() {
            "Tomorrow".into()
        } else if Some(day) == today.pred_opt() {
            "Yesterday".into()
        } else {
            day.format("%a, %b %-d").to_string()
        }
    }

    pub fn time(&self, at: i64) -> String {
        self.local(at)
            .map_or_else(String::new, |local| local.format("%-I:%M %p").to_string())
    }

    /// `10:00 AM – 10:30 AM`, with a mark when it ends on the next day.
    pub fn range(&self, start: Option<i64>, minutes: u32) -> String {
        let Some(start) = start else {
            return "Off calendar".into();
        };
        let end = start + i64::from(minutes) * 60;
        let next = if self.day(start) == self.day(end) {
            ""
        } else {
            " (+1 day)"
        };
        format!("{} – {}{next}", self.time(start), self.time(end))
    }

    /// The next time without a clash on the same day, from the draft's own start on.
    pub fn free_time<K: PartialEq>(
        &self,
        start: i64,
        minutes: u32,
        busy: &[Busy<K>],
        skip: Option<&K>,
    ) -> Option<i64> {
        let day = self.day(start);
        let mut at = start;
        while self.day(at) == day {
            let Some(end) = conflicts(at, minutes, busy, skip)
                .iter()
                .map(|row| row.end())
                .max()
            else {
                return Some(at);
            };
            let next = up_to_quarter(end);
            if next <= at {
                return None;
            }
            at = next;
        }
        None
    }

    /// A new meeting on a day: at nine, or in the next quarter hour today, half an hour long, where nothing else is.
    pub fn new_meeting<K: PartialEq>(
        &self,
        day: NaiveDate,
        keeper: Keeper,
        busy: &[Busy<K>],
    ) -> Draft {
        let nine = NaiveTime::from_hms_opt(9, 0, 0).and_then(|time| self.at(day, time));
        let soon = up_to_quarter(self.now + 600);
        let start = nine.map_or(soon, |nine| nine.max(soon));
        Draft {
            title: String::new(),
            keeper,
            start: self
                .free_time(start, USUAL_MINUTES, busy, None)
                .or(Some(start)),
            minutes: USUAL_MINUTES,
            guests: Vec::new(),
            ..Draft::default()
        }
    }
}

fn up_to_quarter(at: i64) -> i64 {
    (at + QUARTER - 1).div_euclid(QUARTER) * QUARTER
}

/// Monday to Sunday around a day.
pub fn week(day: NaiveDate) -> [NaiveDate; 7] {
    let monday = day
        .checked_sub_days(Days::new(day.weekday().num_days_from_monday().into()))
        .unwrap_or(day);
    std::array::from_fn(|index| {
        monday
            .checked_add_days(Days::new(index as u64))
            .unwrap_or(monday)
    })
}

/// What the page knows of one meeting when it sorts them into days.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub start: Option<i64>,
    pub minutes: u32,
    pub cancelled: bool,
    /// Its call is being written down now.
    pub live: bool,
    /// Its call ended, whatever the calendar says.
    pub over: bool,
    /// Something was prepared, asked, recorded or shared for it.
    pub kept: bool,
    /// Title, calendar, guests, brief and recap for the search.
    pub text: String,
}

impl Row {
    fn end(&self) -> Option<i64> {
        Some(self.start? + i64::from(self.minutes) * 60)
    }

    fn past(&self, now: i64) -> bool {
        self.over || self.end().is_some_and(|end| end <= now)
    }

    /// Also true for the second day of a meeting that runs over midnight.
    pub fn on(&self, day: NaiveDate, clock: &Clock) -> bool {
        let (Some(start), Some(end)) = (self.start, self.end()) else {
            return false;
        };
        !self.cancelled && clock.day(start) <= day && clock.day(end - 1) >= day
    }
}

/// The titled groups of a day, or of a search, as numbers of the given rows.
pub fn groups(
    rows: &[Row],
    day: NaiveDate,
    query: &str,
    clock: &Clock,
) -> Vec<(String, Vec<usize>)> {
    let mut all: Vec<usize> = (0..rows.len()).collect();
    all.sort_by_key(|&index| rows[index].start.unwrap_or(i64::MAX));
    let pick = |keep: &dyn Fn(&Row) -> bool| -> Vec<usize> {
        all.iter()
            .copied()
            .filter(|&index| keep(&rows[index]))
            .collect()
    };
    let mut groups = Vec::new();
    let mut add = |title: String, rows: Vec<usize>| {
        if !rows.is_empty() {
            groups.push((title, rows));
        }
    };
    let query = query.trim().to_lowercase();
    if !query.is_empty() {
        let found = |row: &Row| row.text.to_lowercase().contains(&query);
        add("Meetings".into(), pick(&|row| found(row) && !row.cancelled));
        add("Saved".into(), pick(&|row| found(row) && row.cancelled));
        return groups;
    }
    let today = clock.today();
    let upcoming = pick(&|row| row.on(day, clock) && (row.live || !row.past(clock.now)));
    let mut later = Vec::new();
    if day == today
        && let Some(tomorrow) = today.succ_opt()
    {
        later = pick(&|row| row.on(tomorrow, clock) && !row.past(clock.now));
        later.retain(|index| !upcoming.contains(index));
    }
    add(clock.day_name(day), upcoming);
    add("Tomorrow".into(), later);
    let mut recent = pick(&|row| {
        !row.cancelled && !row.live && row.past(clock.now) && (day == today || row.on(day, clock))
    });
    recent.sort_by_key(|&index| std::cmp::Reverse(rows[index].start.unwrap_or(0)));
    add("Recent".into(), recent);
    if day == today {
        add(
            "Unscheduled".into(),
            pick(&|row| row.start.is_none() && !row.over && !row.cancelled),
        );
        add("Saved".into(), pick(&|row| row.cancelled && row.kept));
    }
    groups
}

/// How far the last check of a calendar reaches. An empty agenda does not prove that nothing is planned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// An agent reads this calendar. A direct connection refreshes itself.
    pub agent: bool,
    pub connected: bool,
    pub checking: bool,
    pub failed: bool,
    pub synced_at: Option<i64>,
    /// The check covered everything up to here.
    pub through: Option<i64>,
}

/// What the page says above the list. `calendars` are only the visible ones.
pub fn notice(
    calendars: &[Checked],
    day: Option<NaiveDate>,
    clock: &Clock,
) -> Option<&'static str> {
    let any = |check: &dyn Fn(&Checked) -> bool| calendars.iter().any(check);
    if any(&|row| row.agent && row.checking) {
        return Some("Checking calendar…");
    }
    if any(&|row| {
        row.agent && (!row.connected || row.synced_at.is_none() || row.through.is_none())
            || row.connected && row.failed
    }) {
        return Some("Some meetings may be missing. Review calendar sync.");
    }
    if let Some(day) = day
        && any(&|row| match (row.agent, row.synced_at, row.through) {
            (true, Some(from), Some(to)) => day < clock.day(from) || day >= clock.day(to),
            _ => false,
        })
    {
        return Some("The last agent check did not cover this entire day.");
    }
    any(&|row| row.agent && row.synced_at.is_some_and(|at| clock.now - at > 3_600))
        .then_some("The agent calendar may be out of date. Check it again in Calendars.")
}
