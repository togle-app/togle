//! What a sentence asks Geni to do by itself: at a time, or now through the
//! to-dos. Only words that plainly say so count. An unclear sentence stays an
//! ordinary task or question.
use crate::Repeat;
use regex::Regex;
use std::sync::LazyLock;

/// The days of a week, from Sunday, as the words name them.
pub const DAYS: [&str; 7] = [
    "sunday",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
];

const DATES: &str = r"(?:tomorrow|today|tonight|once|daily|every (?:day|morning|evening|weekday)|(?:on )?weekdays|(?:every |on |next )?(?:sunday|monday|tuesday|wednesday|thursday|friday|saturday)|(?:on )?\d{4}-\d\d-\d\d)";
const CLOCK: &str = r"(?:\d{1,2}(?::\d\d)?(?:\s*[ap]m)?|noon|midnight)";

/// The words that say when: a day with or without a time, a time with or
/// without a day, or a delay.
fn when() -> String {
    format!(
        r"(?:{DATES}(?: (?:at {CLOCK}|morning|evening|afternoon))?|at {CLOCK}(?: {DATES})?|in \d+ (?:minutes?|hours?))"
    )
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

static LEAD: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^(?:/schedule-agent\b|schedule (?:a |an )?(?:task|job|agent)\b[: ]*|schedule\b|please\b)\s*",
    )
});
static END: LazyLock<Regex> =
    LazyLock::new(|| pattern(&format!(r"(?i)^(.+?)[, ]+({})(?: on (.+))?$", when())));
static BEGIN: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"(?i)^({})[, ]+(.+)$", when())));
static ONLY: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"(?i)^({})$", when())));
static ON: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)^(.+?) on (this computer|[^,]+ (?:pc|computer|laptop|server))$")
});
static CLOCK_AT: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"(?i)\bat ({CLOCK})\b")));
static TOKEN: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(\d+)(?::(\d\d))?\s*([ap]m)?$"));
static NAMED_DAY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\b(sunday|monday|tuesday|wednesday|thursday|friday|saturday)\b"));
static DAILY: LazyLock<Regex> = LazyLock::new(|| pattern(r"\bdaily\b|every (day|morning|evening)"));
static DATE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\d{4}-\d\d-\d\d|today|tomorrow|tonight"));
static RELATIVE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^in (\d+) (minute|hour)"));
static ASKS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^(?:what|when|how|where|which|why|did|is|are|do I|don't|do not|cancel|stop|pause|remove|show|list|reschedule|move|book|can we|am I|do we)\b",
    )
});
static ELSEWHERE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b(?:brief(?:ing)?|inbox|calendar|agenda|available|availability|free (?:time|minutes?|slots?)|messages?|e-?mails?|meetings?|appointments?|invite|call)\b",
    )
});
static LEFT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)\b(every|daily|weekdays|tomorrow|today|at \d|instead of|except|until)\b")
});

/// What a sentence says about a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeRequest {
    /// What to do, without the words for the time.
    pub work: String,
    /// The words for the time.
    pub phrase: Option<String>,
    /// A computer that the sentence names.
    pub named: Option<String>,
    /// The time of the day as "15:00". None for a time that does not exist.
    pub at: Option<String>,
    /// "today", "tomorrow" or a date.
    pub day: Option<String>,
    pub repeat: Repeat,
    /// The named weekday, 0 for Sunday.
    pub weekday: Option<u8>,
    /// A delay from now.
    pub minutes: Option<u64>,
}

