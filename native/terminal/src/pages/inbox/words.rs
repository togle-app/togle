//! The words that the desktop and the phone say about a message.
use super::{Review, Way};
use crate::{
    pages::{
        accounts::{due, symbol},
        today::day::clock_here,
    },
    ui::Symbol,
};
use chrono::{DateTime, Datelike, Duration, TimeZone, Timelike, Utc, Weekday};
use chrono_tz::Tz;
use std::fmt::Display;
use togle_session::Service;

/// What an agent can read of a question.
const LONGEST: usize = 2000;

/// The icon and the name of a service that a report names, or maybe not.
pub fn kind(service: Option<Service>) -> (Symbol, &'static str) {
    match service {
        Some(service) => (symbol(service), service.label()),
        None => (Symbol::Mail, "Update"),
    }
}

/// What a service calls one of its messages, and where all of it is.
pub fn thing(service: Option<Service>) -> (&'static str, &'static str) {
    match service {
        Some(Service::Email) => ("email", "your mail"),
        Some(Service::Slack) => ("thread", "Slack"),
        Some(Service::Jira) => ("issue", "Jira"),
        Some(Service::Github) => ("thread", "GitHub"),
        Some(Service::Calendar) | None => ("update", "its app"),
    }
}

/// Jira and GitHub have comments.
pub fn comments(service: Option<Service>) -> bool {
    matches!(service, Some(Service::Jira | Service::Github))
}

/// The words around the box for a reply.
pub struct Words {
    pub target: String,
    pub to: String,
    pub hint: String,
    pub review: String,
}

pub fn replies(service: Option<Service>, who: Option<&str>, channel: Option<&str>) -> Words {
    let (thing, _) = thing(service);
    let person = who.filter(|_| matches!(service, Some(Service::Email) | None));
    let target = match (channel.filter(|_| service != Some(Service::Email)), person) {
        (Some(channel), _) if comments(service) => format!("Comment on {channel}"),
        (Some(channel), _) => format!("Reply in {channel}"),
        (None, Some(who)) => format!("Reply to {who}"),
        (None, None) if comments(service) => format!("Comment on this {thing}"),
        (None, None) if service == Some(Service::Slack) => format!("Reply in this {thing}"),
        (None, None) => format!("Reply to this {thing}"),
    };
    let to = person.map(|who| format!("To {who}"));
    let first = person.and_then(|who| who.split_whitespace().next());
    let hint = match first {
        Some(first) => format!("Reply to {first}…"),
        None => format!("{target}…"),
    };
    let review = if comments(service) {
        "Review comment"
    } else {
        "Review reply"
    };
    Words {
        to: to.unwrap_or_else(|| target.clone()),
        target,
        hint,
        review: review.into(),
    }
}

/// The request for a draft. With words in the box, it is about them.
pub fn asks_for(service: Option<Service>, words: &str) -> String {
    let kind = if comments(service) {
        "comment"
    } else {
        "reply"
    };
    if words.is_empty() {
        return format!("Draft a {kind}");
    }
    let ask = format!("Improve this {kind} and keep what it says:\n{words}");
    ask.chars().take(LONGEST).collect()
}

/// The time today, the day this week, or else the date.
pub fn when<Z: TimeZone>(at: Option<i64>, zone: &Z, now: DateTime<Utc>) -> String
where
    Z::Offset: Display,
{
    let Some(at) = at.and_then(|at| DateTime::from_timestamp(at, 0)) else {
        return String::new();
    };
    let (at, now) = (at.with_timezone(zone), now.with_timezone(zone));
    match (now.date_naive() - at.date_naive()).num_days() {
        0 => at.format("%-I:%M %p"),
        1 => return "Yesterday".into(),
        2..=6 => at.format("%a"),
        _ => at.format("%b %-d"),
    }
    .to_string()
}

/// Until when a letter waits, such as "Tomorrow · 9 AM".
pub fn until<Z: TimeZone>(at: i64, zone: &Z, now: DateTime<Utc>) -> String
where
    Z::Offset: Display,
{
    let Some(at) = DateTime::from_timestamp(at, 0) else {
        return String::new();
    };
    let (at, now) = (at.with_timezone(zone), now.with_timezone(zone));
    let time = if at.minute() == 0 {
        at.format("%-I %p")
    } else {
        at.format("%-I:%M %p")
    };
    let day = match (at.date_naive() - now.date_naive()).num_days() {
        0 => "Later today".to_owned(),
        1 => "Tomorrow".into(),
        2..=7 if at.weekday() == Weekday::Mon => "Next Monday".into(),
        _ => at.format("%b %-d").to_string(),
    };
    format!("{day} · {time}")
}

