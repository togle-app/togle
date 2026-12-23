//! Agents that wait for the person, listed above the Geni composer. A row
//! opens the agent. It is never part of the conversation or a model request.
use super::sides;
use crate::{
    theme::{palette, semibold},
    ui::{Density, single_line},
};
use egui::{
    FontId, Id, Margin, Rect, Response, ScrollArea, Sense, Stroke, TopBottomPanel, Ui, WidgetInfo,
    WidgetType, pos2, vec2,
};

pub struct Notice {
    pub title: String,
    pub detail: String,
    pub action: &'static str,
}

impl Notice {
    /// `agent` is the CLI that waits, such as Claude Code.
    pub fn waiting(agent: &str, detail: String, question: bool) -> Self {
        let verb = if question {
            "needs an answer"
        } else {
            "is waiting"
        };
        Self {
            title: format!("{agent} {verb}"),
            detail,
            action: if question { "Answer" } else { "Review" },
        }
    }

    fn height(density: Density) -> f32 {
        match density {
            Density::Desktop => 60.,
            Density::Touch => 53.,
        }
    }

    fn show(&self, ui: &mut Ui, density: Density) -> Response {
        let touch = density == Density::Touch;
        let colors = palette(ui.visuals());
        let size = vec2(ui.available_width(), Self::height(density));
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            let label = format!("{}, {}, {}", self.action, self.title, self.detail);
            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label)
        });
        if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(rect, 7, colors.raised);
        }
        let inset = if touch { 0. } else { 6. };
        let action = ui.painter().layout_no_wrap(
            self.action.into(),
            if touch {
                FontId::proportional(13.)
            } else {
                semibold(12.)
            },
            colors.accent,
        );
        let end = rect.right() - inset - action.size().x;
        let at = pos2(end, rect.center().y - action.size().y / 2.);
        ui.painter().galley(at, action, colors.accent);
        // The dot belongs to the title on desktop and to the row on a phone.
        let middle = rect.center().y;
        let (dot, title, detail) = if touch {
            (middle, middle - 7.5, middle + 11.)
        } else {
            (middle - 10., middle - 10., middle + 11.)
        };
        ui.painter()
            .circle_filled(pos2(rect.left() + inset + 3.5, dot), 3.5, colors.wait);
        let text = rect.left() + inset + if touch { 17. } else { 15. };
        let (font, small) = if touch {
            (FontId::proportional(15.), semibold(12.))
        } else {
            (semibold(13.), FontId::proportional(12.))
        };
        let room = end - 8. - text;
        single_line(ui, pos2(text, title), room, &self.title, font, colors.ink);
        let left = if touch { text } else { rect.left() + inset };
        single_line(
            ui,
            pos2(left, detail),
            end - 8. - left,
            &self.detail,
            small,
            colors.muted,
        );
        response.on_hover_text(&self.detail)
    }
}

/// Keeps the rows between the conversation and the composer. Returns the
/// chosen row and the rows that are on screen.
pub fn notice_list<K: Copy + std::hash::Hash>(
    ui: &mut Ui,
    density: Density,
    id: Id,
    enabled: bool,
    rows: &[(K, Notice)],
) -> (Option<K>, Vec<K>) {
    let mut chosen = None;
    let mut seen = Vec::new();
    if rows.is_empty() {
        return (chosen, seen);
    }
    let [page, dock] = sides(ui, density);
    let (gap, side, limit) = match density {
        Density::Desktop => (2., dock, (ui.available_height() * 0.3).min(198.)),
        Density::Touch => (0., page, ui.available_height() * 0.28),
    };
    let row = Notice::height(density);
    let full = rows.len() as f32 * (row + gap) - gap;
    TopBottomPanel::bottom(id)
        .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(side as i8, 0)))
        .show_separator_line(false)
        .exact_height(full.min(limit.max(row)) + 1.)
        .show_inside(ui, |ui| {
            let line = Stroke::new(1_f32, palette(ui.visuals()).line);
            let top = ui.max_rect().top();
            ui.painter().hline(ui.max_rect().x_range(), top, line);
            ui.add_space(1.);
            ScrollArea::vertical()
                .id_salt(id.with("rows"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = gap;
                    for (key, notice) in rows {
                        let row = ui
                            .push_id(key, |ui| {
                                ui.add_enabled_ui(enabled, |ui| notice.show(ui, density))
                                    .inner
                            })
                            .inner;
                        if row.clicked() {
                            chosen = Some(*key);
                        }
                        if visible(ui, row.rect) {
                            seen.push(*key);
                        }
                    }
                });
        });
    (chosen, seen)
}

fn visible(ui: &Ui, row: Rect) -> bool {
    ui.clip_rect().contains(row.center())
}

#[cfg(all(test, feature = "window"))]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Pos2, RawInput};

    #[test]
    fn only_rows_on_the_screen_count_as_read() {
        for density in [Density::Desktop, Density::Touch] {
            for (count, height) in [(0, 500.), (1, 500.), (2, 500.), (12, 500.), (12, 240.)] {
                let rows: Vec<_> = (0..count)
                    .map(|id: u32| {
                        let detail = format!("Session {id} · Studio PC");
                        (id, Notice::waiting("Codex", detail, id.is_multiple_of(2)))
                    })
                    .collect();
                let ctx = Context::default();
                crate::theme::register_fonts(&ctx);
                let mut seen = Vec::new();
                let mut left = 0.;
                for _ in 0..3 {
                    let input = RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(380., height))),
                        ..Default::default()
                    };
                    let _ = ctx.run(input, |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            let id = Id::new("waiting");
                            let (chosen, on_screen) = notice_list(ui, density, id, true, &rows);
                            assert!(chosen.is_none());
                            seen = on_screen;
                            left = ui.available_height();
                        });
                    });
                }
                let shown = seen.len();
                assert!(shown <= count as usize);
                assert_eq!(shown > 0, count > 0, "{density:?} {count} {height}");
                assert_eq!(shown == count as usize, count <= 2, "{density:?} {height}");
                assert!(
                    left > height * 0.5,
                    "the conversation keeps most of the page"
                );
            }
        }
    }

    #[test]
    fn a_question_asks_for_an_answer_and_a_finished_turn_for_a_review() {
        let notice = Notice::waiting("Claude Code", "Invoice import · TSOL".into(), true);
        assert_eq!(notice.title, "Claude Code needs an answer");
        assert_eq!(notice.action, "Answer");
        let notice = Notice::waiting("Codex", "Pricing · TSOL".into(), false);
        assert_eq!(notice.title, "Codex is waiting");
        assert_eq!(notice.action, "Review");
    }
}
