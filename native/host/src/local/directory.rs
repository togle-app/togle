//! The agents that run in a terminal of Togle's own: the ones Togle knows how
//! to start and finds here, and the ones the person adds by their command.
//! The file also keeps what the person took off the lists.
use super::programs;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use togle_session::{
    AgentDirectory, ListedAgent, Provider, TerminalAgent, agent_problem, agent_program_id,
};

mod command;
pub(crate) use command::{one_line, start};

struct Known {
    name: &'static str,
    description: &'static str,
    /// Its command, for a session with a task or without one.
    command: &'static str,
    /// Where its installer puts it, below the person's folder.
    folder: &'static str,
}

/// The agents that the docs of their makers start with these commands.
const KNOWN: [Known; 9] = [
    Known {
        name: "Gemini CLI",
        description: "Google's official CLI for Gemini",
        command: "gemini --prompt-interactive {task}",
        folder: "",
    },
    Known {
        name: "goose",
        description: "A local, extensible, open source AI agent",
        command: "goose session",
        folder: "",
    },
    Known {
        name: "OpenCode",
        description: "The open source coding agent",
        command: "opencode",
        folder: ".opencode/bin",
    },
    Known {
        name: "GitHub Copilot",
        description: "GitHub's AI pair programmer",
        command: "copilot --interactive {task}",
        folder: "",
    },
    Known {
        name: "Qwen Code",
        description: "Alibaba's Qwen coding assistant",
        command: "qwen --prompt-interactive {task}",
        folder: "",
    },
    Known {
        name: "Cursor",
        description: "Cursor's coding agent",
        command: "cursor-agent",
        folder: "",
    },
    Known {
        name: "Aider",
        description: "AI pair programming in your terminal",
        command: "aider",
        folder: "",
    },
    Known {
        name: "Grok",
        description: "xAI's coding agent",
        command: "grok",
        folder: ".grok/bin",
    },
    Known {
        name: "Antigravity CLI",
        description: "Google's Antigravity coding agent",
        command: "agy -i {task}",
        folder: if cfg!(windows) {
            "AppData/Local/agy/bin"
        } else {
            ".local/bin"
        },
    },
];

impl Known {
    fn program(&self) -> &'static str {
        self.command.split(' ').next().unwrap_or(self.command)
    }

    fn agent(&self) -> TerminalAgent {
        TerminalAgent {
            id: agent_program_id(self.name),
            name: self.name.into(),
            description: self.description.into(),
            command: self.command.into(),
            added: false,
            installed: true,
        }
    }
}

/// Whether a program with this name is an agent that Togle knows.
pub(crate) fn is_agent(name: &str) -> bool {
    let providers = Provider::ALL;
    providers.iter().any(|provider| provider.key() == name)
        || KNOWN.iter().any(|known| known.program() == name)
}

