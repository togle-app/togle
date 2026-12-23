//! Only the editor receives a private preference draft. The server's
//! typed response determines which settings view may be shown.
use super::AssistantSettings;
use togle_session::geni_workspace::{
    Target,
    commands::{PreferenceRequest, preference},
};

impl AssistantSettings {
    pub fn open_requested(&mut self, target: &Target, original: &str) -> Result<(), &'static str> {
        match target {
            Target::Settings => self
                .open()
                .then_some(())
                .ok_or("Connect Ask Geni to open assistant settings."),
            Target::Preferences if self.memory.available => {
                let text = match preference(original) {
                    Some(PreferenceRequest::Teach(text)) => Some(text),
                    _ => None,
                };
                self.memory.open(text);
                Ok(())
            }
            _ => Err("Connect to a host with assistant memory to review preferences."),
        }
    }
}
