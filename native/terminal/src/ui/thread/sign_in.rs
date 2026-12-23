//! An app that needs a sign-in before Codex can use it. The person signs in
//! on the page of that app and comes back to say so.
use crate::{
    theme::{palette, semibold},
    ui::{
        Density,
        page::{ButtonStyle, Face, Words, actions},
        paragraph,
    },
};
use egui::Ui;

const TOUCH: Density = Density::Touch;

pub struct SignInRequest<'a> {
    pub app: &'a str,
    /// The person went to its page already.
    pub opened: bool,
    /// The session has YOLO on, which can't sign anyone in.
    pub yolo: bool,
    /// The words for "done" and for "not now".
    pub answers: [&'a str; 2],
    /// An answer is on its way.
    pub busy: bool,
    pub problem: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignIn {
    /// Go to the page of the app.
    Open,
    /// One of the answers.
    Answer(usize),
}

impl SignInRequest<'_> {
    pub fn show(&self, ui: &mut Ui) -> Option<SignIn> {
        let ink = palette(ui.visuals()).ink;
        let app = self.app;
        let text = if self.opened {
            format!("Finish signing in to {app}, then confirm here to let Codex retry.")
        } else {
            let yolo = if self.yolo {
                "YOLO can’t sign you in. "
            } else {
                ""
            };
            format!("Codex needs {app}. {yolo}Use this session’s account on chatgpt.com.")
        };
        paragraph(ui, text, semibold(14.), ink, 20.);
        if let Some(problem) = self.problem {
            Words::Problem.show(ui, TOUCH, problem);
        }
        let open = if self.opened {
            "Open again".to_owned()
        } else {
            format!("Sign in to {app}")
        };
        let (main, plain) = (ButtonStyle::Primary, ButtonStyle::Secondary);
        let mut buttons = Vec::new();
        if self.opened {
            buttons.push((self.answers[0], main, SignIn::Answer(0)));
        }
        let style = if self.opened { plain } else { main };
        buttons.push((open.as_str(), style, SignIn::Open));
        buttons.push((self.answers[1], plain, SignIn::Answer(1)));
        let mut pressed = None;
        actions(ui, TOUCH, |ui| {
            for (label, style, action) in buttons {
                let face = Face::action(ui, TOUCH, label, style);
                let enabled = !self.busy || action == SignIn::Open;
                if face.show(ui, enabled).clicked() {
                    pressed = Some(action);
                }
            }
        });
        pressed
    }
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;

    #[test]
    fn someone_signs_in_first_and_says_so_after_it() {
        let ask = SignInRequest {
            app: "GitHub",
            opened: false,
            yolo: false,
            answers: ["Done", "Skip"],
            busy: false,
            problem: None,
        };
        let stage = Stage::new(328.);
        let shown = stage.show(|ui| ask.show(ui));
        let text = "Codex needs GitHub. Use this session’s account on chatgpt.com.";
        assert!(shown.has(text));
        assert_eq!(
            shown.buttons(),
            [("Sign in to GitHub", true), ("Skip", true)]
        );
        let open = stage.press("Sign in to GitHub", |ui| ask.show(ui));
        assert_eq!(open, Some(SignIn::Open));

        let ask = SignInRequest {
            opened: true,
            problem: Some("The host did not answer."),
            ..ask
        };
        let shown = stage.show(|ui| ask.show(ui));
        assert!(shown.says("then confirm here") && shown.has("The host did not answer."));
        let all = [("Done", true), ("Open again", true), ("Skip", true)];
        let mut buttons = shown.buttons();
        buttons.sort_unstable();
        assert_eq!(buttons, all);
        let skipped = stage.press("Skip", |ui| ask.show(ui));
        assert_eq!(skipped, Some(SignIn::Answer(1)));
        let ask = SignInRequest { busy: true, ..ask };
        let shown = stage.show(|ui| ask.show(ui));
        let mut buttons = shown.buttons();
        buttons.retain(|(_, on)| *on);
        assert_eq!(buttons, [("Open again", true)]);
    }
}
