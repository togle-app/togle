//! How the conversation on the screen stands with its computer.
use std::time::{Duration, Instant};

/// A conversation that comes sooner needs no word about it.
const LATE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Standing {
    #[default]
    Current,
    /// The last read brought nothing.
    Silent { since: Instant, offline: bool },
    /// The computer does not share it with this phone any more.
    Unshared,
}

#[derive(Default)]
pub(in crate::phone) struct Contact {
    of: Option<(String, String)>,
    opened: Option<Instant>,
    standing: Standing,
}

impl Contact {
    /// The computer and the session whose conversation is open.
    pub fn of(&self) -> Option<(&str, &str)> {
        let (host, task) = self.of.as_ref()?;
        Some((host, task))
    }

    pub fn is_open(&self) -> bool {
        self.of.is_some()
    }

    pub fn is_with(&self, host: &str, task: &str) -> bool {
        self.of() == Some((host, task))
    }

    /// How long the page can still wait before it says that it loads.
    pub fn patience(&self) -> Duration {
        let waited = self.opened.map(|opened| opened.elapsed());
        LATE.saturating_sub(waited.unwrap_or(LATE))
    }

    /// Another conversation starts without the problems of the last one.
    pub fn with(&mut self, host: &str, task: &str) {
        if !self.is_with(host, task) {
            *self = Self {
                of: Some((host.to_owned(), task.to_owned())),
                opened: Some(Instant::now()),
                standing: Standing::Current,
            };
        }
    }

    pub fn answered(&mut self) {
        self.standing = Standing::Current;
    }

    pub fn failed(&mut self, error: &anyhow::Error) {
        let since = match self.standing {
            Standing::Silent { since, .. } => since,
            _ => Instant::now(),
        };
        self.standing = Standing::Silent {
            since,
            offline: error.to_string() == "This host is offline",
        };
    }

    pub fn unshared(&mut self) {
        self.standing = Standing::Unshared;
    }

    /// What shows is what the computer said last.
    pub fn is_current(&self) -> bool {
        self.standing == Standing::Current
    }

    pub fn is_unshared(&self) -> bool {
        self.standing == Standing::Unshared
    }

    pub fn is_offline(&self) -> bool {
        matches!(self.standing, Standing::Silent { offline: true, .. })
    }

    /// Why nothing goes out right now.
    pub fn problem(&self, host: &str) -> Option<String> {
        match self.standing {
            Standing::Silent { offline: true, .. } => Some(format!("{host} is offline.")),
            Standing::Silent { .. } => Some(format!("Waiting for {host} to share this session.")),
            Standing::Current | Standing::Unshared => None,
        }
    }

    /// The time between two reads. A computer that stays silent is asked less
    /// and less often.
    pub fn pause(&self) -> Duration {
        match self.standing {
            Standing::Current => Duration::from_secs(3),
            Standing::Unshared => Duration::from_secs(5),
            Standing::Silent { since, .. } => {
                let (least, most) = (Duration::from_secs(5), Duration::from_secs(20));
                (since.elapsed() / 4).clamp(least, most)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    #[test]
    fn a_silent_computer_is_asked_less_often_until_it_answers() {
        let mut contact = Contact::default();
        assert!(!contact.is_open());
        contact.with("a", "1");
        assert_eq!(contact.of(), Some(("a", "1")));
        assert!(!contact.patience().is_zero());
        assert!(contact.is_current() && contact.problem("PC").is_none());
        contact.failed(&anyhow!("The host did not reply"));
        let waits = "Waiting for PC to share this session.";
        assert_eq!(contact.problem("PC").as_deref(), Some(waits));
        assert_eq!(contact.pause(), Duration::from_secs(5));
        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(400))
            .unwrap();
        contact.standing = Standing::Silent {
            since: long_ago,
            offline: false,
        };
        assert_eq!(contact.pause(), Duration::from_secs(20));
        contact.failed(&anyhow!("This host is offline"));
        assert_eq!(contact.problem("PC").as_deref(), Some("PC is offline."));
        assert!(contact.is_offline() && contact.pause() == Duration::from_secs(20));
        contact.with("a", "1");
        assert!(contact.is_offline());
        contact.with("b", "1");
        assert!(contact.is_current());
        contact.unshared();
        assert!(contact.is_unshared() && contact.problem("PC").is_none());
        contact.answered();
        assert!(contact.is_current());
    }
}
