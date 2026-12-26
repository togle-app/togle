//! What a person decides about Geni on this computer: whether it works here,
//! whether it offers ideas by itself, and how much of a plan it leaves for
//! them. The choices lie in the data folder and outlive the host. While Togle
//! can't read them Geni is off, because the person may have turned it off.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use togle_session::{
    checks,
    geni_manage::{
        Command, Control, OFF, PAUSED, READ_ONLY, Suggestions, UNREAD, USUAL_RESERVE, View,
        WorkerAccess,
    },
};

const FILE: &str = "geni-control.json";
/// No plan stays closed to Geni completely.
const MOST: u8 = 90;
/// Another program can have the file open for a moment.
const TAKEN: Duration = Duration::from_secs(1);
const HELD: &str =
    "Togle could not read the saved settings of Geni, so Geni is off and nothing starts by itself.";
const BROKEN: &str = "Togle could not read the saved settings of Geni, so Geni is off and nothing starts by itself. If Try again does not help, turn Geni on and choose the rest again. Togle keeps the old file.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    enabled: bool,
    suggestions: bool,
    reserve: u8,
    workers: WorkerAccess,
    #[serde(skip_serializing_if = "Option::is_none")]
    paused_at: Option<i64>,
    /// The time of the last pause, until someone has read what changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    away: Option<(i64, i64)>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            enabled: true,
            suggestions: true,
            reserve: USUAL_RESERVE,
            workers: WorkerAccess::AskFirst,
            paused_at: None,
            away: None,
        }
    }
}

impl Saved {
    /// What counts while nobody knows the choices.
    fn closed() -> Self {
        Self {
            enabled: false,
            suggestions: false,
            workers: WorkerAccess::ReadOnly,
            ..Self::default()
        }
    }
}

/// Why the choices are unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unread {
    /// The file did not open. Another program can have it.
    Held,
    /// The file opened. Togle does not understand what it says.
    Broken,
}

/// Nothing when there is no file.
fn read(file: &Path) -> Result<Option<Saved>, Unread> {
    match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| Unread::Broken),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Unread::Held),
    }
}

pub(crate) struct Choices {
    file: PathBuf,
    saved: Result<Saved, Unread>,
}

impl Choices {
    pub fn open(root: &Path) -> Self {
        let file = root.join(FILE);
        let since = Instant::now();
        let mut found = read(&file);
        while found == Err(Unread::Held) && since.elapsed() < TAKEN {
            std::thread::sleep(Duration::from_millis(50));
            found = read(&file);
        }
        // On a computer without this file nobody chose anything yet.
        let saved = found.map(Option::unwrap_or_default);
        Self { file, saved }
    }

    /// Whether the choices are known. It reads a file again that it could not
    /// read before, so a lock that ends needs nobody.
    pub fn known(&mut self) -> bool {
        if self.saved.is_err() {
            // The file was there, so its loss does not mean that nobody chose
            // anything.
            self.saved = read(&self.file).and_then(|found| found.ok_or(Unread::Broken));
        }
        self.saved.is_ok()
    }

    fn now(&self) -> Saved {
        self.saved.clone().unwrap_or_else(|_| Saved::closed())
    }

    /// The share of a plan that stays for the person, in percent. Work that
    /// starts by itself always leaves a part.
    #[cfg_attr(not(feature = "geni-api"), allow(dead_code))]
    pub fn reserve(&self) -> u16 {
        u16::from(self.now().reserve).max(checks::RESERVE)
    }

