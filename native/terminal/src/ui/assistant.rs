//! One model-backed conversation renderer for desktop and phone.
use super::{Density, lines::paragraph, message::prompt_card, phone_gutter};
mod checks;
pub use checks::{Checks, checks_command};
mod computers;
pub use computers::{Computer, computers};
#[cfg(feature = "window")]
mod connections;
#[cfg(feature = "window")]
pub use connections::{Connections, Wish};
mod draft;
pub use draft::PromptDraft;
mod flash;
pub use flash::flash;
mod goals;
pub use goals::{Goals, SessionLocation, goal_command, updates_command};
mod header;
pub use header::{Header, PageHeader, Place};
mod identity;
mod memory;
pub use identity::{AssistantSettings, SettingsHost, SettingsLink};
mod models;
pub use models::Models;
mod notices;
pub use notices::{Notice, notice_list};
mod pages;
pub use pages::{OpenPage, OpenPages};
pub mod setup;
mod skills;
use crate::theme;
use egui::{FontId, Margin, Rect, Ui};
pub use skills::{Menu, Shortcut, Skills};
mod workspace;
pub use workspace::display_input;
mod conversation;
pub mod work;
pub use conversation::{Conversation, transcript, turn_gap};

pub use togle_session::geni_workspace::commands::Page;

/// The space beside the conversation, then the one beside the composer.
pub fn sides(ui: &Ui, density: Density) -> [f32; 2] {
    match density {
        Density::Desktop => [18., 14.],
        Density::Touch => {
            let gutter = phone_gutter(ui.ctx());
            [gutter.max(18.), gutter.max(14.)]
        }
    }
}

/// The person's own question. Returns its place, so it can stay above the
/// answer while someone reads.
pub fn question(ui: &mut Ui, density: Density, text: &str) -> Rect {
    let touch = density == Density::Touch;
    let edge = if touch { 10 } else { 9 };
    let margin = Margin {
        left: 15,
        right: 12,
        top: edge,
        bottom: edge,
    };
    let (font, line) = question_font(density);
    prompt_card(ui, margin, |ui| {
        let ink = theme::palette(ui.visuals()).ink;
        paragraph(ui, text, font, ink, line);
    })
}

/// The font and the line of a question, also while it stays at the top.
fn question_font(density: Density) -> (FontId, f32) {
    match density {
        Density::Desktop => (FontId::proportional(13.), 20.15),
        Density::Touch => (FontId::proportional(15.), 22.),
    }
}

/// Stands below a question until its answer arrives.
pub fn working(ui: &mut Ui, density: Density) {
    ui.add_space(turn_gap(density));
    let muted = theme::palette(ui.visuals()).muted;
    let size = match density {
        Density::Desktop => 13.,
        Density::Touch => 14.,
    };
    ui.label(egui::RichText::new("Working…").size(size).color(muted));
}

/// What an empty conversation says. A count is only given for agents that
/// the answering computer reported.
pub fn greeting(ui: &mut Ui, density: Density, waiting: usize, host: Option<&str>) {
    let words = match waiting {
        0 => "What would you like help with first? I can help you start a task or catch up on missed messages.".to_owned(),
        count => {
            let (noun, them) = if count == 1 {
                ("decision", "it")
            } else {
                ("decisions", "them")
            };
            let place = host.map_or(String::new(), |host| format!(" on {host}"));
            format!("You have {count} {noun} waiting in Tasks{place}. Want to review {them}?")
        }
    };
    let muted = theme::palette(ui.visuals()).muted;
    ui.scope(|ui| {
        let (font, line) = match density {
            Density::Desktop => (FontId::proportional(13.), 19.24),
            Density::Touch => (FontId::proportional(14.), 21.),
        };
        if density == Density::Desktop {
            // The design limits it to 34 digits.
            let digit = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
            ui.set_max_width(ui.available_width().min(digit * 34.));
        }
        paragraph(ui, words, font, muted, line);
    });
}

#[derive(Clone, Copy)]
pub struct AvailableCommands {
    pub goals: bool,
    pub models: bool,
    pub memory: bool,
    pub settings: bool,
    pub checks: bool,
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
