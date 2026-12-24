//! What an agent waits for, as cards at the end of a conversation on a phone.
use super::reply::press;
use crate::{
    theme::{Palette, bold, display, palette, semibold},
    ui::{
        Density, Icon,
        lines::Passage,
        message::framed,
        page::{ButtonStyle, Face, Words, with_buttons},
        paragraph,
    },
};
use egui::{
    FontId, Frame, Margin, Rect, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

const TOUCH: Density = Density::Touch;

/// The frame around something that waits for the person.
fn card<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui, &Palette) -> R) -> R {
    let colors = palette(ui.visuals());
    ui.add_space(14.);
    let back = ui.painter().add(Shape::Noop);
    let shown = Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 18,
            top: 18,
            bottom: 17,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.;
            contents(ui, colors)
        });
    let rect = shown.response.rect;
    let shapes = framed(rect, 8, colors.wait, colors.line, colors.surface);
    ui.painter().set(back, Shape::Vec(shapes.to_vec()));
    ui.add_space(6.);
    shown.inner
}

fn title(ui: &mut Ui, colors: &Palette, text: &str) {
    paragraph(ui, text, display(16.), colors.ink, 22.);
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
        card(ui, |ui, colors| {
            let host = format!("On {}", self.host);
            paragraph(ui, host, semibold(12.), colors.muted, 17.);
            title(ui, colors, self.question);
            if !self.can_answer {
                if !self.leads {
                    Words::Note.show(ui, TOUCH, format!("Continue on {}", self.host));
                }
                return None;
            }
            ui.spacing_mut().item_spacing.y = 12.;
            let mut chosen = None;
            for (index, answer) in self.answers.iter().enumerate() {
                if choice(ui, colors, answer, !self.busy) {
                    chosen = Some(index);
                }
            }
            field(ui);
            if let Some(problem) = self.problem {
                Words::Problem.show(ui, TOUCH, problem);
            }
            chosen
        })
    }
}

/// An answer over the whole width, with an arrow at its end.
fn choice(ui: &mut Ui, colors: &Palette, text: &str, enabled: bool) -> bool {
    let width = ui.available_width();
    let room = width - 32. - 8. - 19.;
    let words = Passage::new(ui, text, bold(14.), colors.ink, 19., room);
    let size = vec2(width, (words.height() + 22.).max(48.));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let mut inside = ui.new_child(UiBuilder::new().max_rect(rect));
    if !enabled {
        inside.disable();
    }
    let line = Stroke::new(1_f32, colors.line);
    inside
        .painter()
        .rect(rect, 10, colors.surface, line, StrokeKind::Inside);
    let pressed = press(&mut inside, response.id.with("answer"), rect, text).clicked();
    let top = rect.center().y - words.height() / 2.;
    words.paint(&inside, pos2(rect.left() + 16., top));
    let arrow = pos2(rect.right() - 16. - 9.5, rect.center().y);
    let arrow = Rect::from_center_size(arrow, Vec2::splat(19.));
    Icon::Right.paint(&inside, arrow, colors.ink);
    pressed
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
    /// Why it can do harm.
    pub danger: Option<&'a str>,
    /// The decision that is on its way.
    pub sending: Option<bool>,
    pub problem: Option<&'a str>,
}

