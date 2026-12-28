//! Bind an offer to the stopped journal, including its original provider
//! thread. An item number by itself can be reused after a restore.
use super::{
    AgentProfile, Archive, Journal, Process, Ready, ResumeRecord, Session, archive, found::Takeover,
};
use anyhow::{Result, ensure};
use std::path::{Path, PathBuf};

#[derive(PartialEq, Eq)]
pub(crate) struct ReviewedCli {
    id: u64,
    folder: PathBuf,
    binding: Option<String>,
    resume: ResumeRecord,
}

impl ReviewedCli {
    fn from_record(record: &Archive) -> Option<Self> {
        let row = &record.session;
        let profile = row.cli.as_ref()?;
        let resume = record.resume.as_ref()?;
        (row.agent_item()
            && row.imported.is_none()
            && profile.provider == resume.binding.provider
            && profile.id == resume.binding.id)
            .then(|| Self {
                id: row.id,
                folder: row.folder.clone(),
                binding: record.binding.clone(),
                resume: resume.clone(),
            })
    }

    pub(crate) fn capture(
        root: &Path,
        session: &Session,
        journal: Option<&Journal>,
    ) -> Option<Self> {
        if !session.ended
            || !session.can_resume
            || !session.agent_item()
            || session.imported.is_some()
        {
            return None;
        }
        let profile = session.cli.as_ref()?;
        let target = match journal {
            Some(journal) if journal.port.ended() => {
                Self::from_record(&journal.state.lock().ok()?.archive)?
            }
            Some(_) => return None,
            None => Self::from_record(&archive(root, session.id).ok()?)?,
        };
        (target.id == session.id
            && target.folder == session.folder
            && profile.id == target.resume.binding.id
            && profile.provider == target.resume.binding.provider)
            .then_some(target)
    }

    /// The same for a conversation that Claude Code has open in a terminal.
    pub(crate) fn in_terminal(root: &Path, session: &Session) -> Option<(Self, Takeover)> {
        if !session.can_move_here() || !session.agent_item() || session.imported.is_some() {
            return None;
        }
        let target = Self::from_record(&archive(root, session.id).ok()?)?;
        let binding = &target.resume.binding;
        let account = crate::local::account_in(root, binding.provider, &binding.id).ok()?;
        let terminal = Takeover::find(&account.home, binding.provider, &target.resume.thread);
        let terminal = terminal.ok()??;
        (target.id == session.id && target.folder == session.folder).then_some((target, terminal))
    }

    pub(crate) fn thread(&self) -> &str {
        &self.resume.thread
    }

    pub(crate) fn provider(&self) -> togle_session::Provider {
        self.resume.binding.provider
    }

    pub(crate) fn session(&self) -> u64 {
        self.id
    }

    pub(crate) fn start(
        self,
        root: &Path,
        shared: &crate::reach_setup::SharedFolder,
        flags: Vec<String>,
        check: impl FnOnce(&Path, &AgentProfile, &str) -> Result<()>,
    ) -> Result<(Process, Journal)> {
        let mut record = archive(root, self.id)?;
        ensure!(
            record.session.can_resume
                && Self::from_record(&record).as_ref() == Some(&self)
                && crate::reach_setup::shares(shared, &self.resume.folder)
                && crate::reach_setup::in_scope(&record.session, shared),
            "The saved session changed. Check it and try again."
        );
        if let Some(resume) = record.resume.as_mut().filter(|_| !flags.is_empty()) {
            resume.flags = flags;
        }
        // Reuse the local launch path for writer, folder and profile checks.
        // It must use this exact archive, without a second ID-only lookup.
        Ready::check(root, self.id, record, check)?.start(root)
    }
}
