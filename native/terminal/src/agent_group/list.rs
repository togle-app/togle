//! The menu of a row in a list. A right click opens it, and so does Shift+F10
//! on the row with the keyboard.
use eframe::egui::{self, Ui};
use togle_native_terminal::ui::show_menu;

pub(crate) fn actions(button: &egui::Response, menu: impl FnOnce(&mut Ui)) {
    let id = egui::Popup::default_response_id(button);
    let ctx = &button.ctx;
    // Use the modifiers carried by the key press. Shift may have been
    // released before this frame processed the F10 event.
    if button.has_focus()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10))
    {
        egui::Popup::open_id(ctx, id);
    }
    let mut popup = egui::Popup::context_menu(button);
    if !button.secondary_clicked() && egui::Popup::position_of_id(ctx, id).is_none() {
        popup = popup.anchor(button.rect);
    }
    show_menu(popup, button, menu);
    #[cfg(feature = "terminal-accessibility")]
    ctx.accesskit_node_builder(button.id, |node| {
        node.set_description("Press Shift+F10 for more actions.")
    });
}
