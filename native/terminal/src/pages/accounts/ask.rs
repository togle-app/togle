//! What a question asks for, as far as that can be told without a model.
use super::Area;
use chrono::{Datelike, NaiveDate, Weekday};
use togle_session::Service;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Intent {
    /// When someone has time.
    Free,
    /// What to prepare for a meeting.
    Brief,
    /// An answer to write.
    Reply,
    /// What needs an answer.
    Summary,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Question {
    /// The account that it names.
    pub account: Option<String>,
    /// It asks about all accounts together.
    pub together: bool,
    /// The one source that it names.
    pub source: Option<Service>,
    pub intent: Intent,
    /// Minutes from midnight.
    pub at: Option<u32>,
    /// Minutes.
    pub duration: Option<u32>,
    /// Days from today.
    pub day: Option<u32>,
    /// The words of the question, in lower case.
    pub words: Vec<String>,
}

impl Question {
    pub fn has(&self, word: &str) -> bool {
        self.words.iter().any(|one| one == word)
    }

    /// One of these words is in it.
    pub fn any(&self, words: &[&str]) -> bool {
        words.iter().any(|word| self.has(word))
    }

    /// It names this person, by the whole name or the first one.
    pub fn names(&self, person: &str) -> bool {
        let name = words(person);
        let Some(first) = name.first() else {
            return false;
        };
        self.has(first) || (name.len() > 1 && self.sentence(&name))
    }

    /// These words are in it one after the other.
    fn sentence(&self, run: &[String]) -> bool {
        self.words.windows(run.len()).any(|words| words == run)
    }

    fn phrase(&self, phrase: &str) -> bool {
        self.sentence(&words(phrase))
    }
}

fn words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let parts = lower.split(|letter: char| !letter.is_alphanumeric() && letter != '’');
    parts
        .map(|part| part.trim_matches('’').to_owned())
        .filter(|part| !part.is_empty())
        .collect()
}

/// Reads a question of this area. `accounts` are the names that it can name.
pub fn read(text: &str, area: Area, accounts: &[&str], today: NaiveDate) -> Question {
    let lower = text.to_lowercase();
    let mut question = Question {
        words: words(text),
        ..Question::default()
    };
    let named: Vec<&str> = accounts
        .iter()
        .copied()
        .filter(|name| {
            let run = words(name);
            !run.is_empty() && question.sentence(&run)
        })
        .collect();
    let groups = ["accounts", "calendars", "inboxes"];
    question.together = named.len() > 1
        || groups.iter().any(|group| {
            ["all", "both", "all my", "both my"]
                .iter()
                .any(|all| question.phrase(&format!("{all} {group}")))
        });
    if !question.together {
        question.account = named.first().map(|name| (*name).to_owned());
    }
    let services = [
        (
            Service::Email,
            question.any(&["email", "emails", "mail", "outlook"]),
        ),
        (Service::Slack, question.has("slack")),
        (Service::Jira, question.has("jira")),
        (Service::Github, question.has("github")),
    ];
    let mut named = services.iter().filter(|(_, found)| *found);
    question.source = match (named.next(), named.next()) {
        (Some((service, _)), None) => Some(*service),
        _ => None,
    };
    question.at = clock(&lower);
    question.duration = minutes(&question);
    question.day = day(&question, today);
    question.intent = intent(&question, area, &lower);
    question
}

/// "Prepare my next meeting" and nothing more. A question with a name or
/// another day in it needs a choice.
pub fn next_meeting(text: &str) -> bool {
    let mut words = words(text);
    if words.first().is_some_and(|word| word == "please") {
        words.remove(0);
    }
    let words = words.join(" ");
    let starts = [
        "prep",
        "prep me",
        "prep for",
        "prep me for",
        "prepare",
        "prepare me",
        "prepare for",
        "prepare me for",
        "brief me on",
        "brief me for",
    ];
    ["meeting", "event", "call", "appointment"]
        .iter()
        .filter_map(|kind| words.strip_suffix(&format!(" next {kind}")))
        .any(|rest| {
            let own = rest.strip_suffix(" my");
            let rest = own.or(rest.strip_suffix(" the")).unwrap_or(rest);
            starts.contains(&rest)
        })
}

