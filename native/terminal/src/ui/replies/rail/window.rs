//! Only the visible range of questions needs a label and a hit target.
//! Scrolling over a full rail browses its marks without moving the transcript.
use super::{Id, Rect, STEP, Ui, WIDTH, pos2};

#[derive(Clone, Copy, Default)]
pub(super) struct Window {
    area: Option<Rect>,
    offset: f32,
    revealed: Option<Id>,
}

impl Window {
    pub fn owns_pointer(&self, ui: &Ui) -> bool {
        self.area.is_some_and(|area| ui.rect_contains_pointer(area))
    }

    pub fn take_wheel(&mut self, ui: &Ui) {
        // This runs inside the conversation before egui handles its wheel.
        if self.owns_pointer(ui) {
            self.offset -=
                ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.y)) / STEP;
        }
    }

    pub fn range(
        &mut self,
        viewport: Rect,
        count: usize,
        index: usize,
        id: Id,
    ) -> std::ops::Range<usize> {
        let rows = count.min((viewport.height() / STEP).max(1.) as usize);
        self.area = (rows < count).then(|| {
            Rect::from_min_max(
                viewport.right_top(),
                pos2(viewport.right() + WIDTH, viewport.bottom()),
            )
        });
        // Like the desktop list, keep the current tick visible as the active
        // question changes. Do not reset the range on every paint.
        if self.revealed != Some(id) {
            self.offset = self
                .offset
                .clamp(index.saturating_sub(rows - 1) as f32, index as f32);
            self.revealed = Some(id);
        }
        self.offset = self.offset.clamp(0., (count - rows) as f32);
        let first = self.offset.round() as usize;
        first..first + rows
    }
}
