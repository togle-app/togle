//! Desktop conversation navigation. The question of the answer on the screen
//! stays above it, and a mark beside the conversation leads to every other
//! one. Jumps use the message identity within this exact conversation.
use super::{AgentAnswer, Place, ReplyAction, YouCard, latest, pinned, you};
use crate::{
    theme::palette,
    ui::{Density, Ticks},
};
use egui::{
    Align, Color32, Id, Key, Mesh, Modifiers, Rangef, Rect, ScrollArea, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use std::hash::Hash;

mod measure;
mod window;

const STEP: f32 = 12.;
const WIDTH: f32 = 22.;
/// The scroll bar has this much room beside the marks.
pub(in crate::ui) const GUTTER: f32 = 8.;
/// From here on, a button leads back to the end.
const AWAY: f32 = 160.;

#[derive(Clone, Copy, Default)]
struct Position {
    // A jump is consumed once, when the scroll area next lays out the turns.
    jump: Option<Id>,
    picked: Option<Id>,
    /// The question that stayed above its answer in the last frame.
    pinned: Option<Id>,
    place: Option<Place>,
    window: window::Window,
}

struct Turn<'a> {
    id: Id,
    /// Where the question stands in the conversation.
    rect: Rect,
    /// Where its last answer ends.
    end: f32,
    card: YouCard<'a>,
}

pub struct ThreadRail<'a> {
    scope: Id,
    show: bool,
    selected: Position,
    turns: Vec<Turn<'a>>,
    /// Questions and answers stand between these edges.
    column: Rangef,
    /// Where the conversation starts, above the view once it scrolled.
    start: f32,
    layout: measure::Layout,
}

impl<'a> ThreadRail<'a> {
    pub fn new(ui: &Ui, scope: Id, count: usize) -> Self {
        let scope = scope.with("questions");
        let selected = ui
            .data(|data| data.get_temp::<Position>(scope))
            .unwrap_or_default();
        Self {
            scope,
            show: count >= 3,
            selected,
            turns: Vec::new(),
            column: Rangef::NOTHING,
            start: 0.,
            layout: measure::Layout::new(ui, scope),
        }
    }

    /// The room at the right side of the conversation.
    pub fn room(&self) -> f32 {
        if self.show { WIDTH + 7. } else { 7. }
    }

    pub fn scroll(&self, area: ScrollArea) -> ScrollArea {
        let chosen = self.selected.picked.is_some() || self.selected.jump.is_some();
        if self.show && chosen || self.selected.place.is_some_and(|place| place.held) {
            // A newly arriving answer must not pull a reader back to the end.
            area.stick_to_bottom(false).animated(false)
        } else {
            area
        }
    }

    pub fn begin(&mut self, ui: &mut Ui) {
        self.start = ui.cursor().top();
        if self.show {
            self.selected.window.take_wheel(ui);
            if self.selected.jump == Some(self.scope) {
                ui.scroll_to_cursor(Some(Align::Min));
            }
        }
    }

    /// The answers to the question before end here.
    pub fn end_turn(&mut self, bottom: f32) {
        if let Some(turn) = self.turns.last_mut() {
            turn.end = turn.end.min(bottom);
        }
    }

    /// Draws a question in its place. `more` comes below its words.
    pub fn question(
        &mut self,
        ui: &mut Ui,
        key: impl Hash,
        card: YouCard<'a>,
        more: impl FnOnce(&mut Ui),
    ) {
        let id = self.scope.with(key);
        let top = ui.cursor().top();
        self.end_turn(top);
        self.column = Rangef::new(ui.max_rect().left(), ui.max_rect().right());
        let width = self.column.span();
        let above = top < ui.clip_rect().top();
        let pinned = above && self.selected.pinned == Some(id);
        let version = id.with((
            card.text,
            card.sender.is_some(),
            card.at,
            card.ticks as u8,
            YouCard::open(ui, id),
        ));
        let reuse = !card.pictures
            && (pinned || card.ticks == Ticks::Taken)
            && self.selected.jump != Some(id);
        let seen = if reuse {
            self.layout
                .reuse(ui, version, width, card.page, pinned, |child| {
                    card.show(child, id, |_| {}).size()
                })
        } else {
            None
        };
        let rect = match seen {
            Some(size) => {
                let row = ui.allocate_space(vec2(width, size.y)).1;
                Rect::from_min_size(pos2(row.right() - size.x, row.top()), size)
            }
            _ => {
                let rect = ui.push_id(id, |ui| card.show(ui, id, more)).inner;
                if !card.pictures {
                    measure::Layout::remember(ui, version, width, card.page, rect.size());
                }
                rect
            }
        };
        if self.selected.jump == Some(id) {
            ui.scroll_to_rect(rect, Some(Align::Min));
        }
        let end = f32::INFINITY;
        self.turns.push(Turn {
            id,
            rect,
            end,
            card,
        });
    }