/// The folder of a known program outside the search path.
pub(super) fn folders_of(program: &str) -> Vec<PathBuf> {
    #[cfg(windows)]
    if program == "agy"
        && super::accounts::interactive_enabled()
        && let Some(data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        && data.is_absolute()
    {
        return vec![data.join("agy/bin")];
    }
    let known = KNOWN
        .iter()
        .find(|known| known.program() == program && !known.folder.is_empty());
    known
        .filter(|_| {
            super::accounts::enabled()
                || (matches!(program, "grok" | "agy") && super::accounts::interactive_enabled())
        })
        .and_then(|known| Some(programs::person()?.join(known.folder)))
        .into_iter()
        .collect()
}

fn find(program: &str) -> Option<PathBuf> {
    programs::find(program, &folders_of(program))
}

#[derive(Clone, Serialize, Deserialize)]
struct Added {
    id: String,
    name: String,
    command: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    agents: Vec<Added>,
    /// Programs that Togle finds, but the person doesn't want on the lists.
    #[serde(default)]
    hidden: Vec<String>,
    #[serde(default)]
    providers: Vec<Provider>,
}

/// The original terminal-only entries. Keep a person's explicit commands
/// intact, including commands based on either of these names.
pub(crate) fn integrated(agent: &TerminalAgent) -> Option<Provider> {
    if agent.added {
        return None;
    }
    match agent.id.as_str() {
        "term-grok" => Some(Provider::Grok),
        "term-antigravity-cli" => Some(Provider::Antigravity),
        _ => None,
    }
}

impl Saved {
    fn removed(&self) -> Vec<Provider> {
        let mut removed = self.providers.clone();
        for provider in [Provider::Grok, Provider::Antigravity] {
            if self.hidden.contains(&agent_program_id(provider.label()))
                && !removed.contains(&provider)
            {
                removed.push(provider);
            }
        }
        removed
    }
}

/// What Togle keeps about them, in its own data folder.
pub(crate) struct Directory {
    file: PathBuf,
}

/// The lookups go through many folders, and the lists are read every second
/// while an agent installs.
static FOUND: Mutex<Option<(Instant, Vec<usize>)>> = Mutex::new(None);
const REMEMBERED: Duration = Duration::from_secs(5);

fn found_here() -> Vec<usize> {
    let mut found = FOUND.lock().unwrap();
    if let Some((at, known)) = &*found
        && at.elapsed() < REMEMBERED
    {
        return known.clone();
    }
    let known: Vec<_> = (0..KNOWN.len())
        .filter(|&index| find(KNOWN[index].program()).is_some())
        .collect();
    *found = Some((Instant::now(), known.clone()));
    known
}

impl Directory {
    pub fn new(root: &Path) -> Self {
        Self {
            file: root.join("agent-programs.json"),
        }
    }

    fn read(&self) -> Result<Saved> {
        let saved: Saved = match fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .context("Could not read the agents that were added on this computer")?,
            Err(error) if error.kind() == ErrorKind::NotFound => Saved::default(),
            Err(error) => return Err(error.into()),
        };
        Ok(saved)
    }

    fn write(&self, saved: &Saved) -> Result<()> {
        let folder = self.file.parent().context("Missing data folder")?;
        fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer_pretty(file.as_file_mut(), saved)?;
        file.as_file().sync_all()?;
        file.persist(&self.file)?;
        Ok(())
    }

    pub fn list(&self) -> Result<AgentDirectory> {
        let here = |program: &str| find(program).is_some();
        Ok(listed(&self.read()?, &found_here(), here))
    }

    /// The providers that the person took off the lists.
    pub fn removed(&self) -> Vec<Provider> {
        self.read().map(|saved| saved.removed()).unwrap_or_default()
    }

    pub fn save(&self, id: Option<&str>, name: &str, command: &str) -> Result<()> {
        let name = name.trim();
        let command = command.trim();
        if let Some(problem) = agent_problem(name, command) {
            anyhow::bail!(problem);
        }
        let mut saved = self.read()?;
        if let Some(id) = id {
            if let Some(agent) = saved.agents.iter_mut().find(|agent| agent.id == id) {
                agent.command = command.into();
            } else {
                // A command of the person's own replaces the one Togle knows.
                let known = KNOWN
                    .iter()
                    .find(|known| agent_program_id(known.name) == id)
                    .context("That agent is not on Togle’s lists.")?;
                saved.agents.push(Added {
                    id: id.into(),
                    name: known.name.into(),
                    command: command.into(),
                });
            }
            return self.write(&saved);
        }
        let lower = name.to_lowercase();
        ensure!(
            !Provider::ALL
                .iter()
                .any(|provider| provider.label().to_lowercase() == lower),
            "Togle finds {name} by itself."
        );
        ensure!(
            !saved
                .agents
                .iter()
                .any(|agent| agent.name.to_lowercase() == lower),
            "{name} is on Togle’s lists already."
        );
        let base = agent_program_id(name);
        let taken = |id: &str| {
            saved.agents.iter().any(|agent| agent.id == id)
                || KNOWN
                    .iter()
                    .any(|known| agent_program_id(known.name) == id && known.name != name)
        };
        let id = (1..)
            .map(|number| match number {
                1 => base.clone(),
                _ => format!("{base}-{number}"),
            })
            .find(|id| !taken(id))
            .unwrap_or(base);
        ensure!(
            saved.agents.len() < 1_000,
            "Remove an agent before adding one."
        );
        saved.hidden.retain(|hidden| *hidden != id);
        saved.agents.push(Added {
            id,
            name: name.into(),
            command: command.into(),
        });
        self.write(&saved)
    }

    pub fn change(&self, agent: ListedAgent, listed: bool) -> Result<()> {
        let mut saved = self.read()?;
        match agent {
            ListedAgent::Provider(provider) => {
                saved.providers.retain(|removed| *removed != provider);
                if provider.interactive_only() {
                    let old = agent_program_id(provider.label());
                    saved.hidden.retain(|id| *id != old);
                }
                if !listed {
                    saved.providers.push(provider);
                }
            }
            ListedAgent::Program(id) => {
                let known = KNOWN.iter().any(|known| agent_program_id(known.name) == id);
                let before = saved.agents.len();
                if !listed {
                    saved.agents.retain(|agent| agent.id != id);
                }
                ensure!(
                    known || saved.agents.len() < before,
                    "That agent is not on Togle’s lists."
                );
                saved.hidden.retain(|hidden| *hidden != id);
                if known && !listed {
                    saved.hidden.push(id);
                }
            }
        }
        self.write(&saved)
    }

    pub fn agent(&self, id: &str) -> Result<TerminalAgent> {
        self.list()?
            .programs
            .into_iter()
            .find(|agent| agent.id == id)
            .context("That agent is not on Togle’s lists.")
    }
}

