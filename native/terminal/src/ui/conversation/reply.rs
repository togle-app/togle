//! The reply box of an agent, on a computer and on a phone. Its round button
//! sends. While the agent works and nothing is written, it stops the agent.
use super::{ComposerResponse, MessageAction, editor::Editor, keys};
use crate::{
    theme::{palette, primary},
    ui::{
        Density, Icon,
        glyph::Glyph,
        page::{Compact, Face, Words},
        shadow::Shadow,
        task_page::soft,
    },
};
use egui::{
    Color32, Frame, Id, Margin, Rect, Response, Sense, Shape, Spinner, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use togle_session::quote::{REPLY_LIMIT, fits_reply};

/// The turn that the agent works on, when this box can end it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    /// Someone stopped it, and the agent has not stopped yet.
    pub stopping: bool,
    /// A written reply can stop it and go in at once.
    pub interrupts: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ReplyBox<'a> {
    pub agent: &'a str,
    pub can_attach: bool,
    /// The reply has something besides its words.
    pub attached: bool,
    pub can_send: bool,
    /// A reply waits until the agent can take it.
    pub waits: bool,
    pub turn: Option<Turn>,
    /// The box stands under a task.
    pub task: bool,
    /// How a person speaks into it, where the computer can hear.
    pub talk: Option<TalkKey<'a>>,
}

/// Speaking instead of typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TalkKey<'a> {
    /// "F9". Empty when the key is turned off.
    pub key: &'a str,
    /// The person speaks while it is down.
    pub hold: bool,
    pub listening: bool,
    /// The microphone can be pressed now.
    pub ready: bool,
}

struct Look {
    radius: u8,
    margin: Margin,
    gap: f32,
    /// The button before the words, and its icon.
    attach: Vec2,
    plus: f32,
    round: f32,
    arrow: f32,
    text: f32,
    lowest: f32,
    tallest: f32,
}

/// What the round button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Round {
    Send { ready: bool },
    Stop { stopping: bool },
}

