//! What Geni may read for one meeting: the latest words of agents and the findings of Inbox agents that the person picks.
//!
//! The picker shows the summary that Geni gets. It is chosen together with its version, so a source that says something
//! else by then is never used unseen.
use super::Keeper;
use crate::{MeetingSourceId, Provider, Service};
use serde::{Deserialize, Serialize};

pub const MOST_AGENTS: usize = 12;
pub const MOST_REPORTS: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Coding,
    Email,
    Slack,
    Jira,
    Github,
}

impl SourceKind {
    pub const ALL: [Self; 5] = [
        Self::Coding,
        Self::Email,
        Self::Slack,
        Self::Jira,
        Self::Github,
    ];

    pub fn of(service: Service) -> Option<Self> {
        match service {
            Service::Email => Some(Self::Email),
            Service::Slack => Some(Self::Slack),
            Service::Jira => Some(Self::Jira),
            Service::Github => Some(Self::Github),
            Service::Calendar => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Coding => "Coding",
            Self::Email => "Email",
            Self::Slack => "Slack",
            Self::Jira => "Jira",
            Self::Github => "GitHub",
        }
    }
}

/// One source as the picker shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceChoice {
    pub id: MeetingSourceId,
    pub kind: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    pub title: String,
    /// The account and the project.
    pub detail: String,
    pub summary: String,
    /// When it said this, in seconds.
    #[serde(default)]
    pub at: i64,
    pub version: String,
}

/// A source together with the summary that the person saw.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewedSource {
    pub id: MeetingSourceId,
    pub version: String,
}

/// The choices for one meeting and what it uses now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceList {
    pub meeting: u64,
    pub version: u64,
    pub choices: Vec<SourceChoice>,
    pub selected: Vec<MeetingSourceId>,
}

/// A calendar whose owner decides which agent accounts may tell something about its meetings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalendarScope {
    Google,
    Outlook,
    /// The calendar that an agent checks with this job.
    Agent(u64),
}

impl CalendarScope {
    pub fn direct(keeper: Keeper) -> Option<Self> {
        match keeper {
            Keeper::Togle => None,
            Keeper::Google => Some(Self::Google),
            Keeper::Outlook => Some(Self::Outlook),
        }
    }

    pub fn key(self) -> String {
        match self {
            Self::Google => "google".into(),
            Self::Outlook => "outlook".into(),
            Self::Agent(job) => format!("job-{job}"),
        }
    }
}

/// The agent accounts that may supply sources for the meetings of one calendar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarAccess {
    pub calendar: CalendarScope,
    /// Names the calendar's account and this list. A change made from another state is refused.
    pub revision: String,
    /// Accounts by `AgentProfile::schedule_key`.
    pub accounts: Vec<String>,
}

/// What stops this selection, in words for the person.
pub fn limit(selected: impl IntoIterator<Item = SourceKind>) -> Option<&'static str> {
    let (mut agents, mut reports) = (0, 0);
    for kind in selected {
        if kind == SourceKind::Coding {
            agents += 1;
        } else {
            reports += 1;
        }
    }
    if agents > MOST_AGENTS {
        Some("Choose up to 12 coding sessions.")
    } else if reports > MOST_REPORTS {
        Some("Choose up to 24 Inbox agents.")
    } else {
        None
    }
}

fn title_words(title: &str) -> Vec<String> {
    title
        .to_lowercase()
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| word.chars().count() > 3)
        .map(str::to_owned)
        .collect()
}

impl SourceChoice {
    fn matches(&self, words: &[String]) -> usize {
        let text = format!("{} {} {}", self.title, self.detail, self.summary).to_lowercase();
        words
            .iter()
            .filter(|word| text.contains(word.as_str()))
            .count()
    }

    /// Whether it mentions a word of the meeting's title.
    pub fn suggested(&self, title: &str) -> bool {
        self.matches(&title_words(title)) > 0
    }
}

/// The rows that a filter and a search leave, those closest to the meeting's title first and then the newest.
pub fn filter<'a>(
    choices: &'a [SourceChoice],
    kind: Option<SourceKind>,
    query: &str,
    title: &str,
) -> Vec<&'a SourceChoice> {
    let query = query.to_lowercase();
    let near = title_words(title);
    let mut rows: Vec<_> = choices
        .iter()
        .filter(|row| kind.is_none_or(|kind| kind == row.kind))
        .filter(|row| {
            let text = format!(
                "{} {} {} {}",
                row.title,
                row.kind.label(),
                row.detail,
                row.summary
            )
            .to_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        })
        .collect();
    rows.sort_by_key(|row| {
        (
            std::cmp::Reverse(row.matches(&near)),
            std::cmp::Reverse(row.at),
        )
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(id: u64, kind: SourceKind, title: &str, summary: &str, at: i64) -> SourceChoice {
        SourceChoice {
            id: MeetingSourceId::Agent(id),
            kind,
            provider: None,
            title: title.into(),
            detail: "Claude · Work".into(),
            summary: summary.into(),
            at,
            version: "1".into(),
        }
    }

    #[test]
    fn sources_near_the_title_come_first_and_words_narrow_the_list() {
        let rows = [
            choice(1, SourceKind::Coding, "Fix the menu", "Done", 30),
            choice(2, SourceKind::Email, "Mail", "Delivery prices rose", 10),
            choice(3, SourceKind::Coding, "Delivery times", "Prices next", 20),
        ];
        let ids = |rows: Vec<&SourceChoice>| -> Vec<u64> {
            rows.iter()
                .map(|row| match row.id {
                    MeetingSourceId::Agent(id) | MeetingSourceId::Inbox(id) => id,
                })
                .collect()
        };
        let title = "Delivery prices and the rest";
        assert_eq!(ids(filter(&rows, None, "", title)), [3, 2, 1]);
        assert_eq!(ids(filter(&rows, None, " EMAIL prices ", title)), [2]);
        assert_eq!(ids(filter(&rows, Some(SourceKind::Coding), "", "")), [1, 3]);
        assert!(rows[1].suggested(title) && !rows[0].suggested(title));
        // Short words such as "the" suggest nothing.
        assert!(!rows[0].suggested("the and for"));
    }

    #[test]
    fn a_selection_has_room_for_both_kinds() {
        let many = |agents, reports| {
            std::iter::repeat_n(SourceKind::Coding, agents)
                .chain(std::iter::repeat_n(SourceKind::Slack, reports))
        };
        assert_eq!(limit(many(12, 24)), None);
        assert!(limit(many(13, 0)).unwrap().contains("coding"));
        assert!(limit(many(0, 25)).unwrap().contains("Inbox"));
    }
}
