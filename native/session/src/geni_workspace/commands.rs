//! User-side shortcuts shared between the desktop host and its renderers.
use crate::checks::Frequency;

/// Only an explicit request in the composer may open a workspace page.
/// Replies from a provider never pass through this parser.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    Agents,
    Tasks,
    Inbox,
    Meetings,
    Scheduled,
    ScheduleTask(String),
}

impl Page {
    /// A server cannot substitute its own schedule instructions in an open-page reply.
    pub fn matches_schedule(&self, message: &str) -> bool {
        let Self::ScheduleTask(text) = self else {
            return true;
        };
        let anywhere = crate::schedules::chat::Others {
            any: true,
            preferred: true,
        };
        Self::requested(message).as_ref() == Some(self)
            || (text == message.trim() && crate::schedules::chat::review_hosts(message, anywhere))
    }
    pub fn requested(message: &str) -> Option<Self> {
        let text = message.trim();
        let (verb, instructions) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        if verb.eq_ignore_ascii_case("/schedule-agent") {
            return Some(Self::ScheduleTask(instructions.trim().to_owned()));
        }
        Some(match message.trim().to_ascii_lowercase().as_str() {
            "/agents" | "agents" | "show agents" | "open agents" => Self::Agents,
            "/tasks" | "tasks" | "show tasks" | "open tasks" => Self::Tasks,
            "/inbox" | "show inbox" | "open inbox" => Self::Inbox,
            "/meetings" | "show meetings" | "open meetings" | "show calendar" => Self::Meetings,
            "schedule a task" | "schedule a job" => Self::ScheduleTask(String::new()),
            "/scheduled"
            | "scheduled jobs"
            | "show scheduled jobs"
            | "show my scheduled jobs"
            | "open scheduled jobs" => Self::Scheduled,
            _ => return None,
        })
    }
}
/// Interpret only an explicit setup request in the user's own text.
/// The typed result opens a review. No instructions get copied into a
/// background CLI and no words from a model are interpreted as commands.
pub fn service_setup(text: &str) -> Option<crate::Service> {
    service_plan(text)?.first().copied()
}

// The service host owns the actual cadence. A timing phrase here only
// distinguishes recurring setup from a request to read the Inbox once.
fn before_service_timing(text: &str) -> &str {
    [
        " every ",
        " each ",
        " daily",
        " on weekdays",
        " automatically",
        " in the background",
    ]
    .into_iter()
    .filter_map(|marker| text.find(marker))
    .min()
    .map_or(text, |i| &text[..i])
}

/// Keep the device name intact whether it comes before or after the cadence.
pub fn service_host(text: &str) -> Option<super::HostPreference> {
    let text = text
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let lower = text.to_ascii_lowercase();
    for (index, marker) in lower.rmatch_indices(" on ") {
        let start = index + marker.len();
        let name = before_service_timing(&lower[start..]);
        if !matches!(name, "weekdays" | "weekends") {
            return super::HostPreference::new(&text[start..start + name.len()]);
        }
    }
    None
}

/// A single question may request several services. Keep their order and
/// validate every name. Each one still needs its own host report and approval.
pub fn service_plan(text: &str) -> Option<Vec<crate::Service>> {
    use crate::Service;
    let input = text.trim().trim_end_matches(['.', '!', '?']).to_lowercase();
    let clean = input.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = clean.strip_prefix("please ").unwrap_or(&clean);
    match text {
        "/email-agent" => return Some(vec![Service::Email]),
        "/slack-agent" => return Some(vec![Service::Slack]),
        "/jira-agent" => return Some(vec![Service::Jira]),
        "/github-agent" => return Some(vec![Service::Github]),
        "/calendar" => return Some(vec![Service::Calendar]),
        _ => {}
    }
    let text = text
        .strip_prefix("can you ")
        .or_else(|| text.strip_prefix("help me "))
        .unwrap_or(text);
    let (subject, check) = if let Some(subject) = text
        .strip_prefix("check ")
        .or_else(|| text.strip_prefix("monitor "))
    {
        (subject, true)
    } else {
        (
            [
                "set up ",
                "setup ",
                "connect ",
                "configure ",
                "add ",
                "create ",
                "start ",
                "schedule ",
                "manage ",
            ]
            .iter()
            .find_map(|s| text.strip_prefix(s))?,
            false,
        )
    };
    let base = before_service_timing(subject);
    if check && base.len() == subject.len() {
        return None;
    }
    let subject = base.split_once(" on ").map_or(base, |(name, _)| name);
    let names = subject
        .replace(", and ", ",")
        .replace(" and ", ",")
        .replace(" & ", ",");
    let mut services = Vec::new();
    for name in names.split(',') {
        let service = service_name(name.trim())?;
        if !services.contains(&service) {
            services.push(service);
        }
    }
    Some(services)
}

