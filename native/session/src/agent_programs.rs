//! Agents without a Chat in Togle, such as Gemini CLI or Aider. Each of
//! their sessions is one terminal with the agent's own screen in it.
use crate::Provider;
use serde::{Deserialize, Serialize};

/// Stands for the words of a task in the command that starts an agent.
pub const TASK_WORDS: &str = "{task}";

/// The agent in the terminal of one session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProgram {
    pub id: String,
    pub name: String,
    /// The task, while the person still has to type it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<ProgramExit>,
}

/// How the program of a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramExit {
    Done,
    /// The person stopped it.
    Stopped,
    Failed(u32),
}

/// An agent that a new session can start in a terminal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalAgent {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub command: String,
    /// The person gave the command. Togle found the others.
    #[serde(default)]
    pub added: bool,
    /// Its program is on this computer.
    #[serde(default)]
    pub installed: bool,
}

/// The agents of this computer besides Claude Code, Codex and Hermes, and
/// what the person took off the lists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDirectory {
    #[serde(default)]
    pub programs: Vec<TerminalAgent>,
    /// Found here, but not on the lists.
    #[serde(default)]
    pub others: Vec<TerminalAgent>,
    #[serde(default)]
    pub removed: Vec<Provider>,
}

impl AgentDirectory {
    pub fn program(&self, id: &str) -> Option<&TerminalAgent> {
        self.programs.iter().find(|agent| agent.id == id)
    }
}

/// An agent on the lists of Togle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListedAgent {
    Provider(Provider),
    Program(String),
}

/// Why a name and a command cannot start an agent.
pub fn agent_problem(name: &str, command: &str) -> Option<&'static str> {
    let (name, line) = (name.trim(), command.trim());
    if name.is_empty() {
        Some("Give the agent a name.")
    } else if name.chars().count() > 40 {
        Some("Keep the name under 40 characters.")
    } else if name.chars().any(char::is_control) {
        Some("The name goes on one line.")
    } else if line.is_empty() {
        Some("Give the command that starts it.")
    } else if line.chars().count() > 500 {
        Some("Keep the command under 500 characters.")
    } else if line.contains(['\r', '\n', '\0']) {
        Some("The command goes on one line.")
    } else {
        None
    }
}

/// The ID an agent gets from its name. "Gemini CLI" is term-gemini-cli.
pub fn agent_program_id(name: &str) -> String {
    let mut slug = String::new();
    for letter in name.to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            slug.push(letter);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() == 40 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    format!("term-{}", if slug.is_empty() { "agent" } else { slug })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_gives_the_same_id_as_before() {
        for (name, id) in [
            ("Gemini CLI", "term-gemini-cli"),
            ("  goose ", "term-goose"),
            ("My (new) agent!", "term-my-new-agent"),
            ("日本", "term-agent"),
        ] {
            assert_eq!(agent_program_id(name), id);
        }
        assert_eq!(agent_program_id(&"a".repeat(90)).len(), 45);
    }

    #[test]
    fn an_agent_needs_a_short_name_and_one_command() {
        assert_eq!(agent_problem("Aider", "aider --message {task}"), None);
        for (name, command) in [
            ("", "aider"),
            ("Aider", " "),
            ("Aider", "aider\nrm"),
            (&"a".repeat(41), "aider"),
            ("Aider", &"a".repeat(501)),
        ] {
            assert!(agent_problem(name, command).is_some(), "{name:?}");
        }
    }
}
