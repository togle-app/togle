//! What a person should know before they let an agent go on.
use serde::{Deserialize, Serialize};

/// The host binds this offer to a device, session, and the exact question.
/// An ordinary message must never be interpreted as this action.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuestionAnswer {
    pub request: String,
    pub token: crate::SecretText,
    pub text: String,
}

impl QuestionAnswer {
    pub fn valid_text(text: &str) -> bool {
        !text.trim().is_empty()
            && crate::quote::fits_reply(text)
            && text
                .chars()
                .all(|ch| !ch.is_control() || matches!(ch, '\t' | '\n'))
    }

    pub fn offered(request: &str, token: &crate::SecretText) -> bool {
        request
            .parse::<u64>()
            .is_ok_and(|id| id.to_string() == request)
            && token.0.len() == 43
            && token
                .0
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    }

    pub fn valid(&self) -> bool {
        Self::offered(&self.request, &self.token) && Self::valid_text(&self.text)
    }

    pub fn action(&self, task: &str) -> serde_json::Value {
        serde_json::json!({"what": "reply-text", "task": task, "request": self.request,
            "token": self.token, "text": self.text})
    }
}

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
    /// What sets the command apart from an ordinary one, in plain words: it
    /// runs outside the sandbox of its agent, or in the background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Stands for exactly this request. A decision gives it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
}

/// A request that a person saw before they turned YOLO on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenRequest {
    pub request: u64,
    /// `RequestDetails::mark`. Absent if the host did not give one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
}

/// Whether something runs in another folder than this one of its session. The
/// same folder can be written in several ways.
pub fn in_another_folder(asked: &str, session: &str) -> bool {
    fn plain(path: &str) -> String {
        let path = match path.strip_prefix(r"\\?\UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
        };
        let mut start = path.chars();
        let letter = start.next().is_some_and(|ch| ch.is_ascii_alphabetic());
        let (path, end) = if letter && start.next() == Some(':') || path.starts_with(r"\\") {
            (path.replace('/', r"\").to_lowercase(), '\\')
        } else {
            (path, '/')
        };
        path.trim_end_matches(end).to_owned()
    }
    !asked.is_empty() && plain(asked) != plain(session)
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
    fn a_question_answer_never_serializes_as_an_ordinary_send() {
        let answer = QuestionAnswer {
            request: "7".into(),
            token: crate::SecretText("a".repeat(43)),
            text: "One\nTwo".into(),
        };
        assert!(answer.valid());
        assert_eq!(answer.action("3")["what"], "reply-text");
        let sent = serde_json::to_value(crate::PairedChatAction::Answer(answer)).unwrap();
        assert_eq!(sent["kind"], "answer");
        let restored: crate::PairedChatAction = serde_json::from_value(sent).unwrap();
        assert!(matches!(restored, crate::PairedChatAction::Answer(answer) if answer.valid()));
        for text in ["", " \n\t", "\x1b[2J", "\0", &"🦀".repeat(2001)] {
            assert!(!QuestionAnswer::valid_text(text));
        }
        for (request, token) in [("07", "a"), ("1", "!"), ("", "x")] {
            assert!(!QuestionAnswer::offered(
                request,
                &crate::SecretText(token.repeat(43))
            ));
        }
    }

    #[test]
    fn a_folder_is_another_one_only_if_its_place_differs() {
        let same = [
            ("/work/shop", "/work/shop/"),
            ("/", "/"),
            (r"D:\work\shop", r"d:\Work\shop\"),
            (r"D:\work\shop", "D:/work/shop"),
            (r"\\?\D:\work\shop", r"D:\work\shop"),
            (r"\\?\UNC\server\share", r"\\server\share"),
            // Nothing says where it runs.
            ("", "/work/shop"),
        ];
        for (asked, session) in same {
            assert!(!in_another_folder(asked, session), "{asked}");
        }
        let other = [
            ("/work/shop/api", "/work/shop"),
            ("/work/Shop", "/work/shop"),
            ("/", "/work/shop"),
            (r"D:\work\shop\api", r"D:\work\shop"),
            (r"C:\work\shop", r"D:\work\shop"),
        ];
        for (asked, session) in other {
            assert!(in_another_folder(asked, session), "{asked}");
        }
    }

    /// Neither an earlier window nor an earlier host knows the new fields.
    #[test]
    fn decisions_read_with_and_without_what_the_person_saw() {
        use crate::Action;
        use serde_json::{from_value, json, to_value};
        let tag = |action: &Action| to_value(action).unwrap();
        let old = Action::CodexDecide {
            session: 3,
            request: 7,
            allow: true,
            always: false,
            mark: None,
        };
        let mut sent = tag(&old);
        assert!(sent.get("mark").is_none());
        sent["mark"] = json!("ab");
        let read: Action = from_value(sent).unwrap();
        assert!(matches!(read, Action::CodexDecide { mark: Some(mark), .. } if mark == "ab"));
        let old = Action::SetCodexYolo {
            session: 3,
            enabled: true,
            version: 9,
            seen: None,
        };
        let mut sent = tag(&old);
        assert!(sent.get("seen").is_none());
        let read: Action = from_value(sent.clone()).unwrap();
        assert!(matches!(read, Action::SetCodexYolo { seen: None, .. }));
        sent["seen"] = json!([{"request": 7}, {"request": 8, "mark": "ab"}]);
        let Action::SetCodexYolo { seen, .. } = from_value(sent).unwrap() else {
            panic!("another action");
        };
        let seen = seen.unwrap();
        assert_eq!((seen[0].request, seen[0].mark.as_deref()), (7, None));
        assert_eq!((seen[1].request, seen[1].mark.as_deref()), (8, Some("ab")));
    }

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