    /// Offscreen answers need only their measured height. Menus, focus and
    /// the activity, attachment and confirmation controls remain live.
    pub fn answer(&mut self, ui: &mut Ui, answer: AgentAnswer<'a>) -> Option<ReplyAction<'a>> {
        let key = answer.id(ui);
        let width = ui.available_width();
        if !egui::Popup::is_id_open(ui.ctx(), key)
            && !ui.memory(|memory| memory.has_focus(key.with("options")))
            && let Some(size) = self
                .layout
                .reuse(ui, key, width, answer.page, false, |child| {
                    let top = child.cursor().top();
                    answer.show(child);
                    vec2(
                        width,
                        child.cursor().top() - top - child.spacing().item_spacing.y,
                    )
                })
        {
            ui.allocate_space(size);
            return None;
        }
        let top = ui.cursor().top();
        let page = answer.page;
        let action = answer.show(ui);
        let height = ui.cursor().top() - top - ui.spacing().item_spacing.y;
        measure::Layout::remember(ui, key, width, page, vec2(width, height));
        action
    }

    /// Keeps the question above its answer until the next one arrives. One
    /// that someone opened scrolls away like the rest.
    fn pin(&self, ui: &mut Ui, viewport: Rect) -> Option<Id> {
        let next = self
            .turns
            .partition_point(|turn| turn.rect.top() < viewport.top());
        let turn = &self.turns[next.checked_sub(1)?];
        let size = turn.rect.size();
        let wordless = turn.card.text.trim().is_empty();
        if wordless || YouCard::open(ui, turn.id) || size.y > viewport.height() * 0.6 {
            return None;
        }
        let top = viewport.top().min(turn.end - size.y);
        let clip = viewport.expand2(vec2(ui.visuals().clip_rect_margin, 0.));
        let clip = clip.intersect(ui.clip_rect());
        // A pinned task bubble is narrower than an agent answer. Mask the
        // entire row so neither text nor controls can show through beside it.
        let shown = Rect::from_x_y_ranges(self.column, top..=top + size.y);
        ui.interact(
            shown.intersect(viewport),
            ui.id().with("pinned-prompt"),
            Sense::click() - Sense::FOCUSABLE,
        );
        let place = Rect::from_x_y_ranges(self.column, top..=top + size.y);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(place).id_salt("pinned"));
        ui.set_clip_rect(clip);
        // The place for what stands behind the card, once its height is known.
        let back = ui.painter().add(egui::Shape::Noop);
        let rect = turn.card.show(&mut ui, turn.id, |_| ());
        let colors = palette(ui.visuals());
        let paper = if turn.card.page.is_some() {
            colors.surface
        } else {
            colors.bg
        };
        let behind = Rect::from_min_max(clip.left_top(), pos2(clip.right(), rect.bottom()));
        let mut mesh = Mesh::default();
        mesh.add_colored_rect(behind, paper);
        let below = [
            (rect.bottom(), paper),
            (rect.bottom() + 14., Color32::TRANSPARENT),
        ];
        you::shade(&mut mesh, clip.x_range(), below);
        ui.painter().set(back, mesh);
        Some(turn.id)
    }

    /// Turns can come and go above the ones that someone reads. The words in
    /// the view then stay where they are.
    fn keep_place(&mut self, ui: &Ui, output: &egui::scroll_area::ScrollAreaOutput<()>) {
        let turns = self.turns.iter();
        let turns: Vec<_> = turns
            .map(|turn| (turn.id, turn.rect.top() - self.start))
            .collect();
        let before = self.selected.place.filter(|_| self.selected.jump.is_none());
        // ScrollArea sticks to the end after it lays out all rows. If that
        // moved the end during a resize, paint again at the corrected offset
        // before presenting the frame, preserving the last answer in view.
        if self.layout.reflow
            && before.is_some_and(|place| place.at_end)
            && ui.ctx().current_pass_index() == 0
            && (output.inner_rect.top() - self.start - output.state.offset.y).abs() > 0.5
        {
            ui.ctx()
                .request_discard("keep the latest answer in view during resize");
        }
        let moved = before
            .and_then(|place| place.follow_layout(ui, output, &turns, false, self.layout.reflow));
        self.selected.place = moved.or_else(|| {
            let mut place = Place::of(output, &turns)?;
            // Someone chose what they read.
            place.at_end &= self.selected.picked.is_none();
            Some(place)
        });
        if let Some(place) = &mut self.selected.place {
            place.adjust_above(ui, output, self.layout.above);
        }
    }

