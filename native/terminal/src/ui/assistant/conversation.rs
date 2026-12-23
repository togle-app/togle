//! Private workspace turns and verified controls stay out of shared history.
//! The host returns either a complete snapshot or an unchanged revision.
use super::{
    Density, question, question_font, sides,
    work::{Below, Pick},
};
use crate::ui::{
    Icon,
    markdown::{self, Prose},
    message::{copy_chip, copy_link},
    page::{self, ButtonStyle, Confirm, Words},
    replies::Pin,
};
#[path = "schedule_chat.rs"]
mod scheduling;
use crate::theme;
use egui::{
    Align, Frame, Id, Label, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke, Ui, vec2,
};
use std::time::{Duration, Instant};
use togle_session::geni_history::{self as wire, Command, Receipt, View};

#[derive(Default)]
struct History {
    enabled: bool,
    revision: Option<String>,
    checked: Option<Instant>,
    confirm: Option<String>,
    clear: Option<String>,
    problem: Option<String>,
}

impl Conversation {
    pub fn configure(&mut self, enabled: bool) {
        if enabled != self.history.enabled {
            self.history = History {
                enabled,
                ..Default::default()
            };
            self.turns.clear();
            self.cancel_schedule();
        }
    }

    pub fn suspend(&mut self) {
        self.cancel_schedule();
        self.keep();
        self.history.checked = None;
    }

    /// Drops the question whether to clear this conversation.
    pub fn keep(&mut self) {
        self.history.confirm = None;
        self.history.clear = None;
    }

    pub fn revision(&self) -> Result<Option<String>, &'static str> {
        if self.history.enabled && self.history.revision.is_none() {
            return Err(if self.history.problem.is_some() {
                wire::UNAVAILABLE
            } else {
                "Loading saved messages. Review them before sending."
            });
        }
        Ok(self.history.revision.clone())
    }

    pub fn refresh(&mut self) {
        self.history.checked = None;
    }

    pub fn take_request(&mut self) -> Option<Command> {
        let h = &mut self.history;
        if !h.enabled {
            return None;
        }
        if let Some(at) = h.clear.take() {
            return Some(Command::Clear { at });
        }
        if h.confirm.is_some()
            || h.checked
                .is_some_and(|time| time.elapsed() < Duration::from_secs(10))
        {
            return None;
        }
        h.checked = Some(Instant::now());
        Some(Command::Open {
            known: h.revision.clone(),
        })
    }

    pub fn receive(&mut self, view: View, cleared: bool) {
        if !self.history.enabled {
            return;
        }
        if let Some(saved) = view.turns {
            self.cancel_schedule();
            // Keep local operations beside the turn they followed if that
            // turn still exists. Never carry a stale answer over a clear.
            let old = std::mem::take(&mut self.turns);
            let mut offers = std::collections::BTreeMap::new();
            let mut locals = std::collections::BTreeMap::<Option<String>, Vec<Turn>>::new();
            let mut anchor = None;
            for turn in old {
                if let Some(id) = turn.id {
                    if !cleared && let Some(below) = turn.below {
                        offers.insert(id.clone(), below);
                    }
                    anchor = Some(id);
                } else {
                    locals.entry(anchor.clone()).or_default().push(turn);
                }
            }
            if !cleared
                && (self.history.revision.is_none()
                    || saved.iter().any(|s| Some(&s.id) == anchor.as_ref()))
            {
                self.turns = locals.remove(&None).unwrap_or_default();
            }
            for entry in saved {
                let id = Some(entry.id);
                let after = locals.remove(&id);
                self.push(Turn {
                    below: id.as_ref().and_then(|id| offers.remove(id)),
                    id,
                    question: entry.question,
                    answer: entry.answer,
                    model: model_label(entry.model),
                    status: None,
                });
                for local in after.into_iter().flatten() {
                    self.push(local);
                }
            }
        } else if self.history.revision.as_ref() != Some(&view.at) {
            self.failed(wire::CHANGED.to_owned());
            return;
        }
        self.history.checked = Some(Instant::now());
        self.history.revision = Some(view.at);
        self.history.confirm = None;
        self.history.problem = None;
    }

    pub fn failed(&mut self, message: String) {
        self.history.checked = (message != wire::CHANGED).then(Instant::now);
        self.history.confirm = None;
        self.history.problem = Some(message);
    }

    pub fn delivered(
        &mut self,
        question: String,
        answer: String,
        model: Option<String>,
        receipt: Option<Receipt>,
        work: Option<Box<togle_session::geni_work::Outcome>>,
    ) {
        let below = work.and_then(|answer| Below::new(*answer));
        if !self.history.enabled {
            self.push(Turn {
                below,
                id: None,
                question,
                answer,
                model: model_label(model),
                status: None,
            });
            return;
        }
        if let Some(saved) = receipt {
            self.push(Turn {
                below,
                id: Some(saved.id),
                question,
                answer,
                model: model_label(model),
                status: None,
            });
            self.history.checked = saved.revision.is_some().then(Instant::now);
            self.history.revision = saved.revision;
            self.history.problem = None;
        } else {
            // A failed or superseded write must not enter later model context.
            self.push(Turn {
                below,
                id: None,
                question,
                answer,
                model: model_label(model),
                status: None,
            });
            self.history.problem = Some(wire::NOT_SAVED.to_owned());
            self.history.checked = None;
        }
    }

    /// The part of the settings page that clears this conversation.
    pub(super) fn controls(&mut self, ui: &mut Ui, density: Density, host: &str, active: bool) {
        if self.is_empty() && self.history.problem.is_none() {
            return;
        }
        let touch = density == Density::Touch;
        if !touch {
            page::section(ui, density, "Conversation", None);
        }
        if let Some(problem) = &self.history.problem {
            Words::Note.show(ui, density, problem);
        }
        let Some(at) = self.history.confirm.clone() else {
            let (label, style) = if touch {
                ("Clear this conversation", ButtonStyle::Danger)
            } else {
                ("Clear this chat", ButtonStyle::Secondary)
            };
            if let Ok(at) = self.revision()
                && page::button(ui, density, label, style, active).clicked()
            {
                self.history.confirm = Some(at.unwrap_or_default());
            }
            return;
        };
        let text = match (self.history.enabled, touch) {
            (false, _) => {
                "Clear this chat on this device? Your agents and sessions stay as they are.".into()
            }
            (true, true) => {
                format!("Remove this conversation from {host} and its connected phones?")
            }
            (true, false) => format!(
                "Clear this conversation on {host} and connected phones? Your agents and sessions stay as they are."
            ),
        };
        let ask = Confirm {
            title: "",
            text: &text,
            yes: if touch { "Confirm clear" } else { "Clear chat" },
            no: if touch { "Keep" } else { "Cancel" },
        };
        let Some(yes) = ask.show(ui, density, active) else {
            return;
        };
        self.history.confirm = None;
        if yes && self.history.enabled {
            self.history.clear = Some(at);
        } else if yes {
            self.clear();
        }
    }
}
#[derive(Default)]
pub struct Conversation {
    schedule: Option<scheduling::Pending>,
    turns: Vec<Turn>,
    history: History,
}

