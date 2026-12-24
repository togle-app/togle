//! What an agent asks while it waits, as its computer shared it.
use serde::Deserialize;
use std::borrow::Cow;
use togle_session::connector_title;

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
        /// The page of an app that needs a sign-in before Codex can use it.
        #[serde(default, rename = "appSignIn")]
        app: Option<String>,
        #[serde(default, rename = "nativeAnswer")]
        answer: Option<togle_session::SecretText>,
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

/// An app on chatgpt.com that someone has to sign in to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSignIn<'a> {
    pub name: String,
    pub page: &'a str,
}

impl AppSignIn<'_> {
    /// The answers to a request for a sign-in.
    pub const ANSWERS: [&'static str; 2] = ["I’ve signed in", "Skip"];
}

/// The computer sends this in place of a command that it does not share.
const REVIEW_THERE: &str = "Review this command on its computer";
/// It stands where a password was.
const MASKED: &str = "••••";

impl DeviceRequest {
    /// A text reply must target one question in an active conversation.
    pub fn answer_token(&self) -> Option<&togle_session::SecretText> {
        let DevicePrompt::Question {
            answer: Some(token),
            app: None,
            question,
            ..
        } = &self.prompt
        else {
            return None;
        };
        (!question.trim().is_empty() && togle_session::QuestionAnswer::offered(&self.id, token))
            .then_some(token)
    }

    /// Only the public directory of apps, with the words that a computer
    /// uses for it. Any other address stays on the agent's own screen.
    pub fn app_sign_in(&self) -> Option<AppSignIn<'_>> {
        let DevicePrompt::Question {
            question,
            choices,
            app: Some(page),
            ..
        } = &self.prompt
        else {
            return None;
        };
        let path = page.strip_prefix("https://chatgpt.com/apps/")?;
        let (slug, id) = path.strip_suffix('/').unwrap_or(path).split_once('/')?;
        let small = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let any = |byte: u8| byte.is_ascii_alphanumeric();
        let fits = |text: &str, most: usize, letter: &dyn Fn(u8) -> bool, marks: &[u8]| {
            let mut bytes = text.bytes();
            text.len() <= most
                && bytes.next().is_some_and(letter)
                && bytes.all(|byte| letter(byte) || marks.contains(&byte))
        };
        if !fits(slug, 64, &small, b"-") || !fits(id, 96, &any, b"_-") {
            return None;
        }
        let words = slug.split('-').filter(|word| !word.is_empty());
        let words: Vec<_> = words.map(app_word).collect();
        let name = words.join(" ");
        let asks = format!("Sign in to {name} on ChatGPT to use it in Codex.");
        (*question == asks && choices[..] == AppSignIn::ANSWERS).then_some(AppSignIn { name, page })
    }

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

fn app_word(word: &str) -> String {
    match word {
        "github" => "GitHub".into(),
        "gitlab" => "GitLab".into(),
        "onedrive" => "OneDrive".into(),
        "sharepoint" => "SharePoint".into(),
        _ => {
            let mut letters = word.chars();
            let first = letters.next().map(|letter| letter.to_ascii_uppercase());
            first.into_iter().chain(letters).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn request(value: Value) -> DeviceRequest {
        serde_json::from_value(value).expect("a request")
    }

    #[test]
    fn only_an_app_of_the_public_directory_can_ask_for_a_sign_in() {
        let ask = |page: &str, name: &str, last: &str| {
            request(json!({"id": "1", "kind": "question", "appSignIn": page,
                "question": format!("Sign in to {name} on ChatGPT to use it in Codex."),
                "choices": ["I’ve signed in", last]}))
        };
        let page = "https://chatgpt.com/apps/github-issues/asdk_app-1";
        let asked = ask(page, "GitHub Issues", "Skip");
        let app = asked.app_sign_in().expect("a known app");
        assert_eq!((app.name.as_str(), app.page), ("GitHub Issues", page));
        assert!(ask(page, "Gmail", "Skip").app_sign_in().is_none());
        assert!(ask(page, "GitHub Issues", "Later").app_sign_in().is_none());
        for page in [
            "https://chatgpt.com/apps/gmail",
            "https://chatgpt.com/apps/gmail/",
            "https://chatgpt.com/apps/Gmail/1",
            "https://chatgpt.com/apps/gmail/1/2",
            "https://chatgpt.com/apps/gmail/1?next=2",
            "https://chatgpt.com.example/apps/gmail/1",
            "http://chatgpt.com/apps/gmail/1",
        ] {
            assert!(ask(page, "Gmail", "Skip").app_sign_in().is_none(), "{page}");
        }
        let good = "https://chatgpt.com/apps/gmail/1/";
        assert!(ask(good, "Gmail", "Skip").app_sign_in().is_some());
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