fn listed(saved: &Saved, found: &[usize], here: impl Fn(&str) -> bool) -> AgentDirectory {
    let mut directory = AgentDirectory {
        removed: saved.removed(),
        ..Default::default()
    };
    for known in found.iter().map(|&index| &KNOWN[index]) {
        let agent = known.agent();
        let same = |added: &Added| {
            added.id == agent.id
                || added.name.eq_ignore_ascii_case(&agent.name)
                || added.command == agent.command
        };
        if saved.agents.iter().any(same) {
            continue;
        }
        if saved.hidden.contains(&agent.id) {
            directory.others.push(agent);
        } else {
            directory.programs.push(agent);
        }
    }
    for added in &saved.agents {
        let words = command::words(&added.command);
        directory.programs.push(TerminalAgent {
            id: added.id.clone(),
            name: added.name.clone(),
            description: String::new(),
            command: added.command.clone(),
            added: true,
            installed: words.first().is_some_and(|program| here(program)),
        });
    }
    let by_name = |agent: &TerminalAgent| agent.name.to_lowercase();
    directory.programs.sort_by_key(by_name);
    directory.others.sort_by_key(by_name);
    directory
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(agents: &[TerminalAgent]) -> Vec<&str> {
        agents.iter().map(|agent| agent.name.as_str()).collect()
    }

    /// Gemini CLI, Aider and Grok are on this pretend computer.
    const FOUND: [usize; 3] = [0, 6, 7];

    #[test]
    fn antigravity_has_one_interactive_entry_even_if_already_added() {
        let index = KNOWN
            .iter()
            .position(|known| known.program() == "agy")
            .unwrap();
        let here = [index];
        let directory = listed(&Saved::default(), &here, |_| true);
        let agy = directory.program("term-antigravity-cli").unwrap();
        assert_eq!(agy.command, "agy -i {task}");
        let saved = Saved {
            agents: vec![Added {
                id: "term-mine".into(),
                name: "Antigravity CLI".into(),
                command: "agy".into(),
            }],
            ..Default::default()
        };
        let directory = listed(&saved, &here, |_| true);
        assert_eq!(directory.programs.len(), 1);
        assert!(directory.program("term-mine").unwrap().added);
    }

    #[test]
    fn moving_to_chat_preserves_hidden_entries_and_explicit_commands() {
        for provider in [Provider::Grok, Provider::Antigravity] {
            let tmp = tempfile::tempdir().unwrap();
            let directory = Directory::new(tmp.path());
            let id = agent_program_id(provider.label());
            directory
                .change(ListedAgent::Program(id.clone()), false)
                .unwrap();
            assert_eq!(directory.removed(), [provider]);
            directory
                .change(ListedAgent::Provider(provider), true)
                .unwrap();
            assert!(directory.removed().is_empty());
            let found = KNOWN
                .iter()
                .position(|k| k.program() == provider.key())
                .unwrap();
            let entries = || listed(&directory.read().unwrap(), &[found], |_| true);
            assert_eq!(integrated(entries().program(&id).unwrap()), Some(provider));
            directory
                .save(Some(&id), provider.label(), "my-custom-command {task}")
                .unwrap();
            let custom = entries();
            let entry = custom.program(&id).unwrap();
            assert_eq!(integrated(entry), None);
            assert_eq!(entry.command, "my-custom-command {task}");
        }
    }

    #[test]
    fn found_agents_are_listed_until_the_person_removes_them() {
        let folder = tempfile::tempdir().unwrap();
        let directory = Directory::new(folder.path());
        let now = |directory: &Directory| listed(&directory.read().unwrap(), &FOUND, |_| true);
        assert_eq!(
            names(&now(&directory).programs),
            ["Aider", "Gemini CLI", "Grok"]
        );
        let grok = || ListedAgent::Program("term-grok".into());
        directory.change(grok(), false).unwrap();
        let after = now(&directory);
        assert_eq!(names(&after.programs), ["Aider", "Gemini CLI"]);
        assert_eq!(names(&after.others), ["Grok"]);
        directory.change(grok(), true).unwrap();
        assert!(now(&directory).program("term-grok").is_some());

        directory
            .change(ListedAgent::Provider(Provider::Hermes), false)
            .unwrap();
        directory
            .change(ListedAgent::Provider(Provider::Hermes), false)
            .unwrap();
        assert_eq!(directory.removed(), [Provider::Hermes]);
        directory
            .change(ListedAgent::Provider(Provider::Hermes), true)
            .unwrap();
        assert!(directory.removed().is_empty());
    }

    #[test]
    fn an_added_agent_keeps_its_id_and_takes_the_place_of_a_found_one() {
        let folder = tempfile::tempdir().unwrap();
        let directory = Directory::new(folder.path());
        directory.save(None, " My agent ", "mine {task}").unwrap();
        directory.save(None, "My-agent", "other").unwrap();
        directory
            .save(Some("term-aider"), "", "aider --model sonnet")
            .unwrap_err();
        directory
            .save(Some("term-aider"), "Aider", "aider --model sonnet")
            .unwrap();
        let saved = directory.read().unwrap();
        let now = listed(&saved, &FOUND, |program| program == "mine");
        assert_eq!(
            names(&now.programs),
            ["Aider", "Gemini CLI", "Grok", "My agent", "My-agent"]
        );
        let aider = now.program("term-aider").unwrap();
        assert!(aider.added && aider.command == "aider --model sonnet");
        assert!(now.program("term-my-agent").unwrap().installed);
        assert!(!now.program("term-my-agent-2").unwrap().installed);
        for name in ["my agent", "Claude Code", ""] {
            assert!(directory.save(None, name, "again").is_err(), "{name}");
        }
        assert!(directory.save(Some("term-nobody"), "Nobody", "x").is_err());

        let remove = |id: &str| directory.change(ListedAgent::Program(id.into()), false);
        remove("term-my-agent").unwrap();
        assert!(remove("term-my-agent").is_err());
        remove("term-aider").unwrap();
        let after = listed(&directory.read().unwrap(), &FOUND, |_| true);
        assert_eq!(names(&after.programs), ["Gemini CLI", "Grok", "My-agent"]);
        // Its own command is back when the person adds it again.
        assert_eq!(after.others[0].command, "aider");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let directory = Directory::new(folder.path());
        fs::write(&directory.file, "{ not json").unwrap();
        assert!(directory.save(None, "Mine", "mine").is_err());
        assert_eq!(fs::read(&directory.file).unwrap(), b"{ not json");
    }
}
