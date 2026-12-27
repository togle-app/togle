//! The system's Back on a phone. It presses the arrow back that the page
//! shows, so a page with an arrow needs no rule of its own. The platform hands
//! it over as the browser's Back key.
use super::Density;
use crate::view::under_dialog;
use egui::{Context, Event, Key, Modifiers, Popup, RawInput, Response, Ui, response::Flags};

/// Adds a press on the system's Back to what the phone reports.
pub fn press_back(ctx: &Context, input: &mut RawInput) {
    // An open sheet or menu closes the way it does with Escape.
    let covered = Popup::is_any_open(ctx) || under_dialog(ctx);
    let key = if covered {
        Key::Escape
    } else {
        Key::BrowserBack
    };
    for pressed in [true, false] {
        input.events.push(Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    }
}

/// Takes the system's Back, if it arrived and nothing else wanted it.
pub fn take_back(ctx: &Context) -> bool {
    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::BrowserBack))
}

/// An arrow back on a phone counts as pressed when the system's Back arrives.
/// One that has to wait takes it as well, because its page stays open.
pub fn arrow_back(ui: &Ui, density: Density, mut arrow: Response) -> Response {
    if density == Density::Touch && take_back(ui.ctx()) && ui.is_enabled() {
        arrow.flags.insert(Flags::FAKE_PRIMARY_CLICKED);
    }
    arrow
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        theme,
        ui::{dialog, page::Page},
        view::{pass_begins, pass_is_whole},
    };
    use egui::{Id, vec2};

    struct Screen {
        ctx: Context,
        /// Which pages and sheets are open.
        page: bool,
        sheet: bool,
        saving: bool,
        /// A press that no page wanted.
        left: bool,
    }

    impl Screen {
        fn draw(&mut self, back: bool) {
            let mut input = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Default::default(),
                    vec2(390., 700.),
                )),
                ..Default::default()
            };
            if back {
                press_back(&self.ctx, &mut input);
            }
            let ctx = self.ctx.clone();
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if self.page {
                        let page = Page {
                            density: Density::Touch,
                            id: Id::new("page"),
                            back: "Back to the list",
                            locked: self.saving,
                            busy: self.saving,
                        };
                        if page.show(ui, |_| ()).0 {
                            self.page = false;
                        }
                    }
                });
                if self.sheet {
                    let id = Id::new("sheet");
                    let sheet = dialog(ctx, id, Density::Touch, |ui| {
                        ui.label("Which one?");
                    });
                    if sheet.should_close() {
                        self.sheet = false;
                    }
                }
                self.left |= take_back(ctx);
            });
        }

        fn back(&mut self) {
            self.draw(true);
            self.draw(false);
        }
    }

    #[test]
    fn back_closes_the_sheet_then_the_page_and_then_leaves() {
        let ctx = Context::default();
        theme::apply(&ctx);
        let mut screen = Screen {
            ctx,
            page: true,
            sheet: true,
            saving: false,
            left: false,
        };
        for _ in 0..3 {
            screen.draw(false);
        }
        screen.back();
        assert!((screen.page, screen.sheet, screen.left) == (true, false, false));
        screen.saving = true;
        screen.back();
        assert!((screen.page, screen.left) == (true, false));
        screen.saving = false;
        screen.back();
        assert!((screen.page, screen.left) == (false, false));
        screen.back();
        assert!(screen.left);
    }

    /// The frame before failed, so egui knows of no sheet anymore. The press
    /// is still not one for the page below it.
    #[test]
    fn back_right_after_a_failed_frame_leaves_no_page_below_a_sheet() {
        let ctx = Context::default();
        theme::apply(&ctx);
        let mut screen = Screen {
            ctx,
            page: true,
            sheet: true,
            saving: false,
            left: false,
        };
        for _ in 0..3 {
            screen.draw(false);
        }
        pass_begins(&screen.ctx);
        let _ = screen.ctx.run(RawInput::default(), |_| {});
        screen.back();
        assert!((screen.page, screen.left) == (true, false));
        pass_is_whole(&screen.ctx);
        screen.back();
        assert!((screen.page, screen.sheet, screen.left) == (true, false, false));
        screen.back();
        assert!((screen.page, screen.left) == (false, false));
    }

    #[test]
    fn the_desktop_keeps_its_back_key() {
        let ctx = Context::default();
        theme::apply(&ctx);
        let shown = |density| {
            let mut input = RawInput::default();
            press_back(&ctx, &mut input);
            let mut seen = (false, false);
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let arrow = ui.button("Back to agents");
                    let arrow = arrow_back(ui, density, arrow);
                    seen.0 |= arrow.clicked();
                });
                seen.1 |= take_back(ctx);
            });
            seen
        };
        assert_eq!(shown(Density::Touch), (true, false));
        assert_eq!(shown(Density::Desktop), (false, true));
    }
}