impl ReplyBox<'_> {
    fn look(&self, density: Density) -> Look {
        match (density, self.task) {
            (Density::Desktop, false) => Look {
                radius: 14,
                margin: Margin {
                    left: 12,
                    right: 6,
                    top: 6,
                    bottom: 6,
                },
                gap: 8.,
                attach: vec2(36., 28.),
                plus: 18.,
                round: 28.,
                arrow: 17.,
                text: 13.,
                lowest: 28.,
                tallest: 200.,
            },
            (Density::Desktop, true) => Look {
                radius: 19,
                margin: Margin::symmetric(10, 8),
                gap: 6.,
                attach: vec2(32., 34.),
                plus: 18.,
                round: 34.,
                arrow: 17.,
                text: 14.5,
                lowest: 34.,
                tallest: 200.,
            },
            (Density::Touch, task) => Look {
                radius: if task { 24 } else { 15 },
                margin: Margin {
                    left: if self.can_attach { 5 } else { 14 },
                    right: 5,
                    top: 5,
                    bottom: 5,
                },
                gap: 6.,
                attach: vec2(44., 44.),
                plus: 20.,
                round: 44.,
                arrow: 16.,
                text: 14.,
                lowest: 44.,
                tallest: 100.,
            },
        }
    }

    fn hint(&self, density: Density) -> String {
        match (density, self.task, self.waits) {
            (Density::Touch, _, true) => "Queue a message".into(),
            (_, true, _) => "Reply to task".into(),
            (Density::Touch, ..) => format!("Message {}", self.agent),
            (_, _, true) => format!("Reply: it goes in when {} finishes", self.agent),
            _ => match self.talk {
                Some(TalkKey { key: "", .. }) | None => format!("Reply to {}", self.agent),
                Some(TalkKey { key, hold, .. }) => {
                    let how = if hold { "hold" } else { "press" };
                    format!("Reply, or {how} {key} and talk")
                }
            },
        }
    }

    fn label(&self, density: Density) -> String {
        match (density, self.waits) {
            (Density::Desktop, _) => "Reply to the agent".into(),
            (Density::Touch, true) => format!("Queue a message for {}", self.agent),
            (Density::Touch, false) => format!("Message {}", self.agent),
        }
    }

    /// `files` draws what goes with the words, above them.
    pub fn show(
        self,
        ui: &mut Ui,
        density: Density,
        id: Id,
        draft: &mut String,
        files: impl FnOnce(&mut Ui),
    ) -> ComposerResponse {
        let touch = density == Density::Touch;
        let look = self.look(density);
        let colors = palette(ui.visuals());
        let focused = !touch && ui.memory(|memory| memory.has_focus(id));
        // The keys come first. The field would take them.
        let key = focused
            .then(|| keys::pressed(ui, id, draft.is_empty()))
            .flatten();
        let edge = match touch {
            true if ui.memory(|memory| memory.has_focus(id)) => colors.accent,
            true => colors.border,
            false if focused => colors.accent,
            false => colors.line,
        };
        let shadow = self.shadow(ui, touch);
        let frame = Frame::new()
            .fill(if touch { colors.raised } else { colors.surface })
            .stroke(Stroke::new(1_f32, edge))
            .corner_radius(look.radius)
            .inner_margin(look.margin);
        let mut output = frame.show(ui, |ui| {
            files(ui);
            self.row(ui, density, &look, id, draft, key)
        });
        output.inner.rect = output.response.rect;
        shadow(output.response.rect);
        if !fits_reply(draft) {
            let limit = format!(
                "Shorten your message to {},{:03} characters to send.",
                REPLY_LIMIT / 1000,
                REPLY_LIMIT % 1000
            );
            Words::Problem.show(ui, density, limit);
        }
        if touch && self.turn.is_some_and(|turn| turn.stopping) {
            Words::Note.show(ui, density, "Stopping…");
        }
        output.inner
    }

    /// Keeps the place under the box for its shadow, which also shows past
    /// the edge of the dock.
    fn shadow(&self, ui: &Ui, touch: bool) -> impl FnOnce(Rect) + use<> {
        let painter = ui.ctx().layer_painter(ui.layer_id());
        let painter = painter.with_clip_rect(ui.clip_rect().expand(28.));
        let (radius, shadows) = if touch {
            let shadow = Shadow {
                y: 4.,
                blur: 12.,
                spread: 0.,
            };
            (15., vec![(shadow, Color32::from_black_alpha(9))])
        } else if self.task {
            let color = |alpha| Color32::from_rgba_unmultiplied(15, 30, 70, alpha);
            let [far, near] = [(5., 24.), (1., 4.)].map(|(y, blur)| Shadow {
                y,
                blur,
                spread: 0.,
            });
            (19., vec![(far, color(18)), (near, color(11))])
        } else {
            let shadow = Shadow {
                y: 14.,
                blur: 30.,
                spread: -18.,
            };
            (14., vec![(shadow, ui.visuals().popup_shadow.color)])
        };
        let below = painter.add(Shape::Noop);
        move |place| {
            let shapes = shadows.into_iter();
            let shapes = shapes.map(|(shadow, color)| shadow.under(place, radius, color));
            painter.set(below, Shape::Vec(shapes.collect()));
        }
    }

    fn row(
        &self,
        ui: &mut Ui,
        density: Density,
        look: &Look,
        id: Id,
        draft: &mut String,
        key: Option<keys::Pressed>,
    ) -> ComposerResponse {
        let written = self.attached || !draft.trim().is_empty();
        let ready = self.can_send && written && fits_reply(draft);
        let round = match self.turn {
            Some(turn) if !written => Round::Stop {
                stopping: turn.stopping,
            },
            _ => Round::Send { ready },
        };
        let turn = self.turn.filter(|turn| turn.interrupts && written);
        let interrupt = turn.map(|turn| self.interrupt(ui, turn));
        let width = ui.available_width();
        let before = if self.can_attach {
            look.attach.x + look.gap
        } else {
            0.
        };
        // The microphone makes room as soon as someone types.
        let speaks = self
            .talk
            .filter(|talk| self.task && (draft.is_empty() || talk.listening));
        let mut middle = interrupt.as_ref().map_or(0., |face| face.size.x + look.gap);
        if speaks.is_some() {
            middle += look.attach.x + look.gap;
        }
        let field = (width - before - middle - look.gap - look.round).max(24.);
        let (hint, label) = (self.hint(density), self.label(density));
        let editor = Editor {
            id,
            hint: &hint,
            label: &label,
            size: look.text,
            lowest: look.lowest,
            tallest: look.tallest,
            // A long paste stays whole. Its first part alone must never go
            // to the agent without notice.
            limit: usize::MAX,
        };
        let height = editor.height(ui, draft, field);
        let (row, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let foot = |left: f32, size: Vec2| {
            let top = row.bottom() - (look.round + size.y) / 2.;
            Rect::from_min_size(pos2(left, top), size)
        };
        let mut output = ComposerResponse::default();
        if self.can_attach {
            let place = foot(row.left(), look.attach);
            if self.attach(ui, density, look, id.with("attach"), place) {
                output.action = Some(MessageAction::Attach);
            }
        }
        let place = Rect::from_min_size(pos2(row.left() + before, row.top()), vec2(field, height));
        output.changed = editor.show(ui, place, draft);
        let mut right = row.right() - look.round;
        let place = foot(right, Vec2::splat(look.round));
        let pressed = self.round(ui, density, look, id.with("round"), place, round);
        let mut interrupted = false;
        if let Some((face, turn)) = interrupt.zip(turn) {
            right -= look.gap + face.size.x;
            let place = foot(right, face.size);
            let enabled = ready && !turn.stopping;
            interrupted = face
                .place(ui, id.with("interrupt"), place, enabled)
                .clicked();
        }
        if let Some(talk) = speaks {
            right -= look.gap + look.attach.x;
            if self.microphone(ui, id.with("talk"), foot(right, look.attach), talk) {
                output.action = Some(MessageAction::Talk);
            }
        }
        let interrupts = turn.is_some_and(|turn| !turn.stopping);
        output.action = output.action.or(match (key, round) {
            (Some(keys::Pressed::Recall), _) => Some(MessageAction::Recall),
            (Some(keys::Pressed::Interrupt), _) if ready && interrupts => {
                Some(MessageAction::Interrupt)
            }
            (Some(_), _) if ready => Some(MessageAction::Send),
            _ if interrupted => Some(MessageAction::Interrupt),
            (_, Round::Stop { .. }) if pressed => Some(MessageAction::Stop),
            _ if pressed => Some(MessageAction::Send),
            _ => None,
        });
        output
    }

    fn interrupt(&self, ui: &Ui, turn: Turn) -> Face {
        let label = if turn.stopping {
            "Interrupting…"
        } else {
            "Interrupt"
        };
        Face::compact(ui, label, Compact::Stop)
            .glyph(Glyph::Stop)
            .hint("Stops the agent and sends this now (Ctrl+Enter)")
    }

    fn attach(&self, ui: &mut Ui, density: Density, look: &Look, id: Id, place: Rect) -> bool {
        let colors = palette(ui.visuals());
        let response = press(ui, id, place, true, "Attach image");
        let over = response.hovered() || response.is_pointer_button_down_on();
        let (fill, edge, ink) = match (density, self.task) {
            (Density::Desktop, false) => {
                let edge = if over { colors.muted } else { colors.line };
                (Color32::TRANSPARENT, edge, colors.ink)
            }
            _ if over => (colors.raised, Color32::TRANSPARENT, colors.muted),
            _ => (Color32::TRANSPARENT, Color32::TRANSPARENT, colors.muted),
        };
        let edge = Stroke::new(1_f32, edge);
        ui.painter().rect(place, 8, fill, edge, StrokeKind::Inside);
        let icon = Rect::from_center_size(place.center(), Vec2::splat(look.plus));
        Icon::Plus.paint(ui, icon, ink);
        response.on_hover_text("Attach image").clicked()
    }

    /// Returns whether someone pressed it.
    fn microphone(&self, ui: &mut Ui, id: Id, place: Rect, talk: TalkKey<'_>) -> bool {
        let label = if talk.listening {
            "Stop dictation"
        } else {
            "Voice input"
        };
        let response = press(ui, id, place, talk.ready, label);
        let colors = palette(ui.visuals());
        let over = response.hovered() || response.is_pointer_button_down_on();
        if talk.ready && over {
            ui.painter().rect_filled(place, 8, colors.raised);
        }
        let (glyph, ink) = if talk.listening {
            (Glyph::Stop, colors.danger)
        } else {
            (Glyph::Mic, colors.muted)
        };
        let ink = if talk.ready {
            ink
        } else {
            ink.gamma_multiply(0.5)
        };
        let middle = Rect::from_center_size(place.center(), Vec2::splat(18.));
        glyph.paint(ui.painter(), middle, ink);
        let hint = match talk.key {
            "" => label.to_owned(),
            key => format!("{label} · {key}"),
        };
        response.on_hover_text(hint).clicked()
    }

    /// Returns whether someone pressed it.
    fn round(
        &self,
        ui: &mut Ui,
        density: Density,
        look: &Look,
        id: Id,
        place: Rect,
        round: Round,
    ) -> bool {
        let (label, hint, enabled) = self.words(density, round);
        let response = press(ui, id, place, enabled, label);
        let over = enabled && (response.hovered() || response.is_pointer_button_down_on());
        let colors = palette(ui.visuals());
        let center = place.center();
        // A finger gets more room than the circle takes.
        let radius = match density {
            Density::Desktop => place.width() / 2.,
            Density::Touch => 18.,
        };
        let at = |side: f32| Rect::from_center_size(center, Vec2::splat(side));
        match round {
            Round::Stop { stopping } => {
                let edge = if over && density == Density::Desktop {
                    colors.danger
                } else {
                    colors.danger_soft
                };
                ui.painter().circle(
                    center,
                    radius - 0.5,
                    colors.danger_soft,
                    Stroke::new(1_f32, edge),
                );
                let (square, corner, spinner) = match density {
                    Density::Desktop => (7., 1.5, 12.),
                    Density::Touch => (10., 1., 20.),
                };
                if stopping {
                    let place = at(spinner);
                    let spinner = Spinner::new().size(spinner).color(colors.danger);
                    spinner.paint_at(ui, place);
                } else {
                    ui.painter().rect_filled(at(square), corner, colors.danger);
                }
            }
            Round::Send { ready } => {
                let [fill, edge, ink] = self.send_colors(ui, density, ready, over);
                ui.painter()
                    .circle(center, radius - 0.5, fill, Stroke::new(1_f32, edge));
                Glyph::Up.paint(ui.painter(), at(look.arrow), ink);
            }
        }
        if response.has_focus() {
            let ring = Stroke::new(2_f32, colors.accent);
            ui.painter().circle_stroke(center, radius + 3., ring);
        }
        let response = match hint {
            Some(hint) => response.on_hover_text(hint),
            None => response,
        };
        response.clicked()
    }

    /// What a screen reader says, what a resting pointer shows, and whether
    /// the button works.
    fn words(&self, density: Density, round: Round) -> (&'static str, Option<String>, bool) {
        match (round, density) {
            (Round::Stop { stopping: true }, _) => ("Stopping", None, false),
            (Round::Stop { .. }, Density::Desktop) => {
                let how =
                    "Stops what the agent is doing, as Esc does on its screen (Ctrl+C in Hermes)";
                ("Stop", Some(how.into()), true)
            }
            (Round::Stop { .. }, Density::Touch) => ("Stop working", None, true),
            (Round::Send { ready }, Density::Touch) if self.waits => ("Queue message", None, ready),
            (Round::Send { ready }, Density::Touch) => ("Send message", None, ready),
            (Round::Send { ready }, _) if self.waits => {
                let when = format!("It goes in when {} finishes", self.agent);
                ("Send when it finishes", Some(when), ready)
            }
            (Round::Send { ready }, _) => ("Send", None, ready),
        }
    }

    fn send_colors(&self, ui: &Ui, density: Density, ready: bool, over: bool) -> [Color32; 3] {
        let colors = palette(ui.visuals());
        match (density, self.task, ready) {
            (Density::Touch, _, true) => {
                let (fill, ink) = primary(ui.visuals(), over);
                [fill, fill, ink]
            }
            (Density::Touch, _, false) => [colors.strong, colors.strong, colors.faint],
            (_, true, true) => [TASK_SEND, TASK_SEND, Color32::WHITE],
            (_, true, false) => {
                let fill = soft(colors);
                [fill, fill, colors.muted]
            }
            (_, false, true) => {
                let (fill, ink) = primary(ui.visuals(), over);
                [fill, fill, ink]
            }
            (_, false, false) => {
                let faint = |color| colors.surface.lerp_to_gamma(color, 0.5);
                [colors.surface, faint(colors.line), faint(colors.ink)]
            }
        }
    }
}

/// The same in both themes.
const TASK_SEND: Color32 = Color32::from_rgb(0x43, 0x50, 0xcf);

fn press(ui: &mut Ui, id: Id, place: Rect, enabled: bool, label: &str) -> Response {
    let mut builder = UiBuilder::new().max_rect(place).id(id);
    if !enabled {
        builder = builder.disabled();
    }
    let ui = ui.new_child(builder);
    let response = ui.interact(place, id.with("press"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    response
}
