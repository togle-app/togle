//! One private conversation with a background agent. The desktop, paired
//! computers and the phone share its header, turns and actions.
use super::rows::{local_time, service_mark};
use crate::{
    theme::{display, palette, semibold},
    ui::{
        Density, Icon, ToolbarIcon, arrow_back,
        lines::paragraph,
        message::{Mark, chip, copy_answer, prompt_card, quiet_button, tool},
        page::{ButtonStyle, button},
        task_page::{PageBar, underline},
    },
};
use chrono_tz::Tz;
use egui::{
    Align, Button, Color32, FontId, Frame, InnerResponse, Label, Layout, Margin, Rect, RichText,
    Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use togle_session::{InboxDiscussion, InboxRole, InboxTurn, Service};

/// The widest line of text that is still easy to read.
const COLUMN: f32 = 680.;

/// The update that a conversation is about.
#[derive(Clone, Copy)]
pub struct InboxTopic<'a> {
    pub title: &'a str,
    pub sender: Option<&'a str>,
    pub due: Option<&'a str>,
    pub handled: bool,
}

pub(super) enum Step {
    Quote(String),
    Draft(&'static str),
    Handled(bool),
    CreateTask,
    ViewTask(u64),
}

/// Centers the conversation and its composer on the same column.
pub(super) fn column<R>(
    ui: &mut Ui,
    density: Density,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let full = ui.available_rect_before_wrap();
    let inset = match density {
        Density::Touch => 0.,
        Density::Desktop if full.width() < 510. => 14.,
        Density::Desktop => 24.,
    };
    let width = (full.width() - inset * 2.).clamp(1., COLUMN);
    let rect = Rect::from_min_size(
        pos2(full.center().x - width / 2., full.top()),
        vec2(width, full.height()),
    );
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.set_width(width);
        add(ui)
    })
}

pub(super) struct Thread<'a> {
    pub density: Density,
    pub view: &'a InboxDiscussion,
    pub agent: &'a str,
    pub service: Option<Service>,
    pub topic: Option<InboxTopic<'a>>,
    pub allow_task: bool,
    pub zone: Option<Tz>,
}

