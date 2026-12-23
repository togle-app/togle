//! Where someone reads in a conversation that changes above them.
use egui::{Id, Ui, scroll_area::ScrollAreaOutput};

/// The turns from before the first one that shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Earlier {
    /// Nothing was said before.
    #[default]
    Complete,
    Offered,
    Reading,
    Failed,
}

/// What stood in the view in the last frame.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui) struct Place {
    /// The part that was read, how many came before it, and how far from the
    /// start of the conversation it stood.
    part: Id,
    index: usize,
    top: f32,
    offset: f32,
    /// The conversation went on past the view.
    scrolls: bool,
    /// The view was at the end, where new turns show by themselves.
    pub at_end: bool,
    /// The view was just put here and must not go to the end by itself.
    pub held: bool,
}

impl Place {
    /// The place in this frame. `parts` stand in their order, each with its
    /// distance from the start of the conversation.
    pub fn of(output: &ScrollAreaOutput<()>, parts: &[(Id, f32)]) -> Option<Self> {
        let height = output.inner_rect.height();
        let offset = output.state.offset.y;
        let index = parts
            .partition_point(|(_, top)| *top < offset + 1.)
            .saturating_sub(1);
        let (part, top) = *parts.get(index)?;
        Some(Self {
            part,
            index,
            top,
            offset,
            scrolls: output.content_size.y > height + 1.,
            at_end: output.content_size.y - height - offset < 1.,
            held: false,
        })
    }

    /// Parts can come and go above the ones that someone reads. The words in
    /// the view then stay where they are. With `shows` the view stays as far
    /// from the start as it was, so that what came is in view.
    pub fn follow(
        self,
        ui: &Ui,
        output: &ScrollAreaOutput<()>,
        parts: &[(Id, f32)],
        shows: bool,
    ) -> Option<Self> {
        let index = parts.iter().position(|(id, _)| *id == self.part)?;
        let follows = self.at_end && self.scrolls && !shows;
        if index == self.index || follows {
            return None;
        }
        let top = parts[index].1;
        let mut state = output.state;
        // A short conversation shows the earlier turns from the first one.
        state.offset.y = match (self.scrolls, shows) {
            (false, _) => 0.,
            (true, true) => self.offset,
            (true, false) => (self.offset + top - self.top).max(0.),
        };
        state.store(ui.ctx(), output.id);
        ui.ctx()
            .request_discard("turns came above the ones in view");
        ui.ctx().request_repaint();
        Some(Self {
            index,
            top,
            offset: state.offset.y,
            scrolls: true,
            at_end: false,
            held: true,
            ..self
        })
    }
}