/// Who an answer goes to, when the question is only that: "Draft a reply to
/// Maya Chen".
pub fn reply_to(text: &str) -> Option<String> {
    let words = words(text);
    let mut rest = &words[..];
    let mut skip = |options: &[&str]| {
        if rest
            .first()
            .is_some_and(|word| options.contains(&word.as_str()))
        {
            rest = &rest[1..];
            return true;
        }
        false
    };
    skip(&["please"]);
    if skip(&["draft", "write", "prepare"]) {
        skip(&["a"]);
    }
    if !(skip(&["reply", "respond", "response"]) && skip(&["to"])) {
        return None;
    }
    let first = rest.first()?;
    if ["this", "that", "the"].contains(&first.as_str()) {
        return None;
    }
    Some(rest.join(" "))
}

fn intent(question: &Question, area: Area, lower: &str) -> Intent {
    let free = question.any(&["free", "available", "availability", "busy"]);
    let books = question.any(&["book", "invite", "schedule", "reschedule", "move"]);
    if area == Area::Calendar && free && !books {
        return Intent::Free;
    }
    let meeting = lower.contains("meeting")
        && question.any(&["schedule", "book", "plan", "create", "new", "set", "setup"]);
    let plans = (meeting
        || question.has("book")
        || question.has("invite")
        || question.has("schedule")
        || question.phrase("time with")
        || question.phrase("time for"))
        && !question.phrase("my schedule")
        && !question.has("reschedule");
    if plans || question.any(&["connect", "move", "reschedule"]) {
        return Intent::Other;
    }
    if free {
        return Intent::Free;
    }
    let starts = |words: &str| lower.trim_start().starts_with(words);
    if ["prepare a reply", "prepare reply", "prepare a response"]
        .iter()
        .any(|words| starts(words))
    {
        return Intent::Reply;
    }
    if question.any(&["prepare", "prep"]) || question.phrase("brief me") {
        return Intent::Brief;
    }
    let waits = question.any(&["needs", "need"]) && question.any(&["reply", "response"])
        || question.phrase("should i reply")
        || question.phrase("should i answer")
        || question.phrase("waiting on me")
        || question.phrase("waiting for me");
    if area == Area::Inbox && waits {
        return Intent::Summary;
    }
    if !waits && question.any(&["draft", "write", "reply", "respond", "comment"]) {
        return Intent::Reply;
    }
    Intent::Other
}

/// "3 pm", "3:30pm" or "15:00".
fn clock(lower: &str) -> Option<u32> {
    let bytes = lower.as_bytes();
    let digits = |from: usize| {
        let end = bytes[from..]
            .iter()
            .position(|byte| !byte.is_ascii_digit())
            .map_or(bytes.len(), |place| from + place);
        lower[from..end]
            .parse::<u32>()
            .ok()
            .map(|number| (number, end))
    };
    let mut place = 0;
    let mut full = None;
    while place < bytes.len() {
        let starts = bytes[place].is_ascii_digit()
            && (place == 0 || !bytes[place - 1].is_ascii_alphanumeric());
        if !starts {
            place += 1;
            continue;
        }
        let Some((hour, mut end)) = digits(place) else {
            break;
        };
        let mut minute = None;
        if bytes.get(end) == Some(&b':')
            && let Some((found, after)) = digits(end + 1)
            && after - end - 1 == 2
        {
            minute = Some(found);
            end = after;
        }
        let rest = lower[end..].trim_start();
        let half = ["am", "pm"].into_iter().find(|half| {
            rest.strip_prefix(half)
                .is_some_and(|after| !after.starts_with(|letter: char| letter.is_alphanumeric()))
        });
        if let Some(half) = half
            && (1..=12).contains(&hour)
            && minute.unwrap_or_default() < 60
        {
            let afternoon = if half == "pm" { 12 } else { 0 };
            return Some((hour % 12 + afternoon) * 60 + minute.unwrap_or_default());
        }
        if let Some(minute) = minute
            && hour < 24
            && minute < 60
        {
            full.get_or_insert(hour * 60 + minute);
        }
        place = end.max(place + 1);
    }
    full
}

fn minutes(question: &Question) -> Option<u32> {
    let pairs = question.words.windows(2);
    for pair in pairs {
        if let Ok(count) = pair[0].parse::<u32>()
            && [15, 30, 45, 60].contains(&count)
            && pair[1].starts_with("min")
        {
            return Some(count);
        }
    }
    let joined = question.words.iter().find_map(|word| {
        let count: String = word.chars().take_while(char::is_ascii_digit).collect();
        let count: u32 = count.parse().ok()?;
        let unit = word.trim_start_matches(|letter: char| letter.is_ascii_digit());
        ([15, 30, 45, 60].contains(&count) && unit.starts_with("min")).then_some(count)
    });
    let hour = question.phrase("an hour") || question.phrase("1 hour");
    joined.or(hour.then_some(60))
}

