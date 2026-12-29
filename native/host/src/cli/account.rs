//! The terminal of an account agent, which goes on with the Codex conversation
//! of its checks. It is held to looking: it gets no tools of Togle, no way to
//! ask for approval and none of the flags that another terminal of the profile
//! keeps.

use super::{
    AgentProfile, Archive, DIRECTORY, Journal, Launch, Ready, ResumeRecord, archive, history,
    new_archive, profile, requests, resume,
};
use crate::process::Process;
use anyhow::{Result, ensure};
use std::path::{Path, PathBuf};
use togle_session::{Provider, Session};

const ONLY_CODEX: &str = "Only Codex keeps the conversation of a check";

/// How the conversation that the record of an account agent names stands.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AccountThread {
    /// It can go on.
    Goes(String),
    /// Nobody wrote in it, so there is none yet.
    Unwritten,
    /// It can't go on any more: its profile holds no rollout of it, or is
    /// signed in otherwise than then.
    Gone,
    /// It can't be opened now, and another try may work.
    NotNow,
}

/// Where the terminal works, which is where its check reads.
pub(crate) fn account_folder(project: &Path) -> Result<PathBuf> {
    super::reading::folder(Provider::Codex, project)
}

/// The part of the command line that holds the terminal to looking.
pub(crate) fn view(home: &Path) -> Result<Vec<String>> {
    super::reading::view_arguments(home)
}

/// Goes on with the saved conversation.
pub(super) fn resume_line(view: &[String], thread: &str) -> Vec<String> {
    let start = ["--no-daemon", "resume", thread].map(str::to_owned);
    start.into_iter().chain(view.iter().cloned()).collect()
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
        ensure!(provider == Provider::Codex, ONLY_CODEX);
        let account = crate::local::account(provider, &profile.id)?;
        account.prepare()?;
        let launch = resume::Launch::record(&account, &folder).ok();
        let args = [vec!["--no-daemon".into()], view].concat();
        let agent = (provider, account.home.as_path());
        let mut process = Process::spawn_agent(id, program, args, folder, agent, None)?;
        process.session.label = Some(profile.label());
        process.session.cli = Some(profile);
        process.session.background_job = Some(job);
        process.session.account_agent = true;
        process.session.updated_at = process.updated_millis();
        // Codex names the conversation once somebody writes.
        let record = Archive::fresh(process.session.clone(), None)?;
        let path = new_archive(root, id)?;
        let hearing = requests::Hearing::terminal_only(0);
        let (process, journal) = Self::attach(process, path, record, hearing)?;
        journal.state.lock().unwrap().launch = launch.map(Launch::Codex);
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

    /// The saved conversation of an account agent whose terminal doesn't run.
    /// Codex writes its preferences into a profile and the person changes
    /// settings there. The limits of the terminal are asked of Codex each
    /// time, so of all changes to a profile only another sign-in ends a
    /// conversation.
    pub(crate) fn account_thread(root: &Path, id: u64) -> AccountThread {
        let path = root.join(DIRECTORY).join(format!("{id}.json"));
        let Ok(mut record) = archive(root, id) else {
            return match path.try_exists() {
                Ok(false) => AccountThread::Gone,
                _ => AccountThread::NotNow,
            };
        };
        let Some(mut resume) = record.resume.clone() else {
            return AccountThread::Unwritten;
        };
        let thread = resume.thread.clone();
        if resume.verify(&record.session).is_ok() {
            return AccountThread::Goes(thread);
        }
        if let Ok(now) = resume.binding.codex_at_exit() {
            resume.binding = now;
            if resume.verify(&record.session).is_ok() {
                record.resume = Some(resume);
                return match history::persist(&path, &record) {
                    Ok(()) => AccountThread::Goes(thread),
                    Err(_) => AccountThread::NotNow,
                };
            }
        }
        let missing = crate::local::home(Provider::Codex, &resume.binding.id)
            .is_ok_and(|home| resume::rollout_missing(&home, &thread));
        match missing || resume.binding.signed_in_otherwise() {
            true => AccountThread::Gone,
            false => AccountThread::NotNow,
        }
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
        ensure!(profile.provider == Provider::Codex, ONLY_CODEX);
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
            queued_start: false,
        };
        record.verify(&session)?;
        // This can be the first record of the computer: a check ran before
        // anyone opened a terminal.
        let saved = root.join(DIRECTORY);
        std::fs::create_dir_all(&saved)?;
        let path = saved.join(format!("{id}.json"));
        history::persist(&path, &Archive::fresh(session.clone(), Some(record))?)?;
        Ok(session)
    }
}