impl<'a> Thread<'a> {
    /// Returns the position of each question, so the current one can stay in
    /// view above its answer.
    pub fn show(&self, ui: &mut Ui) -> (Vec<(Rect, &'a str)>, Option<Step>) {
        let touch = self.density == Density::Touch;
        let gap = if touch { 10. } else { 20. };
        let mut prompts = Vec::new();
        let mut step = None;
        let latest = self
            .view
            .turns
            .iter()
            .rposition(|turn| turn.role == InboxRole::Update);
        let mut first = true;
        for (index, turn) in self.view.turns.iter().enumerate() {
            // The overview already lists the updates of the whole agent.
            if self.topic.is_none() && turn.role == InboxRole::Update {
                continue;
            }
            if !std::mem::take(&mut first) {
                ui.add_space(gap);
            }
            let turn_step = ui
                .push_id(index, |ui| {
                    if turn.role == InboxRole::Question {
                        prompts.push((self.question(ui, turn), turn.text.as_str()));
                        return None;
                    }
                    self.report(ui, turn, latest == Some(index))
                })
                .inner;
            step = turn_step.or(step);
        }
        // A host can keep the conversation after its report expires.
        if latest.is_none()
            && let Some(topic) = self.topic
        {
            ui.add_space(gap);
            step = self.actions(ui, topic, None).or(step);
        }
        (prompts, step)
    }

    /// The updates alone, for a host that shares no conversation.
    pub fn summary(&self, ui: &mut Ui) {
        for (index, turn) in self.view.turns.iter().enumerate() {
            ui.push_id(index, |ui| self.report(ui, turn, false));
        }
    }

    fn question(&self, ui: &mut Ui, turn: &InboxTurn) -> Rect {
        let colors = palette(ui.visuals());
        let touch = self.density == Density::Touch;
        let contents = |ui: &mut Ui| {
            self.byline(ui, "You", turn, false);
            self.text(ui, &turn.text);
        };
        if !touch {
            let margin = Margin {
                left: 17,
                right: 14,
                top: 8,
                bottom: 10,
            };
            return prompt_card(ui, margin, contents);
        }
        Frame::new()
            .fill(colors.accent_soft)
            .stroke(Stroke::new(1_f32, colors.line))
            .corner_radius(14)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                contents(ui);
            })
            .response
            .rect
    }

    fn report(&self, ui: &mut Ui, turn: &InboxTurn, latest: bool) -> Option<Step> {
        let colors = palette(ui.visuals());
        let draw = |ui: &mut Ui| {
            ui.set_min_width(ui.available_width());
            let label = if turn.role == InboxRole::Draft {
                "Private draft"
            } else {
                self.agent
            };
            let mut step = self.byline(ui, label, turn, self.view.can_ask);
            if turn.role != InboxRole::Update {
                self.text(ui, &turn.text);
                return step;
            }
            // The host joins an update's title and next step with a line break.
            let (title, next) = turn.text.split_once('\n').unwrap_or(("", &turn.text));
            self.text(ui, next);
            let topic = self.topic.filter(|_| latest);
            let sender = topic.and_then(|topic| topic.sender);
            let due = topic.and_then(|topic| topic.due);
            self.source(ui, sender, title, due);
            if let Some(topic) = topic {
                step = self.actions(ui, topic, Some(turn.at)).or(step);
            }
            step
        };
        if self.density == Density::Touch {
            Frame::new()
                .fill(colors.surface)
                .stroke(Stroke::new(1_f32, colors.line))
                .corner_radius(14)
                .inner_margin(14)
                .show(ui, draw)
                .inner
        } else {
            ui.vertical(draw).inner
        }
    }

    fn byline(&self, ui: &mut Ui, label: &str, turn: &InboxTurn, quote: bool) -> Option<Step> {
        let touch = self.density == Density::Touch;
        let mine = turn.role == InboxRole::Question;
        let mut step = None;
        // The phone sets the time below the name. The desktop sets it beside.
        let (height, layout) = match (touch, mine) {
            (true, false) => (44., Layout::right_to_left(Align::Center)),
            (true, true) => (38., Layout::right_to_left(Align::Center)),
            (false, _) => (24., Layout::left_to_right(Align::Center)),
        };
        ui.allocate_ui_with_layout(vec2(ui.available_width(), height), layout, |ui| {
            if touch {
                if !mine {
                    step = self.tools(ui, turn, quote);
                }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add_space(((ui.available_height() - 34.) / 2.).max(0.));
                    self.author(ui, label, turn);
                });
                return;
            }
            ui.spacing_mut().item_spacing.x = 8.;
            self.author(ui, label, turn);
            if !mine {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    step = self.tools(ui, turn, quote);
                });
            }
        });
        ui.add_space(match (touch, mine) {
            (true, _) => 8.,
            (false, true) => 0.,
            (false, false) => 4.,
        });
        step
    }

    fn author(&self, ui: &mut Ui, label: &str, turn: &InboxTurn) {
        let colors = palette(ui.visuals());
        let touch = self.density == Density::Touch;
        let (name, time) = match (touch, turn.role == InboxRole::Question) {
            (true, _) => (colors.ink, colors.muted),
            (false, true) => (colors.accent, colors.accent),
            (false, false) => (colors.muted, colors.muted),
        };
        ui.label(
            RichText::new(label)
                .font(semibold(if touch { 13. } else { 12. }))
                .color(name),
        );
        if let Some(at) = local_time(turn.at, self.zone) {
            let size = if touch { 12. } else { 11. };
            ui.label(RichText::new(at.short()).size(size).color(time));
        }
    }

    /// Copy at the edge, then Quote, for a layout that runs right to left.
    fn tools(&self, ui: &mut Ui, turn: &InboxTurn, quote: bool) -> Option<Step> {
        ui.spacing_mut().item_spacing.x = 4.;
        let mut step = None;
        copy_answer(ui, self.density, &turn.text, |ui| {
            if quote && tool(ui, self.density, Mark::Quote, "Quote the answer").clicked() {
                step = Some(Step::Quote(turn.text.clone()));
            }
        });
        step
    }

    fn text(&self, ui: &mut Ui, text: &str) {
        let (size, line) = if self.density == Density::Touch {
            (15., 22.)
        } else {
            (14., 21.7)
        };
        let ink = palette(ui.visuals()).ink;
        paragraph(ui, text, FontId::proportional(size), ink, line);
    }

    fn source(&self, ui: &mut Ui, sender: Option<&str>, title: &str, due: Option<&str>) {
        let colors = palette(ui.visuals());
        let heading = [sender.unwrap_or_default(), title]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        if heading.is_empty() && due.is_none() {
            return;
        }
        if self.density == Density::Touch {
            let text = [heading.as_str(), due.unwrap_or_default()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            ui.add_space(4.);
            paragraph(ui, text, FontId::proportional(13.), colors.muted, 20.);
            return;
        }
        ui.add_space(14.);
        let rect = Frame::NONE
            .inner_margin(Margin {
                left: 17,
                right: 0,
                top: 2,
                bottom: 2,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                paragraph(ui, heading, semibold(13.), colors.ink, 19.5);
                if let Some(due) = due {
                    paragraph(ui, due, FontId::proportional(13.), colors.muted, 19.5);
                }
            })
            .response
            .rect;
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(3., rect.height())),
            0,
            colors.line,
        );
    }

    fn actions(&self, ui: &mut Ui, topic: InboxTopic, update: Option<i64>) -> Option<Step> {
        let touch = self.density == Density::Touch;
        let busy = self.view.waiting;
        let drafted = update.is_some_and(|at| {
            self.view
                .turns
                .iter()
                .any(|turn| turn.role == InboxRole::Draft && turn.at >= at)
        });
        let mut step = None;
        ui.add_space(if touch { 6. } else { 14. });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = if touch { vec2(8., 8.) } else { vec2(6., 6.) };
            if self.view.can_ask && !drafted {
                let (label, request) = if self.service == Some(Service::Jira) {
                    ("Draft update", "Draft an update")
                } else {
                    ("Draft reply", "Draft a reply")
                };
                let clicked = if touch {
                    chip(ui, None, label, !busy)
                } else {
                    button(ui, self.density, label, ButtonStyle::Primary, !busy)
                };
                if clicked.clicked() {
                    step = Some(Step::Draft(request));
                }
            }
            if self.allow_task {
                let (label, next) = match self.view.task {
                    Some(id) => ("View task", Step::ViewTask(id)),
                    None => ("Make task", Step::CreateTask),
                };
                let ready = !busy || self.view.task.is_some();
                let button = if touch {
                    chip(ui, None, label, ready)
                } else {
                    ui.add_enabled(ready, Button::new(label).min_size(vec2(0., 30.)))
                };
                if button.clicked() {
                    step = Some(next);
                }
            }
            let label = if topic.handled {
                "Mark unhandled"
            } else {
                "Mark handled"
            };
            let handled = if touch {
                chip(ui, None, label, !busy)
            } else {
                quiet_button(ui, Icon::Check, label, !busy)
            };
            if handled.clicked() {
                step = Some(Step::Handled(!topic.handled));
            }
        });
        step
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxHeaderAction {
    Back,
    Schedule,
}

