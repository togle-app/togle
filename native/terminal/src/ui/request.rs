//! What an agent waits for, as a card over the reply box of a window: a
//! command, files that would change, or a question. All of it shows before
//! someone decides.
use super::{
    Icon,
    lines::{Passage, format},
    markdown::{self, Prose},
    message::framed,
    page::{Compact, Face, Words},
    paragraph,
    steps::disclosure,
};
use crate::theme::{Palette, palette, semibold};
use egui::{
    Align, Color32, FontId, Frame, Label, Margin, Rect, Response, RichText, ScrollArea, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, epaint::RectShape, pos2,
    text::LayoutJob, vec2,
};

/// Who asks. It decides how the card looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Asker<'a> {
    /// An agent on this computer, through Togle.
    #[default]
    Here,
    /// The same, and its own screen shows the request too.
    Screen,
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
    pub folder: &'a str,
    /// Why the agent wants it, in its own words.
    pub reason: &'a str,
    /// Why it can do harm.
    pub danger: Option<&'a str>,
    /// Someone came for this request. It scrolls into view.
    pub reveal: bool,
}

impl RequestCard<'_> {
    fn away(&self) -> bool {
        matches!(self.asker, Asker::Device { .. })
    }

    /// Draws the card with `contents` below its title.
    pub fn show<R>(self, ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
        let colors = palette(ui.visuals());
        // The borders of the design are a part of these.
        let (left, right, top, gap) = match self.asker {
            Asker::Here => (11, 11, 10, 7.),
            Asker::Screen => (13, 11, 10, 6.),
            Asker::Device { .. } => (17, 15, 13, 8.),
        };
        let margin = Margin {
            left,
            right,
            top,
            bottom: top,
        };
        let back = ui.painter().add(Shape::Noop);
        let shown = Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = gap;
            ui.spacing_mut().interact_size.y = 18.;
            self.top(ui, colors);
            contents(ui)
        });
        let place = shown.response.rect;
        let id = shown.response.id.with("request");
        let card = ui.interact(place, id, Sense::focusable_noninteractive());
        card.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, self.name));
        if self.reveal {
            card.scroll_to_me(Some(Align::Center));
            card.request_focus();
        }
        let mut shapes = if self.asker == Asker::Here {
            let line = Stroke::new(1_f32, colors.wait);
            let card = RectShape::new(place, 10, colors.wait_soft, line, StrokeKind::Inside);
            vec![card.into()]
        } else {
            framed(place, 10, colors.wait, colors.line, colors.surface).to_vec()
        };
        if card.has_focus() {
            let line = Stroke::new(2_f32, colors.accent);
            shapes.push(Shape::rect_stroke(place, 10, line, StrokeKind::Outside));
        }
        ui.painter().set(back, Shape::Vec(shapes));
        shown.inner
    }

    fn top(&self, ui: &mut Ui, colors: &Palette) {
        if let Asker::Device { name, server } = self.asker {
            place_line(ui, colors, name, server);
        }
        let size = if self.away() { 15. } else { 13. };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8., 2.);
            let title = RichText::new(self.title).font(semibold(size));
            let title = ui.add(Label::new(title.color(colors.ink)).wrap());
            if !self.hint.is_empty() {
                title.on_hover_text(self.hint);
            }
            if let Some(danger) = self.danger {
                danger_tag(ui).on_hover_text(danger);
            }
            if self.asker == Asker::Screen && !self.folder.is_empty() {
                let folder = RichText::new(self.folder).size(12.).color(colors.muted);
                ui.add(Label::new(folder).wrap());
            }
        });
        if self.away() && !self.folder.is_empty() {
            Words::Small.show(ui, super::Density::Desktop, self.folder);
        }
        if !self.reason.is_empty() {
            scrolled(ui, "reason", 256., |ui| words(ui, colors, self.reason));
        }
    }

    /// The whole command, or what a tool gets.
    pub fn command(&self, ui: &mut Ui, text: &str) {
        let colors = palette(ui.visuals());
        let (size, line, margin, radius) = match self.asker {
            Asker::Here => (12., 18., Margin::ZERO, 0),
            Asker::Screen => (12., 18., Margin::symmetric(8, 6), 6),
            Asker::Device { .. } => (13., 19.5, Margin::symmetric(10, 9), 7),
        };
        let fill = match self.asker {
            Asker::Here => Color32::TRANSPARENT,
            Asker::Screen | Asker::Device { .. } => colors.raised,
        };
        let ink = if self.danger.is_some() && !self.away() {
            colors.danger
        } else {
            colors.ink
        };
        let block = Frame::new().fill(fill).corner_radius(radius);
        block.inner_margin(margin).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            scrolled(ui, "command", 220. - margin.sum().y, |ui| {
                paragraph(ui, text, FontId::monospace(size), ink, line);
            });
        });
    }

    /// What the tool of a connected app gets. Someone can fold it.
    pub fn arguments(&self, ui: &mut Ui, text: &str) {
        let font = FontId::proportional(13.);
        disclosure(ui, 18., font, "Arguments", true, |ui| {
            self.command(ui, text);
        });
    }

    pub fn files(&self, ui: &mut Ui, files: &[String]) {
        let ink = palette(ui.visuals()).ink;
        let margin = Margin {
            left: 18,
            ..Margin::ZERO
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            for file in files {
                let row = Frame::new().inner_margin(margin).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    paragraph(ui, file.as_str(), FontId::monospace(12.), ink, 18.);
                });
                let dot = row.response.rect.min + vec2(9.5, 9.);
                ui.painter().circle_filled(dot, 2.1, ink);
            }
        });
    }

    /// What the agent asks. A plan keeps its headings and lists.
    pub fn question(&self, ui: &mut Ui, text: &str, plan: bool) {
        let colors = palette(ui.visuals());
        scrolled(ui, "question", 256., |ui| {
            if plan {
                markdown::show(ui, Prose::Chat, text);
            } else {
                words(ui, colors, text);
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
        self.choices(ui, labels, enabled && sending.is_none(), |index, label| {
            // On this computer, the first answer is the light one.
            let style = if index == 0 && !self.away() {
                Compact::Main
            } else {
                Compact::Plain
            };
            let waits = self.away() && sending == Some(index);
            let label = if waits { "Answering…" } else { label };
            (label.to_owned(), style, None)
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
            (label.to_owned(), Compact::Plain, Some(label == chosen))
        })
    }

    fn choices(
        &self,
        ui: &mut Ui,
        labels: &[String],
        enabled: bool,
        look: impl Fn(usize, &str) -> (String, Compact, Option<bool>),
    ) -> Option<usize> {
        let accent = palette(ui.visuals()).accent;
        let room = ui.available_width();
        let mut pressed = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(6.);
            for (index, label) in labels.iter().enumerate() {
                let (words, style, chosen) = look(index, label);
                let face = self.face(ui, &words, style, room);
                let (id, place) = ui.allocate_space(face.size);
                let button = face.place(ui, id, place, enabled);
                if let Some(chosen) = chosen {
                    button.widget_info(|| {
                        WidgetInfo::selected(WidgetType::Button, enabled, chosen, &words)
                    });
                    if chosen {
                        let line = Stroke::new(2_f32, accent);
                        ui.painter().rect_stroke(place, 8, line, StrokeKind::Inside);
                    }
                }
                if button.clicked() {
                    pressed = Some(index);
                }
            }
        });
        pressed
    }

    /// Sends the answers that someone chose or wrote.
    pub fn send(&self, ui: &mut Ui, sending: bool, ready: bool) -> bool {
        let label = if sending { "Sending…" } else { "Reply" };
        let room = ui.available_width();
        let face = self.face(ui, label, Compact::Main, room);
        face.show(ui, ready && !sending).clicked()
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
        let room = ui.available_width();
        // Someone who can't see that screen reads why.
        if let Some(danger) = self.danger.filter(|_| self.away()) {
            let ink = palette(ui.visuals()).danger;
            paragraph(ui, danger, FontId::proportional(12.), ink, 16.8);
        }
        let mut decided = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(6.);
            let buttons = [
                (Decision::Approve, offered.approve, Compact::Main),
                (Decision::Deny, offered.deny, Compact::Plain),
            ];
            for (decision, offered, style) in buttons {
                if !offered {
                    continue;
                }
                let label = decision.label(sending == Some(decision));
                let face = self.face(ui, label, style, room);
                let (id, place) = ui.allocate_space(face.size);
                if face.place(ui, id, place, enabled).clicked() {
                    decided = Some(decision);
                }
            }
        });
        // Nothing that can do harm is ever allowed for always.
        if let Some(words) = offered.always.filter(|_| self.danger.is_none()) {
            let waits = sending == Some(Decision::Always);
            let label = if waits { "Allowing…" } else { words };
            if quiet(ui, label, enabled) {
                decided = Some(Decision::Always);
            }
        }
        decided
    }

    fn face(&self, ui: &Ui, words: &str, style: Compact, room: f32) -> Face {
        if !self.away() {
            return Face::fitting(ui, words, style, room);
        }
        let mut face = Face::fitting(ui, words, style, room - 4.);
        face.size = vec2(face.size.x + 4., face.size.y.max(30.));
        face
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

/// Marks something that can do harm.
pub fn danger_tag(ui: &mut Ui) -> Response {
    let colors = palette(ui.visuals());
    let text = Passage::new(
        ui,
        "Dangerous",
        semibold(11.),
        colors.danger,
        15.4,
        f32::INFINITY,
    );
    let size = vec2(text.width() + 16., text.height() + 4.);
    let (place, tag) = ui.allocate_exact_size(size, Sense::hover());
    let round = (size.y / 2.) as u8;
    ui.painter().rect_filled(place, round, colors.danger_soft);
    text.show(ui, place.min + vec2(8., 2.), tag.id.with("words"));
    tag
}

/// Says which computer the agent works on.
fn place_line(ui: &mut Ui, colors: &Palette, name: &str, server: bool) {
    let width = ui.available_width();
    let small = FontId::proportional(12.);
    let mut job = LayoutJob::default();
    job.append("On ", 0., format(small.clone(), colors.muted, 16.8));
    job.append(name, 0., format(semibold(12.), colors.ink, 16.8));
    job.wrap.max_width = (width - 17.).max(1.);
    let text = Passage::styled(ui, job, small, colors.muted);
    let (row, line) = ui.allocate_exact_size(vec2(width, text.height()), Sense::hover());
    let mark = pos2(row.left() + 6.5, row.top() + 8.4);
    let mark = Rect::from_center_size(mark, Vec2::splat(13.));
    Icon::host(server).paint(ui, mark, colors.muted);
    text.show(ui, row.min + vec2(17., 0.), line.id.with("words"));
}

fn words(ui: &mut Ui, colors: &Palette, text: &str) {
    paragraph(ui, text, FontId::proportional(13.), colors.ink, 18.2);
}

/// Something long scrolls inside its card.
fn scrolled(ui: &mut Ui, name: &str, height: f32, contents: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical()
        .id_salt(name)
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, contents);
}

