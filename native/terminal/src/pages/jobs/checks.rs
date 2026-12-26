//! The checks that background agents of a paired computer make. Both apps
//! read them from the reports of that computer, and Scheduled lists them.
use super::{Cadence, Checks, Plan, PlanKey, check_times};
use crate::pages::{accounts::account, inbox::Here, status::Standing};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use togle_session::{JobState, Service, group_reports::CheckStatus};

/// Why this device can't end the checks.
pub const FIXED: &str = "To remove this check, use the owning computer or the device with the original setup permission.";
pub const AWAY: &str = "Reconnect the original computer to check this source.";

/// A host that is awake starts a check well within this time.
const LATE: i64 = 15 * 60;

/// Whether the time of a check passed without one.
pub fn overdue(at: i64, now: DateTime<Utc>) -> bool {
    now.timestamp().saturating_sub(at) > LATE
}

/// [`overdue`] for a source of a paired computer.
pub fn late(check: &CheckStatus, now: DateTime<Utc>) -> bool {
    check.enabled && check.next_at.is_some_and(|at| overdue(at, now))
}

/// When the next check comes, or when it should have come.
pub fn due(at: i64, zone: Tz, now: DateTime<Utc>) -> String {
    match overdue(at, now) {
        true => format!("Overdue · {}", past(at, zone, now)),
        false => ahead(at, zone, now),
    }
}

/// "Today at 9:00 AM", "Tomorrow at 9:00 AM", "Mon at 9:00 AM".
pub fn ahead(at: i64, zone: Tz, now: DateTime<Utc>) -> String {
    let Some(at) = DateTime::from_timestamp(at, 0) else {
        return "Not scheduled".into();
    };
    let (at, now) = (at.with_timezone(&zone), now.with_timezone(&zone));
    let day = match (at.date_naive() - now.date_naive()).num_days() {
        0 => "Today".to_owned(),
        1 => "Tomorrow".into(),
        2..=6 => at.format("%a").to_string(),
        _ => at.format("%b %-d").to_string(),
    };
    format!("{day} at {}", at.format("%-I:%M %p"))
}

/// The time today, else the day with the time.
pub fn past(at: i64, zone: Tz, now: DateTime<Utc>) -> String {
    let Some(at) = DateTime::from_timestamp(at, 0) else {
        return String::new();
    };
    let (at, now) = (at.with_timezone(&zone), now.with_timezone(&zone));
    let time = at.format("%-I:%M %p");
    match (now.date_naive() - at.date_naive()).num_days() {
        0 => time.to_string(),
        1 => format!("Yesterday {time}"),
        _ => format!("{} {time}", at.format("%b %-d")),
    }
}

/// One source of a paired computer and how its checks stand.
#[derive(Clone, Copy)]
pub struct Paired<'a> {
    pub device: &'a str,
    /// The name of that computer.
    pub computer: &'a str,
    pub server: bool,
    /// It can't be reached now.
    pub away: bool,
    pub check: &'a CheckStatus,
    /// How many rows of its report are here.
    pub rows: usize,
}

