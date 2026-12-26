//! Updates: the version of the host, and what a newer one waits for.
use super::{Launcher, show};
use eframe::egui::Context;
use togle_native_terminal::pages::settings::{Block, Part, Word};

impl Launcher {
    pub(super) fn show_updates(&mut self, ctx: &Context) -> bool {
        let update = &mut self.host_update;
        update.refresh(ctx, &mut self.client);
        let safe = self.client.supports_session_safe_updates();
        let page = vec![
            Block::new("Software updates")
                .lines(update.lines(safe, |step| step))
                .into(),
            Part::Small(vec![Word::Plain(
                "A new version waits here until the terminals that still use the old one are closed.".into(),
            )]),
        ];
        let (pressed, close) = show(ctx, &mut self.settings.place, page);
        for step in pressed {
            self.host_update.act(ctx, &mut self.client, step);
        }
        close
    }
}
