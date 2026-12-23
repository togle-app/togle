//! The page of one task on a computer: its name, the conversation that works
//! on it and the reply box. They stand in a readable column in the middle of
//! the pane. The whole pane scrolls them, and its width sets their sizes.
mod bar;
#[cfg(feature = "window")]
mod entry;
mod intro;
mod toolbar;
#[cfg(feature = "window")]
use super::markdown::Prose;
use crate::theme::Palette;
pub(super) use bar::underline;
pub use bar::{BarLead, PageBar};
use egui::{Color32, Id, Rangef, Rect, ScrollArea, Stroke, Ui, UiBuilder};
#[cfg(feature = "window")]
pub use entry::{EntryIntro, entry_text};
pub use intro::TaskIntro;
pub use toolbar::{TaskPager, TaskToolbar, ToolbarEvent};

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

/// The lines of the toolbar are lighter than those of the window.
fn rule(colors: &Palette) -> Stroke {
    Stroke::new(1_f32, colors.surface.lerp_to_gamma(colors.line, 0.74))
}

/// The column in `place`, which is all of a pane this wide or a part of it.
fn column(pane: f32, place: Rangef) -> Rangef {
    let sides = (pane * 0.11).clamp(34., 116.);
    let width = (place.span() - sides).clamp(1., 740.);
    let left = place.center() - width / 2.;
    Rangef::new(left, left + width)
}

/// Where the words of a page stand in `place`: a little inside the reply box.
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

/// The page of a task that no agent works on.
pub fn task_details<R>(ui: &mut Ui, id: Id, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let place = ui.available_rect_before_wrap().x_range();
    let words = words(place.span(), place);
    let output = ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            between(ui, words, |ui| {
                ui.add_space(TaskPage::of(place.span()).above(place.span()));
                let inner = contents(ui);
                ui.add_space(20.);
                inner
            })
        });
    keep_scroll(ui, id, output.state.offset.y);
    output.inner
}

fn scrolled() -> Id {
    Id::new("task-page-scrolled")
}

/// Whether the name of the task is out of sight on its page.
#[derive(Clone, Copy, Default)]
struct Scrolled {
    page: Option<Id>,
    away: bool,
    /// When the page last agreed with `away`.
    at: f64,
}

/// How long the page has to stay moved.
const STAYS: f64 = 0.25;

/// The toolbar shows the name of the task once the page has moved it away. A
/// turn that begins or ends moves the page back and forth, and the bar waits
/// until that is over. Another page counts at once.
pub(super) fn keep_scroll(ui: &Ui, page: Id, offset: f32) {
    let away = offset > 56.;
    let now = ui.input(|input| input.time);
    let again = ui.data_mut(|data| {
        let kept = data.get_temp_mut_or_default::<Scrolled>(scrolled());
        let left = STAYS - (now - kept.at);
        let waits = kept.page == Some(page) && kept.away != away && left > 0.;
        if waits {
            return Some(left);
        }
        let changed = kept.away != away;
        *kept = Scrolled {
            page: Some(page),
            away,
            at: now,
        };
        changed.then_some(0.)
    });
    if let Some(left) = again {
        let left = std::time::Duration::from_secs_f64(left);
        ui.ctx().request_repaint_after(left);
    }
}

fn title_away(ui: &Ui) -> bool {
    let kept = ui.data(|data| data.get_temp::<Scrolled>(scrolled()));
    kept.is_some_and(|kept| kept.away)
}
