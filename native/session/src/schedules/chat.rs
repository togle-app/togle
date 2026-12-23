//! User-written schedule requests. This recognizer is used on both
//! clients and checked again on the host. A proposed time is expressed
//! in the managing computer's zone.
use super::Repeat;
use crate::geni_workspace::{HostPreference, commands};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Propose { text: String },
    Choose { ticket: String, index: usize },
    Confirm { ticket: String },
    Cancel { ticket: String },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Confirm {
    Schedule,
    Change,
    Remove,
}
impl Confirm {
    pub fn label(self) -> &'static str {
        match self {
            Self::Schedule => "Schedule",
            Self::Change => "Save changes",
            Self::Remove => "Remove",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Choose {
        ticket: String,
        description: String,
        workers: Vec<String>,
    },
    Review {
        ticket: String,
        description: String,
        confirm: Confirm,
    },
    Note(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    New { instructions: String, when: Timing },
    Move { title: String, when: Timing },
    Remove { title: String },
    CheckTime,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timing {
    pub day: Option<String>,
    pub repeat: Option<Repeat>,
    pub time: String,
}

pub fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn unquote(s: &str) -> &str {
    s.trim().trim_matches(['"', '“', '”']).trim()
}

fn clock(hour: &str, minute: Option<&str>, suffix: Option<&str>) -> Option<String> {
    let mut hour: u8 = hour.parse().ok()?;
    let minute: u8 = minute.unwrap_or("00").parse().ok()?;
    if let Some(suffix) = suffix {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12
            + if suffix.eq_ignore_ascii_case("pm") {
                12
            } else {
                0
            };
    }
    (hour < 24 && minute < 60).then(|| format!("{hour:02}:{minute:02}"))
}

static INTRO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:(?:please|can you|could you) )+").unwrap());
static EDIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:move|reschedule) (?:the )?(?:schedule (?:for )?)?(.+?) to (.+)$").unwrap()
});
static REMOVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:remove|delete) (?:the )?(?:schedule (?:for )?)?(.+)$").unwrap()
});
static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:/schedule-agent|schedule (?:an? )?(?:task|job)(?: to)?)(?: |$)").unwrap()
});
static TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(.*?) )??(?:(every weekday|weekdays|daily|every day|tomorrow|today|once|[0-9]{4}-[0-9]{2}-[0-9]{2}) )?(?:at )?([0-9]{1,2})(?::([0-9]{2}))? ?(am|pm)?$").unwrap()
});
static TASK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(review|check|run|summarize|find|prepare|have|ask|use|monitor|build|test|analyze|schedule|report|audit|read|draft) ").unwrap()
});
static EXCLUDED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(meeting|appointment|calendar|invite|call with|sync with|e-?mails?|jira|slack|github|pull requests?)\b").unwrap()
});

pub fn parse(message: &str) -> Option<Intent> {
    if message.len() > 8000 || message.contains(['\r', '\n']) {
        return None;
    }
    let words = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = INTRO.replace(words.trim_end_matches(['.', '!', '?']), "");
    let command = COMMAND.find(&text);
    if command.is_none() && EXCLUDED.is_match(&text) {
        return None;
    }
    if let Some(capture) = REMOVE.captures(&text) {
        let title = unquote(&capture[1]).to_owned();
        return (!title.is_empty()).then_some(Intent::Remove { title });
    }
    let edit = EDIT.captures(&text);
    let tail = edit.as_ref().map_or_else(
        || &text[command.as_ref().map_or(0, |m| m.end())..],
        |c| &c[2],
    );
    let Some(m) = TIME.captures(tail) else {
        return edit.is_some().then_some(Intent::CheckTime);
    };
    let prefix = unquote(m.get(1).map_or("", |m| m.as_str()));
    let cadence = m
        .get(2)
        .map_or(String::new(), |m| m.as_str().to_ascii_lowercase());
    let repeat = match cadence.as_str() {
        "every weekday" | "weekdays" => Some(Repeat::Weekdays),
        "daily" | "every day" => Some(Repeat::Daily),
        "once" => Some(Repeat::Once),
        _ => None,
    };
    if edit.is_none()
        && command.is_none()
        && (cadence.is_empty()
            || !TASK.is_match(&text)
            || (text.to_ascii_lowercase().starts_with("schedule ")
                && !matches!(repeat, Some(Repeat::Weekdays | Repeat::Daily))))
    {
        return None;
    }
    let Some(time) = clock(
        &m[3],
        m.get(4).map(|s| s.as_str()),
        m.get(5).map(|s| s.as_str()),
    ) else {
        return Some(Intent::CheckTime);
    };
    let when = Timing {
        day: (repeat.is_none() && !cadence.is_empty()).then_some(cadence),
        repeat,
        time,
    };
    if let Some(edit) = &edit {
        let title = unquote(&edit[1]).to_string();
        if !prefix.is_empty() || title.is_empty() {
            return Some(Intent::CheckTime);
        }
        return Some(Intent::Move { title, when });
    }
    let work = if prefix.to_ascii_lowercase().starts_with("schedule ") {
        unquote(&prefix[9..])
    } else {
        prefix
    };
    if work.is_empty() || work.len() > super::TITLE_BYTES || work.chars().any(char::is_control) {
        return Some(Intent::CheckTime);
    }
    Some(Intent::New {
        instructions: work.to_owned(),
        when,
    })
}