/// The times that the snooze offers, with their words.
pub fn snooze_times<Z: TimeZone>(now: DateTime<Z>) -> Vec<(String, i64)>
where
    Z::Offset: Display,
{
    let zone = now.timezone();
    let at = |day: chrono::NaiveDate, hour: u32| {
        let time = day.and_hms_opt(hour, 0, 0)?;
        zone.from_local_datetime(&time).earliest()
    };
    let hour = |at: DateTime<Z>| at.format("%-I %p").to_string();
    let today = now.date_naive();
    let mut all = Vec::new();
    // After three, later today is some hours from now.
    let later = if now.hour() < 15 {
        at(today, 15)
    } else {
        at(today, (now.hour() + 3).min(23)).filter(|at| *at > now)
    };
    if let Some(later) = later {
        let when = later.timestamp();
        all.push((format!("Later today · {}", hour(later)), when));
    }
    let tomorrow = today + Duration::days(1);
    if let Some(morning) = at(tomorrow, 9) {
        let when = morning.timestamp();
        all.push((format!("Tomorrow · {}", hour(morning)), when));
    }
    let mut monday = tomorrow + Duration::days(1);
    while monday.weekday() != Weekday::Mon {
        monday += Duration::days(1);
    }
    if let Some(morning) = at(monday, 9) {
        let when = morning.timestamp();
        all.push((format!("Next Monday · {}", hour(morning)), when));
    }
    all
}

/// Email goes to people by name. Other services answer in a channel or an
/// issue.
fn mail(service: Option<Service>) -> bool {
    matches!(service, Some(Service::Email) | None)
}

fn copies(service: Option<Service>) -> &'static str {
    if comments(service) {
        "comment"
    } else {
        "reply"
    }
}

/// What someone looks over before they copy a reply to the service.
pub fn copy_review(
    service: Option<Service>,
    account: &str,
    title: &str,
    who: Option<&str>,
    channel: Option<&str>,
    route: Way,
) -> Review {
    let mail = mail(service);
    let (label, home) = (kind(service).1, thing(service).1);
    let copies = copies(service);
    Review {
        title: if mail {
            "Review email".into()
        } else {
            format!("Review {label} {copies}")
        },
        from: if mail {
            format!("Sending from {account}")
        } else {
            format!("{account} · {label}")
        },
        address: if mail {
            format!("{account} account")
        } else {
            format!("{} · {title}", channel.unwrap_or(label))
        },
        route,
        confirm: false,
        to: who
            .filter(|_| mail)
            .map(|who| (who.to_owned(), format!("Re: {title}"))),
        note: format!("Togle can’t send it yet. Copy the {copies} and paste it in {home}."),
        problem: None,
        changed: false,
        act: (
            format!("Copy {}", if mail { "email" } else { copies }),
            Some(Symbol::Copy),
        ),
    }
}

/// What the page says once the reply is copied.
pub fn copied(service: Option<Service>) -> String {
    let done = if comments(service) {
        "Comment"
    } else {
        "Reply"
    };
    format!("{done} copied. Paste it in {}.", thing(service).1)
}

/// An address that a mail program takes.
pub fn valid_address(words: &str) -> bool {
    let words = words.trim();
    let Some((name, host)) = words.split_once('@') else {
        return false;
    };
    let clean = |part: &str| {
        !part.is_empty() && !part.contains(|letter: char| letter.is_whitespace() || letter == '@')
    };
    clean(name)
        && clean(host)
        && host
            .rsplit_once('.')
            .is_some_and(|(start, end)| !start.is_empty() && !end.is_empty())
}

/// The clock of this computer, for words about a time.
#[derive(Clone, Copy)]
pub struct Here {
    pub zone: Tz,
    pub now: DateTime<Utc>,
}

impl Here {
    pub fn now() -> Self {
        let clock = clock_here();
        let now = DateTime::from_timestamp(clock.now, 0).unwrap_or_else(Utc::now);
        Self {
            zone: clock.zone,
            now,
        }
    }

    /// Such as "Europe/Berlin".
    pub fn zone_name(&self) -> &'static str {
        self.zone.name()
    }

    /// The time today, the day this week, or else the date.
    pub fn when(&self, at: Option<i64>) -> String {
        when(at, &self.zone, self.now)
    }

    /// Until when a message waits.
    pub fn until(&self, at: i64) -> String {
        until(at, &self.zone, self.now)
    }

    /// A deadline that an agent wrote.
    pub fn due(&self, words: &str) -> String {
        due(
            words,
            self.zone,
            self.now.with_timezone(&self.zone).date_naive(),
        )
    }

    pub fn snoozes(&self) -> Vec<(String, i64)> {
        snooze_times(self.now.with_timezone(&self.zone))
    }

    /// The time of day, and the day when it is not today.
    pub fn moment(&self, at: i64) -> String {
        let Some(at) = DateTime::from_timestamp(at, 0) else {
            return String::new();
        };
        let (at, today) = (
            at.with_timezone(&self.zone),
            self.now.with_timezone(&self.zone),
        );
        if at.date_naive() == today.date_naive() {
            at.format("%-I:%M %p").to_string()
        } else {
            at.format("%b %-d at %-I:%M %p").to_string()
        }
    }
}
