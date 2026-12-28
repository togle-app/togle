//! The title bar of the window. On Windows it takes the place of the one that
//! the system draws, so it also moves the window, and an edge changes its size.
use eframe::egui::{Context, Frame, TopBottomPanel, Ui};
use togle_native_terminal::{
    pages::frame::{Bar, Controls, FrameAction, bar_height, bar_with_voice},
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
    let panel = TopBottomPanel::top("workspace-titlebar")
        .exact_height(bar_height(size.y))
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::NONE);
    let show = |ui: &mut Ui| -> Seen<FrameAction> {
        let place = ui.max_rect();
        // Windows has its own floating voice window.
        let voice = voice
            .filter(|_| !cfg!(windows))
            .and_then(crate::voice::Voice::bar);
        let seen = view::show(ui, place, bar_with_voice(p, shown, size, voice));
        #[cfg(windows)]
        caption::handle(ui, place, &seen, shown.controls);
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
