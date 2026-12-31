//! One asyncRewake listener on a native Claude Code launch or Continue.
//! The hook gets only a fixed unread signal, never message or draft text.
use super::Journal;
use anyhow::{Context, Result, ensure};
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Listener {
    // Set from the exact --session-id or --resume argument before spawn.
    thread: Option<String>,
    fresh: bool,
    waiting: Option<String>,
    heartbeat: Option<Instant>,
}

impl Listener {
    fn arm(&mut self, thread: &str, ticket: &str, first: bool) -> Result<()> {
        ensure!(self.thread.as_deref() == Some(thread), "Session changed.");
        if first {
            self.waiting = Some(ticket.to_owned());
        }
        ensure!(self.waiting.as_deref() == Some(ticket), "Hook replaced.");
        self.heartbeat = Some(Instant::now());
        Ok(())
    }
    pub fn listening(&self) -> bool {
        self.waiting.is_some()
            && self
                .heartbeat
                .is_some_and(|last| last.elapsed() < Duration::from_secs(12))
    }
}

impl Journal {
    pub(crate) fn claude_listener(&self, thread: &str, ticket: &str, first: bool) -> Result<()> {
        let tools = self.tools.get().context("No messaging bridge")?;
        ensure!(!self.port.ended(), "Session ended.");
        tools.claude.lock().unwrap().arm(thread, ticket, first)
    }
    pub(crate) fn claude_signal(&self, thread: &str, attempted: &mut bool) -> Result<()> {
        let state = self.state.try_lock().ok().context("Busy")?;
        let saved = state.archive.resume.as_ref().context("No saved session")?;
        ensure!(saved.thread == thread, "Session changed.");
        let mut listener = self.tools.get().context("No tools")?.claude.lock().unwrap();
        ensure!(
            listener.thread.as_deref() == Some(thread) && listener.listening(),
            "Hook expired."
        );
        if listener.fresh {
            // A new CLI has a Togle-generated ID and authenticated hook, but
            // no transcript until the first turn. Still check profile and cwd.
            saved.check(&self.session)?;
        } else {
            saved.verify(&self.session)?;
        }
        drop(state);
        self.at_mail_prompt(|| {
            // Invalidate liveness immediately. If our response is lost,
            // only the same hook ticket may resume heartbeats until a
            // newer hook replaces it. The durable reminder budget still
            // controls whether a later heartbeat can signal anything.
            listener.heartbeat = None;
            *attempted = true;
            Ok(())
        })
    }
}

#[cfg(windows)]
fn supported(path: &Path) -> bool {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    if !path.is_absolute()
        || path
            .file_name()
            .is_none_or(|n| !n.to_string_lossy().eq_ignore_ascii_case("claude.exe"))
    {
        return false;
    }
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: buffers cover the API-reported sizes, the root points into
    // the live version buffer, and we read the fixed data unaligned.
    unsafe {
        let size = GetFileVersionInfoSizeW(name.as_ptr(), ptr::null_mut());
        if size == 0 || size > 1024 * 1024 {
            return false;
        }
        let mut buf = vec![0u8; size as usize];
        let mut block = ptr::null_mut();
        let mut length = 0;
        if GetFileVersionInfoW(name.as_ptr(), 0, size, buf.as_mut_ptr().cast()) == 0
            || VerQueryValueW(
                buf.as_ptr().cast(),
                [92u16, 0].as_ptr(),
                &mut block,
                &mut length,
            ) == 0
            || block.is_null()
            || (length as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
        {
            return false;
        }
        let info = ptr::read_unaligned(block.cast::<VS_FIXEDFILEINFO>());
        info.dwSignature == 0xfeef04bd
            && info.dwProductVersionMS == (2 << 16 | 1)
            && info.dwProductVersionLS == 358 << 16
    }
}

#[cfg(not(windows))]
fn supported(_: &Path) -> bool {
    false
}

pub(super) fn attach(
    program: &Path,
    thread: &str,
    fresh: bool,
    hearing: &super::requests::Hearing,
    handed: &super::tools::Handed,
) -> Result<()> {
    ensure!(supported(program), "Unsupported Claude Code build.");
    let (exe, endpoint) = super::tools::hook_program().context("Bridge unavailable")?;
    hearing
        .address
        .as_ref()
        .context("No settings")?
        .attach_mail(exe, endpoint)?;
    let mut listener = handed.tools.claude.lock().unwrap();
    listener.thread = Some(thread.to_owned());
    listener.fresh = fresh;
    Ok(())
}

#[cfg(test)]
impl super::scripted::Cli {
    /// Exercise the real listener and profile binding in an isolated
    /// host. The scripted CLI never invokes a provider.
    pub(crate) fn prepare_claude_listener(
        &self,
        data: &Path,
        thread: &str,
        resumed: bool,
    ) -> Result<()> {
        use super::{ResumeRecord, profile::Binding, tools::Tools};
        use togle_session::Provider;
        ensure!(
            data.join("isolated-test").is_file() && data == crate::codex::dev_home()?,
            "Not a rehearsal"
        );
        let project = self.program.root.path().canonicalize()?;
        let home = project.join("home");
        std::fs::create_dir_all(&home)?;
        crate::local::Account::note_for_test(data, Provider::Claude, "test", &home);
        let account = crate::local::account(Provider::Claude, "test")?;
        let saved = ResumeRecord::new(thread.into(), project.clone(), Binding::record(&account)?);
        if resumed {
            let dir = home
                .join("projects")
                .join(crate::cli::legacy_claude::project_bucket(&project)?);
            std::fs::create_dir_all(&dir)?;
            let event = serde_json::json!({"sessionId":thread,"cwd":project,"type":"user","message":{"role":"user","content":"Test input"}});
            let reply = serde_json::json!({"sessionId":thread,"cwd":project,"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Finished."}],"stop_reason":"end_turn"}});
            std::fs::write(
                dir.join(format!("{thread}.jsonl")),
                format!("{event}\n{reply}\n"),
            )?;
            saved.verify(&self.journal.session)?;
        }
        let tools = Tools::scripted(&project);
        {
            let mut listener = tools.claude.lock().unwrap();
            listener.thread = Some(thread.into());
            listener.fresh = !resumed;
        }
        self.journal.keep_tools(Some(tools));
        self.journal.state.lock().unwrap().archive.resume = Some(saved);
        Ok(())
    }
}

