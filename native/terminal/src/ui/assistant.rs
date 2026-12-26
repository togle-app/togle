//! One model-backed conversation renderer for desktop and phone.
use super::Density;
mod checks;
pub use checks::{Checks, Leads, checks_command};
mod commands;
pub use commands::{Command, Listed, Names, Request, Source, TaskList, list as commands};
mod draft;
pub use draft::{Previous, PromptDraft};
mod goals;
pub use goals::{GoalStep, GoalSummary, Goals, SessionLocation, goal_command, runs_on};
mod identity;
pub use identity::Named;
mod known;
pub use known::{ASLEEP, CONNECT_BOTH, Known, Receipt, Tools};
mod notices;
pub use notices::Notice;
mod pages;
pub use pages::{OpenPage, OpenPages};
pub mod setup;
mod skills;
mod todos;
use egui::Ui;
pub use skills::Skills;
pub use todos::{TodoAnswer, TodoProgress};
mod workspace;
pub use workspace::display_input;
mod conversation;
pub mod work;
pub use conversation::{Conversation, Past, ScheduleReview, answer};

pub use togle_session::geni_workspace::commands::Page;

/// Whether Enter sends what someone writes in this box. It has to be asked
/// before the box shows, because the box would take the key.
pub fn sends(ui: &Ui, editor: egui::Id) -> bool {
    super::conversation::keys::submitted(ui, editor).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_page_requests_navigate() {
        assert_eq!(Page::requested("  /AgENts "), Some(Page::Agents));
        assert_eq!(
            Page::requested("open scheduled jobs"),
            Some(Page::Scheduled)
        );
        assert_eq!(Page::requested("/agents this one"), None);
        assert_eq!(
            Page::requested("Show my scheduled jobs"),
            Some(Page::Scheduled)
        );
        assert_eq!(
            Page::requested("/schedule-agent"),
            Some(Page::ScheduleTask(String::new()))
        );
        assert_eq!(
            Page::requested(" /Schedule-agent  Review Milestones\nKeep the QA name "),
            Some(Page::ScheduleTask(
                "Review Milestones\nKeep the QA name".into()
            ))
        );
        assert_eq!(Page::requested("/schedule-agent-extra test"), None);
        assert_eq!(Page::requested("Explain /schedule-agent"), None);
        assert_eq!(Page::requested("Tell me about /tasks"), None);
    }
}