impl ApprovalCard<'_> {
    /// Returns the decision.
    pub fn show(&self, ui: &mut Ui) -> Option<bool> {
        card(ui, |ui, colors| {
            self.place(ui, colors);
            title(ui, colors, self.title);
            if !self.folder.is_empty() {
                Words::Note.show(ui, TOUCH, self.folder);
            }
            Frame::new()
                .fill(colors.raised)
                .corner_radius(7)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let font = FontId::monospace(13.);
                    paragraph(ui, self.action, font, colors.ink, 22.);
                });
            if let Some(danger) = self.danger {
                let font = FontId::proportional(13.);
                paragraph(ui, danger, font, colors.danger, 20.);
            }
            let decided = self.answers(ui);
            if let Some(problem) = self.problem {
                Words::Problem.show(ui, TOUCH, problem);
            }
            decided
        })
    }

    fn place(&self, ui: &mut Ui, colors: &Palette) {
        let width = ui.available_width();
        let text = format!("On {}", self.host);
        let words = Passage::new(ui, text, semibold(12.), colors.muted, 17., width - 21.);
        let size = vec2(width, words.height().max(17.));
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let mark = pos2(rect.left() + 7.5, rect.top() + 8.5);
        let mark = Rect::from_center_size(mark, Vec2::splat(15.));
        Icon::host(self.server).paint(ui, mark, colors.muted);
        let start = rect.min + vec2(21., 0.);
        words.show(ui, start, response.id.with("words"));
    }

    fn answers(&self, ui: &mut Ui) -> Option<bool> {
        let labels = [
            (true, "Approve once", "Approving…", ButtonStyle::Primary),
            (false, "Deny", "Denying…", ButtonStyle::Danger),
        ];
        let mut decided = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(8.);
            for (allow, label, busy, style) in labels {
                let label = if self.sending == Some(allow) {
                    busy
                } else {
                    label
                };
                let face = Face::action(ui, TOUCH, label, style);
                let (id, place) = ui.allocate_space(face.size);
                if face.place(ui, id, place, self.sending.is_none()).clicked() {
                    decided = Some(allow);
                }
            }
        });
        decided
    }
}

/// Says why a conversation shows nothing else. `button` is what a person can
/// do about it. Returns whether they pressed it.
pub fn thread_note(ui: &mut Ui, text: &str, button: Option<&str>) -> bool {
    let colors = palette(ui.visuals());
    ui.add_space(10.);
    Frame::new()
        .fill(colors.raised)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            let face = button.map(|label| (Face::link(ui, TOUCH, label), (), true));
            let words = |ui: &Ui, room: f32| {
                let font = FontId::proportional(13.);
                Passage::new(ui, text, font, colors.muted, 20., room)
            };
            let buttons = face.into_iter().collect();
            with_buttons(ui, 120., vec2(8., 4.), words, buttons).is_some()
        })
        .inner
}

/// Something that a person has to do for the agent on its computer first.
pub fn thread_card(ui: &mut Ui, title: &str, text: &str) {
    card(ui, |ui, colors| {
        self::title(ui, colors, title);
        Words::Note.show(ui, TOUCH, text);
    });
}

/// The last words of a session whose computer shares no messages.
pub fn thread_line(ui: &mut Ui, text: &str) {
    let color = palette(ui.visuals()).ink;
    paragraph(ui, text, FontId::proportional(14.), color, 22.);
}

/// Something that shows for a while in the color of quiet words.
pub fn thread_status(ui: &mut Ui, text: &str) {
    let color = palette(ui.visuals()).muted;
    paragraph(ui, text, FontId::proportional(13.), color, 20.);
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
                assert!(place.height() >= 48. && place.right() <= width, "{place:?}");
                assert!(index == 0 || place.top() >= places[index - 1].bottom());
            }
            assert_eq!(places[1].height() > 48., width < 500.);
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
            "It deletes files.",
        ] {
            assert!(shown.has(words), "{words}");
        }
        let all = shown.at(action);
        assert!(all.height() > 60. && all.right() <= 320., "{all:?}");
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
    fn a_note_offers_what_a_person_can_do_about_it() {
        let stage = Stage::new(320.);
        let note = |button| move |ui: &mut Ui| thread_note(ui, "The computer is offline.", button);
        let shown = stage.show(note(None));
        assert!(shown.has("The computer is offline.") && shown.buttons().is_empty());
        assert!(stage.press("Try again", note(Some("Try again"))));
        assert!(!stage.show(note(Some("Try again"))).answer);
        let status = stage.show(|ui| thread_status(ui, "Reading the conversation…"));
        assert!(status.has("Reading the conversation…"));
        let setup = stage.show(|ui| thread_card(ui, "Agent setup needed", "Install it first."));
        assert!(setup.has("Agent setup needed") && setup.has("Install it first."));
        assert!(
            stage
                .show(|ui| thread_line(ui, "The build is green."))
                .has("The build is green.")
        );
    }
}
