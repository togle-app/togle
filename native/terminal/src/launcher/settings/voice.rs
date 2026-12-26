//! Voice: the microphone, the language and the words that Togle knows.
use super::{Launcher, show};
use eframe::egui::Context;
use togle_native_terminal::pages::settings::Part;

impl Launcher {
    pub(super) fn show_voice_settings(&mut self, ctx: &Context) -> bool {
        let place = &mut self.settings.place;
        match &mut self.voice {
            Some(voice) => voice.settings(ctx, |page| show(ctx, place, page)),
            None => {
                let words = "Voice typing could not start on this computer.";
                show::<()>(ctx, place, vec![Part::About(words.into())]).1
            }
        }
    }
}