/// Names the agent, the profile or computer behind it, and its schedule.
pub struct InboxHeader<'a> {
    pub service: Option<Service>,
    pub title: &'a str,
    /// "Codex on Work laptop", or the update's title on the phone.
    pub status: &'a str,
    /// Absent for a summary that offers no conversation.
    pub private: bool,
    /// Absent when this device cannot open the schedule.
    pub paused: Option<bool>,
    /// A narrow window and the phone show the list and the thread in turn.
    pub back: bool,
}

impl InboxHeader<'_> {
    pub fn show(&self, ui: &mut Ui, density: Density) -> Option<InboxHeaderAction> {
        self.show_with(ui, density, |_| ()).0
    }

    /// `more` draws at the right end, such as a menu.
    pub fn show_with<R>(
        &self,
        ui: &mut Ui,
        density: Density,
        more: impl FnOnce(&mut Ui) -> R,
    ) -> (Option<InboxHeaderAction>, R) {
        let colors = palette(ui.visuals());
        let touch = density == Density::Touch;
        let mut action = None;
        let (side, height) = match (touch, self.back) {
            (true, _) => (0, 44.),
            (false, back) => {
                let height = PageBar::height(ui.available_width());
                (if back { 8 } else { 20 }, height)
            }
        };
        let frame = Frame::NONE.inner_margin(Margin::symmetric(side, 0));
        let shown = frame.show(ui, |ui| {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = if self.back { 6. } else { 10. };
                    if self.back {
                        let back = if touch {
                            let arrow = tool(ui, density, Mark::Icon(Icon::Left), "Back to Inbox");
                            arrow_back(ui, density, arrow)
                        } else {
                            ToolbarIcon::Back.show(ui, density, false, "Back to Inbox")
                        };
                        if back.clicked() {
                            action = Some(InboxHeaderAction::Back);
                        }
                    } else if let Some(service) = self.service {
                        let (mark, _) = ui.allocate_exact_size(vec2(34., 34.), Sense::hover());
                        service_mark(ui, mark, service, self.title);
                    }
                    let end = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let inner = more(ui);
                        if let Some(paused) = self.paused
                            && self.schedule(ui, density, paused)
                        {
                            action = Some(InboxHeaderAction::Schedule);
                        }
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 2.;
                            let title = RichText::new(self.title);
                            let title = if touch {
                                title.font(semibold(15.))
                            } else {
                                title.font(display(16.))
                            };
                            let lines = if touch { 20. + 17. } else { 19. + 17. };
                            ui.add_space(((ui.available_height() - lines) / 2.).max(0.));
                            let name = ui.add(Label::new(title).truncate());
                            #[cfg(feature = "terminal-accessibility")]
                            ui.ctx().accesskit_node_builder(name.id, |node| {
                                node.set_role(egui::accesskit::Role::Heading)
                            });
                            let _ = name;
                            self.status(ui, touch, colors.muted);
                        });
                        inner
                    });
                    end.inner
                },
            )
        });
        if !touch {
            underline(ui, shown.response.rect);
        }
        (action, shown.inner.inner)
    }

    fn status(&self, ui: &mut Ui, touch: bool, ink: Color32) {
        if touch {
            ui.add(Label::new(RichText::new(self.status).size(12.).color(ink)).truncate());
            return;
        }
        let line = |text: &str| Label::new(RichText::new(text).size(12.).color(ink)).truncate();
        if !self.private {
            ui.add(line(self.status));
            return;
        }
        // A row is as tall as a button unless its height is set.
        ui.spacing_mut().interact_size.y = 15.;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let (mark, _) = ui.allocate_exact_size(vec2(12., 15.), Sense::hover());
            Icon::Lock.paint(
                ui,
                Rect::from_center_size(mark.center(), vec2(12., 12.)),
                ink,
            );
            let text = format!("Private chat · {}", self.status);
            let service = self.service.map_or("the service", Service::label);
            ui.add(line(&text))
                .on_hover_text(format!("{text}. Nothing is sent to {service}."));
        });
    }

    fn schedule(&self, ui: &mut Ui, density: Density, paused: bool) -> bool {
        if density == Density::Touch {
            return tool(ui, density, Mark::Icon(Icon::Clock), "View schedule").clicked();
        }
        let label = if paused { "Paused" } else { "Schedule" };
        quiet_button(ui, Icon::Clock, label, true)
            .on_hover_text("View schedule")
            .clicked()
    }
}
