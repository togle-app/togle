//! A conversation that Togle does not run: where it is open now, and the way
//! to go on with it here.
use super::DESKTOP;
use eframe::egui::Ui;
use togle_native_terminal::ui::{
    BannerButton, banner,
    page::{SmallStyle, Words},
};
use togle_session::{Outside, Session};

/// The part of the page that shows it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Chat,
    Terminal,
}

fn words(session: &Session, outside: Outside, continues: bool, place: Place) -> String {
    let agent = session
        .cli
        .as_ref()
        .map_or("the agent", |cli| cli.provider.label());
    match outside {
        Outside::Saved if !continues => {
            "The folder of this conversation is gone, so it can’t continue here.".into()
        }
        Outside::Saved if place == Place::Terminal => {
            let title = session.label.as_deref().unwrap_or(agent);
            let folder = session.folder.display();
            format!("Continue {title} in {folder} to open Terminal.")
        }
        Outside::Saved => format!(
            "Togle is not running this task. Continue it here: it opens as {agent}'s own screen, to answer there."
        ),
        Outside::Terminal | Outside::Window => {
            "It runs in its own window, where it is answered.".into()
        }
        Outside::Background => "It runs in the background.".into(),
    }
}

/// Returns whether to continue it here.
pub(super) fn show(
    ui: &mut Ui,
    session: &Session,
    continues: bool,
    place: Place,
    problem: Option<&str>,
) -> bool {
    let Some(outside) = session.outside else {
        return false;
    };
    let text = words(session, outside, continues, place);
    let buttons = if outside == Outside::Saved && continues {
        vec![BannerButton {
            label: "Continue here",
            style: SmallStyle::Main,
            enabled: true,
            action: (),
        }]
    } else {
        Vec::new()
    };
    let pressed = banner(ui, &text, buttons).is_some();
    if let Some(problem) = problem {
        Words::Problem.show(ui, DESKTOP, problem);
    }
    ui.add_space(9.);
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_place_has_its_own_words() {
        let session: Session = serde_json::from_value(serde_json::json!({
            "id": 7, "pid": 0, "folder": "/work/project", "ended": true, "label": "Fix the menu",
            "cli": {"id": "claude", "name": "Default", "provider": "claude"},
        }))
        .unwrap();
        let text = |outside, continues, place| words(&session, outside, continues, place);
        assert_eq!(
            text(Outside::Saved, true, Place::Chat),
            "Togle is not running this task. Continue it here: it opens as Claude Code's own screen, to answer there."
        );
        assert_eq!(
            text(Outside::Saved, true, Place::Terminal),
            "Continue Fix the menu in /work/project to open Terminal."
        );
        for place in [Place::Chat, Place::Terminal] {
            assert!(text(Outside::Saved, false, place).contains("is gone"));
            for open in [Outside::Terminal, Outside::Window] {
                assert_eq!(
                    text(open, false, place),
                    "It runs in its own window, where it is answered."
                );
            }
        }
    }
}
