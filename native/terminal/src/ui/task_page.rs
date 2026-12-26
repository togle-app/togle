//! The page of one task on a computer: its name, the conversation that works
//! on it and the reply box. They stand in a readable column in the middle of
//! the pane. The whole pane scrolls them, and its width sets their sizes.
#[cfg(feature = "window")]
mod entry;
#[cfg(feature = "window")]
use super::markdown::Prose;
use crate::theme::Palette;
use egui::{Color32, Rangef, Rect, Ui, UiBuilder};
#[cfg(feature = "window")]
pub use entry::entry_text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskPage {
    Wide,
    Middle,
    Narrow,
}

impl TaskPage {
    /// The page in a pane this wide.
    pub fn of(pane: f32) -> Self {
        if pane <= 470. {
            Self::Narrow
        } else if pane <= 645. {
            Self::Middle
        } else {
            Self::Wide
        }
    }

    /// One of three sizes, for a wide, a middle and a narrow pane.
    #[cfg(feature = "window")]
    fn pick<T>(self, [wide, middle, narrow]: [T; 3]) -> T {
        match self {
            Self::Wide => wide,
            Self::Middle => middle,
            Self::Narrow => narrow,
        }
    }

    #[cfg(feature = "window")]
    pub(super) fn prose(self) -> Prose {
        self.pick([Prose::Review, Prose::Review, Prose::Compact])
    }

    /// The room over the name of the task.
    #[cfg(feature = "window")]
    pub(super) fn above(self, pane: f32) -> f32 {
        let above = (pane * 0.04).clamp(23., 38.);
        self.pick([above, above, 19.])
    }

    /// The room under the reply box.
    #[cfg(feature = "window")]
    pub(super) fn foot(self) -> f32 {
        self.pick([23., 16., 12.])
    }
}

/// The faint fill behind an answer and under a pointer.
pub(super) fn soft(colors: &Palette) -> Color32 {
    colors.surface.lerp_to_gamma(colors.ink, 0.045)
}

/// The column in `place`, which is all of a pane this wide or a part of it.
fn column(pane: f32, place: Rangef) -> Rangef {
    let sides = (pane * 0.11).clamp(34., 116.);
    let width = (place.span() - sides).clamp(1., 740.);
    let left = place.center() - width / 2.;
    Rangef::new(left, left + width)
}

/// Where the words of a page stand in `place`: a little inside the reply box.
#[cfg(feature = "window")]
pub(super) fn words(pane: f32, place: Rangef) -> Rangef {
    let column = column(pane, place);
    let inset = TaskPage::of(pane).pick([6., 2., 2.]);
    Rangef::new(column.min + inset, column.max - inset)
}

/// Draws between two edges, below what stands there already.
pub(super) fn between<R>(ui: &mut Ui, sides: Rangef, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let height = ui.available_rect_before_wrap().y_range();
    let place = Rect::from_x_y_ranges(sides, height);
    ui.scope_builder(UiBuilder::new().max_rect(place), contents)
        .inner
}

/// Draws in the column of a task's page.
pub fn task_column<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let place = ui.available_rect_before_wrap().x_range();
    let column = column(place.span(), place);
    between(ui, column, contents)
}