    /// Return true only for the explicit "Show earlier turns" action.
    pub fn show(
        mut self,
        ui: &mut Ui,
        output: &egui::scroll_area::ScrollAreaOutput<()>,
        earlier: bool,
    ) -> bool {
        let mut viewport = output.inner_rect;
        self.keep_place(ui, output);
        self.selected.pinned = self.pin(ui, viewport);
        let rest = output.content_size.y - viewport.height() - output.state.offset.y;
        if rest > AWAY && viewport.height() > 90. && latest(ui, Density::Desktop, viewport) {
            let mut state = output.state;
            state.offset.y += rest;
            state.store(ui.ctx(), output.id);
            self.selected.picked = None;
            ui.ctx().request_repaint();
        }
        if !self.show || self.turns.len() < 3 || viewport.height() < STEP {
            let position = Position {
                pinned: self.selected.pinned,
                place: self.selected.place,
                ..Position::default()
            };
            ui.data_mut(|data| data.insert_temp(self.scope, position));
            return false;
        }
        viewport.max.x -= WIDTH + GUTTER;
        let max_scroll = output.content_size.y - viewport.height();
        let bottom = max_scroll > 4. && max_scroll - output.state.offset.y < 4.;
        let manual = ui.input(|input| {
            input
                .pointer
                .hover_pos()
                .is_some_and(|p| output.inner_rect.contains(p))
                && (input.raw_scroll_delta.y != 0. || input.pointer.any_pressed())
        });
        if manual && !self.selected.window.owns_pointer(ui) {
            self.selected.picked = None;
        }
        let picked = self
            .selected
            .picked
            .and_then(|id| self.turns.iter().position(|turn| turn.id == id));
        if self.selected.jump.is_none()
            && picked.is_none_or(|n| {
                let start = self.turns[n].rect.top();
                let end = self
                    .turns
                    .get(n + 1)
                    .map_or(f32::INFINITY, |turn| turn.rect.top());
                start >= viewport.bottom() || end <= viewport.top()
            })
        {
            self.selected.picked = None;
        }
        self.selected.jump = None;
        let active = self.selected.picked.unwrap_or_else(|| {
            let reading = if bottom {
                self.turns.len() - 1
            } else {
                self.turns
                    .partition_point(|turn| {
                        turn.rect.top() <= viewport.top() + ui.spacing().item_spacing.y + 8.
                    })
                    .saturating_sub(1)
            };
            self.turns[reading].id
        });
        let open = self.controls(ui, viewport, active, earlier);
        ui.data_mut(|data| data.insert_temp(self.scope, self.selected));
        open
    }

