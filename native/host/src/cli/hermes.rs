//! A fresh Hermes TUI can select the most recent session when another
//! screen exits. Give the new session a private, unique title, then bind
//! only the matching saved row or confirmed exit summary. The short
//! identifier in the header is a different, temporary screen ID.
use super::{ResumeRecord, profile};
use anyhow::Result;
use std::path::{Path, PathBuf};
use togle_session::Provider;

mod preferences;

#[derive(Clone)]
pub(super) struct Launch {
    started: u64,
    configuration: Option<[u8; 32]>,
    binding: profile::Binding,
    folder: PathBuf,
    title: String,
}

impl Launch {
    pub(super) fn new(account: &crate::local::Account, folder: &Path) -> Result<Self> {
        let title = format!("Togle-{}", super::thread_id()?.replace('-', ""));
        Ok(Self {
            started: super::transcript::now(),
            configuration: preferences::revision(&account.home),
            binding: profile::Binding::record(account)?,
            folder: folder.canonicalize()?,
            title,
        })
    }

    pub(super) fn arguments(&self) -> Vec<String> {
        vec![
            "chat".into(),
            "--tui".into(),
            "-c".into(),
            self.title.clone(),
            "--create-if-missing".into(),
            "--no-restore-cwd".into(),
        ]
    }

    pub(super) fn active(&self) -> Option<ResumeRecord> {
        let home = crate::local::home(Provider::Hermes, &self.binding.id).ok()?;
        let thread =
            super::transcript::hermes_thread(&home, &self.folder, &self.title, self.started)
                .ok()?;
        self.bind(thread)
    }

    pub(super) fn resolve(&self, tail: &[u8]) -> Option<ResumeRecord> {
        self.bind(exit_thread(tail, &self.title)?)
    }

    fn current_profile(&self) -> Result<profile::Binding> {
        self.binding.hermes_at_exit(|home| {
            self.configuration.is_some() && self.configuration == preferences::revision(home)
        })
    }

    #[cfg(feature = "geni-api")]
    pub(super) fn goal_folder(&self) -> Result<&PathBuf> {
        self.current_profile()?;
        Ok(&self.folder)
    }

    fn bind(&self, thread: String) -> Option<ResumeRecord> {
        let binding = self.current_profile().ok()?;
        Some(ResumeRecord::new(thread, self.folder.clone(), binding))
    }
}

pub(super) fn valid_thread(thread: &str) -> bool {
    if let Some(hex) = thread.strip_prefix("local-") {
        // Hermes prints a unique prefix for a canonical local ID.
        return matches!(hex.len(), 16 | 64) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let mut parts = thread.split('_');
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    parts.next().is_some_and(|day| digits(day, 8))
        && parts.next().is_some_and(|time| digits(time, 6))
        && parts.next().is_some_and(|suffix| {
            matches!(suffix.len(), 6 | 8 | 12) && suffix.bytes().all(|b| b.is_ascii_hexdigit())
        })
        && parts.next().is_none()
}

fn exit_thread(tail: &[u8], title: &str) -> Option<String> {
    let output = super::resume::exit_text(tail);
    let (_, hint) = output.rsplit_once("hermes --tui --resume ")?;
    let mut lines = hint.lines().map(str::trim).filter(|line| !line.is_empty());
    let thread = lines.next()?;
    if !valid_thread(thread)
        || lines.next()? != format!("hermes --tui -c \"{title}\"")
        || lines.next()?.strip_prefix("Session:")?.trim() != thread
        || lines.next()?.strip_prefix("Title:")?.trim() != title
        || lines
            .next()?
            .strip_prefix("Messages:")?
            .trim()
            .parse::<u64>()
            .ok()?
            == 0
    {
        return None;
    }
    Some(thread.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_matching_exit_summary_can_bind_a_hermes_screen() {
        let title = "Togle-1bb90ea6fc8d4efdbd97913a8fa87904";
        let summary = |id: &str| {
            format!(
                "Resume this session with:\x1b[K\r\n  hermes --tui --resume {id}\r\n  hermes --tui -c \"{title}\"\r\n\r\nSession:        {id}\r\nTitle:          {title}\r\nMessages:       2\x1b[K\r\nTokens: 20"
            )
        };
        let id = "20261221_203438_557fcc";
        let hint = summary(id);
        let conpty = hint.replace("\r\n\r\nSession:", "\x1b[10;1HSession:");
        assert_eq!(exit_thread(conpty.as_bytes(), title).as_deref(), Some(id));
        let modes = "\r\n\x1b[?25h\x1b[?25l\x1b[?9001l\x1b[?1004l  hermes --tui -c";
        let conpty = conpty.replace("\r\n  hermes --tui -c", modes);
        assert_eq!(exit_thread(conpty.as_bytes(), title).as_deref(), Some(id));
        for id in [
            id,
            "local-abcde12345678901",
            &format!("local-{}", "1".repeat(64)),
        ] {
            assert_eq!(
                exit_thread(summary(id).as_bytes(), title).as_deref(),
                Some(id)
            );
        }
        assert!(exit_thread(hint.as_bytes(), "Togle-other").is_none());
        for bad in [
            summary("latest"),
            summary("--help"),
            summary("20261221_203438_557fcc --other"),
            summary("../../outside"),
            summary("local-abc"),
            summary("20261221_203438_abcdef_extra"),
            hint.replacen(id, "20261221_203438_7abdef", 1),
            hint.replacen(title, "unrelated", 1),
            hint.replace("Messages:       2", "Messages:       0"),
            format!("{hint}\r\n  hermes --tui --resume {id}"),
        ] {
            assert!(exit_thread(bad.as_bytes(), title).is_none(), "{bad}");
        }
    }
}
