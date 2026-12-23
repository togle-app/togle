//! One editor shared by desktop and phone. The host owns the revision.
//! Refreshes never turn a retained draft into a write.
use super::AssistantSettings;
use togle_session::memory::{Area, Command, Preference, View};

mod commands;
mod render;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct Memory {
    available: bool,
    open: bool,
    view: Option<View>,
    edit: Option<Edit>,
    queued: Option<Command>,
    flight: Option<Flight>,
    problem: Option<String>,
    confirm_reset: bool,
    confirm_discard: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flight {
    Read,
    Save,
    Change,
    Review,
}

struct Edit {
    original: Option<Preference>,
    area: Area,
    text: String,
    id: egui::Id,
}

impl Edit {
    fn new(original: Option<Preference>, initial: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        // A new id also drops undo history from a previous account or note.
        let id = egui::Id::new((
            "teach",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        ));
        Self {
            area: original
                .as_ref()
                .map_or_else(|| Area::suggest(initial, Area::Agents), |p| p.area),
            text: original
                .as_ref()
                .map_or_else(|| initial.to_owned(), |p| p.text.clone()),
            original,
            id,
        }
    }
    fn dirty(&self) -> bool {
        self.original.as_ref().map_or_else(
            || !self.text.is_empty(),
            |n| self.text != n.text || self.area != n.area,
        )
    }
    fn latest<'a>(&self, view: &'a View) -> Option<&'a Preference> {
        let old = self.original.as_ref()?;
        view.notes.iter().find(|n| n.id == old.id)
    }
    fn update(&self, view: &View) -> Option<Command> {
        let text = self.text.trim();
        if self.latest(view) != self.original.as_ref()
            || text.is_empty()
            || text.encode_utf16().count() > togle_session::memory::NOTE_LIMIT
        {
            return None;
        }
        Some(Command::Preference {
            at: view.at.clone(),
            id: self.original.as_ref().map(|n| n.id.clone()),
            area: self.area,
            text: text.into(),
        })
    }
}

impl Memory {
    pub fn configure(&mut self, available: bool) {
        if !available {
            *self = Self::default();
        }
        self.available = available;
    }

    pub fn available(&self) -> bool {
        self.available
    }
    pub fn shown(&self) -> bool {
        self.open
    }
    pub fn dirty(&self) -> bool {
        self.edit.as_ref().is_some_and(Edit::dirty)
            || matches!(self.flight, Some(Flight::Save | Flight::Change))
            || self.queued.as_ref().is_some_and(|c| c.revision().is_some())
    }

    pub(super) fn open(&mut self, initial: Option<&str>) {
        if !self.available || self.open {
            return;
        }
        self.open = true;
        self.edit = initial.map(|text| Edit::new(None, text));
        self.refresh();
    }

    fn refresh(&mut self) {
        self.problem = None;
        self.confirm_reset = false;
        self.confirm_discard = false;
        self.queued = Some(Command::Open);
    }

    pub(super) fn suspend(&mut self) {
        if !self.open {
            return;
        }
        self.view = None;
        self.flight = None;
        self.refresh();
    }

    /// Closes the page. An edit is lost.
    pub(super) fn close(&mut self) {
        *self = Self {
            available: self.available,
            ..Self::default()
        };
    }

    fn back(&mut self) {
        if self.flight.is_some() || self.queued.is_some() {
            return;
        }
        if self.edit.as_ref().is_some_and(Edit::dirty) && !self.confirm_discard {
            self.confirm_discard = true;
            return;
        }
        self.confirm_discard = false;
        if self.edit.take().is_none() {
            self.close();
        } else if self.view.is_some() {
            self.problem = None;
        }
    }

    pub fn take_request(&mut self) -> Option<Command> {
        if !self.open || self.flight.is_some() {
            return None;
        }
        let command = self.queued.take()?;
        self.problem = None;
        self.flight = Some(match command {
            Command::Open => Flight::Read,
            Command::ReviewSkill { .. } => Flight::Review,
            Command::Preference { .. } => Flight::Save,
            _ => Flight::Change,
        });
        Some(command)
    }

    pub fn receive(&mut self, mut view: View) {
        let Some(flight) = self.flight.take() else {
            return;
        };
        if flight != Flight::Review {
            view.suggestion = None;
        }
        if flight == Flight::Save {
            self.edit = None;
        }
        self.problem = None;
        self.confirm_discard = false;
        self.confirm_reset = false;
        self.view = Some(view);
    }

    pub(super) fn open_suggestion(&mut self, skills: &mut super::Skills) -> bool {
        let Some(draft) = self.view.as_mut().and_then(|v| v.suggestion.take()) else {
            return false;
        };
        if !skills.review(draft) {
            self.problem =
                Some("Finish the current skill edit before reviewing this suggestion.".into());
            return false;
        }
        self.back();
        true
    }

    pub fn failed(&mut self, message: String) {
        if self.flight.take().is_some() {
            self.problem = Some(message);
            self.confirm_reset = false;
        }
    }
}
