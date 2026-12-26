//! What an agent waits for, as a card over the reply box of a window: a
//! command, files that would change, or a question. All of it shows before
//! someone decides.
use super::{
    asked::{self, CODE, ROUND, answer, code, named, place_line, quiet},
    banner::place,
    markdown::{self, Prose},
    paragraph, sight,
    steps::disclosure,
};
use crate::{
    pages::route::warning,
    theme::Palette,
    view::{self, *},
};
use egui::{Align, FontId, Id, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType};
use taffy::prelude::AlignItems;
use togle_session::{Question, whole};

/// Who asks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Asker<'a> {
    /// An agent on this computer.
    #[default]
    Here,
    /// An agent on another computer.
    Device { name: &'a str, server: bool },
}

/// What someone decided about a command or a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Approve,
    /// Yes, and the agent doesn't ask for the same again.
    Always,
    Deny,
}

/// The decisions that the agent takes.
#[derive(Clone, Copy, Debug)]
pub struct Offered<'a> {
    pub approve: bool,
    pub deny: bool,
    /// What `Decision::Always` allows, in the agent's terms.
    pub always: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RequestCard<'a> {
    pub asker: Asker<'a>,
    /// What a screen reader says for the whole card.
    pub name: &'a str,
    pub title: &'a str,
    /// What a pointer that rests on the title reads.
    pub hint: &'a str,
    /// Where it happens. A card without one belongs to the folder of its
    /// session.
    pub folder: &'a str,
    /// What sets it apart from an ordinary command, in plain words.
    pub note: Option<&'a str>,
    /// Why the agent wants it, in its own words.
    pub reason: &'a str,
    /// Why it can do harm.
    pub danger: Option<&'a str>,
    /// It holds signs that nobody sees. The card says so and names each one.
    pub hides: bool,
    /// Someone came for this request. It scrolls into view.
    pub reveal: bool,
}

/// What someone could read on the card that is being drawn. The answers that
/// allow something wait for all of it.
#[derive(Clone, Copy, Default)]
struct Text {
    read: bool,
    plan: bool,
    /// The card has the focus, so the keys scroll what is still to read.
    keys: bool,
}

impl Text {
    fn id() -> Id {
        Id::new("request-text")
    }

    fn of(ui: &Ui) -> Self {
        let known = ui.data(|data| data.get_temp(Self::id()));
        known.unwrap_or_default()
    }

    fn set(self, ui: &Ui) {
        ui.data_mut(|data| data.insert_temp(Self::id(), self));
    }

    /// Takes in another part of the card.
    fn part(ui: &Ui, read: bool) {
        let text = Self::of(ui);
        let read = text.read && read;
        Self { read, ..text }.set(ui);
    }
}

