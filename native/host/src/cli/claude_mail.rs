//! One opt-in asyncRewake listener on a verified Claude Code Continue.
//! The hook gets only a fixed unread signal, never message or draft text.
use super::Journal;
use anyhow::{Context, Result, ensure};
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Listener {
    pub enabled: bool,
    waiting: Option<(String, Instant)>,
    heartbeat: Option<Instant>,
}

impl Listener {
    fn arm(&mut self, ticket: &str, first: bool) -> Result<()> {
        ensure!(self.enabled, "No hook on this launch.");
        if first {
            self.waiting = Some((ticket.to_owned(), Instant::now()));
        }
        ensure!(
            self.waiting
                .as_ref()
                .is_some_and(|(id, at)| id == ticket && at.elapsed() < Duration::from_secs(602)),
            "Hook expired."
        );
        self.heartbeat = Some(Instant::now());
        Ok(())
    }
    pub fn listening(&self) -> bool {
        self.heartbeat
            .is_some_and(|last| last.elapsed() < Duration::from_secs(12))
            && self
                .waiting
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(602))
    }
}

impl Journal {
    pub(crate) fn claude_listener(&self, thread: &str, ticket: &str, first: bool) -> Result<()> {
        let tools = self.tools.get().context("No messaging bridge")?;
        if first {
            let state = self.state.try_lock().ok().context("Busy")?;
            let saved = state.archive.resume.as_ref().context("No saved session")?;
            ensure!(
                saved.thread == thread && !self.port.ended(),
                "Session changed."
            );
        }
        tools.claude.lock().unwrap().arm(ticket, first)
    }
    pub(crate) fn claude_signal(&self, thread: &str, attempted: &mut bool) -> Result<()> {
        let state = self.state.try_lock().ok().context("Busy")?;
        let saved = state.archive.resume.as_ref().context("No saved session")?;
        ensure!(saved.thread == thread, "Session changed.");
        saved.verify(&self.session)?;
        drop(state);
        let mut listener = self.tools.get().context("No tools")?.claude.lock().unwrap();
        ensure!(listener.listening(), "Hook expired.");
        self.at_mail_prompt(|| {
            listener.waiting = None;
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
    root: &Path,
    id: u64,
    program: &Path,
    hearing: &super::requests::Hearing,
    handed: &super::tools::Handed,
) -> Result<()> {
    ensure!(
        supported(program) && crate::geni::collab::Book::new(root).automatic(id)?,
        "Manual pickup."
    );
    let (exe, endpoint) = super::tools::hook_program().context("Bridge unavailable")?;
    hearing
        .address
        .as_ref()
        .context("No settings")?
        .attach_mail(exe, endpoint)?;
    handed.tools.claude.lock().unwrap().enabled = true;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_current_listener_only() {
        let mut l = Listener::default();
        assert!(l.arm("a", true).is_err());
        l.enabled = true;
        l.arm("a", true).unwrap();
        l.arm("b", true).unwrap();
        assert!(l.arm("a", false).is_err());
        l.arm("b", false).unwrap();
        l.waiting.as_mut().unwrap().1 -= Duration::from_secs(90);
        l.arm("b", false).unwrap();
        assert!(l.listening());
        l.heartbeat = Some(Instant::now() - Duration::from_secs(13));
        assert!(!l.listening());
        l.arm("b", false).unwrap();
        l.waiting.as_mut().unwrap().1 -= Duration::from_secs(513);
        assert!(!l.listening());
        assert!(l.arm("b", false).is_err());
        assert!(!supported(Path::new("claude.exe")));
    }
}
