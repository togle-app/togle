//! The title bar of the window. On Windows it takes the place of the one that
//! the system draws, so it also moves the window, and an edge changes its size.
#[cfg(any(windows, target_os = "macos"))]
use eframe::egui;
use eframe::egui::{Context, Frame, TopBottomPanel, Ui};
use togle_native_terminal::{
    pages::frame::{Bar, Controls, FrameAction, bar_with_voice},
    theme,
    view::{self, Seen},
};

#[cfg(windows)]
mod caption;
#[cfg(windows)]
pub(super) use caption::{edge_cursor, take_edge};

/// What the window is called. A build for development has a name of its own.
pub(super) fn name(ctx: &Context) -> String {
    let title = ctx.input(|input| input.viewport().title.clone());
    match title.as_deref().map(str::trim) {
        None | Some("" | "Togle Native Dev") => "Togle Dev".to_owned(),
        Some(title) => title.to_owned(),
    }
}

/// The buttons of the window. Only Windows leaves them to us.
pub(super) fn controls(ctx: &Context, to_tray: bool) -> Option<Controls> {
    let full = ctx.input(|input| input.viewport().maximized.unwrap_or_default());
    cfg!(windows).then_some(Controls { full, to_tray })
}

/// Shows the title bar and returns what someone pressed in it. The buttons of
/// the window itself have done their work by then.
pub(super) fn titlebar(
    ctx: &Context,
    shown: &Bar,
    voice: Option<&crate::voice::Voice>,
) -> Vec<FrameAction> {
    let p = theme::palette(&ctx.style().visuals);
    let size = ctx.content_rect().size();
    #[cfg(target_os = "macos")]
    let (inset, height) = mac_header(ctx);
    #[cfg(not(target_os = "macos"))]
    let height = togle_native_terminal::pages::frame::bar_height(size.y);
    let panel = TopBottomPanel::top("workspace-titlebar")
        .exact_height(height)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::NONE);
    let show = |ui: &mut Ui| -> Seen<FrameAction> {
        let place = ui.max_rect();
        // Windows has its own floating voice window.
        let voice = voice
            .filter(|_| !cfg!(windows))
            .and_then(crate::voice::Voice::bar);
        #[cfg(target_os = "macos")]
        let size = egui::vec2((size.x - inset).max(0.), size.y);
        let bar = bar_with_voice(p, shown, size, voice);
        #[cfg(target_os = "macos")]
        let bar = bar
            .h(height)
            .css(|style| style.padding.left = taffy::prelude::length(inset));
        let seen = view::show(ui, place, bar);
        #[cfg(windows)]
        drag(
            ui,
            place,
            &seen,
            shown.controls.is_some_and(|state| state.full),
        );
        #[cfg(target_os = "macos")]
        if !ctx.input(|input| input.viewport().fullscreen.unwrap_or(false)) {
            let mut free = place;
            free.min.x += inset;
            let full = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
            drag(ui, free, &seen, full);
        }
        seen
    };
    #[allow(unused_mut)]
    let mut actions = panel.show(ctx, show).inner.actions;
    #[cfg(windows)]
    actions.extend(caption::above_dialog(ctx, shown.controls));
    #[cfg(windows)]
    actions.retain(|action| !caption::press(ctx, *action, shown.controls));
    actions
}

/// The native buttons use AppKit points, independent of Togle's UI zoom.
/// In full screen the system moves them into its own sliding menu bar.
#[cfg(target_os = "macos")]
fn mac_header(ctx: &Context) -> (f32, f32) {
    let zoom = ctx.zoom_factor();
    let fullscreen = ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
    let inset = if fullscreen { 0. } else { 74. / zoom };
    (inset, (40. / zoom).max(40.))
}

/// What is free of the title bar moves the window. A double click there makes
/// it fill the screen, or takes it back to its size.
#[cfg(any(windows, target_os = "macos"))]
fn drag(ui: &Ui, bar: egui::Rect, seen: &Seen<FrameAction>, full: bool) {
    use egui::{PointerButton, Rect, Sense, ViewportCommand};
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

#[cfg(all(test, target_os = "macos"))]
mod macos_tests;