    fn controls(&mut self, ui: &mut Ui, viewport: Rect, active: Id, earlier: bool) -> bool {
        let offset = usize::from(earlier);
        let count = self.turns.len() + offset;
        let id_at = |i: usize| {
            if i < offset {
                self.scope
            } else {
                self.turns[i - offset].id
            }
        };
        let current = (0..count).find(|&i| id_at(i) == active).unwrap_or(offset);
        let mut focused = ui
            .memory(|m| m.focused())
            .and_then(|id| (0..count).find(|&i| id_at(i) == id));
        if let Some(i) = focused {
            let next = ui.input_mut(|input| {
                if input.consume_key(Modifiers::NONE, Key::Home) {
                    Some(0)
                } else if input.consume_key(Modifiers::NONE, Key::End) {
                    Some(count - 1)
                } else if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    Some(i.saturating_sub(1))
                } else if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    Some((i + 1).min(count - 1))
                } else {
                    None
                }
            });
            if let Some(next) = next {
                ui.memory_mut(|m| {
                    // A rapid second arrow can arrive before the new tick has
                    // its focus filter. Consume egui's pending spatial move too.
                    m.move_focus(egui::FocusDirection::None);
                    m.request_focus(id_at(next));
                });
                focused = Some(next);
            }
        }
        let cursor = focused.unwrap_or(current);
        let range = self
            .selected
            .window
            .range(viewport, count, cursor, id_at(cursor));
        let rows = range.len();
        let start = range.start;
        let tab_stop = cursor.clamp(start, range.end - 1);
        let y = viewport.center().y - STEP * rows as f32 / 2.;
        let paint = ui.painter_at(Rect::from_min_max(
            viewport.min,
            viewport.max + vec2(WIDTH, 0.),
        ));
        let colors = palette(ui.visuals());
        let mut tooltip = None;
        let mut open = false;
        for i in range {
            let id = id_at(i);
            let rect = Rect::from_min_size(
                pos2(viewport.right(), y + (i - start) as f32 * STEP),
                vec2(WIDTH, STEP),
            );
            let text = if i < offset {
                "Show earlier turns".to_owned()
            } else {
                let prompt = &self.turns[i - offset];
                pinned::preview(ui, prompt.card.text).map_or_else(
                    || {
                        if prompt.card.text.trim().is_empty() {
                            "A picture".into()
                        } else {
                            format!("Question {}", i - offset + 1)
                        }
                    },
                    |excerpt| {
                        excerpt
                            .as_str()
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                    },
                )
            };
            let tab = tab_stop == i;
            let sense = if tab {
                Sense::click()
            } else {
                Sense::click() - Sense::FOCUSABLE
            };
            let button = ui.interact(rect, id, sense);
            button.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::Button,
                    ui.is_enabled(),
                    id == active,
                    cut(&text, 120),
                )
            });
            if button.has_focus() {
                ui.memory_mut(|m| {
                    m.set_focus_lock_filter(
                        id,
                        egui::EventFilter {
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    )
                });
                paint.rect_stroke(
                    rect.shrink(1.),
                    3,
                    Stroke::new(1.5_f32, colors.accent),
                    StrokeKind::Inside,
                );
            }
            if button.clicked() {
                self.selected.jump = Some(id);
                self.selected.picked = (i >= offset).then_some(id);
                open = i < offset;
                ui.ctx().request_repaint();
            }
            if button.hovered() || (button.has_focus() && tooltip.is_none()) {
                let at = i.checked_sub(offset).and_then(|n| self.turns[n].card.at);
                tooltip = Some((rect.center().y, text, at));
            }
            let strong = id == active || button.has_focus() || button.hovered();
            let color = if id == active {
                colors.accent
            } else if strong {
                colors.ink
            } else {
                colors.muted.gamma_multiply(0.68)
            };
            let end = pos2(rect.right() - 4., rect.center().y);
            if i < offset {
                paint.add(egui::Shape::line(
                    vec![
                        end + vec2(-8., 2.),
                        end + vec2(-4., -2.),
                        end + vec2(0., 2.),
                    ],
                    Stroke::new(1.5_f32, color),
                ));
            } else {
                let width = if strong { 12. } else { 8. };
                paint.rect_filled(
                    Rect::from_min_size(end - vec2(width, 1.), vec2(width, 2.)),
                    1,
                    color,
                );
            }
        }
        if let Some((y, text, at)) = tooltip {
            tip(ui, viewport, y, &text, at);
        }
        open
    }
}

fn cut(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut body = chars.by_ref().take(limit).collect::<String>();
    if chars.next().is_some() {
        body.pop();
        body = format!("{}…", body.trim_end());
    }
    body
}

fn tip(ui: &Ui, viewport: Rect, y: f32, text: &str, at: Option<u64>) {
    use egui::{FontId, TextFormat, text::LayoutJob};
    if viewport.width() < 70. || viewport.height() < 26. {
        return;
    }
    let colors = palette(ui.visuals());
    let mut job = LayoutJob::default();
    if let Some(at) = super::super::activity::local_time(at) {
        job.append(
            &format!("{}\n", at.format("%H:%M")),
            0.,
            TextFormat::simple(FontId::proportional(11.), colors.muted),
        );
    }
    job.append(
        &cut(text, 160),
        0.,
        TextFormat::simple(FontId::proportional(12.), colors.ink),
    );
    job.wrap.max_width = (viewport.width() - 27.).min(280.);
    job.wrap.max_rows = if at.is_some() { 4 } else { 3 };
    let paint = ui.painter_at(viewport);
    let label = paint.layout_job(job);
    let size = label.size() + vec2(20., 14.);
    let top = (y - size.y / 2.)
        .min(viewport.bottom() - size.y)
        .max(viewport.top());
    let corner = pos2(viewport.right() - 6. - size.x, top);
    let rect = Rect::from_min_size(corner, size);
    paint.rect_filled(rect, 10, colors.surface);
    paint.rect_stroke(
        rect,
        10,
        Stroke::new(1_f32, colors.line),
        StrokeKind::Inside,
    );
    paint.galley(rect.min + vec2(10., 7.), label, colors.ink);
}

#[cfg(test)]
mod tests;
