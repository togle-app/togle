//! Agents without a Chat. Each session is one terminal, and the agent asks
//! and gets its answers there.
use super::{Host, Process, Reply, Result};
use crate::local::directory::{self, Directory};
use std::path::PathBuf;
use togle_session::{Action, AgentProgram, ListedAgent, LocalSetup, Provider, Session};

fn directory() -> Result<Directory> {
    Ok(Directory::new(&crate::codex::dev_home()?))
}

/// Agent terminals stay open between turns. The process tracks the current
/// turn separately from the exit code.
pub(super) fn live(session: &mut Session, process: &Process) {
    let Some(program) = &mut session.program else {
        return;
    };
    let (status, exit) = process.program_state();
    program.exit = exit;
    session.ended = program.exit.is_some();
    if session.ended {
        program.words = None;
    }
    session.set_agent_status(status);
}

/// The sessions of the providers that the person took off the lists stay on
/// this computer, but Togle doesn't show them.
pub(super) fn removed() -> Vec<Provider> {
    directory().map_or_else(|_| Vec::new(), |directory| directory.removed())
}

/// Nothing offers a provider that the person took off the lists.
pub(super) fn leave_out(setup: &mut LocalSetup, providers: &[Provider]) {
    setup
        .agents
        .retain(|agent| !providers.contains(&agent.provider));
    for profiles in [&mut setup.profiles, &mut setup.hidden] {
        profiles.retain(|profile| !providers.contains(&profile.provider));
    }
}

pub(super) fn belongs_to(session: &Session, providers: &[Provider]) -> bool {
    !providers.is_empty() && provider(session).is_some_and(|own| providers.contains(&own))
}

pub(super) fn list() -> Result<Reply> {
    let mut agents = directory()?.list()?;
    // The same installation now comes from LocalSetup. A host with account
    // discovery disabled can still offer the plain terminal programs.
    if crate::local::accounts::interactive_enabled() {
        let terminal =
            |agent: &togle_session::TerminalAgent| directory::integrated(agent).is_none();
        agents.programs.retain(terminal);
        agents.others.retain(terminal);
    }
    Ok(Reply::AgentDirectory(agents))
}

/// The accounts and programs of this computer, without those that the person
/// took off the lists.
pub(super) fn setup() -> Result<LocalSetup> {
    let mut setup = crate::local::setup()?;
    leave_out(&mut setup, &removed());
    Ok(setup)
}

impl Host {
    pub(super) fn agent_programs(&mut self, action: Action) -> Result<Reply> {
        let directory = directory()?;
        match action {
            Action::AgentDirectory => list(),
            Action::SaveAgentProgram { id, name, command } => {
                // The directory supplies the command for the next launch.
                // Each live terminal keeps its process, input owner and task.
                directory.save(id.as_deref(), &name, &command)?;
                list()
            }
            Action::ListAgent { agent, listed } => {
                directory.change(agent.clone(), listed)?;
                if let (ListedAgent::Program(id), false) = (&agent, listed) {
                    self.stop_agent(id)?;
                }
                list()
            }
            Action::StartAgentProgram { id, folder, task } => {
                self.start_agent_program(&directory, &id, folder, &task)
            }
            Action::TypeAgentTask { session } => self.type_agent_task(session),
            _ => unreachable!("agent program action"),
        }
    }

    fn start_agent_program(
        &mut self,
        directory: &Directory,
        id: &str,
        folder: PathBuf,
        task: &str,
    ) -> Result<Reply> {
        anyhow::ensure!(task.len() <= 32_000, "The task is too long for a terminal.");
        let agent = directory.agent(id)?;
        // A window opened before the update can still send a program ID.
        if crate::local::accounts::interactive_enabled()
            && let Some(provider) = directory::integrated(&agent)
        {
            let profile = self
                .local_setup()?
                .profiles
                .into_iter()
                .find(|p| p.provider == provider)
                .ok_or_else(|| anyhow::anyhow!("Choose a {} profile first.", provider.label()))?;
            if task.trim().is_empty() {
                return self.launch_profile(provider, profile.id, folder);
            }
            let start = togle_session::AgentStart {
                provider,
                profile: Some(profile.id),
                folder,
                text: task.to_owned(),
                title: None,
                pictures: Vec::new(),
                task: None,
                asks: false,
                account: None,
            };
            let Reply::AgentStarted(started) = self.start_agent_task(start, None)? else {
                anyhow::bail!("Could not start this agent.");
            };
            return Ok(Reply::Started(started.session));
        }
        let start = directory::start(&agent.name, &agent.command, task)?;
        self.forget_ended();
        self.next_session += 1;
        let title = directory::one_line(task);
        let mut process = Process::spawn_program(
            self.next_session,
            start.program,
            start.args,
            folder,
            &start.executable,
            !title.is_empty() && start.words.is_none(),
        )?;
        process.session.label = Some(if title.is_empty() {
            agent.name.clone()
        } else {
            title.chars().take(90).collect()
        });
        process.session.program = Some(AgentProgram {
            id: agent.id,
            name: agent.name,
            words: start.words,
            exit: None,
        });
        self.insert(process)
    }