struct Turn {
    /// These stay in the client that received the answer and expire with it.
    below: Option<Box<Below>>,
    id: Option<String>,
    question: String,
    answer: String,
    model: String,
    status: Option<String>,
}

impl Conversation {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    pub fn disconnect(&mut self) {
        self.clear();
    }

    pub(super) fn workspace_turn(
        &mut self,
        question: String,
        answer: String,
        model: Option<String>,
        status: Option<String>,
    ) {
        self.push(Turn {
            below: None,
            id: None,
            question,
            answer,
            model: model_label(model),
            status,
        });
    }

    pub fn answered(&mut self, question: String, answer: String, model: Option<String>) {
        self.workspace_turn(question, answer, model, None);
    }

    /// A display-only turn. An old answer may predate model labels.
    #[cfg(windows)]
    pub fn archived(question: String, answer: String, model: Option<String>) -> Self {
        let mut conversation = Self::default();
        conversation.push(Turn {
            below: None,
            id: None,
            question,
            answer,
            model: model.unwrap_or_default(),
            status: None,
        });
        conversation
    }

    /// Even an interrupted change must never be offered for a second tap.
    pub fn settle(&mut self, tickets: &[String]) {
        if !tickets.is_empty() {
            for turn in &mut self.turns {
                if let Some(below) = &mut turn.below {
                    below.settle(tickets);
                }
            }
        }
    }

    pub fn forget_offers(&mut self) {
        for turn in &mut self.turns {
            turn.below = None;
        }
    }

    fn push(&mut self, turn: Turn) {
        self.cancel_schedule();
        if self.turns.len() >= 50 {
            self.turns.remove(0);
        }
        self.turns.push(turn);
    }

    /// Draws every turn. The questions go into `asked` with their places.
    pub fn show<'a>(
        &'a self,
        ui: &mut Ui,
        density: Density,
        name: &str,
        asked: &mut Vec<(Rect, &'a str)>,
    ) {
        self.show_with_offers(ui, density, name, asked, "", false);
    }