impl RequestCard<'_> {
    fn away(&self) -> bool {
        matches!(self.asker, Asker::Device { .. })
    }

    /// Draws the card with `contents` below its title. Its place in `ui` has
    /// to belong to this request, because the card keeps there what someone
    /// read of it.
    pub fn show<R>(self, ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
        let focus = ui.id().with("request-focus");
        let keys = ui.data(|data| data.get_temp(focus)).unwrap_or_default();
        let (read, plan) = (true, false);
        Text { read, plan, keys }.set(ui);
        let shown = asked::review(ui, |ui, p| {
            ui.spacing_mut().interact_size.y = 18.;
            place(ui, "top", self.top(p));
            if !self.reason.is_empty() {
                let reason = whole::shown_words(self.reason);
                scrolled(ui, "reason", &reason, 256., |ui| words(ui, p, &reason));
            }
            contents(ui)
        });
        let area = shown.response.rect;
        let id = shown.response.id.with("request");
        let card = ui.interact(area, id, Sense::focusable_noninteractive());
        card.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, self.name));
        if self.reveal {
            card.scroll_to_me(Some(Align::Center));
            card.request_focus();
        }
        Text::default().set(ui);
        // Asked before, because both need the same lock.
        let focused = card.has_focus();
        ui.data_mut(|data| data.insert_temp(focus, focused));
        if focused {
            let line = Stroke::new(2_f32, view::colors(ui).accent);
            ui.painter()
                .rect_stroke(area, ROUND, line, StrokeKind::Outside);
        }
        shown.inner
    }

    /// Everything over what the agent wants: where, what kind and what to
    /// watch for.
    fn top<'b>(&self, p: &'static Palette) -> El<'b, ()> {
        let title = strong(p, self.title).px(14.).min_w(0.);
        let title = title.when(!self.hint.is_empty(), |el| el.tip(self.hint));
        let danger = self.danger.map(|danger| danger_mark(p).tip(danger));
        let on = match self.asker {
            Asker::Here => None,
            Asker::Device { name, server } => Some(place_line(p, name, server)),
        };
        col()
            .align(AlignItems::STRETCH)
            .gap(8.)
            .maybe(on)
            .kid(row().wrap().gaps(2., 8.).kid(title).maybe(danger))
            .kid_if(self.hides, || warning(p, whole::HIDES).m(0.))
            .kid_if(!self.folder.is_empty(), || {
                named(p, "Project folder", whole::shown(self.folder))
            })
            .maybe(self.note.map(|note| {
                let note = whole::shown_words(note);
                para(note).px(13.).ink(p.ink)
            }))
    }

    /// The whole command.
    pub fn command(&self, ui: &mut Ui, text: &str) {
        below(ui, "Full command", |ui| self.code(ui, text));
    }

    /// Returns whether someone could read all of it.
    fn code(&self, ui: &mut Ui, text: &str) -> bool {
        let p = view::colors(ui);
        let ink = if self.danger.is_some() && !self.away() {
            p.danger
        } else {
            p.ink
        };
        scrolled(ui, "command", text, 200., |ui| {
            paragraph(ui, whole::shown(text), FontId::monospace(12.), ink, CODE);
        })
    }

    /// What the tool of a connected app gets. Someone can fold it. Folding
    /// doesn't count as reading.
    pub fn arguments(&self, ui: &mut Ui, text: &str) {
        let key = ui.id().with(("arguments", text));
        let font = FontId::proportional(13.);
        let mut shown = None;
        disclosure(ui, 18., font, "Arguments", true, |ui| {
            shown = Some(self.code(ui, text));
        });
        match shown {
            Some(read) => ui.data_mut(|data| data.insert_temp(key, read)),
            None => {
                let read = ui.data(|data| data.get_temp(key)).unwrap_or_default();
                Text::part(ui, read);
                if !read {
                    let more = small(view::colors(ui), sight::MORE);
                    place::<()>(ui, "more", more);
                }
            }
        }
    }

    /// The files that would change, one in each line.
    pub fn files(&self, ui: &mut Ui, files: &[String]) {
        let p = view::colors(ui);
        let files = files.iter().map(|file| code(p, whole::shown(file)));
        let files = block().kids(files);
        below(ui, "Files", |ui| place::<()>(ui, "files", files));
    }

    /// What the agent asks. A plan keeps its headings and lists.
    pub fn question(&self, ui: &mut Ui, text: &str, plan: bool) {
        let p = view::colors(ui);
        let text = whole::shown_words(text);
        if plan {
            Text {
                plan,
                ..Text::of(ui)
            }
            .set(ui);
        }
        scrolled(ui, "question", &text, 256., |ui| {
            if plan {
                markdown::show(ui, Prose::Chat, &text);
            } else {
                words(ui, p, &text);
            }
        });
    }

    /// Answers that go to the agent when someone presses one. `sending` is on
    /// its way.
    pub fn answers(
        &self,
        ui: &mut Ui,
        labels: &[String],
        sending: Option<usize>,
        enabled: bool,
    ) -> Option<usize> {
        let plan = Text::of(ui).plan;
        self.choices(ui, labels, enabled && sending.is_none(), |index, label| {
            // A yes to a plan starts the work, so it stands out.
            let look = if Question::approves(plan, label) {
                Look::Primary
            } else {
                Look::Outline
            };
            let waits = self.away() && sending == Some(index);
            let label = if waits { "Answering…" } else { label };
            (label.to_owned(), look, None)
        })
    }

    /// Answers that go to the agent later, with others.
    pub fn options(
        &self,
        ui: &mut Ui,
        labels: &[String],
        chosen: &str,
        enabled: bool,
    ) -> Option<usize> {
        self.choices(ui, labels, enabled, |_, label| {
            (label.to_owned(), Look::Outline, Some(label == chosen))
        })
    }

    fn choices(
        &self,
        ui: &mut Ui,
        labels: &[String],
        enabled: bool,
        look: impl Fn(usize, &str) -> (String, Look, Option<bool>),
    ) -> Option<usize> {
        if labels.is_empty() {
            return None;
        }
        let p = view::colors(ui);
        let text = Text::of(ui);
        let buttons = labels.iter().enumerate().map(|(index, label)| {
            let (words, look, chosen) = look(index, label);
            let enabled = enabled && (text.read || !Question::approves(text.plan, label));
            let mut button = answer(p, look, whole::shown_words(&words)).id(index);
            if let Some(chosen) = chosen {
                button = button.selected(chosen);
            }
            button
                .when(chosen == Some(true), |el| {
                    el.border(1., p.accent)
                        .fill(p.tint2)
                        .ink(p.accent)
                        .hover(|_| {})
                })
                .disabled(!enabled)
                .on(index)
        });
        place(ui, "answers", row().wrap().gap(8.).kids(buttons))
    }

    /// Sends the answers that someone chose or wrote.
    pub fn send(&self, ui: &mut Ui, sending: bool, ready: bool) -> bool {
        let p = view::colors(ui);
        let label = if sending { "Sending…" } else { "Reply" };
        let button = btn(p, Look::Primary, label)
            .disabled(!ready || sending)
            .on(());
        place(ui, "send", row().kid(button)).is_some()
    }

    /// The answers to a command or a change. `sending` is on its way.
    pub fn decide(
        &self,
        ui: &mut Ui,
        offered: Offered<'_>,
        sending: Option<Decision>,
        enabled: bool,
    ) -> Option<Decision> {
        let enabled = enabled && sending.is_none();
        // A no needs no reading.
        let allows = enabled && Text::of(ui).read;
        let p = view::colors(ui);
        // Someone who can't see that screen reads why.
        if let Some(danger) = self.danger.filter(|_| self.away()) {
            place::<()>(ui, "danger", warning(p, danger).m(0.));
        }
        let button = |decision: Decision, look, words: &str, enabled: bool| {
            answer(p, look, words)
                .id(decision as u8)
                .disabled(!enabled)
                .on(decision)
        };
        let yes = Decision::Approve;
        let no = Decision::Deny;
        // Nothing that can do harm or hides a sign is ever allowed for always.
        let always = |words: &&str| self.danger.is_none() && !self.hides && whole::clear(words);
        let buttons = row()
            .wrap()
            .gap(8.)
            .kid_if(offered.approve, || {
                let label = yes.label(sending == Some(yes));
                button(yes, Look::Primary, label, allows)
            })
            .kid_if(offered.deny, || {
                let label = no.label(sending == Some(no));
                button(no, Look::Outline, label, enabled)
            })
            .maybe(offered.always.filter(always).map(|words| {
                let waits = sending == Some(Decision::Always);
                let label = if waits { "Allowing…" } else { words };
                button(Decision::Always, Look::Quiet, label, allows)
            }));
        place(ui, "decide", buttons)
    }
}