// Only interpret "on …" *after* a complete new task and its time.
// "Check status on staging daily at 9" keeps "on staging" in the work.
static DESTINATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+on\s+").unwrap());
pub fn targeted_task(prompt: &str) -> Option<(&str, HostPreference)> {
    if prompt.len() > 8000 || prompt.contains(['\r', '\n']) {
        return None;
    }
    let text = prompt.trim().trim_end_matches(['.', '!', '?']);
    let suffix = DESTINATION.find_iter(text).last()?;
    let before = &text[..suffix.start()];
    new_task(before)?;
    if commands::service_setup(prompt).is_some() {
        return None;
    }
    Some((before, HostPreference::new(&text[suffix.end()..])?))
}

/// The computers that could take work instead of the one that runs Geni.
#[derive(Clone, Copy, Default)]
pub struct Others {
    pub any: bool,
    /// A server, which stays on for scheduled work.
    pub preferred: bool,
}

/// A named device must be checked even if there are currently no peers.
/// Without a matching report the editor will offer no automatic fallback.
/// A named agent may be on any computer, so all of them are checked.
pub fn review_hosts(prompt: &str, others: Others) -> bool {
    targeted_task(prompt).is_some()
        || new_task(prompt).is_some_and(|(work, _)| {
            others.preferred || (others.any && super::agent::is_named(&work))
        })
}

/// Edits and confirmations must never create a new task on a different device.
pub fn new_task(prompt: &str) -> Option<(String, Timing)> {
    match parse(prompt)? {
        Intent::New { instructions, when } => Some((instructions, when)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn named_work_follows_the_time_and_keeps_project_words_intact() {
        let question = "Review status on staging every weekday at 9 AM on Work PC?";
        let (text, target) = targeted_task(question).unwrap();
        assert_eq!(target.label(), "Work PC");
        let (instructions, when) = new_task(text).unwrap();
        assert_eq!(instructions, "Review status on staging");
        assert_eq!(when.repeat, Some(Repeat::Weekdays));
        assert_eq!(when.time, "09:00");
        let alone = Others::default();
        let computers = Others {
            any: true,
            preferred: false,
        };
        let server = Others {
            any: true,
            preferred: true,
        };
        assert!(review_hosts(question, alone));
        assert!(!review_hosts(text, alone) && !review_hosts(text, computers));
        assert!(review_hosts(text, server));
        let named = "Ask Codex to review builds daily at 10 AM";
        assert!(!review_hosts(named, alone) && review_hosts(named, computers));
        let (named, target) =
            targeted_task("Ask Codex to review builds daily at 10 on TSOL").unwrap();
        assert_eq!(new_task(named).unwrap().0, "Ask Codex to review builds");
        assert_eq!(target.label(), "TSOL");
        assert_eq!(
            targeted_task("Schedule a task to audit logs daily at 23:10 ON “TSOL”")
                .unwrap()
                .1
                .label(),
            "TSOL"
        );
        for prompt in [
            "Check status on staging every weekday at 9 AM",
            "Move release review to 9 AM on TSOL",
            "Remove check on TSOL",
            "Check inbox every weekday at 9 AM on TSOL",
            "Check calendar every weekday at 9 AM on TSOL",
            "Review work daily at 27 on TSOL",
            "Review builds daily at 9 on TSOL\nthen remove it",
        ] {
            assert!(targeted_task(prompt).is_none(), "{prompt}");
        }
    }

    #[test]
    fn an_ordinary_request_matches_the_original_schedule_examples() {
        let Some(Intent::New { instructions, when }) =
            parse("Please Review storefront changes every weekday at 9 AM.")
        else {
            panic!()
        };
        assert_eq!(instructions, "Review storefront changes");
        assert_eq!(
            when,
            Timing {
                time: "09:00".into(),
                day: None,
                repeat: Some(Repeat::Weekdays)
            }
        );
        let Some(Intent::Move { title, when }) =
            parse("Move “Review storefront changes” to 10:30 AM")
        else {
            panic!()
        };
        assert_eq!(title, instructions);
        assert_eq!(when.time, "10:30");
        assert!(when.day.is_none() && when.repeat.is_none());
        assert_eq!(
            parse("Remove Review storefront changes"),
            Some(Intent::Remove { title })
        );
        assert!(
            matches!(parse("reschedule the schedule for QA to tomorrow at 12:15 pm"),
            Some(Intent::Move{title,when}) if title=="QA" && when.time=="12:15" && when.day.as_deref()==Some("tomorrow"))
        );
        assert!(
            matches!(parse("/schedule-agent Test QA 2030-01-12 at 12 am"),Some(Intent::New{instructions,when}) if instructions=="Test QA"&&when.time=="00:00"&&when.day.as_deref()==Some("2030-01-12"))
        );
        assert!(
            matches!(parse("check builds Daily at 5PM"),Some(Intent::New{when,..}) if when.time=="17:00"&&when.repeat==Some(Repeat::Daily))
        );
    }
    #[test]
    fn reject_invalid_time_and_keep_other_workflows_separate() {
        for line in [
            "Review QA daily at 13pm",
            "Test nightly daily at 27:09",
            "Move QA to almost noon",
        ] {
            assert_eq!(parse(line), Some(Intent::CheckTime), "{line}");
        }
        for line in [
            "Review QA at 3pm",
            "Check slack daily at 3pm",
            "Schedule my meeting tomorrow at 9 AM",
            "/schedule-agent Review milestones",
            "Tell me tomorrow at 9 AM",
            "/schedule-agent",
            "Show my scheduled jobs",
            "Remove Jira agent",
            "What does /schedule-agent do?",
            "Yes",
            "Confirm",
        ] {
            assert!(parse(line).is_none(), "{line}");
        }
    }
}