    pub fn show_with_offers<'a>(
        &'a self,
        ui: &mut Ui,
        density: Density,
        name: &str,
        asked: &mut Vec<(Rect, &'a str)>,
        host: &str,
        active: bool,
    ) -> Option<Pick> {
        let mut picked = None;
        if let Some(problem) = &self.history.problem {
            ui.weak(problem);
        }
        let gap = turn_gap(density);
        for (index, turn) in self.turns.iter().enumerate() {
            let id = turn.id.as_ref().map_or(Id::new(index), Id::new);
            ui.push_id(id, |ui| {
                let place = question(ui, density, &turn.question);
                asked.push((place, turn.question.as_str()));
                ui.add_space(gap);
                match density {
                    Density::Desktop => turn.panel(ui, name),
                    Density::Touch => turn.card(ui, name),
                }
                if let Some(below) = &turn.below {
                    ui.add_space(6.);
                    let last = index + 1 == self.turns.len();
                    picked = below
                        .show(ui, density, host, active, last)
                        .or(picked.take());
                }
                ui.add_space(gap);
            });
        }
        picked
    }
}

/// The space between a question and its answer, and between turns.
pub fn turn_gap(density: Density) -> f32 {
    match density {
        Density::Desktop => 16.,
        Density::Touch => 11.,
    }
}

/// The scrolling part of the conversation. A long answer keeps its question
/// at the top until the next one arrives.
pub fn transcript<'a, R>(
    ui: &mut Ui,
    density: Density,
    id: Id,
    contents: impl FnOnce(&mut Ui, &mut Vec<(Rect, &'a str)>) -> R,
) -> R {
    let side = sides(ui, density)[0] as i8;
    let (top, bottom) = match density {
        Density::Desktop => (14, 4),
        Density::Touch => (1, 5),
    };
    let margin = Margin {
        left: side,
        right: side,
        top,
        bottom,
    };
    let mut asked = Vec::new();
    let output = ScrollArea::vertical()
        .id_salt(id)
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(margin)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 0.;
                    contents(ui, &mut asked)
                })
                .inner
        });
    let view = output.inner_rect.shrink2(vec2(f32::from(margin.left), 0.));
    let (font, line) = question_font(density);
    Pin {
        author: "",
        font,
        line,
        inset: 15.,
        plain: true,
    }
    .show(ui, view, &asked);
    output.inner
}

impl Turn {
    /// The name, the model and Copy, then the answer without a card.
    fn panel(&self, ui: &mut Ui, name: &str) {
        let colors = theme::palette(ui.visuals());
        let last = ui.make_persistent_id("answer");
        let shown = ui
            .data(|data| data.get_temp::<Rect>(last))
            .is_some_and(|place| ui.rect_contains_pointer(place));
        let place = ui
            .scope(|ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(23.);
                    ui.spacing_mut().item_spacing.x = 8.;
                    let author = RichText::new(name).font(theme::semibold(13.));
                    ui.add(Label::new(author.color(colors.accent)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        copy_link(ui, &self.answer, shown);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let model = RichText::new(&self.model).size(11.).color(colors.muted);
                            ui.add(Label::new(model).truncate());
                        });
                    });
                });
                ui.add_space(3.);
                markdown::show(ui, Prose::Panel, self.answer.trim());
                self.status(ui, 7.);
            })
            .response
            .rect;
        ui.data_mut(|data| data.insert_temp(last, place));
    }

    fn card(&self, ui: &mut Ui, name: &str) {
        let colors = theme::palette(ui.visuals());
        Frame::new()
            .fill(colors.surface)
            .stroke(Stroke::new(1_f32, colors.line))
            .corner_radius(14)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 9.;
                    let (mark, _) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
                    Icon::Sparkle.paint(ui, mark, colors.accent);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        copy_chip(ui, &self.answer);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 2.;
                            let author = RichText::new(name).font(theme::semibold(15.));
                            ui.add(Label::new(author).truncate());
                            let model = RichText::new(&self.model).size(12.).color(colors.muted);
                            ui.add(Label::new(model).truncate());
                        });
                    });
                });
                if !self.answer.trim().is_empty() {
                    ui.add_space(10.);
                    markdown::show(ui, Prose::Phone, self.answer.trim());
                }
                self.status(ui, 10.);
            });
    }

    /// What the host confirmed about a scheduled job.
    fn status(&self, ui: &mut Ui, gap: f32) {
        let Some(status) = &self.status else {
            return;
        };
        ui.add_space(gap);
        Frame::new()
            .fill(theme::palette(ui.visuals()).accent_soft)
            .corner_radius(10)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("Scheduled tasks").font(theme::semibold(13.)));
                ui.add_space(2.);
                ui.label(status);
            });
    }
}

fn model_label(model: Option<String>) -> String {
    model
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| "Connected model".into())
}
