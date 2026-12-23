//! One-time upgrade of an old interactive Codex record. Do the sign-in
//! lookup and history read off the host mutex so the other PTYs stay usable.
use super::{Host, Provider, Reply, gate_closed};
use anyhow::{Context, Result, ensure};
use std::sync::Mutex;

pub(super) fn resume(host: &Mutex<Host>, id: u64) -> Result<Reply> {
    let root = crate::codex::dev_home()?;
    let (check, binding, account, saved) = {
        let mut host = host.lock().unwrap();
        host.check_continuation()?;
        if crate::cli::has_continued_codex(&root, id)? {
            return host.resume_cli(id);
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
            return host.resume_cli(id);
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
        return host.resume_cli(id);
    }
    ensure!(
        !host.sessions.contains_key(&id) && !host.cli.contains_key(&id),
        "The selected session changed"
    );
    host.make_room()?;
    let (process, journal) = prepared.start(&root, |home, profile, thread| {
        host.ensure_thread_free(home, profile, thread)
    })?;
    host.cli.insert(id, journal);
    host.insert(process)
}

impl Host {
    #[cfg(feature = "reach-setup")]
    pub(super) fn continue_from_device(
        &mut self,
        folder: &std::path::Path,
        peer: &crate::reach_setup::Peer<'_>,
        note: &serde_json::Value,
        terminal: bool,
    ) -> serde_json::Value {
        // The reply never includes a path, profile, process id or local error.
        // A stale request cannot attach to an already running terminal.
        let result = (|| -> Result<()> {
            ensure!(
                terminal && self.reach_setup.access.allowed(peer.book, peer.pass)?,
                "Check access"
            );
            let reviewed = self.device_control.take_continuation(peer, folder, note)?;
            let id = reviewed.session();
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
                self.make_room()?;
            }
            let (process, journal) = reviewed.start(
                &crate::codex::dev_home()?,
                folder,
                |home, profile, thread| self.ensure_thread_free(home, profile, thread),
            )?;
            self.cli.insert(id, journal);
            self.insert(process)?;
            Ok(())
        })();
        let mut reply = serde_json::json!({
            "kind":"acted", "n":note["n"].as_str().filter(|id| id.len() <= 40).unwrap_or_default(),
            "ok":result.is_ok(), "at":peer.now
        });
        if result.is_err() {
            reply["message"] = serde_json::json!(
                "Could not continue the saved session. Check its profile on the original computer."
            );
        }
        reply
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