/// Reads the time in a sentence, at either end of it.
pub fn time_request(text: &str) -> TimeRequest {
    let raw = LEAD.replace(text.trim(), "");
    let raw = raw.trim_end_matches(['.', '!', '?']).trim();
    let group =
        |found: &regex::Captures<'_>, index| found.get(index).map(|part| part.as_str().to_owned());
    let (mut work, mut phrase, mut named) = if ONLY.is_match(raw) {
        (Some(String::new()), Some(raw.to_owned()), None)
    } else if let Some(found) = END.captures(raw) {
        (group(&found, 1), group(&found, 2), group(&found, 3))
    } else {
        (None, None, None)
    };
    if phrase.is_none()
        && let Some(found) = BEGIN.captures(raw)
    {
        phrase = group(&found, 1);
        let rest = group(&found, 2).unwrap_or_default();
        match ON.captures(&rest) {
            Some(parts) => {
                work = group(&parts, 1);
                named = group(&parts, 2);
            }
            None => {
                work = Some(rest);
                named = None;
            }
        }
    }
    let timing = phrase.as_deref().unwrap_or_default().to_lowercase();
    let token = CLOCK_AT
        .captures(&timing)
        .and_then(|found| group(&found, 1))
        .unwrap_or_else(|| {
            if timing.contains("evening") || timing.contains("tonight") {
                "18".into()
            } else if timing.contains("afternoon") {
                "14".into()
            } else {
                "9".into()
            }
        });
    let weekday = NAMED_DAY.find(&timing).and_then(|found| {
        DAYS.iter()
            .position(|day| *day == found.as_str())
            .map(|day| day as u8)
    });
    let repeat = if weekday.is_some() && timing.contains("every ") {
        Repeat::Weekly
    } else if timing.contains("weekday") {
        Repeat::Weekdays
    } else if DAILY.is_match(&timing) {
        Repeat::Daily
    } else {
        Repeat::Once
    };
    let day = DATE.find(&timing).map(|found| match found.as_str() {
        "tonight" => "today".into(),
        day => day.to_owned(),
    });
    let minutes = RELATIVE.captures(&timing).and_then(|found| {
        let count: u64 = found[1].parse().ok()?;
        count.checked_mul(if &found[2] == "hour" { 60 } else { 1 })
    });
    TimeRequest {
        work: work.map_or_else(|| raw.to_owned(), |work| work.trim().to_owned()),
        phrase,
        named,
        at: clock(&token),
        day,
        repeat,
        weekday,
        minutes,
    }
}

/// "3 pm", "17:30" or "noon" as "15:00", "17:30" and "12:00".
fn clock(token: &str) -> Option<String> {
    match token {
        "noon" => return Some("12:00".into()),
        "midnight" => return Some("00:00".into()),
        _ => {}
    }
    let found = TOKEN.captures(token)?;
    let hour: u32 = found[1].parse().ok()?;
    let minute = found.get(2).map_or("00", |part| part.as_str());
    let half = found.get(3).map(|part| part.as_str());
    if half.is_some() && (hour == 0 || hour > 12) {
        return None;
    }
    let hour = match half {
        Some(half) => hour % 12 + if half == "pm" { 12 } else { 0 },
        None => hour,
    };
    (hour <= 23 && minute.parse::<u32>().ok()? <= 59).then(|| format!("{hour:02}:{minute}"))
}

/// Words about the time that are still in what to do. Such a request is not
/// clear enough to schedule.
pub fn timing_left(work: &str) -> bool {
    LEFT.is_match(work)
}

/// A sentence that asks for work at a time, and not a question about a day,
/// the Inbox or the calendar.
pub fn is_timed_request(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || ASKS.is_match(text) || ELSEWHERE.is_match(text) {
        return false;
    }
    let request = time_request(text);
    !request.work.is_empty() && request.phrase.is_some() && !timing_left(&request.work)
}

static AWAY: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"(?i)^(?:please |(?:can|could|would) you )?",
        r"(?:(?:keep|continue) (?:checking|watching|monitoring)|watch|monitor|check)",
        r"(?: (?:it|this|(?:this |the )?(?:(?:mon|tues|wednes|thurs|fri|satur|sun)day )?",
        r"(?:release|deployment|checks|fix|export|github(?: checks)?)))? (?:even )?(?:while|when|after) ",
        r"(?:(?:my |the )?(?:laptop|computer|pc) ",
        r"(?:sleeps|goes offline|(?:is )?(?:closed|asleep|offline))",
        r"|i close my (?:laptop|computer)|i(?: am|['\u{2019}]m) away)[?.!]?$"
    ))
});

/// A request to keep checking while this computer sleeps or its user is
/// away. Leave questions about specific accounts, tasks and times alone.
pub fn watches_while_away(text: &str) -> bool {
    AWAY.is_match(text.trim())
}

/// A request about the to-dos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkIntent {
    /// No further task starts.
    Stop,
    /// Only the task that is open.
    This,
    /// Every eligible task. `personal` when the words name that account.
    All { personal: bool },
}

static STOP: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^(?:stop after this task|stop (?:automatic tasks|working through (?:my )?(?:tasks|to-?dos))|cancel remaining tasks)$",
    )
});
static THIS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)^(?:do|start|work on|handle|take care of) (?:this|the current) task(?: for me)?$")
});
static ALL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^(?:work through|go through|take care of|do|handle|start|finish|process) (?:all )?(?:my |the )?(?:(work|personal) )?(?:open |remaining |pending )?(?:to-?dos|tasks|to-?do list)(?: (?:for me|one at a time))?$",
    )
});
static PLEASE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^please\s+"));

