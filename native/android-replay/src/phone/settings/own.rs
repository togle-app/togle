//! What this phone itself keeps: its look, its privacy and its terminals.
use super::{super::look::AppChoice, Press};
use eframe::egui::Context;
use togle_native_terminal::{
    pages::settings::{AppLook, Appearance, Block, Button, Line, Page, Row, terminal_text},
    ui::Density,
    view::Look,
};

/// iOS has no way to leave an app out of screenshots.
const HIDES: bool = !cfg!(target_os = "ios");

const UNSAVED: &str = "Could not save this setting.";

pub(super) fn general(choice: AppChoice, unsaved: bool) -> Page<'static, Press> {
    let looks = Appearance::ALL.map(|look| AppLook {
        kind: look,
        chosen: look == choice.look,
        press: Press::App(AppChoice { look, ..choice }),
    });
    let problem = unsaved.then(|| Line::Problem(UNSAVED.into()));
    let looks = Block::new("Appearance")
        .line(Line::Looks(looks.into()))
        .lines(problem);
    let mut page = vec![looks.into()];
    if HIDES {
        let hidden = !choice.hidden;
        let hide = Row::new("Hide Togle in screen captures")
            .note("Also hides its picture in the list of recent apps.")
            .switch(
                choice.hidden,
                Some(Press::App(AppChoice { hidden, ..choice })),
            );
        page.push(Block::new("Privacy").line(hide).into());
    }
    page
}

/// `folder` is the one that the small terminal stands in.
pub(super) fn terminal(ctx: &Context, folder: &str, unsaved: bool) -> Page<'static, Press> {
    let sort = Row::new("Sort tasks by subject").note("Turn it on or off on your computer.");
    let sessions = Button::new(Look::Text, "Sessions", Press::AllSessions);
    let terminals = Block::new("Terminal")
        .lines(terminal_text::lines(
            ctx,
            Density::Touch,
            folder,
            Press::Terminal,
        ))
        .lines(unsaved.then(|| Line::Problem(UNSAVED.into())))
        .line(
            Row::new("Terminal groups")
                .note("Start a shell or agent from a pinned folder.")
                .button(sessions),
        );
    vec![Block::new("Tasks").line(sort).into(), terminals.into()]
}
