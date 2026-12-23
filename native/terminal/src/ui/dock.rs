//! Keep the reply controls against the bottom of a conversation in Chat, the
//! Inbox and paired sessions. Extra rows can appear for quotes, images, errors
//! and saved-session recovery. Measure them in the actual pane so a wrapped
//! label does not hide the next action.
use egui::{Id, ScrollArea, Ui};

pub struct ReplyDock {
    id: Id,
    transcript_height: f32,
    reserved: f32,
    limit: f32,
}

impl ReplyDock {
    pub fn new(ui: &Ui, id: Id, estimate: f32) -> Self {
        let available = (ui.available_height() - ui.spacing().item_spacing.y).max(1.);
        // Even on small windows the conversation and its controls must both
        // be scrollable. Only the reply area scrolls when its contents grow.
        let limit = (available * 0.6).max(76.).min((available - 42.).max(1.));
        let height = ui
            .data_mut(|data| data.get_temp::<f32>(id))
            .unwrap_or(estimate);
        let reserved = height.clamp(0., limit);
        Self {
            id,
            transcript_height: (available - reserved).max(1.),
            reserved,
            limit,
        }
    }

    pub fn transcript(&self) -> ScrollArea {
        ScrollArea::vertical()
            .id_salt(self.id.with("messages"))
            .auto_shrink([false, false])
            .min_scrolled_height(1.)
            .max_height(self.transcript_height)
            .stick_to_bottom(true)
    }

    pub fn show<R>(self, ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
        let dock = ScrollArea::vertical()
            .id_salt(self.id.with("controls"))
            .auto_shrink([false, true])
            .min_scrolled_height(1.)
            .max_height(ui.available_height().max(1.))
            .stick_to_bottom(true)
            .show(ui, contents);
        let next = dock.content_size.y.ceil();
        ui.data_mut(|data| data.insert_temp(self.id, next));
        if (next.min(self.limit) - self.reserved).abs() > 0.25 {
            ui.ctx().request_repaint();
        }
        dock.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, vec2};

    #[test]
    fn controls_remain_at_the_foot_after_short_long_and_resized_conversations() {
        let ctx = egui::Context::default();
        for (width, height, transcript, rows) in [
            (480., 760., 1, 1),
            (480., 760., 100, 4),
            (284., 310., 2, 18),
            (284., 310., 1, 1),
        ] {
            // As with resizing, one frame measures the new contents, then
            // the following frames must keep the controls in the same place.
            for pass in 0..4 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let viewport = ui.available_rect_before_wrap();
                        let dock = ReplyDock::new(ui, ui.id().with("session"), 64.);
                        let messages = dock.transcript().show(ui, |ui| {
                            for _ in 0..transcript {
                                ui.label("Message");
                            }
                        });
                        let rect = dock.show(ui, |ui| {
                            for _ in 1..rows {
                                ui.label("Extra detail");
                            }
                            ui.button("Send").rect
                        });
                        if pass >= 2 {
                            assert!(messages.inner_rect.height() >= 42.);
                            assert!(rect.top() >= messages.inner_rect.bottom());
                            assert!(
                                (rect.bottom() - viewport.bottom()).abs() <= 2.,
                                "{rect:?} in {viewport:?}"
                            );
                        }
                    });
                });
            }
        }
    }
}
