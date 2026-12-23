//! A list on a computer with its details beside it. All, Suggested and
//! Scheduled share one place, one width and one header, so nothing moves when
//! someone goes from one to another. Each keeps its own place in its rows.
use super::{Density, controls::group_heading, paragraph, task_row::PAD};
use crate::theme::palette;
use egui::{
    CentralPanel, Context, FontId, Frame, Id, LayerId, Margin, Rangef, Rect, ScrollArea, SidePanel,
    Stroke, Ui, UiBuilder, vec2,
};
use std::hash::Hash;

mod header;
mod row;
#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests;
pub(super) use header::BESIDE;
pub use header::{ListHead, ListHeader, ListSearch, list_button, list_title};
pub use row::{ListRow, RowAction, ShownRow, Sign};

/// The rows reach this close to the edge of the list.
const EDGE: f32 = 9.;
/// The space over the name of the list.
pub(super) const ABOVE: f32 = 16.;
/// From the edge of a list to its name.
pub(super) const INSET: f32 = EDGE + header::SIDE as f32;
/// How wide the list of Inbox and the one of Meetings can be.
const WIDE: Rangef = Rangef {
    min: 292.,
    max: 340.,
};

/// What Inbox and Meetings give their list of a page this wide.
pub(super) fn wide_list(page: f32) -> f32 {
    WIDE.clamp((page * 0.3).round())
}

/// The places of a list and its details. A narrow window has room for one.
pub struct ListPane {
    name: &'static str,
    width: Rangef,
    /// Until someone moves the divider.
    first: f32,
    margin: Margin,
    split: bool,
    /// Someone opened something, so a narrow window shows the details.
    reads: bool,
    edge: Option<Rect>,
}

impl ListPane {
    /// The list of Tasks.
    pub fn tasks(ctx: &Context, reads: bool) -> Self {
        let width = Rangef::new(256., 370.);
        Self {
            name: "tasks-feed",
            width,
            first: width.min,
            margin: Margin {
                left: EDGE as i8,
                right: EDGE as i8,
                top: ABOVE as i8,
                bottom: 0,
            },
            split: ctx.content_rect().width() > 760. && ctx.available_rect().width() >= 590.,
            reads,
            edge: None,
        }
    }

    /// The list of Inbox. It has one divider with the list of Meetings.
    pub fn inbox(ctx: &Context, reads: bool) -> Self {
        let page = ctx.available_rect().width();
        Self {
            name: "wide-list",
            width: WIDE,
            first: wide_list(page),
            split: page > 645.,
            ..Self::tasks(ctx, reads)
        }
    }

    /// The list of Meetings. It fills its pane up to the edges.
    pub fn meetings(ctx: &Context, reads: bool) -> Self {
        Self {
            margin: Margin::ZERO,
            split: super::meetings::agenda_width(ctx.available_rect().width()).is_some(),
            ..Self::inbox(ctx, reads)
        }
    }

    /// The details take the place of the list, so they need a way back.
    pub fn alone(&self) -> bool {
        !self.split
    }

    pub fn list<R>(&mut self, ctx: &Context, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        let frame = Frame::NONE
            .fill(palette(&ctx.style().visuals).surface)
            .inner_margin(self.margin);
        if !self.split {
            let page = CentralPanel::default().frame(frame);
            return (!self.reads).then(|| page.show(ctx, add).inner);
        }
        let shown = SidePanel::left(self.name)
            .default_width(self.first)
            .width_range(self.width)
            .show_separator_line(false)
            .frame(frame)
            .show(ctx, |ui| {
                // A list keeps its width, however narrow its rows are.
                ui.take_available_width();
                add(ui)
            });
        self.edge = Some(shown.response.rect);
        Some(shown.inner)
    }

    /// The details reach every edge of their pane. Draw them after the list.
    pub fn details<R>(self, ctx: &Context, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        if !self.split && !self.reads {
            return None;
        }
        let colors = palette(&ctx.style().visuals);
        let page = CentralPanel::default().frame(Frame::NONE.fill(colors.surface));
        let inner = page.show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            add(ui)
        });
        if let Some(edge) = self.edge {
            divider(ctx, edge);
        }
        Some(inner.inner)
    }
}

/// The line that a pointer can move, with its handle. It stands over both
/// panes and under every menu.
fn divider(ctx: &Context, list: Rect) {
    let colors = palette(&ctx.style().visuals);
    let painter = ctx.layer_painter(LayerId::background());
    let line = Stroke::new(1_f32, colors.line);
    painter.vline(list.right() - 0.5, list.y_range(), line);
    let handle = Rect::from_center_size(list.right_center(), vec2(4., 36.));
    painter.rect_filled(handle, 2, colors.muted.gamma_multiply(0.55));
}

/// The rows under the header. Every `tab` keeps how far someone scrolled.
pub fn list_rows<R>(ui: &mut Ui, tab: impl Hash, add: impl FnOnce(&mut Ui) -> R) -> R {
    ScrollArea::vertical()
        .id_salt(("list-rows", tab))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let inner = add(ui);
            ui.add_space(16.);
            inner
        })
        .inner
}

/// Rows on a page. They reach out on both sides by the space that each has
/// inside, so their signs stand in line with the text around them.
pub fn page_rows<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let place = ui.available_rect_before_wrap();
    let clip = ui.clip_rect();
    let room = (place.left() - clip.left()).min(clip.right() - place.right());
    let wide = place.expand2(vec2(PAD.min(room.max(0.)), 0.));
    let mut rows = ui.new_child(UiBuilder::new().max_rect(wide));
    rows.spacing_mut().item_spacing.y = 2.;
    let inner = add(&mut rows);
    ui.advance_cursor_after_rect(rows.min_rect().intersect(place));
    inner
}

/// The name of some rows. A press folds them. Returns whether they show.
pub fn list_group(ui: &mut Ui, name: &str, count: (usize, &str), open: &mut bool) -> bool {
    if group_heading(ui, Density::Desktop, name, count, *open).clicked() {
        *open = !*open;
    }
    *open
}

/// The groups that someone folded. While a list has a filter it keeps others,
/// and they start open, so no match hides.
#[derive(Debug, Default)]
pub struct ListFolds {
    closed: Vec<&'static str>,
    filter: Option<Id>,
    hidden: Vec<&'static str>,
}

impl ListFolds {
    /// Draws the name of a group. Returns whether its rows show.
    pub fn group(
        &mut self,
        ui: &mut Ui,
        name: &'static str,
        count: (usize, &str),
        filter: Option<Id>,
    ) -> bool {
        if self.filter != filter {
            self.filter = filter;
            self.hidden.clear();
        }
        let closed = match filter {
            Some(_) => &mut self.hidden,
            None => &mut self.closed,
        };
        let mut open = !closed.contains(&name);
        let before = open;
        list_group(ui, name, count, &mut open);
        if open != before {
            closed.retain(|closed| *closed != name);
            if before {
                closed.push(name);
            }
        }
        open
    }
}

/// Why there are no rows. It stands where their words would.
pub fn list_note(ui: &mut Ui, text: &str) {
    ui.add_space(7.);
    let mut place = ui.available_rect_before_wrap();
    place = place.shrink2(vec2(PAD, 0.));
    ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
        let ink = palette(ui.visuals()).muted;
        paragraph(ui, text, FontId::proportional(13.), ink, 19.5);
    });
}
