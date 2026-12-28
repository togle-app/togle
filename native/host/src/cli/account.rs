//! The terminal of an account agent. It is held to looking: it gets no tools
//! of Togle, no way to ask for approval and none of the flags that another
//! terminal of the profile keeps.

use super::{
    AgentProfile, Archive, Journal, Launch, Ready, ResumeRecord, archive, new_archive, profile,
    requests, resume, thread_id,
};
use crate::process::Process;
use anyhow::{Result, bail, ensure};
use std::path::{Path, PathBuf};
use togle_session::Provider;

pub(crate) const NO_HERMES: &str =
    "Hermes has no account agent terminal. Details shows what each check said.";

/// Where the terminal works, which is where its check reads.
pub(crate) fn account_folder(provider: Provider, project: &Path) -> Result<PathBuf> {
    super::reading::folder(provider, project)
}

/// The part of the command line that holds the terminal to looking.
pub(crate) fn view(provider: Provider, home: &Path, folder: &Path) -> Result<Vec<String>> {
    match provider {
        Provider::Codex => super::reading::view_arguments(home),
        // No tools: the profile's own are off with all of its servers.
        Provider::Claude => super::reading::arguments(provider, home, folder, &[]),
        Provider::Hermes => bail!(NO_HERMES),
    }
}

/// Goes on with the saved conversation.
pub(super) fn resume_line(provider: Provider, view: &[String], thread: &str) -> Vec<String> {
    let thread = thread.to_owned();
    let view = view.iter().cloned();
    let start: &[&str] = match provider {
        Provider::Codex => &["--no-daemon", "resume"],
        _ => &["--resume"],
    };
    let start = start.iter().map(|word| (*word).to_owned());
    start.chain([thread]).chain(view).collect()
}

impl Journal {
    /// Starts the terminal of an account agent with a conversation of its own.
    #[allow(clippy::too_many_arguments)]
    pub fn open_account(
        root: &Path,
        id: u64,
        profile: AgentProfile,
        program: PathBuf,
        folder: PathBuf,
        job: u64,
        view: Vec<String>,
    ) -> Result<(Process, Self)> {
        let provider = profile.provider;
        let account = crate::local::account(provider, &profile.id)?;
        account.prepare()?;
        let (mut args, launch, thread) = match provider {
            Provider::Codex => {
                let launch = resume::Launch::record(&account, &folder).ok();
                (vec!["--no-daemon".into()], launch.map(Launch::Codex), None)
            }
            Provider::Claude => {
                let thread = thread_id()?;
                let args = vec!["--session-id".into(), thread.clone()];
                (args, None, Some(thread))
            }
            Provider::Hermes => bail!(NO_HERMES),
        };
        args.extend(view);
        let resume = thread
            .map(|thread| -> Result<ResumeRecord> {
                Ok(ResumeRecord::new(
                    thread,
                    folder.canonicalize()?,
                    profile::Binding::record(&account)?,
                ))
            })
            .transpose()?;
        let agent = (provider, account.home.as_path());
        let mut process = Process::spawn_agent(id, program, args, folder, agent, None)?;
        process.session.label = Some(profile.label());
        process.session.cli = Some(profile);
        process.session.background_job = Some(job);
        process.session.account_agent = true;
        process.session.updated_at = process.updated_millis();
        let record = Archive::fresh(process.session.clone(), resume)?;
        let path = new_archive(root, id)?;
        let hearing = requests::Hearing::terminal_only(0);
        let (process, journal) = Self::attach(process, path, record, hearing)?;
        journal.state.lock().unwrap().launch = launch;
        Ok((process, journal))
    }

    /// Opens the saved conversation of an account agent again.
    pub fn resume_account(
        root: &Path,
        id: u64,
        view: Vec<String>,
        check_home: impl FnOnce(&Path, &AgentProfile, &str) -> Result<()>,
    ) -> Result<(Process, Self)> {
        let record = archive(root, id)?;
        ensure!(record.session.account_agent, "Choose an account agent");
        let mut ready = Ready::check(root, id, record, check_home)?;
        ready.view = Some(view);
        ready.start(root)
    }

    /// Whether the conversation of this account agent can open again. A CLI
    /// that ended before anybody wrote has saved none.
    pub(crate) fn account_resumable(root: &Path, id: u64) -> bool {
        let Ok(record) = archive(root, id) else {
            return false;
        };
        let Some(resume) = record.resume.as_ref() else {
            return false;
        };
        let provider = resume.binding.provider;
        let Ok(home) = crate::local::home(provider, &resume.binding.id) else {
            return false;
        };
        match provider {
            Provider::Codex => {
                resume::unique_rollout(&home, &resume.thread, resume.found).is_ok()
            }
            Provider::Claude => claude_saved(&home, &resume.thread),
            Provider::Hermes => false,
        }
    }
}

/// Claude Code keeps a conversation in one file of one of its projects.
fn claude_saved(home: &Path, thread: &str) -> bool {
    let name = format!("{thread}.jsonl");
    let projects = std::fs::read_dir(home.join("projects"));
    let mut projects = projects.into_iter().flatten().flatten();
    projects.any(|project| project.path().join(&name).is_file())
}
