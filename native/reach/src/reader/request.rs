//! What an agent asks while it waits, as its computer shared it.
use serde::Deserialize;
use std::borrow::Cow;

#[derive(Clone, Deserialize)]
pub struct DeviceRequest {
    pub id: String,
    #[serde(flatten)]
    pub prompt: DevicePrompt,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DevicePrompt {
    Question {
        #[serde(default)]
        question: String,
        #[serde(default)]
        choices: Vec<String>,
    },
    Command(DevicePermission),
    /// The agent wants to change files.
    Edit(DevicePermission),
    #[serde(other)]
    Other,
}

/// Something that the agent may do only after a yes.
#[derive(Clone, Default, Deserialize)]
pub struct DevicePermission {
    #[serde(default)]
    command: Option<String>,
    /// The tool of a connected app. The command then holds what it gets.
    #[serde(default)]
    connector: Option<String>,
    #[serde(default)]
    files: Option<Vec<String>>,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    danger: Option<String>,
    /// Binds a decision to exactly this request.
    #[serde(default)]
    approval: Option<String>,
}

/// All that a person reads before they decide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceReview<'a> {
    pub title: String,
    pub folder: &'a str,
    /// The whole command, or the files that would change.
    pub action: Cow<'a, str>,
    /// Why it can do harm.
    pub danger: Option<&'a str>,
    pub approval: &'a str,
}

/// The computer sends this in place of a command that it does not share.
const REVIEW_THERE: &str = "Review this command on its computer";
/// It stands where a password was.
const MASKED: &str = "••••";

impl DeviceRequest {
    /// Only what shows in full can be decided here. Anything else belongs to
    /// the computer that asks.
    pub fn review(&self) -> Option<DeviceReview<'_>> {
        let (permission, edit) = match &self.prompt {
            DevicePrompt::Command(permission) => (permission, false),
            DevicePrompt::Edit(permission) => (permission, true),
            DevicePrompt::Question { .. } | DevicePrompt::Other => return None,
        };
        let approval = permission.approval.as_deref()?;
        let token = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
        let named = !self.id.trim().is_empty() && self.id.len() <= 200;
        if !named || approval.len() != 43 || !approval.bytes().all(token) {
            return None;
        }
        let folder = permission.folder.as_deref();
        let folder = folder.filter(|folder| on_one_line(folder, 1000))?;
        let danger = permission.danger.as_deref();
        if danger.is_some_and(|danger| !on_one_line(danger, 1000)) {
            return None;
        }
        let (title, action) = if edit {
            ("Allow file changes?".to_owned(), permission.changes()?)
        } else {
            let (title, command) = permission.command()?;
            (title, Cow::Borrowed(command))
        };
        Some(DeviceReview {
            title,
            folder,
            action,
            danger,
            approval,
        })
    }
}

impl DevicePermission {
    fn changes(&self) -> Option<Cow<'_, str>> {
        let files = self.files.as_deref()?;
        let whole = (1..=20).contains(&files.len())
            && files.iter().all(|file| on_one_line(file, 400))
            && self.command.is_none()
            && self.connector.is_none();
        whole.then(|| Cow::Owned(files.join("\n")))
    }

    fn command(&self) -> Option<(String, &str)> {
        let command = self.command.as_deref()?;
        if self.files.is_some() || command == REVIEW_THERE || !visible(command, 8000) {
            return None;
        }
        let Some(tool) = self.connector.as_deref() else {
            return Some(("Allow this action?".to_owned(), command));
        };
        let title = connector_title(tool).filter(|_| on_one_line(tool, 256))?;
        let sends = command.strip_prefix(tool)?.strip_prefix('\n')?;
        let sends: serde_json::Value = serde_json::from_str(sends).ok()?;
        sends.is_object().then_some((title, command))
    }
}

/// Nothing in it is hidden or can change how the rest reads.
fn visible(text: &str, most: usize) -> bool {
    let hidden = |ch: char| {
        matches!(ch, '\0'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{ad}'
            | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    !text.trim().is_empty()
        && text.encode_utf16().count() <= most
        && !text.chars().any(hidden)
        && !text.contains(MASKED)
}

fn on_one_line(text: &str, most: usize) -> bool {
    visible(text, most) && !text.contains(['\t', '\n'])
}

/// "mcp__claude_ai_Slack__sendMessage" reads "Slack · Send Message".
fn connector_title(tool: &str) -> Option<String> {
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
    use serde_json::{Value, json};

    fn request(value: Value) -> DeviceRequest {
        serde_json::from_value(value).expect("a request")
    }

    #[test]
    fn a_decision_needs_the_whole_action_in_plain_sight() {
        let token = "a".repeat(43);
        let whole = json!({"id": "1", "kind": "command", "command": "git push\norigin main",
            "folder": "Storefront", "approval": token, "danger": "It changes the server."});
        let shown = request(whole.clone());
        let review = shown.review().expect("nothing is hidden");
        assert_eq!(review.title, "Allow this action?");
        assert_eq!(review.action, "git push\norigin main");
        assert_eq!((review.folder, review.approval), ("Storefront", &*token));
        assert_eq!(review.danger, Some("It changes the server."));
        for (key, value) in [
            ("approval", json!("a".repeat(42))),
            ("approval", json!("ü".repeat(43))),
            ("approval", Value::Null),
            ("folder", json!("Store\nfront")),
            ("folder", Value::Null),
            ("command", json!("rm \u{202e}txt.exe")),
            ("command", json!("export KEY=••••")),
            ("command", json!(REVIEW_THERE)),
            ("command", json!("x".repeat(8001))),
            ("danger", json!("")),
            ("files", json!(["a.txt"])),
            ("id", json!(" ")),
        ] {
            let mut partly = whole.clone();
            partly[key] = value;
            assert_eq!(request(partly).review(), None, "{key}");
        }
    }

    #[test]
    fn changes_to_files_and_connected_apps_say_what_they_are() {
        let token = "b".repeat(43);
        let edit = json!({"id": "2", "kind": "edit", "folder": "Storefront",
            "files": ["src/cart.rs", "src/tax.rs"], "approval": token});
        let shown = request(edit.clone());
        let review = shown.review().expect("both files show");
        assert_eq!(review.title, "Allow file changes?");
        assert_eq!(review.action, "src/cart.rs\nsrc/tax.rs");
        let mut none = edit;
        none["files"] = json!([]);
        assert_eq!(request(none).review(), None);

        let tool = "mcp__claude_ai_Slack__sendMessage";
        let call = |command: String| {
            request(json!({"id": "3", "kind": "command", "folder": "Storefront",
                "connector": tool, "command": command, "approval": "c".repeat(43)}))
        };
        let shown = call(format!("{tool}\n{{\"text\":\"Hi\"}}"));
        let review = shown.review().expect("the message shows");
        assert_eq!(review.title, "Slack · Send Message");
        // What it would send is missing.
        assert_eq!(call(tool.to_owned()).review(), None);
        assert_eq!(call(format!("{tool}\nHi")).review(), None);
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

    #[test]
    fn a_question_and_an_unknown_request_have_no_decision() {
        let question = json!({"id": "4", "kind": "question", "question": "Which one?",
            "choices": ["First"], "approval": "d".repeat(43)});
        assert_eq!(request(question).review(), None);
        let other = request(json!({"id": "5", "kind": "something-new"}));
        assert!(matches!(other.prompt, DevicePrompt::Other));
        assert_eq!(other.review(), None);
    }
}
