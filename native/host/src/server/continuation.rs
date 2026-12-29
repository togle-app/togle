//! One-time upgrade of an old interactive Codex record. Do the sign-in
//! lookup and history read off the host mutex so the other PTYs stay usable.
use super::table::Mutex;
use super::{Host, Provider, Reply, gate_closed};
use anyhow::{Context, Result, ensure};

pub(super) fn resume(host: &Mutex<Host>, id: u64) -> Result<Reply> {
    let root = crate::codex::dev_home()?;
    let (check, binding, account, saved) = {
        let mut host = host.lock().unwrap();
        host.check_continuation()?;
        if crate::cli::has_continued_codex(&root, id)? {
            return host.resume_cli(id, Vec::new());
        }
        let saved = host
            .saved
            .iter()
            .find(|session| {
                session.id == id
                    && session.ended
                    && session.agent_item()
                    && session.can_resume
                    && session.cli.is_none()
            })
            .context("Select an earlier Codex conversation")?
            .clone();
        let profile = saved
            .codex_profile
            .as_deref()
            .context("Missing Codex profile")?;
        crate::local::profile(Provider::Codex, profile)?;
        let account = crate::local::account(Provider::Codex, profile)?;
        host.ensure_sign_in_idle(&account.home)?;
        let program = crate::local::executable(Provider::Codex).context("Install Codex first")?;
        let binding = crate::cli::ProfileBinding::record(&account)?;
        let check = host
            .profiles
            .check_saved_owner(id, &program, &account, profile)?;
        (check, binding, account, saved)
    };
    let home = &account.home;
    let verified = check.verify();
    {
        let mut host = host.lock().unwrap();
        host.profiles.finish_owner_check(home);
        host.check_continuation()?;
        host.ensure_sign_in_idle(home)?;
        if crate::cli::has_continued_codex(&root, id)? {
            return host.resume_cli(id, Vec::new());
        }
    }
    let verified = verified?;
    binding.check()?;
    let prepared = crate::cli::SavedCodex::prepare(&root, &account, &saved, verified, binding)?;
    let mut host = host.lock().unwrap();
    host.check_continuation()?;
    host.ensure_sign_in_idle(home)?;
    // Two windows may have requested the same thread before either check
    // completed. Once promoted, only the terminal journal is authoritative.
    if crate::cli::has_continued_codex(&root, id)? {
        return host.resume_cli(id, Vec::new());
    }
    ensure!(
        !host.sessions.contains_key(&id) && !host.cli.contains_key(&id),
        "The selected session changed"
    );
    host.forget_ended();
    let (process, journal) = prepared.start(&root, |home, profile, thread| {
        host.ensure_thread_free(home, profile, thread)
    })?;
    host.keep_journal(id, journal);
    host.insert(process)
}

/// What a device hears about an action.
#[cfg(feature = "reach-setup")]
pub(super) fn acted(
    note: &serde_json::Value,
    now: u64,
    problem: Option<String>,
) -> serde_json::Value {
    let mut reply = serde_json::json!({
        "kind":"acted", "n":note["n"].as_str().filter(|id| id.len() <= 40).unwrap_or_default(),
        "ok":problem.is_none(), "at":now
    });
    if let Some(problem) = problem {
        reply["message"] = problem.into();
    }
    reply
}

impl Host {
    #[cfg(feature = "reach-setup")]
    pub(super) fn continue_from_device(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &crate::reach_setup::Peer<'_>,
        note: &serde_json::Value,
        terminal: bool,
    ) -> serde_json::Value {
        // The reply never includes a path, profile, process id or local error.
        // A stale request cannot attach to an already running terminal.
        let mut message =
            "Could not continue the saved session. Check its profile on the original computer."
                .to_owned();
        let result = (|| -> Result<()> {
            ensure!(
                terminal && self.reach_setup.access.allowed(peer.book, peer.pass)?,
                "Check access"
            );
            let (reviewed, flags) = self.device_control.take_continuation(peer, folder, note)?;
            let id = reviewed.session();
            self.check_owner(id)?;
            ensure!(
                !self.repairs.contains_key(&id),
                "Continue from the original computer."
            );
            if !flags.is_empty() {
                // The person's own program has ended by now.
                let thread = reviewed.thread();
                message = format!(
                    "The conversation did not open. Reopen it on that device with claude --resume {thread}"
                );
            }
            self.ensure_job_idle(id)?;
            ensure!(
                self.sessions
                    .get(&id)
                    .is_none_or(|state| state.process.ended())
                    && (self.cli.contains_key(&id)
                        || self.saved.iter().any(|row| row.id == id)
                        || self.outside(id)?),
                "The saved session changed"
            );
            if !self.sessions.contains_key(&id) {
                self.forget_ended();
            }
            let (process, journal) = reviewed.start(
                &crate::codex::dev_home()?,
                folder,
                flags,
                |home, profile, thread| self.ensure_thread_free(home, profile, thread),
            )?;
            self.keep_journal(id, journal);
            self.insert(process)?;
            Ok(())
        })();
        acted(note, peer.now, result.err().map(|_| message))
    }

    /// The program that ends here because another device takes its
    /// conversation over. Everything is checked before it does.
    #[cfg(feature = "reach-setup")]
    pub(super) fn terminal_for_device(
        &mut self,
        folder: &std::path::Path,
        from: &crate::reach_setup::Caller<'_>,
        note: &serde_json::Value,
    ) -> Result<crate::cli::found::Takeover> {
        let now = crate::reach_setup::now()?;
        let pass = from.book.trusted(from.device, now);
        let peer = crate::reach_setup::Peer {
            book: from.book,
            pass: pass.context("This device’s access has ended")?,
            now,
            connection: from.connection,
        };
        let access = &mut self.reach_setup.access;
        ensure!(
            access.allowed(peer.book, peer.pass)? && access.terminal(peer.book, peer.pass)?,
            "Terminal access changed on that computer."
        );
        let id = note["act"]["task"].as_str().and_then(|id| id.parse().ok());
        let id = id.context("Select a session")?;
        let terminal = self.in_terminal(&crate::codex::dev_home()?, id)?;
        let terminal = terminal.context("This session changed. Check it and try again.")?;
        self.device_control
            .review_takeover(&peer, folder, note, &terminal)?;
        Ok(terminal)
    }

    pub(super) fn ensure_thread_free(
        &mut self,
        home: &std::path::Path,
        profile: &togle_session::AgentProfile,
        thread: &str,
    ) -> Result<()> {
        self.ensure_sign_in_idle(home)?;
        ensure!(
            !self
                .cli
                .values()
                .any(|journal| journal.owns_thread(profile, thread)),
            "This conversation is already open in another agent item."
        );
        Ok(())
    }

    fn check_continuation(&mut self) -> Result<()> {
        ensure!(
            !self.shutting_down && !gate_closed(self.update_gate.as_deref()),
            "The native host is restarting"
        );
        self.recover_workspace()
    }
}