fn service_name(mut subject: &str) -> Option<crate::Service> {
    use crate::Service;
    for prefix in [
        "a ",
        "an ",
        "the ",
        "my ",
        "work ",
        "background ",
        "agent for ",
        "agents for ",
        "my ",
        "the ",
        "work ",
    ] {
        subject = subject.strip_prefix(prefix).unwrap_or(subject);
    }
    let subject = [
        " agent",
        " agents",
        " checks",
        " check",
        " integration",
        " monitoring",
    ]
    .iter()
    .find_map(|s| subject.strip_suffix(s))
    .unwrap_or(subject);
    Some(match subject {
        "email" | "emails" | "e-mail" | "mail" | "gmail" | "inbox" => Service::Email,
        "slack" => Service::Slack,
        "jira" => Service::Jira,
        "github" | "github reviews" | "github pull requests" | "github notifications" => {
            Service::Github
        }
        "calendar" | "meetings" | "meeting" | "google calendar" => Service::Calendar,
        _ => return None,
    })
}

pub fn vps_setup(text: &str) -> bool {
    let input = text
        .trim()
        .trim_end_matches(['.', '?', '!'])
        .to_ascii_lowercase();
    let clean = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean == "/setup-vps" {
        return true;
    }
    let mut text = clean.as_str();
    for prefix in ["please ", "can you ", "help me ", "please "] {
        text = text.strip_prefix(prefix).unwrap_or(text);
    }
    let Some(target) = [
        "set up ",
        "setup ",
        "add ",
        "install ",
        "connect ",
        "configure ",
    ]
    .into_iter()
    .find_map(|s| text.strip_prefix(s)) else {
        return false;
    };
    let target = target
        .strip_prefix("togle on ")
        .or_else(|| target.strip_prefix("togle to "))
        .unwrap_or(target);
    let target = target.trim_end_matches(" to togle");
    let target = ["a ", "my ", "the "]
        .into_iter()
        .find_map(|s| target.strip_prefix(s))
        .unwrap_or(target);
    matches!(target, "vps" | "server" | "linux vps" | "linux server")
}

#[cfg(test)]
mod setup_tests {
    use super::*;
    use crate::Service;
    #[test]
    fn a_group_setup_can_request_separate_checks_without_expanding_its_scope() {
        use Service::*;
        for input in [
            "Help me set up my inbox and meetings",
            "Set up background agents for email and calendar on my VPS",
            "Connect email & my Google Calendar",
            "Set up mail, email and meetings agents",
        ] {
            assert_eq!(service_plan(input), Some(vec![Email, Calendar]), "{input}");
            assert_eq!(service_setup(input), Some(Email));
        }
        assert_eq!(
            service_plan("Manage calendar, Slack, Jira, and email"),
            Some(vec![Calendar, Slack, Jira, Email])
        );
        for input in [
            "Set up inbox and delete my emails",
            "Set up calendar and live meeting support",
            "Set up GitHub and approve my pull requests",
            "Set up email,",
            "Check email and meetings",
            "Set up email and not calendar",
        ] {
            assert!(service_plan(input).is_none(), "{input}");
        }
        for input in [
            "Can you help me set up Togle on my VPS?",
            "setup togle on vps",
            "Please install Togle on a Linux server",
            "Connect my VPS to Togle",
        ] {
            assert!(vps_setup(input), "{input}");
        }
        assert!(!vps_setup("do not set up my VPS"));
        assert!(!vps_setup("setup VPS and run a command"));
    }
    #[test]
    fn service_destination_survives_either_word_order() {
        for input in [
            "Check my email on Work PC every weekday",
            "Check my email daily on Work PC",
            "Check my email ON Work PC on weekdays",
            "Check email each morning on Work PC!",
            "Check email on Work PC in the background",
        ] {
            assert_eq!(service_setup(input), Some(Service::Email), "{input}");
            assert_eq!(service_host(input).unwrap().label(), "Work PC", "{input}");
        }
        assert!(service_host("Check my email on weekdays").is_none());
        assert!(service_setup("Check my email on Work PC").is_none());
    }
    #[test]
    fn new_background_work_requires_an_explicit_request() {
        for (input, service) in [
            ("Set up an email agent", Service::Email),
            ("please check my work email every weekday", Service::Email),
            ("Create a background agent for meetings", Service::Calendar),
            ("Connect my Google Calendar", Service::Calendar),
            ("Schedule Slack checks on my VPS", Service::Slack),
            ("Manage Jira", Service::Jira),
            ("/github-agent", Service::Github),
            (
                "Check my GitHub pull requests every weekday",
                Service::Github,
            ),
            ("Manage my GitHub checks on TSOL", Service::Github),
        ] {
            assert_eq!(service_setup(input), Some(service), "{input}");
        }
        for input in [
            "Do not set up email",
            "/email-agent D:\\Other",
            "check my inbox",
            "Open Meetings",
            "Review the email design every day",
            "Email Alice every weekday",
        ] {
            assert!(service_setup(input).is_none(), "{input}");
        }
        assert!(vps_setup("Set up Togle on my VPS"));
        assert!(!vps_setup("use /setup-vps with this code"));
    }
}