fn day(question: &Question, today: NaiveDate) -> Option<u32> {
    if question.has("tomorrow") {
        return Some(1);
    }
    if question.has("today") || question.phrase("this afternoon") {
        return Some(0);
    }
    let names = [
        ("monday", Weekday::Mon),
        ("tuesday", Weekday::Tue),
        ("wednesday", Weekday::Wed),
        ("thursday", Weekday::Thu),
        ("friday", Weekday::Fri),
        ("saturday", Weekday::Sat),
        ("sunday", Weekday::Sun),
    ];
    let found = names.iter().find(|(name, _)| question.has(name))?;
    let ahead = (found.1.num_days_from_monday() + 7 - today.weekday().num_days_from_monday()) % 7;
    Some(ahead)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, area: Area) -> Question {
        // A Tuesday.
        let today = "2026-09-15".parse().unwrap();
        super::read(text, area, &["Work", "Personal"], today)
    }

    #[test]
    fn a_question_names_an_account_a_source_and_what_it_wants() {
        let work = read("Read my work email", Area::Inbox);
        assert_eq!(work.account.as_deref(), Some("Work"));
        assert_eq!(work.source, Some(Service::Email));
        let both = read("What needs a reply in Work and Personal?", Area::Inbox);
        assert!(both.together && both.account.is_none());
        assert_eq!(both.intent, Intent::Summary);
        let all = read("Summarize both accounts", Area::Inbox);
        assert!(all.together);
        for text in [
            "Find 30 free minutes",
            "Find 30 minutes of free time across both calendars",
            "Am I busy tomorrow?",
        ] {
            assert_eq!(read(text, Area::Calendar).intent, Intent::Free, "{text}");
        }
        assert_eq!(read("Draft a reply", Area::Inbox).intent, Intent::Reply);
        assert_eq!(read("Draft an email", Area::Inbox).intent, Intent::Reply);
        assert_eq!(read("Plan my day", Area::Calendar).intent, Intent::Other);
        assert_eq!(
            read("Brief me on the review", Area::Calendar).intent,
            Intent::Brief
        );
        assert_eq!(
            read("Book time with Leo", Area::Calendar).intent,
            Intent::Other
        );
    }

    #[test]
    fn only_a_plain_question_goes_straight_to_one_meeting_or_person() {
        for text in [
            "Prepare my next meeting",
            "Please brief me on the next call.",
            "prep next event",
            "Prepare me for my next appointment",
        ] {
            assert!(next_meeting(text), "{text}");
        }
        for text in [
            "Prepare my next meeting with Leo",
            "Prepare for a meeting",
            "Prepare tomorrow’s next meeting",
            "Move my next meeting",
        ] {
            assert!(!next_meeting(text), "{text}");
        }
        let to = |text| reply_to(text);
        assert_eq!(to("Draft a reply to Maya").as_deref(), Some("maya"));
        assert_eq!(to("Reply to Maya Chen.").as_deref(), Some("maya chen"));
        assert_eq!(to("Draft a reply to the thread"), None);
        assert_eq!(to("Draft a reply"), None);
        assert_eq!(to("What did Maya reply to"), None);
    }

    #[test]
    fn times_and_days_are_read_from_the_words() {
        let question = read(
            "Am I free on Thursday at 3:30 pm for an hour?",
            Area::Calendar,
        );
        assert_eq!(question.at, Some(15 * 60 + 30));
        assert_eq!(question.duration, Some(60));
        assert_eq!(question.day, Some(2));
        assert_eq!(read("free at 14:00", Area::Calendar).at, Some(14 * 60));
        assert_eq!(
            read("15-minute slot today", Area::Calendar).duration,
            Some(15)
        );
        assert_eq!(
            read("free 45min tomorrow", Area::Calendar).duration,
            Some(45)
        );
        assert_eq!(read("free on Monday", Area::Calendar).day, Some(6));
        assert!(read("meet Ana Diaz", Area::Calendar).names("Ana Diaz"));
        assert!(!read("meet Ana", Area::Calendar).names("Anna"));
    }
}
