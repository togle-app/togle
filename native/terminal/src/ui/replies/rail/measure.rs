//! Keep dimensions, never message bodies, for the preceding frame. During
//! resize the offscreen rows keep their old heights. Once the width settles,
//! remeasure a few per frame so scrolling remains accurate.
use crate::ui::TaskPage;
use egui::{Id, Ui, UiBuilder, Vec2, cache::FramePublisher};

#[cfg(test)]
mod tests;

const MARGIN: f32 = 140.;
const REFLOW: usize = 4;

#[derive(Clone, Copy)]
pub(super) struct Size {
    width: f32,
    page: Option<TaskPage>,
    size: Vec2,
}

type Sizes = FramePublisher<Id, Size>;

pub(super) struct Layout {
    enabled: bool,
    overscan: f32,
    remaining: usize,
    queued: bool,
    pub reflow: bool,
    pub above: f32,
}

impl Layout {
    pub fn new(ui: &Ui, scope: Id) -> Self {
        let width = ui.available_width();
        let previous = ui.memory_mut(|memory| {
            let widths = memory.caches.cache::<FramePublisher<Id, f32>>();
            let previous = widths.get(&scope).copied();
            widths.set(scope, width);
            previous
        });
        let changed = previous.is_some_and(|last| last != width);
        // Allow the full accessibility tree to be built when requested.
        let enabled = !ui.ctx().options(|options| options.screen_reader)
            && ui.ctx().accesskit_node_builder(ui.id(), |_| ()).is_none();
        let first_pass = ui.ctx().current_pass_index() == 0;
        Self {
            enabled,
            // Premeasure rows just beyond the viewport as the width changes.
            // After that, measure stale offscreen rows in isolation.
            overscan: if first_pass && changed {
                let growth = width / previous.unwrap_or(width).max(1.);
                MARGIN.max(ui.available_height() * (growth - 1.).clamp(0.5, 2.))
            } else {
                0.
            },
            // A second pass places the already measured rows at the corrected
            // scroll offset. Do not change that offset again in the same frame.
            remaining: if changed || !first_pass { 0 } else { REFLOW },
            queued: false,
            reflow: false,
            above: 0.,
        }
    }

    pub fn remember(ui: &Ui, key: Id, width: f32, page: Option<TaskPage>, size: Vec2) {
        ui.memory_mut(|memory| {
            memory
                .caches
                .cache::<Sizes>()
                .set(key, Size { width, page, size })
        });
    }

    pub fn reuse(
        &mut self,
        ui: &mut Ui,
        key: Id,
        width: f32,
        page: Option<TaskPage>,
        pinned: bool,
        measure: impl FnOnce(&mut Ui) -> Vec2,
    ) -> Option<Vec2> {
        let last = ui.memory_mut(|memory| memory.caches.cache::<Sizes>().get(&key).copied())?;
        let exact = last.width == width && last.page == page;
        if !exact {
            self.reflow = true;
        }
        let previous = egui::vec2(last.size.x.min(width), last.size.y);
        if !pinned || !exact {
            let top = ui.cursor().top();
            let margin = if exact { MARGIN } else { self.overscan };
            let visible = ui.clip_rect().y_range().expand(margin);
            if pinned
                || !self.enabled
                || ui.is_sizing_pass()
                || top < visible.max && top + last.size.y > visible.min
            {
                return None;
            }
            if !exact {
                if !self.queued {
                    ui.ctx().request_repaint();
                    self.queued = true;
                }
                if self.remaining > 0 {
                    self.remaining -= 1;
                    // Measure in isolation. Keep all positions in this pass
                    // unchanged and apply the size and scroll adjustment
                    // together on the next frame, without another render pass.
                    let mut child = ui.new_child(
                        UiBuilder::new()
                            .max_rect(ui.available_rect_before_wrap())
                            .id_salt(key.with("measure"))
                            .invisible(),
                    );
                    let size = measure(&mut child);
                    if top + last.size.y <= visible.min {
                        self.above += size.y - last.size.y;
                    }
                    Self::remember(ui, key, width, page, size);
                    return Some(previous);
                }
            }
        }
        Self::remember(ui, key, last.width, last.page, last.size);
        Some(previous)
    }
}
