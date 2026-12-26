//! How the app looks, and whether screenshots show it.
use super::{Launcher, show};
use eframe::egui::{Context, ThemePreference, ViewportCommand, ViewportId};
use std::path::PathBuf;
use togle_native_terminal::{
    pages::settings::{AppLook, Appearance, Block, Line, Page, Row},
    theme,
};

#[derive(Clone, Debug, PartialEq)]
enum Press {
    Look(Appearance),
    Hide(bool),
    Alerts(bool),
    Details(bool),
}

pub(in crate::launcher) struct General {
    /// Screenshots and shared screens leave out the windows.
    hidden: bool,
    /// What the main window and the quick task know about it.
    told: (bool, bool),
    /// No notification tells that an agent waits.
    quiet: bool,
    /// An alert may name the task it is about.
    details: bool,
    problem: Option<Problem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Problem {
    Look,
    Captures,
    Alerts,
    Details,
}

fn captures_file() -> Option<PathBuf> {
    let home = togle_native_host::dev_home().ok()?;
    Some(home.join("desktop-screen-captures"))
}

fn alerts_file() -> Option<PathBuf> {
    let home = togle_native_host::dev_home().ok()?;
    Some(home.join("desktop-task-alerts"))
}

fn details_file() -> Option<PathBuf> {
    let home = togle_native_host::dev_home().ok()?;
    Some(home.join("desktop-alert-details"))
}

/// Only the alerts on Windows can name a task.
const DETAILS: bool = cfg!(windows);

/// A notification tells that an agent waits on Windows and on Linux.
const ALERTS: bool = cfg!(any(windows, target_os = "linux"));

/// Hiding the windows works on Windows and on a Mac.
const HIDES: bool = cfg!(any(windows, target_os = "macos"));

impl Default for General {
    fn default() -> Self {
        let kept = captures_file().and_then(|path| std::fs::read_to_string(path).ok());
        let alerts = alerts_file().and_then(|path| std::fs::read_to_string(path).ok());
        let details = details_file().and_then(|path| std::fs::read_to_string(path).ok());
        Self {
            hidden: HIDES && kept.is_some_and(|kept| kept.trim() == "hidden"),
            told: (false, false),
            quiet: alerts.is_some_and(|alerts| alerts.trim() == "off"),
            details: details.is_some_and(|details| details.trim() == "on"),
            problem: None,
        }
    }
}

impl General {
    /// Tells the windows whether captures may show them. `quick` says that
    /// the quick task is open, which has a window of its own.
    pub fn tell_windows(&mut self, ctx: &Context, quick: bool) {
        let next = (self.hidden, self.hidden && quick);
        let before = std::mem::replace(&mut self.told, next);
        let hide = ViewportCommand::ContentProtected(self.hidden);
        if before.0 != next.0 {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, hide.clone());
        }
        if before.1 != next.1 && quick {
            ctx.send_viewport_cmd_to(ViewportId::from_hash_of("quick-task"), hide);
        }
    }

    /// How many agents a notification may tell about.
    #[cfg(any(windows, target_os = "linux"))]
    pub fn alerts(&self, waiting: usize) -> usize {
        if self.quiet { 0 } else { waiting }
    }

    /// Whether an alert may name the task it is about. While captures leave
    /// out Togle, the alerts keep quiet about it too.
    pub fn previews(&self) -> bool {
        DETAILS && self.details && !self.hidden && !self.quiet
    }

    fn page(&self, look: ThemePreference, here: &str) -> Page<'static, Press> {
        let looks = Appearance::ALL.map(|kind| AppLook {
            kind,
            chosen: preference(kind) == look,
            press: Press::Look(kind),
        });
        let failed = |problem, words: &str| {
            (self.problem == Some(problem)).then(|| Line::Problem(words.into()))
        };
        let mut page = vec![
            Block::new("Appearance")
                .line(Line::Looks(looks.into()))
                .lines(failed(Problem::Look, "Could not save the theme."))
                .into(),
        ];
        let words = "Could not save this setting.";
        let mut privacy = Block::new("Privacy & notifications");
        if HIDES {
            let hide = Row::new("Hide Togle in screen captures")
                .note("Also hides task details in new alerts.")
                .switch(self.hidden, Some(Press::Hide(!self.hidden)));
            privacy = privacy.line(hide).lines(failed(Problem::Captures, words));
        }
        if ALERTS {
            let alerts = Row::new("Task notifications")
                .note(format!("On {here}"))
                .switch(!self.quiet, Some(Press::Alerts(self.quiet)));
            let note = match (DETAILS, self.hidden) {
                (false, _) => "Alerts never include task details.",
                (true, true) => "Hidden while capture protection is on.",
                (true, false) => "Include a short preview in alerts.",
            };
            let turn = Press::Details(!self.details);
            let details = Row::new("Show task details").note(note).switch(
                self.previews(),
                (DETAILS && !self.hidden && !self.quiet).then_some(turn),
            );
            privacy = privacy
                .line(alerts)
                .lines(failed(Problem::Alerts, words))
                .line(details)
                .lines(failed(Problem::Details, words));
        }
        page.push(privacy.into());
        page
    }

    fn take(&mut self, ctx: &Context, press: Press) {
        self.problem = None;
        match press {
            Press::Look(kind) => {
                if theme::change_appearance(ctx, preference(kind)).is_err() {
                    self.problem = Some(Problem::Look);
                }
            }
            Press::Alerts(on) => {
                let kept = alerts_file().is_some_and(|path| {
                    let text = if on { "on" } else { "off" };
                    theme::save_desktop_setting(&path, text).is_ok()
                });
                if kept {
                    self.quiet = !on;
                } else {
                    self.problem = Some(Problem::Alerts);
                }
            }
            Press::Details(on) => {
                let kept = details_file().is_some_and(|path| {
                    let text = if on { "on" } else { "off" };
                    theme::save_desktop_setting(&path, text).is_ok()
                });
                if kept {
                    self.details = on;
                } else {
                    self.problem = Some(Problem::Details);
                }
            }
            Press::Hide(hide) => {
                let kept = captures_file().is_some_and(|path| {
                    let text = if hide { "hidden" } else { "shown" };
                    theme::save_desktop_setting(&path, text).is_ok()
                });
                if kept {
                    self.hidden = hide;
                } else {
                    self.problem = Some(Problem::Captures);
                }
            }
        }
    }
}

const fn preference(kind: Appearance) -> ThemePreference {
    match kind {
        Appearance::Light => ThemePreference::Light,
        Appearance::Dark => ThemePreference::Dark,
        Appearance::System => ThemePreference::System,
    }
}

impl Launcher {
    pub(super) fn show_general(&mut self, ctx: &Context) -> bool {
        let here = self.here();
        let settings = &mut self.settings;
        let page = settings.general.page(theme::appearance(ctx), &here);
        let (pressed, close) = show(ctx, &mut settings.place, page);
        for press in pressed {
            settings.general.take(ctx, press);
        }
        close
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn an_alert_names_its_task_only_while_nothing_hides_it() {
        let mut general = General {
            hidden: false,
            told: (false, false),
            quiet: false,
            details: false,
            problem: None,
        };
        assert!(!general.previews(), "It is off until someone turns it on.");
        general.details = true;
        assert!(general.previews());
        general.hidden = true;
        assert!(!general.previews());
        (general.hidden, general.quiet) = (false, true);
        assert!(!general.previews());
    }
}