/// Words without a frame. A pointer that rests on them underlines them.
fn quiet(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    let shown = ui.add_enabled_ui(enabled, |ui| {
        let colors = palette(ui.visuals());
        let width = ui.available_width();
        let font = FontId::proportional(12.);
        let passage = |ui: &Ui, ink: Color32, underline: Stroke| {
            let mut format = format(font.clone(), ink, 16.8);
            format.underline = underline;
            let mut job = LayoutJob::single_section(text.to_owned(), format);
            job.wrap.max_width = width;
            Passage::styled(ui, job, font.clone(), ink)
        };
        let words = passage(ui, colors.muted, Stroke::NONE);
        let size = vec2(words.width(), words.height());
        let (place, button) = ui.allocate_exact_size(size, Sense::click());
        button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), text));
        if ui.is_enabled() && (button.hovered() || button.has_focus()) {
            let line = Stroke::new(1_f32, colors.ink);
            passage(ui, colors.ink, line).paint(ui, place.min);
        } else {
            words.paint(ui, place.min);
        }
        button.clicked()
    });
    shown.inner
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;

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
            reason: "",
            danger,
            reveal: false,
        }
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
        for asker in [Asker::Here, Asker::Screen, DEVICE] {
            for width in [300., 640.] {
                let stage = Stage::new(width);
                let shown = stage.show(part(asker, None, None));
                assert!(shown.has("The agent wants to run a command"));
                assert!(shown.has(COMMAND) && !shown.has("Dangerous"));
                // Another computer and the agent's own screen name the folder.
                assert_eq!(shown.has("/projects/export"), asker != Asker::Here);
                assert_eq!(shown.has("On Studio Server"), asker == DEVICE);
                let yes = shown.at("Approve once");
                assert!(yes.top() >= shown.at(COMMAND).bottom());
                assert!(yes.height() >= if asker == DEVICE { 30. } else { 25. });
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
        for asker in [Asker::Here, Asker::Screen, DEVICE] {
            let shown = stage.show(|ui| {
                let card = card(asker, None);
                card.show(ui, |ui| card.command(ui, &long));
            });
            let all = shown.at("The agent wants to run a command");
            assert!((220. ..330.).contains(&all.height()), "{all:?}");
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
        assert!(all.height() < 330., "{all:?}");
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