    /// Why Geni answers nobody now.
    pub fn rests(&self) -> Option<&'static str> {
        let saved = self.now();
        if self.saved.is_err() {
            Some(UNREAD)
        } else if !saved.enabled {
            Some(OFF)
        } else if saved.paused_at.is_some() {
            Some(PAUSED)
        } else {
            None
        }
    }

    /// Why agents get no instructions from Geni now.
    pub fn read_only(&self) -> Option<&'static str> {
        if self.saved.is_err() {
            return Some(UNREAD);
        }
        (self.now().workers == WorkerAccess::ReadOnly).then_some(READ_ONLY)
    }

    pub fn view(&self) -> View {
        let saved = self.now();
        let unread = self.saved.as_ref().err().map(|why| match why {
            Unread::Held => HELD,
            Unread::Broken => BROKEN,
        });
        View {
            control: Control {
                enabled: saved.enabled,
                paused_at: saved.paused_at,
                away: saved.away,
                suggestions: if saved.suggestions {
                    Suggestions::Ready
                } else {
                    Suggestions::Off
                },
                reserve: saved.reserve,
                workers: saved.workers,
                unread: unread.map(str::to_owned),
                ..Control::default()
            },
            ..View::default()
        }
    }

    /// A person's change of choices that are unknown starts from everything
    /// off.
    pub fn run(&mut self, command: Command, now: i64) -> Result<View> {
        self.known();
        let mut next = self.now();
        match command {
            Command::Status | Command::Open => return Ok(self.view()),
            Command::Pause { paused: true } => next.paused_at = next.paused_at.or(Some(now)),
            Command::Pause { paused: false } => {
                if let Some(since) = next.paused_at.take() {
                    next.away = Some((since, now.max(since)));
                }
            }
            Command::Enable { on } => next.enabled = on,
            Command::Suggest { on } => next.suggestions = on,
            Command::Reserve { percent } => {
                ensure!(percent <= MOST, "Choose a reserve of up to {MOST}%.");
                next.reserve = percent;
            }
            Command::Workers { access } => next.workers = access,
            Command::CaughtUp => next.away = None,
            _ => anyhow::bail!("Geni workspaces are unavailable on this host."),
        }
        self.save(next)?;
        Ok(self.view())
    }

    fn save(&mut self, next: Saved) -> Result<()> {
        ensure!(
            self.saved != Err(Unread::Held),
            "Togle could not read the saved settings of Geni, so it changed nothing. Try again."
        );
        if self.saved.is_err() {
            // The old file stays in its place until the new one takes it, so
            // Geni is off if the power goes between the two.
            crate::save::keep_damaged(&self.file)?;
        }
        crate::save::bytes(&self.file, serde_json::to_vec_pretty(&next)?)?;
        self.saved = Ok(next);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choices_outlive_the_host_and_ten_percent_always_stays() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut choices = Choices::open(root.path());
        assert_eq!(choices.reserve(), 20);
        assert!(choices.rests().is_none());
        choices.run(Command::Reserve { percent: 30 }, 1)?;
        choices.run(Command::Suggest { on: false }, 1)?;
        choices.run(Command::Enable { on: false }, 1)?;
        assert!(choices.run(Command::Reserve { percent: 95 }, 1).is_err());

        let mut again = Choices::open(root.path());
        assert_eq!(again.reserve(), 30);
        assert_eq!(again.rests(), Some(OFF));
        let view = again.run(Command::Reserve { percent: 0 }, 1)?;
        // The page shows the choice. Work that starts by itself keeps ten.
        assert_eq!((view.control.reserve, again.reserve()), (0, 10));
        assert!(!view.control.suggestions.on());

        assert!(again.read_only().is_none());
        let access = WorkerAccess::ReadOnly;
        again.run(Command::Workers { access }, 1)?;
        assert_eq!(Choices::open(root.path()).read_only(), Some(READ_ONLY));
        Ok(())
    }

    #[test]
    fn a_pause_remembers_its_time_until_someone_has_read_what_changed() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut choices = Choices::open(root.path());
        choices.run(Command::Pause { paused: true }, 100)?;
        let view = choices.run(Command::Pause { paused: true }, 200)?;
        assert_eq!(view.control.paused_at, Some(100));
        assert_eq!(choices.rests(), Some(PAUSED));
        let view = choices.run(Command::Pause { paused: false }, 300)?;
        assert_eq!(view.control.away, Some((100, 300)));
        let view = choices.run(Command::CaughtUp, 400)?;
        assert!(view.control.away.is_none() && choices.rests().is_none());
        Ok(())
    }

    fn stays_off(choices: &Choices, why: &str) {
        assert_eq!(choices.rests(), Some(UNREAD));
        assert_eq!(choices.read_only(), Some(UNREAD));
        let control = choices.view().control;
        assert!(!control.enabled && !control.suggestions.on());
        assert_eq!(control.workers, WorkerAccess::ReadOnly);
        assert_eq!(control.unread.as_deref(), Some(why));
    }

    #[test]
    fn choices_that_togle_cannot_read_leave_geni_off_until_a_person_chooses() -> Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join(FILE);
        for old in [&b"from a later version"[..], b"", &[0; 64]] {
            fs::write(&file, old)?;
            let mut choices = Choices::open(root.path());
            stays_off(&choices, BROKEN);
            // Try again reads the file once more and changes nothing.
            choices.run(Command::Status, 1)?;
            stays_off(&choices, BROKEN);
            assert_eq!(fs::read(&file)?, old);
        }

        // Someone turns Geni on. The rest stays off until they choose it.
        let mut choices = Choices::open(root.path());
        let view = choices.run(Command::Enable { on: true }, 1)?;
        assert!(view.control.enabled && view.control.unread.is_none());
        assert!(!view.control.suggestions.on() && choices.rests().is_none());
        assert_eq!(choices.read_only(), Some(READ_ONLY));
        let kept = root.path().join(format!("{FILE}.damaged"));
        assert_eq!(fs::read(kept)?, [0; 64]);
        assert!(Choices::open(root.path()).rests().is_none());
        Ok(())
    }

    #[test]
    fn a_file_that_is_free_again_counts_without_the_person() -> Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join(FILE);
        // Nobody can read a folder as a file, like one that is locked.
        fs::create_dir(&file)?;
        let mut choices = Choices::open(root.path());
        stays_off(&choices, HELD);
        assert!(!choices.known());
        assert!(choices.run(Command::Enable { on: true }, 1).is_err());
        assert!(file.is_dir());

        // A file that went away in between is no reason to turn Geni on.
        fs::remove_dir(&file)?;
        assert!(!choices.known());
        stays_off(&choices, BROKEN);

        fs::write(&file, br#"{"reserve": 30}"#)?;
        assert!(choices.known() && choices.rests().is_none());
        assert_eq!(choices.reserve(), 30);
        assert!(choices.view().control.unread.is_none());
        Ok(())
    }
}
