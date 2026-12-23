//! The servers that this desktop keeps connected: the one its launcher
//! watches, and those someone added in the private form. The names stay on
//! this computer.
use super::{
    transport::{Launcher, Target},
    watcher::Watcher,
};
use std::path::{Path, PathBuf};
use togle_session::server_setup::{Progress, valid_alias};

/// More servers than anyone sets up from one desktop.
const MOST: usize = 8;
const FILE: &str = "dev-servers.json";

#[derive(Default)]
pub(crate) struct Servers {
    launcher: Option<Launcher>,
    watchers: Vec<Watcher>,
    /// Where the added names are kept.
    folder: Option<PathBuf>,
    started: bool,
}

/// What this desktop knows about one server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    /// The launcher watches it in its own terminal.
    Launcher,
    /// Nobody connected it yet.
    Idle,
    Watching {
        progress: Progress,
        /// The connection tries again without anyone's help.
        retries: bool,
    },
}

impl Servers {
    /// Connects the servers that someone added earlier. Runs once.
    pub(crate) fn restore(&mut self, ctx: &egui::Context) {
        if self.started {
            return;
        }
        self.started = true;
        self.launcher = Launcher::configured();
        if self.launcher.is_none() {
            return;
        }
        self.folder = togle_native_host::dev_home().ok();
        self.resume(ctx);
    }

    fn resume(&mut self, ctx: &egui::Context) {
        let names = self.folder.as_deref().map(saved).unwrap_or_default();
        for name in names {
            self.watch(&name, ctx);
        }
    }

    pub(super) fn launcher(&self) -> Option<&Launcher> {
        self.launcher.as_ref()
    }

    pub(super) fn target(&self, alias: &str) -> Option<Target> {
        self.launcher.as_ref()?.target(alias)
    }

    fn watch(&mut self, alias: &str, ctx: &egui::Context) {
        let Some(launcher) = &self.launcher else {
            return;
        };
        if !valid_alias(alias)
            || launcher.watched() == Some(alias)
            || self.watchers.len() >= MOST
            || self.watchers.iter().any(|one| one.alias() == alias)
        {
            return;
        }
        let watcher = Watcher::start(launcher, alias, ctx.clone());
        self.watchers.push(watcher);
    }

    /// Connects a server, also after a failure.
    pub(super) fn connect(&mut self, alias: &str, ctx: &egui::Context) {
        self.watchers.retain(|one| one.alias() != alias);
        self.watch(alias, ctx);
    }

    pub(super) fn disconnect(&mut self, alias: &str) {
        self.watchers.retain(|one| one.alias() != alias);
        self.keep(|names| names.retain(|name| name != alias));
    }

    /// A server that answered once connects again with the next window.
    pub(super) fn remember(&self, alias: &str) {
        self.keep(|names| {
            if !names.iter().any(|name| name == alias) && names.len() < MOST {
                names.push(alias.to_owned());
            }
        });
    }

    fn keep(&self, change: impl FnOnce(&mut Vec<String>)) {
        let Some(folder) = &self.folder else { return };
        let before = saved(folder);
        let mut names = before.clone();
        change(&mut names);
        if names != before {
            // Without the file only the next window has to be told again.
            let _ = store(folder, &names);
        }
    }

    pub(super) fn link(&self, alias: &str) -> Link {
        if self
            .launcher
            .as_ref()
            .is_some_and(|launcher| launcher.watched() == Some(alias))
        {
            return Link::Launcher;
        }
        let watcher = self.watchers.iter().find(|one| one.alias() == alias);
        watcher.map_or(Link::Idle, |watcher| {
            let (progress, retries) = watcher.state();
            Link::Watching { progress, retries }
        })
    }

    /// Every server that this desktop connects, the launcher's first.
    pub(super) fn names(&self) -> Vec<String> {
        let launcher = self.launcher.as_ref().and_then(Launcher::watched);
        launcher
            .into_iter()
            .chain(self.watchers.iter().map(Watcher::alias))
            .map(str::to_owned)
            .collect()
    }

    #[cfg(test)]
    pub(super) fn pretend(launcher: Launcher, folder: &Path) -> Self {
        Self {
            launcher: Some(launcher),
            folder: Some(folder.to_owned()),
            started: true,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn reopen(&mut self, ctx: &egui::Context) {
        self.resume(ctx);
    }
}

fn saved(folder: &Path) -> Vec<String> {
    let text = std::fs::read(folder.join(FILE)).unwrap_or_default();
    let names: Vec<String> = serde_json::from_slice(&text).unwrap_or_default();
    names
        .into_iter()
        .filter(|name| valid_alias(name))
        .take(MOST)
        .collect()
}

fn store(folder: &Path, names: &[String]) -> anyhow::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    serde_json::to_writer(file.as_file_mut(), names)?;
    file.as_file().sync_all()?;
    file.persist(folder.join(FILE))?;
    Ok(())
}

/// The names in this computer's SSH settings. Patterns and includes stay out.
pub(super) fn ssh_names() -> Vec<String> {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(home)
        .map(|home| Path::new(&home).join(".ssh").join("config"))
        .and_then(|file| std::fs::read_to_string(file).ok())
        .map(|text| names_in(&text))
        .unwrap_or_default()
}

fn names_in(config: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in config.lines() {
        let mut words = line.split([' ', '\t', '=']).filter(|word| !word.is_empty());
        if !words
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case("host"))
        {
            continue;
        }
        for name in words.map(|word| word.trim_matches('"')) {
            // Code hosts have an entry for their key and no shell.
            let shell = !["github.com", "gitlab.com", "bitbucket.org"].contains(&name);
            if shell && valid_alias(name) && !names.iter().any(|known| known == name) {
                names.push(name.to_owned());
            }
        }
    }
    names.truncate(MOST);
    names
}

#[cfg(test)]
mod tests;
