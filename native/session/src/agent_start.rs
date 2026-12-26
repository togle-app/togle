//! A new agent together with its first words, and what another program asks
//! of the window that is open on this computer.
use crate::{Provider, Session, Task, TaskAccount, shell};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The most characters of a title someone gives a task or a session.
pub const TITLE_LENGTH: usize = 120;

/// A name as every list shows it: one line of words that a person can read in
/// full. Nothing when it takes more than `most` characters.
pub fn one_line(name: &str, most: usize) -> Option<String> {
    let seen = shell::seen(name);
    let words = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    (words.chars().count() <= most).then_some(words)
}

/// The title that someone gives a new session, or why it can't have it. It
/// has none when nothing is left of the words.
pub fn session_title(words: &str) -> Result<Option<String>, String> {
    let title = one_line(words, TITLE_LENGTH)
        .ok_or_else(|| format!("Use up to {TITLE_LENGTH} characters for the title."))?;
    Ok(Some(title).filter(|title| !title.is_empty()))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStart {
    pub provider: Provider,
    /// The account. Without one the host takes the first it knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub folder: PathBuf,
    pub text: String,
    /// Names the session and its task. Without one the first line does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Up to four pictures the agent looks at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<PathBuf>,
    /// The open task this session works on. Without one the host adds a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u64>,
    /// Ask before commands and edits, if the agent has a way to be told so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
    /// The account of the task that the host adds. Without one it takes the
    /// account that the agent is named for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<TaskAccount>,
}

/// An agent that is open. Its words go in as soon as it takes them, also
/// after a sign-in or a question about the folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentStarted {
    pub session: Session,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    /// Why the words are not with the agent. The session is open anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// What another program asks of the open window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WindowRequest {
    /// Come to the front.
    Show,
    /// Open the task box, for the person to type or say the task.
    TaskBox { provider: Provider, folder: PathBuf },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_one_line_of_words_that_a_person_sees() {
        let title = |words: &str| session_title(words).unwrap();
        assert_eq!(
            title("  Fix\nthe \t CSV  export ").as_deref(),
            Some("Fix the CSV export")
        );
        assert_eq!(
            title("\u{1b}[31mRed\u{1b}[0m \u{202e}tu\u{200b}o\u{7}\u{e0041}").as_deref(),
            Some("Red tuo")
        );
        assert_eq!(
            title("Größe 界 👩\u{200d}💻").as_deref(),
            Some("Größe 界 👩\u{200d}💻")
        );
        for nothing in ["", " \r\n ", "\u{200b}\u{2066}", "\u{1b}]0;hidden\u{7}"] {
            assert_eq!(title(nothing), None, "{nothing:?}");
        }
        assert_eq!(
            title(&"é".repeat(TITLE_LENGTH)).map(|it| it.len()),
            Some(240)
        );
        let long = session_title(&"x".repeat(TITLE_LENGTH + 1)).unwrap_err();
        assert!(long.contains("120 characters"), "{long}");
    }

    #[test]
    fn devices_and_hosts_without_titles_stay_readable() {
        use crate::{DeviceAgentRequest as Ask, DeviceAgentSetup};
        let start = r#"{"operation":"start","provider":"codex","profile":"personal"}"#;
        let Ok(Ask::Start { title, folder, .. }) = serde_json::from_str(start) else {
            panic!("an earlier phone")
        };
        assert!(title.is_empty() && folder.is_empty());
        let ask = Ask::Start {
            provider: Provider::Codex,
            profile: "personal".into(),
            folder,
            title,
        };
        assert_eq!(serde_json::to_string(&ask).unwrap(), start);
        let setup = r#"{"folder":"Projects","agents":[],"profiles":[]}"#;
        let setup: DeviceAgentSetup = serde_json::from_str(setup).unwrap();
        assert_eq!(setup.terminals, None);
        assert!(!serde_json::to_string(&setup).unwrap().contains("terminals"));
    }
}
