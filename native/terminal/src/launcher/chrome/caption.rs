//! What Windows leaves to a window that draws its own frame: moving it by the
//! title bar, its three buttons, and its size by the edges.
use eframe::egui::{
    Area, Context, CursorIcon, Event, Id, Order, PointerButton, Pos2, RawInput, Rect,
    ResizeDirection, Sense, Ui, ViewportCommand, ViewportId, vec2,
};
use togle_native_terminal::{
    pages::frame::{Controls, FrameAction, bar_height, controls_above},
    view::{self, Seen},
};

/// So near to an edge a press changes the size of the window.
const EDGE: f32 = 5.;

/// Takes a press at the edge of the window out of the input. What lies there
/// never hears of it.
pub(in crate::launcher) fn take_edge(input: &mut RawInput) -> Option<ResizeDirection> {
    let full = input.viewport().maximized.unwrap_or_default();
    if full || input.viewport_id != ViewportId::ROOT {
        return None;
    }
    let window = input.screen_rect?;
    let mut taken = None;
    input.events.retain(|event| {
        let Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            ..
        } = event
        else {
            return true;
        };
        let edge = edge_at(window, *pos);
        if let Some((direction, _)) = edge {
            taken = Some(direction);
        }
        edge.is_none()
    });
    taken
}

/// Shows what a press at the edge would do. It comes last in a frame, so the
/// controls there don't change the pointer again.
pub(in crate::launcher) fn edge_cursor(ctx: &Context) {
    let pointer = ctx.input(|input| {
        let full = input.viewport().maximized.unwrap_or_default();
        let held = input.pointer.any_down();
        input.pointer.hover_pos().filter(|_| !full && !held)
    });
    let edge = pointer.and_then(|pointer| edge_at(ctx.content_rect(), pointer));
    if let Some((_, cursor)) = edge {
        ctx.set_cursor_icon(cursor);
    }
}

fn edge_at(window: Rect, pointer: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    if !window.contains(pointer) {
        return None;
    }
    let left = pointer.x < window.left() + EDGE;
    let right = pointer.x > window.right() - EDGE;
    let top = pointer.y < window.top() + EDGE;
    let bottom = pointer.y > window.bottom() - EDGE;
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (true, _, _, _) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (_, true, _, _) => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (ResizeDirection::North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (ResizeDirection::South, CursorIcon::ResizeVertical),
        _ => return None,
    })
}

/// What is free of the title bar moves the window. A double click there makes
/// it fill the screen, or takes it back to its size.
pub(super) fn handle(ui: &Ui, bar: Rect, seen: &Seen<FrameAction>, state: Option<Controls>) {
    let full = state.is_some_and(|state| state.full);
    let end = seen
        .place("controls")
        .map_or(bar.right(), |place| place.left());
    let tools = seen.place("tools");
    let (left, right) = tools.map_or((end, end), |tools| (tools.left(), tools.right()));
    for (part, from, to) in [("left", bar.left(), left), ("right", right, end)] {
        if to <= from {
            continue;
        }
        let place = Rect::from_x_y_ranges(from..=to, bar.y_range());
        let sense = Sense::click_and_drag().difference(Sense::focusable_noninteractive());
        let free = ui.interact(place, ui.id().with(("window-drag", part)), sense);
        if free.double_clicked_by(PointerButton::Primary) {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!full));
        } else if free.drag_started_by(PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }
}

/// A dialog lies over the title bar too. The window still moves and closes
/// while one is open.
pub(super) fn above_dialog(ctx: &Context, state: Option<Controls>) -> Vec<FrameAction> {
    let open = ctx.memory(|memory| memory.top_modal_layer().is_some());
    let Some(state) = state.filter(|_| open) else {
        return Vec::new();
    };
    let window = ctx.content_rect();
    let size = vec2(window.width(), bar_height(window.height()));
    let bar = Rect::from_min_size(window.min, size);
    let area = Area::new(Id::new("caption-above-dialog"))
        .order(Order::Tooltip)
        .fixed_pos(bar.min)
        .constrain(false)
        .movable(false);
    let shown = area.show(ctx, |ui| {
        ui.set_clip_rect(bar);
        let buttons = controls_above(view::colors(ui), state, window.size());
        let seen = view::show(ui, bar, buttons);
        ui.advance_cursor_after_rect(bar);
        handle(ui, bar, &seen, Some(state));
        seen.actions
    });
    shown.inner
}

/// Does what a button of the window is for. Returns whether it was one.
pub(super) fn press(ctx: &Context, action: FrameAction, state: Option<Controls>) -> bool {
    let full = state.is_some_and(|state| state.full);
    ctx.send_viewport_cmd(match action {
        FrameAction::Minimize => ViewportCommand::Minimized(true),
        FrameAction::Size => ViewportCommand::Maximized(!full),
        FrameAction::Close => ViewportCommand::Close,
        _ => return false,
    });
    true
}

#[cfg(test)]
mod tests;
