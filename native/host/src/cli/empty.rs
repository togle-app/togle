//! Continue a local Codex terminal that never got as far as a thread.
use super::*;

impl Archive {
    pub(super) fn launched(
        session: &mut Session,
        previous: Option<Self>,
        resume: Option<ResumeRecord>,
        start: Option<&EmptyStart>,
    ) -> Result<Self> {
        let mut record = if let Some(mut record) = previous {
            session.label.clone_from(&record.session.label);
            record.session = session.clone();
            record.resume = resume;
            record
        } else {
            Self::fresh(session.clone(), resume)?
        };
        record.empty_start = start
            .filter(|s| s.binding.provider == Provider::Codex)
            .map(|start| EmptyStart {
                pending: true,
                ..start.clone()
            });
        Ok(record)
    }

    pub(super) fn reopen(
        &self,
        root: &Path,
        start: &EmptyStart,
        check_home: impl FnOnce(&Path, &AgentProfile) -> Result<()>,
    ) -> Result<AgentProfile> {
        self.check_empty(start)?;
        let provider = start.binding.provider;
        let profile = crate::local::profile(provider, &start.binding.id)?;
        // Sign-in checks use the configured home, not its canonical spelling.
        let account = crate::local::account(provider, &profile.id)?;
        check_home(&account.home, &profile)?;
        if provider == Provider::Codex {
            let latest = archive(root, self.session.id)?;
            ensure!(
                latest.binding == self.binding
                    && latest.session.folder == self.session.folder
                    && latest.empty_start.as_ref() == Some(start)
                    && latest.session.can_resume
                    && latest.draft.version == self.draft.version
                    && latest.queue.first().map(|row| &row.paired_reply)
                        == self.queue.first().map(|row| &row.paired_reply),
                "The original Codex session changed"
            );
        }
        Ok(profile)
    }

    /// An unsent first item reserves a number without creating a turn.
    pub(super) fn queued_start(&self) -> bool {
        #[cfg(feature = "geni-api")]
        if let [row] = self.queue.as_slice() {
            return self.resume.is_none()
                && self.next == 1
                && row.id == 1
                && row.legacy_receipt.is_none()
                && queue::reminder(row)
                && row.sender.as_ref().is_some_and(|sender| {
                    sender.valid() && sender.key != togle_session::team::Key::here(self.session.id)
                })
                && row.paired_reply.as_ref().is_some_and(|origin| {
                    origin.membership == 0 && togle_session::collab::message_id(&origin.request)
                });
        }
        false
    }

    pub(super) fn empty_input(&self, provider: Provider) -> bool {
        let untouched = self.queue.is_empty() && self.next == 0;
        if provider != Provider::Codex {
            return provider.interactive_only() && untouched;
        }
        let row = &self.session;
        (untouched || self.queued_start())
            && self
                .binding
                .as_deref()
                .is_some_and(legacy_claude::valid_thread)
            && self.progress.empty()
            && self.delivered_replies.is_empty()
            && self.context_usage.is_none()
            && !self.legacy_loaded
            && self.imported_images.is_empty()
            && !row.account_agent
            && !row.legacy_chat
            && row.codex_profile.is_none()
            && row.outside.is_none()
            && row.program.is_none()
            && !found::is(row.id)
            && row.id < IMPORTED_SESSION_BASE
    }

    /// Older versions did not keep a welcome-screen checkpoint. Only infer
    /// one for an original local journal with its first unsent reminder.
    /// Never infer a thread or create a profile while reading history.
    pub(super) fn legacy_start(&self, root: &Path) -> Option<EmptyStart> {
        let row = &self.session;
        let cli = row.cli.as_ref()?;
        if cli.provider != Provider::Codex
            || !self.queued_start()
            || !self.empty_input(cli.provider)
            || !self.messages.is_empty()
            || !row.agent_item()
            || row.imported.is_some()
            || history::path(root, row.id) != root.join(DIRECTORY).join(format!("{}.json", row.id))
        {
            return None;
        }
        Some(EmptyStart {
            folder: row.folder.canonicalize().ok()?,
            binding: profile::Binding::existing_codex(&cli.id, row.updated_at).ok()?,
            // The old journal did not store this option. Ask before acting.
            asks: true,
            pending: false,
        })
    }
}
