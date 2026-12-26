//! What someone can do with a schedule. Its row and its page offer the same.
use super::removal;
use eframe::egui;
use togle_native_terminal::ui::{Icon, MenuItem, menu_divider};
use togle_session::{AgentProfile, ScheduledJob, ScheduledJobs};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Run,
    /// Goes on (true) or pauses.
    Turn(bool),
    Edit,
    Remove,
}

/// The choices that show, each with whether it works now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Can {
    pub run: Option<bool>,
    /// What the next press does, and whether it works now.
    pub turn: Option<(bool, bool)>,
    pub edit: Option<bool>,
    pub remove: Option<(&'static str, bool)>,
}

impl Can {
    /// `online` is false while the host does not answer.
    pub fn of(report: &ScheduledJobs, job: &ScheduledJob, online: bool) -> Self {
        let free = online && !removal::busy(job);
        let goes = job.enabled || job.enable_on_success;
        // The host lets only some profiles start by themselves.
        let able = AgentProfile::supports_recurring_checks(&job.schedule.profile);
        let turns = !super::completed(job) && (goes || able);
        Self {
            run: Some(free),
            turn: turns.then_some((!goes, online)),
            edit: Some(free),
            remove: removal::request(report, job).map(|_| (removal::label(job), free)),
        }
    }

    pub fn any(self) -> bool {
        self != Self::default()
    }

    pub fn menu(self, ui: &mut egui::Ui) -> Option<Choice> {
        let mut choice = None;
        let mut add = |ui: &mut egui::Ui, item: MenuItem<'_>, enabled, value| {
            if item.show(ui, enabled) {
                choice = Some(value);
            }
        };
        if let Some(enabled) = self.run {
            let item = MenuItem::new("Run now").icon(Icon::Play);
            add(ui, item, enabled, Choice::Run);
        }
        if let Some((goes_on, enabled)) = self.turn {
            let item = if goes_on {
                MenuItem::new("Resume").icon(Icon::Refresh)
            } else {
                MenuItem::new("Pause").icon(Icon::Pause)
            };
            add(ui, item, enabled, Choice::Turn(goes_on));
        }
        if let Some(enabled) = self.edit {
            let item = MenuItem::new("Edit schedule").icon(Icon::Clock);
            add(ui, item, enabled, Choice::Edit);
        }
        if let Some((label, enabled)) = self.remove {
            menu_divider(ui);
            let item = MenuItem::new(label).icon(Icon::Close).danger();
            add(ui, item, enabled, Choice::Remove);
        }
        choice
    }
}