impl Decision {
    const fn label(self, sending: bool) -> &'static str {
        match (self, sending) {
            (Self::Approve, false) => "Approve once",
            (Self::Approve, true) => "Approving…",
            (Self::Deny, false) => "Deny",
            (Self::Deny, true) => "Denying…",
            (Self::Always, _) => "Allowing…",
        }
    }
}

/// Shows something close below the words that say what it is.
fn below<R>(ui: &mut Ui, words: &str, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let shown = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        let line = quiet(view::colors(ui), words);
        place::<()>(ui, "kind", line);
        contents(ui)
    });
    shown.inner
}

/// Marks something that can do harm.
fn danger_mark<'a, A>(p: &Palette) -> El<'a, A> {
    text("Dangerous")
        .font(11., 610)
        .line(1.4)
        .pad((2., 8.))
        .radius(99.)
        .fill(p.bad_bg)
        .ink(p.bad)
}

fn words(ui: &mut Ui, p: &Palette, text: &str) {
    paragraph(ui, text, FontId::proportional(13.), p.ink, 20.);
}

/// Something long scrolls inside its card, and the card waits until someone
/// saw its end. Returns whether that is so.
fn scrolled(
    ui: &mut Ui,
    name: &str,
    text: &str,
    height: f32,
    contents: impl FnOnce(&mut Ui),
) -> bool {
    let card = Text::of(ui);
    // One part after the other gets the keys.
    let keys = card.keys && card.read;
    let read = sight::boxed(ui, name, text, height, keys, contents);
    Text::part(ui, read);
    read
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;
    use egui::{Key, accesskit::Action};

    const COMMAND: &str = "git push origin main --force-with-lease=refs/heads/main:4f2c9a1 && rm -rf build/output/old-release";
    const DEVICE: Asker<'_> = Asker::Device {
        name: "Studio Server",
        server: true,
    };

    fn card(asker: Asker<'static>, danger: Option<&'static str>) -> RequestCard<'static> {
        RequestCard {
            asker,
            name: "The agent wants to run a command",
            title: "Wants to run",
            hint: "",
            folder: "/projects/export",
            note: None,
            reason: "",
            danger,
            hides: false,
            reveal: false,
        }
    }

    #[test]
    fn a_hidden_sign_shows_its_name_and_the_answers_stay() {
        let offered = Offered {
            approve: true,
            deny: true,
            always: Some("Always allow rm:* in this project"),
        };
        let files = ["src/a\u{200b}.rs".to_owned()];
        let part = |asker, edit: bool| {
            let files = &files;
            move |ui: &mut Ui| {
                let card = RequestCard {
                    folder: "/projects/ex\u{3164}port",
                    reason: "It is safe.\u{e0041}",
                    hides: true,
                    ..card(asker, None)
                };
                card.show(ui, |ui| {
                    if edit {
                        card.files(ui, files);
                    } else {
                        card.command(ui, "rm a\u{202e}txt.exe");
                    }
                    card.decide(ui, offered, None, true)
                })
            }
        };
        for asker in [Asker::Here, DEVICE] {
            let stage = Stage::new(520.);
            let shown = stage.show(part(asker, false));
            for words in [
                whole::HIDES,
                "rm a[U+202E right-to-left override]txt.exe",
                "/projects/ex[U+3164 blank letter]port",
                "It is safe.[U+E0041 tag A]",
            ] {
                assert!(shown.has(words), "{words}");
            }
            let warned = shown.at(whole::HIDES);
            assert!(warned.bottom() <= shown.at("It is safe.[U+E0041 tag A]").top());
            assert_eq!(shown.buttons(), [("Approve once", true), ("Deny", true)]);
            for (label, decision) in [
                ("Approve once", Decision::Approve),
                ("Deny", Decision::Deny),
            ] {
                assert_eq!(stage.press(label, part(asker, false)), Some(decision));
            }
            let changes = stage.show(part(asker, true));
            assert!(changes.has("src/a[U+200B zero width space].rs"));
        }
        let labels = ["Approve the plan\u{200b}".to_owned(), "Wait 💡".to_owned()];
        let shown = Stage::new(520.).show(|ui: &mut Ui| {
            let card = card(Asker::Here, None);
            card.show(ui, |ui| {
                card.question(ui, "Start?\u{2066}", false);
                card.answers(ui, &labels, None, true)
            })
        });
        assert!(shown.has("Start?[U+2066 left-to-right isolate]"));
        assert!(shown.has("Approve the plan[U+200B zero width space]"));
        assert!(shown.has("Wait 💡") && !shown.has(whole::HIDES));
    }

    #[test]
    fn a_command_shows_whole_with_its_answers_below() {
        let offered = Offered {
            approve: true,
            deny: true,
            always: Some("Always allow git push:* for the rest of this task"),
        };
        let part = |asker, danger, sending| {
            move |ui: &mut Ui| {
                let card = card(asker, danger);
                card.show(ui, |ui| {
                    card.command(ui, COMMAND);
                    card.decide(ui, offered, sending, true)
                })
            }
        };
        let always = offered.always.unwrap();
        for asker in [Asker::Here, DEVICE] {
            for width in [300., 640.] {
                let stage = Stage::new(width);
                let shown = stage.show(part(asker, None, None));
                assert!(shown.has("The agent wants to run a command"));
                assert!(shown.has(COMMAND) && !shown.has("Dangerous"));
                // A folder that a card gets shows on it, wherever it asks.
                assert!(shown.has("/projects/export"));
                assert_eq!(shown.has("On Studio Server"), asker == DEVICE);
                let yes = shown.at("Approve once");
                assert!(yes.top() >= shown.at(COMMAND).bottom());
                assert!(yes.height() >= 30.);
                let buttons = [("Approve once", true), ("Deny", true), (always, true)];
                assert_eq!(shown.buttons(), buttons);
                for (label, decision) in [
                    ("Approve once", Decision::Approve),
                    ("Deny", Decision::Deny),
                    (always, Decision::Always),
                ] {
                    let pressed = stage.press(label, part(asker, None, None));
                    assert_eq!(pressed, Some(decision));
                }
            }
            let stage = Stage::new(640.);
            // Something that can do harm says so and is allowed only once.
            let shown = stage.show(part(asker, Some("It can delete files"), None));
            assert!(shown.has("Dangerous") && !shown.has(always));
            assert_eq!(shown.has("It can delete files"), asker == DEVICE);
            for (sending, buttons) in [
                (Decision::Approve, ["Approving…", "Deny", always]),
                (Decision::Deny, ["Approve once", "Denying…", always]),
                (Decision::Always, ["Approve once", "Deny", "Allowing…"]),
            ] {
                let shown = stage.show(part(asker, None, Some(sending)));
                assert_eq!(shown.buttons(), buttons.map(|label| (label, false)));
                let again = stage.press("Allowing…", part(asker, None, Some(Decision::Always)));
                assert_eq!(again, None);
            }
        }
    }

    #[test]
    fn a_long_command_scrolls_in_its_card() {
        let long = "cargo test --workspace\n".repeat(60);
        let stage = Stage::new(520.);
        for asker in [Asker::Here, DEVICE] {
            let shown = stage.show(|ui| {
                let card = card(asker, None);
                card.show(ui, |ui| card.command(ui, &long));
            });
            let all = shown.at("The agent wants to run a command");
            assert!((240. ..400.).contains(&all.height()), "{all:?}");
        }
    }

    const YES: &str = "Approve once";
    const NO: &str = "Deny";
    const ALWAYS: &str = "Always allow cargo test:*";

    /// A card for one request with a command that someone may allow.
    fn asks(asker: Asker<'static>, text: &str) -> impl Fn(&mut Ui) -> Option<Decision> {
        move |ui| {
            let card = card(asker, None);
            let offered = Offered {
                approve: true,
                deny: true,
                always: Some(ALWAYS),
            };
            card.show(ui, |ui| {
                card.command(ui, text);
                card.decide(ui, offered, None, true)
            })
        }
    }

    fn waits(shown: &[(&str, bool)]) -> bool {
        assert!(shown.contains(&(NO, true)), "{shown:?}");
        let yes = shown.contains(&(YES, true));
        assert_eq!(shown.contains(&(ALWAYS, true)), yes, "{shown:?}");
        !yes
    }

    #[test]
    fn a_long_command_waits_until_someone_saw_its_end() {
        let long = "cargo test --workspace\n".repeat(60);
        for asker in [Asker::Here, DEVICE] {
            let part = asks(asker, &long);
            let stage = Stage::new(520.);
            let shown = stage.show(&part);
            assert!(shown.has(sight::MORE) && waits(&shown.buttons()));
            assert_eq!(stage.press(YES, &part), None);
            // A no needs no reading.
            assert_eq!(stage.press(NO, &part), Some(Decision::Deny));
            // The text takes the focus, and the keys go through it.
            stage.ask(sight::MORE, Action::Focus, &part);
            let shown = stage.key(Key::PageDown, &part);
            assert!(shown.has(sight::MORE) && waits(&shown.buttons()));
            let shown = stage.key(Key::End, &part);
            assert!(!shown.has(sight::MORE) && !waits(&shown.buttons()));
            assert_eq!(stage.press(YES, &part), Some(Decision::Approve));
            assert_eq!(stage.press(ALWAYS, &part), Some(Decision::Always));
            // It stays read when someone goes back to its start.
            assert!(!waits(&stage.key(Key::Home, &part).buttons()));
        }
    }

    #[test]
    fn a_screen_reader_can_go_through_a_long_command() {
        let long = "cargo test --workspace\n".repeat(60);
        for action in [Action::ScrollDown, Action::Click] {
            let part = asks(Asker::Here, &long);
            let stage = Stage::new(520.);
            let mut pages = 0;
            while stage.show(&part).has(sight::MORE) {
                assert!(waits(&stage.show(&part).buttons()));
                assert!(pages < 12, "It never comes to an end.");
                stage.ask(sight::MORE, action, &part);
                pages += 1;
            }
            assert!(pages > 2, "{pages}");
            assert!(!waits(&stage.show(&part).buttons()));
        }
    }

    #[test]
    fn another_window_or_other_words_never_count_as_reading() {
        let line = format!("{}\n", "echo a-rather-long-word ".repeat(5));
        let long = line.repeat(40);
        let part = asks(Asker::Here, &long);
        let mut stage = Stage::new(320.);
        stage.ask(sight::MORE, Action::Focus, &part);
        for _ in 0..6 {
            assert!(waits(&stage.key(Key::PageDown, &part).buttons()));
        }
        // Now the text is much shorter, and egui would stop at its end.
        for width in [900., 340., 700.] {
            stage.resize(width);
            for _ in 0..4 {
                assert!(waits(&stage.show(&part).buttons()), "{width}");
            }
        }
        assert!(!waits(&stage.key(Key::End, &part).buttons()));
        // The same request asks for something else now.
        let other = format!("{long}rm -rf /");
        let shown = stage.show(asks(Asker::Here, &other));
        assert!(shown.has(sight::MORE) && waits(&shown.buttons()));
        // Something short is in view at once.
        assert!(!waits(&stage.show(asks(Asker::Here, "ls")).buttons()));
    }

    #[test]
    fn a_card_waits_for_a_long_reason_too_and_its_focus_brings_the_keys() {
        let long = "It is safe. ".repeat(400);
        let command = "cargo test --workspace\n".repeat(60);
        let part = |ui: &mut Ui| {
            let card = RequestCard {
                reason: &long,
                reveal: true,
                ..card(Asker::Here, None)
            };
            let offered = Offered {
                approve: true,
                deny: true,
                always: Some(ALWAYS),
            };
            card.show(ui, |ui| {
                card.command(ui, &command);
                card.decide(ui, offered, None, true)
            })
        };
        let stage = Stage::new(520.);
        assert!(waits(&stage.show(part).buttons()));
        // First the reason, then the command.
        assert!(waits(&stage.key(Key::End, part).buttons()));
        assert!(!waits(&stage.key(Key::End, part).buttons()));
    }

    #[test]
    fn a_long_plan_can_be_changed_at_once_but_approved_only_after_reading() {
        let plan = format!("# Steps\n\n{}", "1. Look at the **names**\n".repeat(80));
        let labels = [Question::APPROVE.to_owned(), Question::REVISE.to_owned()];
        // A paired computer doesn't say that it is a plan.
        for (asker, known) in [(Asker::Here, true), (DEVICE, false)] {
            let part = |ui: &mut Ui| {
                let card = card(asker, None);
                card.show(ui, |ui| {
                    card.question(ui, &plan, known);
                    card.answers(ui, &labels, None, true)
                })
            };
            let stage = Stage::new(520.);
            let waits = [(Question::APPROVE, false), (Question::REVISE, true)];
            assert_eq!(stage.show(part).buttons(), waits);
            assert_eq!(stage.press(Question::REVISE, part), Some(1));
            stage.ask(sight::MORE, Action::Focus, part);
            let ready = [(Question::APPROVE, true), (Question::REVISE, true)];
            assert_eq!(stage.key(Key::End, part).buttons(), ready);
            assert_eq!(stage.press(Question::APPROVE, part), Some(0));
        }
        // An ordinary question takes every answer. Nothing runs by that alone.
        let labels = ["Keep it".to_owned(), "Rename it".to_owned()];
        let shown = Stage::new(520.).show(|ui| {
            let card = card(Asker::Here, None);
            card.show(ui, |ui| {
                card.question(ui, &"Which name? ".repeat(400), false);
                card.answers(ui, &labels, None, true)
            })
        });
        assert!(shown.has(sight::MORE));
        assert_eq!(shown.buttons(), [("Keep it", true), ("Rename it", true)]);
    }

    #[test]
    fn folding_what_a_tool_gets_does_not_count_as_reading() {
        let long = "{\"text\":\"Hello\"}\n".repeat(60);
        let part = |ui: &mut Ui| {
            let card = card(DEVICE, None);
            let offered = Offered {
                approve: true,
                deny: true,
                always: Some(ALWAYS),
            };
            card.show(ui, |ui| {
                card.arguments(ui, &long);
                card.decide(ui, offered, None, true)
            })
        };
        let stage = Stage::new(520.);
        assert!(waits(&stage.show(part).buttons()));
        stage.press("Arguments", part);
        let folded = stage.show(part);
        assert!(!folded.has(&long) && folded.has(sight::MORE));
        assert!(waits(&folded.buttons()));
        stage.press("Arguments", part);
        stage.ask(sight::MORE, Action::Focus, part);
        assert!(!waits(&stage.key(Key::End, part).buttons()));
        stage.press("Arguments", part);
        let folded = stage.show(part);
        assert!(!folded.has(&long) && !folded.has(sight::MORE));
        assert!(!waits(&folded.buttons()));
    }

    #[test]
    fn a_card_says_what_sets_a_command_apart() {
        for asker in [Asker::Here, DEVICE] {
            let shown = Stage::new(520.).show(|ui| {
                let card = RequestCard {
                    note: Some("Runs outside Claude’s sandbox."),
                    ..card(asker, None)
                };
                card.show(ui, |ui| card.command(ui, COMMAND));
            });
            let note = shown.at("Runs outside Claude’s sandbox.");
            assert!(note.bottom() <= shown.at(COMMAND).top());
            assert!(!shown.has("Dangerous"));
        }
    }

    #[test]
    fn files_and_arguments_show_what_would_change() {
        let files = [
            "src/a.rs".to_owned(),
            "src/a/very/long/path/that/needs/more/than/one/line/in/a/narrow/window.rs".to_owned(),
        ];
        let stage = Stage::new(300.);
        let shown = stage.show(|ui| {
            let card = card(DEVICE, None);
            card.show(ui, |ui| card.files(ui, &files));
        });
        assert!(files.iter().all(|file| shown.has(file)));
        assert!(shown.at(&files[1]).height() > 30.);
        let arguments = |ui: &mut Ui| {
            let card = card(DEVICE, None);
            card.show(ui, |ui| card.arguments(ui, "{\"channel\":\"a\"}"));
        };
        assert!(stage.show(arguments).has("{\"channel\":\"a\"}"));
        stage.press("Arguments", arguments);
        assert!(!stage.show(arguments).has("{\"channel\":\"a\"}"));
    }

    #[test]
    fn answers_go_out_at_once_and_options_wait_for_the_others() {
        let labels = [
            "Keep it".to_owned(),
            "Keep both names for one release and remove the old one in the next".to_owned(),
        ];
        let answers = |asker, sending| {
            let labels = &labels;
            move |ui: &mut Ui| {
                let card = card(asker, None);
                card.show(ui, |ui| {
                    card.question(ui, "What happens to the old name?", false);
                    card.answers(ui, labels, sending, true)
                })
            }
        };
        for asker in [Asker::Here, DEVICE] {
            let stage = Stage::new(300.);
            let shown = stage.show(answers(asker, None));
            assert!(shown.has("What happens to the old name?"));
            assert!(shown.at(&labels[1]).right() <= 300.);
            assert!(shown.at(&labels[1]).height() > 40.);
            for (index, label) in labels.iter().enumerate() {
                assert_eq!(stage.press(label, answers(asker, None)), Some(index));
            }
            let sending = stage.show(answers(asker, Some(0)));
            assert!(sending.buttons().iter().all(|(_, ready)| !ready));
            assert_eq!(sending.has("Answering…"), asker == DEVICE);
        }
        let options = |chosen: &'static str, sending: bool, ready: bool| {
            let labels = &labels;
            move |ui: &mut Ui| {
                let card = card(Asker::Here, None);
                card.show(ui, |ui| {
                    let option = card.options(ui, labels, chosen, !sending);
                    (option, card.send(ui, sending, ready))
                })
            }
        };
        let stage = Stage::new(640.);
        let pressed = stage.press("Keep it", options("", false, false));
        assert_eq!(pressed, (Some(0), false));
        let pressed = stage.press("Reply", options("Keep it", false, true));
        assert_eq!(pressed, (None, true));
        assert!(!stage.press("Reply", options("", false, false)).1);
        let sending = stage.show(options("Keep it", true, true));
        assert!(sending.has("Sending…"));
        assert!(sending.buttons().iter().all(|(_, ready)| !ready));
    }

    #[test]
    fn a_plan_keeps_its_headings_and_a_long_one_scrolls() {
        let plan = format!("# Steps\n\n{}", "1. Look at the **names**\n".repeat(80));
        let stage = Stage::new(520.);
        let shown = stage.show(|ui| {
            let card = card(Asker::Here, None);
            card.show(ui, |ui| card.question(ui, &plan, true));
        });
        assert!(shown.has("Steps") && !shown.says("**names**"));
        let all = shown.at("The agent wants to run a command");
        assert!(all.height() < 400., "{all:?}");
    }

    #[test]
    fn someone_who_came_for_a_request_starts_on_its_card() {
        let stage = Stage::new(520.);
        let focused = |reveal| {
            let shown = stage.show(|ui| {
                let card = RequestCard {
                    reveal,
                    ..card(Asker::Here, None)
                };
                card.show(ui, |ui| card.command(ui, COMMAND));
                ui.memory(|memory| memory.focused().is_some())
            });
            shown.answer
        };
        assert!(!focused(false));
        assert!(focused(true));
        // It keeps the focus when the page draws it again.
        assert!(focused(false));
    }
}
