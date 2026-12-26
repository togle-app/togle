//! Schedules: what Geni runs and when, as plain data. The page of the tasks
//! lists them and shows one of them.
pub mod checks;
mod named;
pub mod older;
pub mod review;
pub mod rules;

pub use named::named;
use togle_session::Service;

/// Which schedule: one of this computer, one of a paired computer, or the
/// checks that a background agent makes there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlanKey {
    Here(u64),
    Paired { pairing: String, id: u64 },
    Checks { pairing: String, source: String },
}

/// How often it runs. Agents that read the Inbox and the calendar run every
/// half hour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cadence {
    Once,
    Daily,
    Weekdays,
    Weekly,
    Every30Minutes,
}

impl Cadence {
    pub fn name(self) -> &'static str {
        match self {
            Self::Once => "Once",
            Self::Daily => "Daily",
            Self::Weekdays => "Weekdays",
            Self::Weekly => "Weekly",
            Self::Every30Minutes => "Every 30 minutes",
        }
    }
}

/// The parts of the list, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlanState {
    Active,
    NeedsAttention,
    Paused,
    Completed,
}

impl PlanState {
    pub const ALL: [Self; 4] = [
        Self::Active,
        Self::NeedsAttention,
        Self::Paused,
        Self::Completed,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::NeedsAttention => "Needs attention",
            Self::Paused => "Paused",
            Self::Completed => "Completed",
        }
    }
}

/// How one run went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Starting,
    Working,
    Ready,
    Failed,
    Interrupted,
    Skipped,
}

impl RunState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Starting => "Starting",
            Self::Working => "Working",
            Self::Ready => "Ready",
            Self::Failed => "Failed",
            Self::Interrupted => "Interrupted",
            Self::Skipped => "Skipped",
        }
    }
}

/// One run of a schedule.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub key: String,
    pub state: RunState,
    /// Started by its time and not by hand. A paired computer that does not
    /// say leaves it open.
    pub scheduled: Option<bool>,
    /// Day and time in the zone of its computer, as "2026-09-11 16:30".
    pub when: String,
    /// The report, or why it was skipped or failed.
    pub summary: String,
    /// The task that someone made of the report.
    pub task: Option<u64>,
    /// Someone can make a task of the report.
    pub follow_up: bool,
    /// Its session can be opened.
    pub session: bool,
}

/// What a background agent reads, and when it does.
#[derive(Clone, Debug, PartialEq)]
pub struct Checks {
    pub service: Service,
    /// "Work" or "Personal".
    pub account: String,
    pub computer: String,
    /// Such as "Weekdays at 9:00 AM · Europe/Berlin".
    pub when: String,
    pub updated: String,
    pub next: String,
    /// Its computer, project and agent.
    pub worker: String,
    /// Why nobody can end the checks here.
    pub fixed: Option<String>,
}

impl Checks {
    /// Such as "Work Email checks".
    pub fn title(&self) -> String {
        let service = self.service.label();
        match self.named() {
            Some(account) => format!("{account} {service} checks"),
            None => format!("{service} checks"),
        }
    }

    /// The account. A paired computer can keep its name to itself, and then
    /// the name of the service stands there.
    pub fn named(&self) -> Option<&str> {
        Some(self.account.as_str()).filter(|name| *name != self.service.label())
    }
}

/// How often a background agent reads this service.
pub fn check_times(service: Service) -> &'static str {
    match service {
        Service::Calendar => "Every 30 minutes",
        _ => "Weekdays at 9:00 AM",
    }
}

/// One schedule with everything that its page shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub key: PlanKey,
    pub title: String,
    /// The name of its computer.
    pub computer: String,
    pub server: bool,
    /// The account whose agent works on it, and its tool.
    pub account: String,
    pub tool: String,
    /// The full project folder, empty when its computer does not say.
    pub folder: String,
    /// Only what this device may read.
    pub instructions: Option<String>,
    pub cadence: Cadence,
    /// The time of the day, as "16:30".
    pub at: String,
    pub zone: String,
    /// The day of the next run, as "2026-09-18". None after a single run.
    pub next: Option<String>,
    pub active: bool,
    /// Why its computer can't run it or take changes now.
    pub access: Option<String>,
    /// Why Pause or Resume can't be used now.
    pub blocked: Option<String>,
    /// Someone here may edit and remove it.
    pub editable: bool,
    /// It can be started by hand now.
    pub runnable: bool,
    pub runs: Vec<Run>,
    /// It has earlier runs than these.
    pub earlier: bool,
    /// The next part of them is on its way.
    pub reading: bool,
    /// Set for a background agent. Its page is about the source that it reads.
    pub checks: Option<Checks>,
}

impl Plan {
    /// The part of the list that it belongs to.
    pub fn state(&self) -> PlanState {
        match () {
            () if self.next.is_none() => PlanState::Completed,
            () if !self.active => PlanState::Paused,
            () if self.access.is_some() => PlanState::NeedsAttention,
            () => PlanState::Active,
        }
    }

    /// Its computer shares the name and the next run, and nothing else.
    pub fn named_only(&self) -> bool {
        matches!(self.key, PlanKey::Paired { .. }) && self.zone.is_empty()
    }

    /// When it runs. The list says it shorter for what repeats.
    pub fn timing(&self, compact: bool) -> String {
        if let Some(checks) = &self.checks {
            return checks.when.clone();
        }
        let Some(next) = &self.next else {
            return "Completed".into();
        };
        if self.named_only() {
            return match self.active {
                true => format!("Next run {} at {}", day_part(next, "%a, %b %-d"), self.at),
                false => "Paused".into(),
            };
        }
        let short = !self.active || compact && self.cadence != Cadence::Once;
        timing(self.cadence, next, &self.at, &self.zone, short)
    }
}

impl rules::Resolved {
    /// When a new schedule runs first, as its page says it.
    pub fn timing(&self, zone: &str) -> String {
        let cadence = rules::cadence(self.repeat);
        timing(cadence, &self.day, &self.at, zone, false)
    }
}

/// `short` leaves out the day of the next run.
fn timing(cadence: Cadence, next: &str, at: &str, zone: &str, short: bool) -> String {
    if cadence == Cadence::Every30Minutes {
        return cadence.name().into();
    }
    if short {
        let when = match cadence {
            Cadence::Weekly => format!("Every {}", day_part(next, "%A")),
            cadence => cadence.name().to_owned(),
        };
        return format!("{when} · {at} {zone}");
    }
    let day = day_part(next, "%a, %b %-d");
    match cadence {
        Cadence::Once => format!("{day} at {at} {zone}"),
        cadence => format!("{} · {day} at {at} {zone}", cadence.name()),
    }
}

/// A day written in another way, or as it is when it can't be read.
fn day_part(day: &str, form: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map_or_else(|_| day.to_owned(), |date| date.format(form).to_string())
}

/// What someone wants to change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Pause,
    Resume,
    Remove,
    /// One run now. The next scheduled one stays.
    Run,
    /// A new sentence for what and when.
    Edit(String),
    /// A task for the report of this run.
    FollowUp(String),
}
