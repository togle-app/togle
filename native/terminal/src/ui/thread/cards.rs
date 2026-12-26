//! What an agent waits for, as cards at the end of a conversation on a phone.
use crate::{
    pages::route::warning,
    theme::Palette,
    ui::{
        asked::{self, answer, named, place_line},
        banner::place,
        next_key,
    },
    view::*,
};
use egui::Ui;
use taffy::prelude::AlignItems;

/// The box around something that waits for the person.
fn card<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui, &'static Palette) -> R) -> R {
    ui.add_space(10.);
    let shown = asked::review(ui, contents).inner;
    ui.add_space(6.);
    shown
}

/// Lines below each other.
fn lines<'a>() -> El<'a, ()> {
    col().align(AlignItems::STRETCH).gap(8.)
}

fn problem<'a>(p: &Palette, words: &str) -> El<'a, ()> {
    small(p, words).ink(p.danger).px(13.)
}

/// A question with its listed answers. Without the right to answer, it says
/// where the person can.
pub struct QuestionCard<'a> {
    /// The computer that the agent works on.
    pub host: &'a str,
    pub question: &'a str,
    pub answers: &'a [String],
    pub can_answer: bool,
    /// The foot of the page already leads to the place for an answer.
    pub leads: bool,
    /// The answer is on its way.
    pub busy: bool,
    /// What went wrong with the last one.
    pub problem: Option<&'a str>,
}

impl QuestionCard<'_> {
    /// Returns the answer that someone pressed.
    pub fn show(&self, ui: &mut Ui) -> Option<usize> {
        self.show_with(ui, |_| {})
    }

    /// Hosts that advertise individual text answers also provide a field.
    pub fn show_with(&self, ui: &mut Ui, field: impl FnOnce(&mut Ui)) -> Option<usize> {
        card(ui, |ui, p| {
            let there = !self.can_answer && !self.leads;
            let about = lines()
                .gap(6.)
                .kid(small(p, format!("On {}", self.host)))
                .kid(
                    text(self.question)
                        .px(15.)
                        .line(1.55)
                        .ink(p.ink)
                        .selectable(),
                )
                .kid_if(there, || small(p, format!("Continue on {}", self.host)));
            place(ui, "question", about);
            if !self.can_answer {
                return None;
            }
            let mut chosen = None;
            if !self.answers.is_empty() {
                let answers = self.answers.iter().enumerate().map(|(index, words)| {
                    answer(p, Look::Outline, words)
                        .id(index)
                        .disabled(self.busy)
                        .on(index)
                });
                chosen = place(ui, "answers", row().wrap().gap(8.).kids(answers));
            }
            field(ui);
            if let Some(words) = self.problem {
                place(ui, "problem", problem(p, words));
            }
            chosen
        })
    }
}

/// Something that the agent may do only after a yes. The person sees all of
/// it before they decide.
pub struct ApprovalCard<'a> {
    pub host: &'a str,
    pub server: bool,
    pub title: &'a str,
    pub folder: &'a str,
    /// The whole command, or the files that would change.
    pub action: &'a str,
    /// What sets it apart from an ordinary command, in plain words.
    pub note: Option<&'a str>,
    /// Why it can do harm.
    pub danger: Option<&'a str>,
    /// The decision that is on its way.
    pub sending: Option<bool>,
    pub problem: Option<&'a str>,
}

impl ApprovalCard<'_> {
    /// Returns the decision.
    pub fn show(&self, ui: &mut Ui) -> Option<bool> {
        card(ui, |ui, p| {
            let warned = self.danger.map(|danger| warning(p, danger).m(0.));
            let about = lines()
                .kid(place_line(p, self.host, self.server))
                .kid(strong(p, self.title).px(15.).line(1.45))
                .kid_if(!self.folder.is_empty(), || {
                    named(p, "Project folder", self.folder)
                })
                .kid(named(p, "Request", self.action))
                .maybe(self.note.map(|note| para(note).px(13.).ink(p.ink)))
                .maybe(warned);
            place(ui, "about", about);
            let buttons = [
                (true, Look::Primary, "Approve once", "Approving…"),
                (false, Look::Outline, "Deny", "Denying…"),
            ];
            let buttons = buttons.map(|(allow, look, label, busy)| {
                let sends = self.sending == Some(allow);
                btn(p, look, if sends { busy } else { label })
                    .disabled(self.sending.is_some())
                    .on(allow)
            });
            let decided = place(ui, "decide", row().wrap().gap(8.).kids(buttons));
            if let Some(words) = self.problem {
                place(ui, "problem", problem(p, words));
            }
            decided
        })
    }
}

