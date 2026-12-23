//! What a person should know before they let an agent go on.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestDetails {
    /// The files that would change. A command names none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Why the agent wants to do it, in its own words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Why it can do harm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger: Option<String>,
    /// What the agent would do from then on without asking. It is there only
    /// if the agent offered it for this request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always: Option<String>,
    /// The tool of a connected app. The command then holds what it gets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<String>,
    /// Togle does not know this tool. Only a person at this computer decides.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub here_only: bool,
}

/// "mcp__claude_ai_Slack__sendMessage" reads "Slack · Send Message".
pub fn connector_title(tool: &str) -> Option<String> {
    let name = |text: &str| {
        let known = |ch: char| ch.is_ascii_alphanumeric() || "_.-".contains(ch);
        !text.is_empty() && text.chars().all(known)
    };
    let rest = tool.strip_prefix("mcp__")?;
    // The first mark after at least one character ends the name of the server.
    let end = rest.get(1..)?.find("__")? + 1;
    let (server, action) = (&rest[..end], &rest[end + 2..]);
    if !name(server) || !name(action) {
        return None;
    }
    let server = spaced(server.strip_prefix("claude_ai_").unwrap_or(server));
    let mut words = String::new();
    let mut last = ' ';
    for ch in action.chars() {
        if ch.is_ascii_uppercase() && (last.is_ascii_lowercase() || last.is_ascii_digit()) {
            words.push(' ');
        }
        words.push(ch);
        last = ch;
    }
    let words = spaced(&words);
    let mut letters = words.chars();
    let first = letters.next().filter(|_| !server.is_empty())?;
    let action = first.to_uppercase().chain(letters).collect::<String>();
    Some(format!("{server} · {action}"))
}

fn spaced(text: &str) -> String {
    let words = text.split(['_', '-', ' ']).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Prompt, Question, Yolo};

    #[test]
    fn a_request_from_an_older_host_still_reads() {
        let old =
            r#"{"kind":"command","command":"cargo test","folder":"/a","approve":true,"deny":true}"#;
        let Prompt::Command { details, .. } = serde_json::from_str(old).unwrap() else {
            panic!("not a command");
        };
        assert_eq!(details, RequestDetails::default());
        assert_eq!(serde_json::to_string(&details).unwrap(), "{}");
        let old = r#"{"id":"0","text":"Which?","options":[],"free":true,"secret":false}"#;
        assert!(!serde_json::from_str::<Question>(old).unwrap().plan);
        // It has no switch for it.
        let old = r#"{"enabled":false,"version":0}"#;
        assert!(!serde_json::from_str::<Yolo>(old).unwrap().available);
    }
    #[test]
    fn a_connected_app_and_its_tool_read_as_words() {
        let names = [
            ("mcp__calendar__list-events", Some("calendar · List events")),
            ("mcp__a__b__c", Some("a · B c")),
            ("mcp____b", None),
            ("mcp__calendar", None),
            ("calendar__list", None),
        ];
        for (tool, title) in names {
            assert_eq!(connector_title(tool).as_deref(), title, "{tool}");
        }
    }
}