pub fn goal_command(text: &str) -> Option<&str> {
    let text = text.trim();
    for prefix in ["/goal", "my goal is"] {
        if let Some(start) = text.get(..prefix.len())
            && start.eq_ignore_ascii_case(prefix)
            && let Some(rest) = text.get(prefix.len()..)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return Some(rest.trim());
        }
    }
    None
}

pub fn checks_command(prompt: &str) -> Option<Option<Frequency>> {
    let normalized = prompt
        .trim()
        .trim_end_matches(['.', '?'])
        .to_ascii_lowercase()
        .replace("todos", "to-dos");
    Some(match normalized.as_str() {
        "/checks" | "to-do checks" | "show to-do checks" | "work through my to-dos" => None,
        "check my to-dos hourly" | "/checks hourly" => Some(Frequency::Hourly),
        "check my to-dos daily" | "/checks daily" => Some(Frequency::Daily),
        "turn off to-do checks" | "stop checking my to-dos" | "/checks off" => Some(Frequency::Off),
        _ => return None,
    })
}

#[derive(PartialEq, Eq)]
pub enum PreferenceRequest<'a> {
    Open,
    Teach(&'a str),
    Settings,
}

fn split(s: &str) -> (&str, &str) {
    s.split_once(char::is_whitespace)
        .map_or((s, ""), |(head, tail)| (head, tail.trim_start()))
}

pub fn preference(s: &str) -> Option<PreferenceRequest<'_>> {
    let text = s.trim();
    let (key, tail) = split(text);
    match key.to_ascii_lowercase().as_str() {
        "/memory" => return Some(PreferenceRequest::Open),
        "/remember" => return Some(PreferenceRequest::Teach(tail)),
        "/settings" => return Some(PreferenceRequest::Settings),
        _ => {}
    }
    let (verb, words) = if key.eq_ignore_ascii_case("please") {
        split(tail)
    } else {
        (key, tail)
    };
    if verb.eq_ignore_ascii_case("remember") && !words.is_empty() && !text.ends_with('?') {
        let (that, rest) = split(words);
        return Some(PreferenceRequest::Teach(
            if that.eq_ignore_ascii_case("that") && !rest.is_empty() {
                rest
            } else {
                words
            },
        ));
    }
    let clean = text.strip_suffix('?').unwrap_or(text).to_ascii_lowercase();
    if matches!(
        clean.as_str(),
        "what do you know about me"
            | "what do you remember about me"
            | "what have you learned about me"
            | "show my habits"
            | "show habits"
            | "show my preferences"
            | "show preferences"
            | "review my habits"
            | "review habits"
            | "review my preferences"
            | "review preferences"
    ) {
        return Some(PreferenceRequest::Open);
    }
    None
}