    fn type_agent_task(&mut self, id: u64) -> Result<Reply> {
        let state = self.session(id)?;
        anyhow::ensure!(!state.process.ended(), "The agent has ended.");
        let words = state
            .process
            .session
            .program
            .as_ref()
            .and_then(|program| program.words.clone());
        if let Some(words) = words {
            state
                .process
                .send(directory::one_line(&words).into_bytes())?;
            if let Some(program) = &mut state.process.session.program {
                program.words = None;
            }
        }
        Ok(Reply::Ok)
    }

    /// Explicit removal ends every running session of this program,
    /// including sessions started with an earlier command.
    fn stop_agent(&mut self, id: &str) -> Result<()> {
        for state in self.sessions.values_mut() {
            let same = |program: &AgentProgram| program.id == id;
            if state.process.session.program.as_ref().is_some_and(same) && !state.process.ended() {
                state.process.stop()?;
                state.entry.hold().owner = None;
            }
        }
        Ok(())
    }
}

fn provider(session: &Session) -> Option<Provider> {
    let imported = || session.imported.as_ref().map(|saved| saved.provider);
    let codex = || session.codex_profile.as_ref().map(|_| Provider::Codex);
    session
        .cli
        .as_ref()
        .map(|cli| cli.provider)
        .or_else(imported)
        .or_else(codex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_removed_provider_covers_each_way_a_session_names_it() {
        let row = |extra: serde_json::Value| {
            let mut row = json!({"id": 4, "pid": 3, "folder": "Project"});
            row.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<Session>(row).unwrap()
        };
        let cli = json!({"cli": {"provider": "claude", "id": "a", "name": "A"}});
        assert_eq!(provider(&row(cli)), Some(Provider::Claude));
        let saved = json!({"imported": {"provider": "hermes", "profile": "a", "thread": "t"}});
        assert_eq!(provider(&row(saved)), Some(Provider::Hermes));
        let codex = json!({"codex_profile": "a"});
        assert_eq!(provider(&row(codex)), Some(Provider::Codex));
        let other = json!({"program": {"id": "term-aider", "name": "Aider"}});
        let other = row(other);
        assert_eq!(provider(&other), None);
        assert!(other.agent_item() && other.opens_terminal() && !other.has_chat());
    }

    #[test]
    fn grok_and_agy_report_accurate_worker_capabilities() {
        let mut setup: LocalSetup = serde_json::from_value(json!({
            "agents": [{"provider":"grok","executable":"grok"},{"provider":"agy","executable":"agy"}],
            "profiles": [{"provider":"grok","id":"one","name":"Mine"},{"provider":"agy","id":"two","name":"Personal"}]
        })).unwrap();
        let kinds = |setup: &LocalSetup| {
            setup
                .defaults()
                .ordered()
                .into_iter()
                .map(|p| p.provider)
                .collect::<Vec<_>>()
        };
        let providers = |profiles: Vec<&togle_session::AgentProfile>| {
            profiles.into_iter().map(|p| p.provider).collect::<Vec<_>>()
        };
        assert_eq!(kinds(&setup), [Provider::Grok, Provider::Antigravity]);
        assert_eq!(
            providers(setup.background_profiles()),
            [Provider::Grok, Provider::Antigravity]
        );
        assert_eq!(
            providers(setup.known_profiles()),
            [Provider::Grok, Provider::Antigravity]
        );
        assert_eq!(providers(setup.service_profiles()), [Provider::Grok]);
        assert_eq!(providers(setup.known_service_profiles()), [Provider::Grok]);
        leave_out(&mut setup, &[Provider::Grok]);
        assert_eq!(kinds(&setup), [Provider::Antigravity]);
        assert_eq!(providers(setup.known_profiles()), [Provider::Antigravity]);
        assert!(setup.service_profiles().is_empty());
        assert!(setup.known_service_profiles().is_empty());
    }

    #[test]
    fn a_removed_provider_is_not_offered() {
        let agent = |provider| json!({"provider": provider, "executable": "agent"});
        let profile = |provider| json!({"provider": provider, "id": provider, "name": "Mine"});
        let mut setup: LocalSetup = serde_json::from_value(json!({
            "agents": [agent("claude"), agent("codex")],
            "profiles": [profile("claude"), profile("codex")]
        }))
        .unwrap();
        leave_out(&mut setup, &[Provider::Codex]);
        let left: Vec<_> = setup.background_profiles();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].provider, Provider::Claude);
        assert_eq!(setup.agents.len(), 1);
    }
}
