//! The terminal of an account agent. It is held to looking: it gets no tools
//! of Togle, no way to ask for approval and none of the flags that another
//! terminal of the profile keeps.

use super::{
    AgentProfile, Archive, DIRECTORY, Journal, Launch, Ready, ResumeRecord, archive, history,
    new_archive, profile, requests, resume, thread_id,
};
use crate::process::Process;
use anyhow::{Result, bail, ensure};
use std::path::{Path, PathBuf};
use togle_session::{Provider, Session};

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
        Self::account_thread(root, id).is_some()
    }

    /// The saved conversation of this account agent, when it can go on.
    pub(crate) fn account_thread(root: &Path, id: u64) -> Option<String> {
        let record = archive(root, id).ok()?;
        let resume = record.resume.as_ref()?;
        resume.verify(&record.session).ok()?;
        Some(resume.thread.clone())
    }

    /// Whether the record of this account agent has no conversation yet.
    pub(crate) fn account_unwritten(root: &Path, id: u64) -> bool {
        archive(root, id).is_ok_and(|record| record.resume.is_none())
    }

    /// Points the saved record of an account agent at the conversation that a
    /// check of its account started. It opens nowhere else.
    pub(crate) fn keep_account_thread(
        root: &Path,
        id: u64,
        profile: AgentProfile,
        folder: &Path,
        job: u64,
        thread: &str,
    ) -> Result<Session> {
        ensure!(
            profile.provider == Provider::Codex,
            "Only Codex keeps the conversation of a check"
        );
        let account = crate::local::account(profile.provider, &profile.id)?;
        let binding = profile::Binding::record(&account)?;
        let mut record = ResumeRecord::new(thread.to_owned(), folder.canonicalize()?, binding);
        record.rollout = Some(resume::unique_rollout(&account.home, thread, false)?);
        record.account = true;
        let session = Session {
            id,
            pid: 0,
            folder: folder.to_owned(),
            parent: None,
            ended: true,
            codex_profile: None,
            label: Some(profile.label()),
            cli: Some(profile),
            program: None,
            updated_at: crate::workspace::now().max(0) as u64 * 1_000,
            sign_in: false,
            waiting: 0,
            working: false,
            agent_status: None,
            commands_running: false,
            new_turn: None,
            background_job: Some(job),
            can_resume: false,
            legacy_chat: false,
            imported: None,
            outside: None,
            account_agent: true,
        };
        record.verify(&session)?;
        let path = root.join(DIRECTORY).join(format!("{id}.json"));
        history::persist(&path, &Archive::fresh(session.clone(), Some(record))?)?;
        Ok(session)
    }
}