/// Something that shows for a while in the color of quiet words.
pub fn thread_status(ui: &mut Ui, text: &str) {
    let words = small(colors(ui), text).px(13.);
    let key = next_key(ui);
    place::<()>(ui, key, words);
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;

    const LONG: &str = "Keep both names for one release and remove the old one in the next";

    #[test]
    fn a_question_offers_its_answers_to_someone_who_can_give_one() {
        let answers = [
            "Keep it".to_owned(),
            LONG.to_owned(),
            "Remove it".to_owned(),
        ];
        let card = |busy, problem| {
            let answers = &answers;
            move |ui: &mut Ui| {
                let card = QuestionCard {
                    host: "Studio Laptop",
                    question: "What happens to the old name?",
                    answers,
                    can_answer: true,
                    leads: false,
                    busy,
                    problem,
                };
                card.show(ui)
            }
        };
        for width in [320., 700.] {
            let stage = Stage::new(width);
            let shown = stage.show(card(false, None));
            assert!(shown.has("On Studio Laptop") && shown.has("What happens to the old name?"));
            assert!(!shown.says("Continue on"));
            let places = answers.each_ref().map(|answer| shown.at(answer));
            for (index, place) in places.iter().enumerate() {
                assert!(place.height() >= 34. && place.right() <= width, "{place:?}");
                // They stand beside each other as long as they fit.
                let before = index.checked_sub(1).map(|before| places[before]);
                assert!(before.is_none_or(|before| {
                    place.left() >= before.right() || place.top() >= before.bottom()
                }));
            }
            assert_eq!(places[1].height() > 40., width < 500.);
            for (index, answer) in answers.iter().enumerate() {
                assert_eq!(stage.press(answer, card(false, None)), Some(index));
            }
            // Its answer is on its way, or did not arrive.
            let problem = "The computer did not answer.";
            let busy = stage.show(card(true, Some(problem)));
            assert!(busy.has(problem) && busy.buttons().iter().all(|(_, ready)| !ready));
            assert_eq!(stage.press("Keep it", card(true, None)), None);
        }
    }

    #[test]
    fn a_question_that_can_not_be_answered_here_says_where_it_can() {
        let answers = ["Yes".to_owned()];
        let card = |leads| {
            let answers = &answers;
            move |ui: &mut Ui| {
                let card = QuestionCard {
                    host: "Studio Laptop",
                    question: "Continue?",
                    answers,
                    can_answer: false,
                    leads,
                    busy: false,
                    problem: None,
                };
                card.show(ui)
            }
        };
        let stage = Stage::new(360.);
        for leads in [false, true] {
            let shown = stage.show(card(leads));
            assert!(shown.has("Continue?") && shown.buttons().is_empty());
            assert_eq!(shown.has("Continue on Studio Laptop"), !leads);
        }
    }

    #[test]
    fn an_approval_shows_the_whole_action_before_someone_decides() {
        let action = "git push origin main --force-with-lease=refs/heads/main:4f2c9a1 && rm -rf build/output/old-release";
        let card = |sending, problem| {
            move |ui: &mut Ui| {
                let card = ApprovalCard {
                    host: "Studio Laptop",
                    server: false,
                    title: "Run this command?",
                    folder: "~/projects/export",
                    action,
                    note: Some("Runs outside Claude’s sandbox."),
                    danger: Some("It deletes files."),
                    sending,
                    problem,
                };
                card.show(ui)
            }
        };
        let stage = Stage::new(320.);
        let shown = stage.show(card(None, None));
        for words in [
            "On Studio Laptop",
            "~/projects/export",
            action,
            "Runs outside Claude’s sandbox.",
            "It deletes files.",
        ] {
            assert!(shown.has(words), "{words}");
        }
        let all = shown.at(action);
        assert!(all.height() > 50. && all.right() <= 320., "{all:?}");
        assert!(shown.at("Approve once").top() > all.bottom());
        assert_eq!(shown.buttons(), [("Approve once", true), ("Deny", true)]);
        assert_eq!(stage.press("Approve once", card(None, None)), Some(true));
        assert_eq!(stage.press("Deny", card(None, None)), Some(false));
        let sending = stage.show(card(Some(true), None));
        assert_eq!(sending.buttons(), [("Approving…", false), ("Deny", false)]);
        assert_eq!(stage.press("Deny", card(Some(true), None)), None);
        let sending = stage.show(card(Some(false), Some("Try again.")));
        assert_eq!(
            sending.buttons(),
            [("Approve once", false), ("Denying…", false)]
        );
        assert!(sending.has("Try again."));
    }

    #[test]
    fn a_status_says_what_happens_now() {
        let stage = Stage::new(320.);
        let status = stage.show(|ui| thread_status(ui, "Reading the conversation…"));
        assert!(status.has("Reading the conversation…"));
    }
}
