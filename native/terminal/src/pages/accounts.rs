//! The accounts that agents read for a person, in the words of the pages.
use crate::ui::Symbol;
use chrono::{DateTime, NaiveDate};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use togle_session::{JobState, Service, group_reports::CheckStatus};

pub mod ask;
pub mod chats;
pub mod coordinator;
mod line;
pub mod panel;
pub mod reply;
pub mod scope;
pub use line::*;
pub use togle_session::service_agents::account;

/// Inbox or Calendar: what Geni coordinates as a whole, and what an agent of
/// one account reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Area {
    #[default]
    Inbox,
    Calendar,
}

impl Area {
    pub const ALL: [Self; 2] = [Self::Inbox, Self::Calendar];

    pub fn name(self) -> &'static str {
        match self {
            Self::Inbox => "Inbox",
            Self::Calendar => "Calendar",
        }
    }

    pub fn symbol(self) -> Symbol {
        match self {
            Self::Inbox => Symbol::Inbox,
            Self::Calendar => Symbol::Calendar2,
        }
    }

    /// The area that reads this service.
    pub fn of(service: Service) -> Self {
        if service.is_inbox() {
            Self::Inbox
        } else {
            Self::Calendar
        }
    }
}

/// The icon of a service.
pub fn symbol(service: Service) -> Symbol {
    match service {
        Service::Email => Symbol::Mail,
        Service::Slack => Symbol::Slack,
        Service::Jira => Symbol::Jira,
        Service::Github => Symbol::Branch,
        Service::Calendar => Symbol::Calendar2,
    }
}

/// An agent writes a deadline in words or as a date.
pub fn due(words: &str, zone: Tz, today: NaiveDate) -> String {
    let words = words.trim();
    let day = |date: NaiveDate| match (date - today).num_days() {
        -1 => "yesterday".to_owned(),
        0 => "today".to_owned(),
        1 => "tomorrow".to_owned(),
        _ => date.format("%b %-d").to_string(),
    };
    if let Ok(date) = words.parse::<NaiveDate>() {
        return format!("Due {}", day(date));
    }
    if let Ok(at) = DateTime::parse_from_rfc3339(words) {
        let at = at.with_timezone(&zone);
        return format!("Due {} at {}", day(at.date_naive()), at.format("%-I:%M %p"));
    }
    let first = words.split_whitespace().next().unwrap_or_default();
    let rest = &words[first.len()..];
    let low = first.to_lowercase();
    match low.as_str() {
        "due" | "overdue" | "by" | "before" | "until" => {
            let mut letters = low.chars();
            let first = letters.next().into_iter().flat_map(char::to_uppercase);
            first.chain(letters).chain(rest.chars()).collect()
        }
        // "By" doesn't go with these.
        "yesterday" | "today" | "tonight" | "tomorrow" | "at" | "in" | "on" | "within" | "as"
        | "now" | "soon" => format!("Due {low}{rest}"),
        "asap" => "Due as soon as possible".to_owned(),
        _ => format!("By {words}"),
    }
}

/// Why the last check on a paired computer brought nothing new.
pub fn trouble(check: &CheckStatus, host: &str) -> Option<String> {
    let source = check.github.as_ref();
    let why = source.and_then(|source| Some(source.trouble?.words(&source.repository, host)));
    if let (Some(JobState::Failed), Some(why)) = (check.state, why) {
        return Some(why);
    }
    Some(match check.state {
        Some(JobState::Failed) => {
            format!("The last check failed. Open this agent on {host} to see what happened.")
        }
        Some(JobState::Interrupted) => {
            format!("The last check was interrupted. Check again on {host}.")
        }
        Some(JobState::Skipped) => format!("The last check was skipped. Check again on {host}."),
        _ if check.partial => "The last check read only a part of the calendar.".into(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_the_middle_of_the_title() {
        let email = Some(Service::Email);
        for (title, name) in [
            ("Email · Work · Codex", "Work"),
            ("Email · Work", "Work"),
            ("Email · Codex · Codex", "Codex"),
            ("Email · Email · Work · Claude Code", "Work"),
            ("Email · Codex", "Codex"),
            ("Email", "Email"),
            ("Morning mail", "Morning mail"),
            ("Email · Ace · Studio · Codex", "Ace · Studio"),
        ] {
            assert_eq!(account(title, email), name, "{title}");
        }
        assert_eq!(account("Work mail · Codex", None), "Work mail");
    }

    /// Only a failed check has a reason, and GitHub CLI names its own.
    #[test]
    fn a_check_through_github_cli_says_what_was_in_the_way() {
        use togle_session::github::{GithubSource, Trouble};
        let mut check: CheckStatus = serde_json::from_value(serde_json::json!({
            "source": "GitHub · Work", "service": "github", "state": "failed",
            "checked_at": 100, "enabled": true, "next_at": null, "partial": false,
        }))
        .unwrap();
        let plain = "The last check failed. Open this agent on VEGA to see what happened.";
        assert_eq!(trouble(&check, "VEGA").as_deref(), Some(plain));
        for why in Trouble::ALL {
            check.state = Some(JobState::Failed);
            check.github = Some(GithubSource {
                repository: "northstar/storefront".into(),
                trouble: Some(why),
            });
            let words = why.words("northstar/storefront", "VEGA");
            assert_eq!(trouble(&check, "VEGA"), Some(words));
            check.state = Some(JobState::Finished);
            assert_eq!(trouble(&check, "VEGA"), None);
        }
    }

    #[test]
    fn a_deadline_reads_like_a_sentence() {
        let today = "2026-09-15".parse().unwrap();
        let zone = chrono_tz::Europe::Berlin;
        for (words, text) in [
            ("2026-09-15", "Due today"),
            ("2026-09-16", "Due tomorrow"),
            ("2026-09-14", "Due yesterday"),
            ("2026-09-18", "Due Sep 18"),
            ("2026-09-15T13:00:00Z", "Due today at 3:00 PM"),
            ("3 PM", "By 3 PM"),
            ("noon", "By noon"),
            ("Friday", "By Friday"),
            ("end of the week", "By end of the week"),
            ("by 3 PM", "By 3 PM"),
            ("BEFORE Friday", "Before Friday"),
            ("Due next week", "Due next week"),
            ("Today at 3 PM", "Due today at 3 PM"),
            ("tomorrow", "Due tomorrow"),
            ("in two days", "Due in two days"),
            ("ASAP", "Due as soon as possible"),
        ] {
            assert_eq!(due(words, zone, today), text, "{words}");
        }
    }
}