impl Paired<'_> {
    pub fn account(&self) -> String {
        account(&self.check.source, Some(self.check.service))
    }

    pub fn failed(&self) -> bool {
        matches!(
            self.check.state,
            Some(JobState::Failed | JobState::Interrupted | JobState::Skipped)
        )
    }

    /// When its last report was made. A computer shares a source only with a
    /// report, which can be empty.
    pub fn updated(&self, here: Here) -> Option<String> {
        let at = self.check.checked_at;
        at.map(|at| past(at, here.zone, here.now))
    }

    pub fn next(&self, here: Here) -> String {
        match self.check.next_at.filter(|_| self.check.enabled) {
            Some(at) => due(at, here.zone, here.now),
            None if self.check.paused => "Paused".into(),
            None => "Not scheduled".into(),
        }
    }

    /// How "Check status" describes it.
    pub fn standing(&self, here: Here) -> Standing {
        let service = self.check.service;
        let updated = self.updated(here);
        // The rows of a computer that is away can be gone from this device.
        let counted = service != Service::Calendar && (!self.away || self.rows > 0);
        Standing {
            service,
            account: self.account(),
            computer: self.computer.to_owned(),
            count: (counted && updated.is_some()).then_some(self.rows),
            // Its computer doesn't say when a check failed.
            last: updated.clone().map(|at| match self.failed() {
                true => (true, String::new()),
                false => (false, at),
            }),
            updated,
            checking: self.check.state.is_some_and(JobState::active),
            next: self.next(here),
            overdue: late(self.check, here.now),
            away: self.away,
            github: self.check.github.clone(),
            held: self.check.held,
        }
    }

    /// A source without rows loses its name for a while, so its schedule
    /// tells it apart. Only an older host doesn't name that.
    pub fn key(&self) -> PlanKey {
        let service = self.check.service.key();
        PlanKey::Checks {
            pairing: self.device.to_owned(),
            source: match self.check.job {
                Some(job) => format!("{service} {job}"),
                None => format!("{service} {}", self.check.source),
            },
        }
    }

    /// The entry on Scheduled. None for a source without a schedule.
    pub fn plan(&self, here: Here) -> Option<Plan> {
        let check = self.check;
        let next = check.next_at.filter(|_| check.enabled);
        let next = next.and_then(|at| DateTime::from_timestamp(at, 0));
        let next = next.map(|at| at.with_timezone(&here.zone));
        if next.is_none() && !check.paused {
            return None;
        }
        let service = check.service;
        let checks = Checks {
            service,
            account: self.account(),
            computer: self.computer.to_owned(),
            when: check_times(service).into(),
            updated: self.updated(here).unwrap_or_else(|| "No report yet".into()),
            next: self.next(here),
            worker: self.computer.to_owned(),
            fixed: Some(FIXED.into()),
        };
        let today = here.now.with_timezone(&here.zone);
        Some(Plan {
            key: self.key(),
            title: checks.title(),
            computer: self.computer.to_owned(),
            server: self.server,
            account: checks.account.clone(),
            tool: String::new(),
            folder: String::new(),
            instructions: None,
            cadence: match service {
                Service::Calendar => Cadence::Every30Minutes,
                _ => Cadence::Weekdays,
            },
            at: next.map_or_else(String::new, |at| at.format("%H:%M").to_string()),
            zone: here.zone_name().into(),
            // Paused checks go on whenever someone resumes them.
            next: Some(next.unwrap_or(today).date_naive().to_string()),
            active: next.is_some(),
            access: self.away.then(|| AWAY.into()),
            blocked: None,
            editable: false,
            runnable: false,
            runs: Vec::new(),
            earlier: false,
            reading: false,
            checks: Some(checks),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::jobs::PlanState;
    use chrono::TimeZone;

    #[test]
    fn a_time_says_which_day_it_is() {
        let now = Utc.with_ymd_and_hms(2026, 12, 24, 12, 0, 0).unwrap();
        let at = |day, hour| {
            let at = Utc.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap();
            at.timestamp()
        };
        assert_eq!(ahead(at(24, 14), Tz::UTC, now), "Today at 2:00 PM");
        assert_eq!(ahead(at(25, 9), Tz::UTC, now), "Tomorrow at 9:00 AM");
        assert_eq!(ahead(at(28, 9), Tz::UTC, now), "Mon at 9:00 AM");
        assert_eq!(past(at(24, 9), Tz::UTC, now), "9:00 AM");
        assert_eq!(past(at(23, 9), Tz::UTC, now), "Yesterday 9:00 AM");
        // The host gets some minutes to start it.
        let soon = now.timestamp() - LATE;
        assert_eq!(due(soon, Tz::UTC, now), "Today at 11:45 AM");
        assert_eq!(due(soon - 1, Tz::UTC, now), "Overdue · 11:44 AM");
        assert_eq!(due(at(22, 9), Tz::UTC, now), "Overdue · Dec 22 9:00 AM");
    }

    /// A computer that slept through a check says nothing until it is back.
    #[test]
    fn a_missed_check_leaves_an_unverified_report() {
        let now = Utc.with_ymd_and_hms(2026, 12, 24, 12, 0, 0).unwrap();
        let here = Here { zone: Tz::UTC, now };
        let check = CheckStatus {
            source: "GitHub · Work".into(),
            service: Service::Github,
            state: Some(JobState::Finished),
            checked_at: Some(now.timestamp() - 27 * 3600),
            enabled: true,
            next_at: Some(now.timestamp() - 3 * 3600),
            partial: false,
            assignment: 0,
            job: Some(4),
            paused: false,
            github: None,
            held: true,
        };
        let stands = |check: &CheckStatus, away| {
            let paired = Paired {
                device: "studio",
                computer: "Studio PC",
                server: false,
                away,
                check,
                rows: 0,
            };
            paired.standing(here)
        };
        let rest = "The latest status isn’t verified. The report from yesterday 9:00 AM is still available.";
        let away = stands(&check, true);
        assert_eq!(
            away.warning(),
            Some(format!("Studio PC is offline. {rest}"))
        );
        assert_eq!(away.count, None, "nobody knows how many items it had");
        let back = stands(&check, false);
        assert_eq!(back.next, "Overdue · 9:00 AM");
        assert_eq!(
            back.warning(),
            Some(format!("The check is overdue. {rest}"))
        );
        // Checks that someone paused aren't late.
        let mut paused = check.clone();
        (paused.enabled, paused.paused) = (false, true);
        assert_eq!(stands(&paused, false).warning(), None);
    }

    #[test]
    fn only_checks_with_a_schedule_are_listed() {
        let now = Utc.with_ymd_and_hms(2026, 12, 24, 12, 0, 0).unwrap();
        let here = Here { zone: Tz::UTC, now };
        let mut check = CheckStatus {
            source: "Email · Work".into(),
            service: Service::Email,
            state: Some(JobState::Finished),
            checked_at: Some(now.timestamp() - 3600),
            enabled: true,
            next_at: Some(now.timestamp() + 21 * 3600),
            partial: false,
            assignment: 0,
            job: Some(4),
            paused: false,
            github: None,
            held: true,
        };
        let plan = |check: &CheckStatus, away| {
            let paired = Paired {
                device: "studio",
                computer: "Studio PC",
                server: false,
                away,
                check,
                rows: 0,
            };
            paired.plan(here)
        };
        let shown = plan(&check, false).unwrap();
        assert_eq!(shown.title, "Work Email checks");
        assert_eq!(shown.state(), PlanState::Active);
        assert_eq!(shown.timing(true), "Weekdays at 9:00 AM");
        let checks = shown.checks.clone().unwrap();
        assert_eq!(checks.updated, "11:00 AM");
        assert_eq!(checks.next, "Tomorrow at 9:00 AM");
        assert_eq!(checks.fixed.as_deref(), Some(FIXED));
        assert_eq!(plan(&check, true).unwrap().access.as_deref(), Some(AWAY));

        (check.enabled, check.next_at, check.paused) = (false, None, true);
        let paused = plan(&check, false).unwrap();
        assert_eq!(paused.state(), PlanState::Paused);
        assert_eq!(paused.checks.unwrap().next, "Paused");
        // The connection stays without a schedule after someone ends them.
        check.paused = false;
        assert!(plan(&check, false).is_none());

        // A computer that keeps the name of its account to itself.
        check.paused = true;
        check.source = "Email".into();
        let unnamed = plan(&check, false).unwrap();
        assert_eq!(unnamed.title, "Email checks");
        assert_eq!(unnamed.key, shown.key, "its page stays open");
    }
}