#[cfg(test)]
impl Journal {
    pub(crate) fn assert_quiet_mail_ready(&self) {
        let gate = self.check_idle(true);
        let ready = self.idle_for_mail();
        let state = self.state.lock().unwrap();
        assert!(
            ready,
            "mail gate {gate:?}, status {:?}, report {:?}, open {}, prompt {:?}/{:?}, hint {:?}, rev {:?}, unread {}, entry {:?}, settled {}, tools {}, input {}",
            state.reported,
            state.evidence.report(state.archive.progress.report()),
            state.open,
            state.status,
            state.screen,
            state.claude_hint,
            state.observed,
            state.unread.is_some(),
            state.need,
            state.evidence.allows_idle_hint(),
            self.accepts_agent_mail(),
            self.port.has_personal_input()
        );
    }

    pub(crate) fn claude_suggestion_for_test(
        &self,
        program: &super::scripted::Program,
        hint: &str,
    ) {
        use super::scripted::screen;
        let edge = "─".repeat(150);
        let mut frame = screen(&format!(
            "{}● Finished.\n{edge}\n❯ {hint}\n{edge}\n  ? for shortcuts",
            "\n".repeat(27)
        ));
        frame.cursor = Some((2, 29));
        for c in &mut frame.rows[29][2..] {
            c.style.flags = togle_session::CellStyle::FAINT;
        }
        program.act(|_| {});
        *program.hold() = frame;
        self.stays();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_current_listener_only() {
        let mut l = Listener::default();
        assert!(l.arm("thread", "a", true).is_err());
        l.thread = Some("thread".into());
        l.arm("thread", "a", true).unwrap();
        l.arm("thread", "b", true).unwrap();
        assert!(l.arm("thread", "a", false).is_err());
        assert!(l.arm("other", "b", true).is_err());
        l.arm("thread", "b", false).unwrap();
        assert!(l.listening());
        l.heartbeat = None;
        assert!(!l.listening());
        assert!(l.arm("thread", "a", false).is_err());
        l.arm("thread", "b", false).unwrap();
        assert!(l.listening());
        // A sleep or a long idle interval invalidates the liveness signal
        // without invalidating the only current listener.
        l.heartbeat = Some(Instant::now() - Duration::from_secs(3600));
        assert!(!l.listening());
        l.arm("thread", "b", false).unwrap();
        assert!(l.listening());
        l.waiting = None;
        assert!(!l.listening());
        assert!(l.arm("thread", "b", false).is_err());
        assert!(!supported(Path::new("claude.exe")));
    }
}
