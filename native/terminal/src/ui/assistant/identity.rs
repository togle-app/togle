//! The editor is tied to the displayed assistant account on either device.
//! A refresh can update an idle field. It cannot approve or replay an edit.
use crate::ui::{Density, ToolbarIcon};
use egui::Ui;
use togle_session::assistant::{self, DEFAULT_NAME, Identity, Rename};

mod page;
pub use page::{SettingsHost, SettingsLink};

#[derive(Default)]
pub struct AssistantSettings {
    pub memory: super::memory::Memory,
    saved: Option<Identity>,
    edit: Option<Edit>,
    rename: Option<Rename>,
    saving: bool,
    problem: Option<String>,
}

struct Edit {
    original: Identity,
    text: String,
}

impl From<Identity> for Edit {
    fn from(original: Identity) -> Self {
        Self {
            text: original.name.clone(),
            original,
        }
    }
}

impl AssistantSettings {
    pub fn name(&self) -> &str {
        self.saved
            .as_ref()
            .map_or(DEFAULT_NAME, |saved| &saved.name)
    }

    pub fn available(&self) -> bool {
        self.saved.is_some()
    }
    pub fn shown(&self) -> bool {
        self.edit.is_some() || self.memory.shown()
    }

    pub fn dirty(&self) -> bool {
        self.memory.dirty()
            || self.saving
            || self
                .edit
                .as_ref()
                .is_some_and(|edit| edit.text != edit.original.name)
    }

    /// Callers reset this editor before switching account, device or grant.
    pub fn refresh(&mut self, latest: Option<Identity>) {
        if latest.is_none() {
            *self = Self::default();
            return;
        }
        if self.edit.is_some() && !self.dirty() {
            self.edit = latest.clone().map(Edit::from);
        }
        self.saved = latest;
    }

    pub fn open(&mut self) -> bool {
        let Some(saved) = &self.saved else {
            return false;
        };
        if !self.shown() {
            self.edit = Some(saved.clone().into());
            self.problem = None;
        }
        true
    }

    /// Closes the page. An edit of the name or a preference is lost.
    pub fn close(&mut self) {
        self.edit = None;
        self.problem = None;
        self.memory.close();
    }

    pub fn suspend(&mut self) {
        self.memory.suspend();
        if self.saving {
            self.failed("Check the saved name before trying again.".into());
        }
    }

    pub fn failed(&mut self, message: String) {
        self.problem = Some(message);
        self.rename = None;
        self.saving = false;
    }

    pub fn saved(&mut self, saved: Identity) {
        // The page stays open and shows the name that was saved.
        self.edit = self.edit.is_some().then(|| Edit::from(saved.clone()));
        self.saved = Some(saved);
        self.rename = None;
        self.saving = false;
        self.problem = None;
    }

    pub fn receive_memory(
        &mut self,
        view: togle_session::memory::View,
        skills: &mut super::Skills,
    ) {
        self.memory.receive(view);
        if !self.dirty() && self.memory.open_suggestion(skills) {
            self.edit = None;
            self.problem = None;
        }
    }

    pub fn button(&mut self, ui: &mut Ui, density: Density, enabled: bool) -> bool {
        self.saved.is_some()
            && ui
                .add_enabled_ui(enabled, |ui| {
                    ToolbarIcon::Settings.show(ui, density, false, "Assistant settings")
                })
                .inner
                .clicked()
            && self.open()
    }

    fn change(&self) -> Option<Rename> {
        let edit = self.edit.as_ref()?;
        let name = edit.text.trim();
        if self.saving
            || &edit.original != self.saved.as_ref()?
            || name == edit.original.name
            || !assistant::valid(name)
        {
            return None;
        }
        Some(Rename {
            at: edit.original.at.clone(),
            name: name.to_owned(),
        })
    }

    /// The reviewed name, once. It waits here while the connection is busy.
    pub fn take_rename(&mut self) -> Option<Rename> {
        self.rename.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn identity(name: &str) -> Identity {
        Identity {
            name: name.into(),
            at: format!("revision-{name}"),
        }
    }
    #[test]
    fn stale_edits_are_kept_but_cannot_overwrite_a_new_name() {
        let mut settings = AssistantSettings::default();
        assert!(!settings.open());
        settings.refresh(Some(identity("Geni")));
        assert!(settings.open());
        settings.edit.as_mut().unwrap().text = " Éva ".into();
        assert_eq!(settings.change().unwrap().name, "Éva");
        settings.refresh(Some(identity("Nora")));
        assert_eq!(settings.name(), "Nora");
        assert!(settings.dirty() && settings.change().is_none());
        assert_eq!(settings.edit.as_ref().unwrap().text, " Éva ");
        settings.refresh(None);
        assert!(!settings.shown() && !settings.dirty());
    }
}