pub fn work_intent(input: &str) -> Option<WorkIntent> {
    let text = input.trim().trim_end_matches(['.', '!', '?']);
    let text = PLEASE.replace(text, "");
    if STOP.is_match(&text) {
        return Some(WorkIntent::Stop);
    }
    if THIS.is_match(&text) {
        return Some(WorkIntent::This);
    }
    let found = ALL.captures(&text)?;
    let personal = found
        .get(1)
        .is_some_and(|account| account.as_str().eq_ignore_ascii_case("personal"));
    Some(WorkIntent::All { personal })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_requests_ask_for_checks_while_away() {
        for text in [
            "Keep checking while my laptop is closed",
            "Can you monitor the deployment while I’m away?",
            "Please continue watching the Friday release when my laptop sleeps.",
            "Watch this even after I close my laptop",
            "Check the export when the PC goes offline",
            "Keep checking GitHub checks while I am away",
        ] {
            assert!(watches_while_away(text), "{text}");
            assert!(
                !is_timed_request(text) && work_intent(text).is_none(),
                "{text}"
            );
        }
        for text in [
            "What happens while my laptop is closed?",
            "Check my email while I’m away",
            "Stop watching while I’m away",
            "Review the release daily at 9 AM",
            "Create task to keep checking while my laptop is closed",
            "Keep checking",
        ] {
            assert!(!watches_while_away(text), "{text}");
        }
    }

    #[test]
    fn a_time_is_read_at_either_end() {
        for (text, work, day, at, repeat) in [
            (
                "Every weekday at 9 AM, review builds",
                "review builds",
                None,
                "09:00",
                Repeat::Weekdays,
            ),
            (
                "Check staging tomorrow at 3 PM",
                "Check staging",
                Some("tomorrow"),
                "15:00",
                Repeat::Once,
            ),
            (
                "Every Monday at noon, test exports",
                "test exports",
                None,
                "12:00",
                Repeat::Weekly,
            ),
            (
                "Review changes daily at 17:30",
                "Review changes",
                None,
                "17:30",
                Repeat::Daily,
            ),
            (
                "/schedule-agent Run the tests tonight.",
                "Run the tests",
                Some("today"),
                "18:00",
                Repeat::Once,
            ),
        ] {
            let request = time_request(text);
            assert_eq!(request.work, work, "{text}");
            assert_eq!(request.day.as_deref(), day, "{text}");
            assert_eq!(request.at.as_deref(), Some(at), "{text}");
            assert_eq!(request.repeat, repeat, "{text}");
            assert!(is_timed_request(text) || text.starts_with('/'), "{text}");
        }
        let later = time_request("Review logs in 5 minutes");
        assert_eq!(
            (later.work.as_str(), later.minutes),
            ("Review logs", Some(5))
        );
        assert_eq!(time_request("at 4 PM").work, "");
        assert_eq!(time_request("Every Monday at noon, test").weekday, Some(1));
        let named = time_request("Run tests at 10 AM on Unknown machine");
        assert_eq!(named.named.as_deref(), Some("Unknown machine"));
        let before = time_request("Tomorrow at 9, test on Remote PC");
        assert_eq!(
            (before.work.as_str(), before.named.as_deref()),
            ("test", Some("Remote PC"))
        );
        assert_eq!(time_request("Run tests at 28:00").at, None);
        assert_eq!(time_request("Run tests at 13 PM").at, None);
    }

    #[test]
    fn questions_about_a_day_are_not_scheduled() {
        for text in [
            "What needs attention today?",
            "Find 30 free minutes today",
            "Do I have an appointment tomorrow?",
            "Show my tasks tomorrow",
            "Review my email every weekday",
            "Move the meeting tomorrow at 11",
            "Open my calendar tomorrow",
            "What time is my call today?",
            "Review builds",
            "At noon",
        ] {
            assert!(!is_timed_request(text), "{text}");
        }
    }

    #[test]
    fn only_plain_requests_about_the_to_dos_start_or_stop_work() {
        for (words, intent) in [
            (
                "Work through my to-dos",
                WorkIntent::All { personal: false },
            ),
            (
                "Take care of my work tasks.",
                WorkIntent::All { personal: false },
            ),
            (
                "please handle my personal tasks",
                WorkIntent::All { personal: true },
            ),
            (
                "Work through my personal tasks",
                WorkIntent::All { personal: true },
            ),
            ("Start this task", WorkIntent::This),
            ("Work on this task", WorkIntent::This),
            ("Stop after this task", WorkIntent::Stop),
            ("cancel remaining tasks", WorkIntent::Stop),
        ] {
            assert_eq!(work_intent(words), Some(intent), "{words}");
        }
        for words in [
            "Do the dishes",
            "Work through my to-dos tomorrow",
            "Check my to-dos hourly",
            "Stop the tests",
            "Show my tasks",
        ] {
            assert_eq!(work_intent(words), None, "{words}");
        }
    }
}
