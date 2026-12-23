//! The same picker is used on desktop and touch. Listing models never sends
//! a prompt. A change requires a deliberate tap against the displayed version.
use crate::ui::{
    Density, Icon,
    page::{self, ButtonStyle, Card, Field, Item, Page, Words, button},
};
use egui::Ui;
use std::time::{Duration, Instant};
use togle_session::models::{ModelCommand as Request, ModelView};

#[derive(Default)]
pub struct Models {
    available: bool,
    open: bool,
    filter: String,
    view: Option<ModelView>,
    problem: Option<String>,
    queued: Option<Request>,
    loading: Option<Request>,
    poll: Option<Instant>,
}

impl Models {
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

    pub fn writing(&self) -> bool {
        matches!(self.loading, Some(Request::Choose { .. }))
            || matches!(self.queued, Some(Request::Choose { .. }))
    }

    pub fn interrupt(&mut self) {
        *self = Self {
            available: self.available,
            ..Self::default()
        };
    }

    pub fn open(&mut self) -> bool {
        if !self.available || self.writing() {
            return false;
        }
        self.interrupt();
        self.open = true;
        self.queue(Request::List { refresh: false });
        true
    }

    fn queue(&mut self, request: Request) {
        self.poll = None;
        self.problem = None;
        self.queued = Some(request);
    }

    pub fn take_request(&mut self) -> Option<Request> {
        if !self.open || self.loading.is_some() {
            return None;
        }
        if self.poll.is_some_and(|at| at <= Instant::now()) {
            self.queue(Request::List { refresh: false });
        }
        let request = self.queued.take()?;
        self.loading = Some(request.clone());
        Some(request)
    }

    pub fn receive(&mut self, view: ModelView) {
        let Some(request) = self.loading.take() else {
            return;
        };
        if matches!(request, Request::Choose { .. }) {
            self.interrupt();
            return;
        }
        self.poll = view
            .loading
            .then(|| Instant::now() + Duration::from_millis(600));
        if view.rows.len() <= 7 {
            self.filter.clear();
        }
        self.view = Some(view);
    }

    pub fn failed(&mut self, problem: String) {
        self.loading = None;
        self.queued = None;
        self.poll = None;
        self.view = None;
        self.problem = Some(problem);
    }

    fn choose(&mut self, id: Option<String>) {
        let Some(view) = &self.view else {
            return;
        };
        if view.selected == id {
            self.interrupt();
        } else {
            self.queue(Request::Choose {
                at: view.at.clone(),
                id,
            });
        }
    }

    pub fn show(&mut self, ui: &mut Ui, density: Density, host: &str) {
        if let Some(at) = self.poll {
            ui.ctx()
                .request_repaint_after(at.saturating_duration_since(Instant::now()));
        }
        let busy = self.loading.is_some() || self.queued.is_some();
        let page = Page {
            density,
            id: ui.id().with(("geni-models", host)),
            back: "Back to Ask Geni",
            locked: self.writing(),
            busy: busy || self.poll.is_some(),
        };
        let (back, step) = page.show(ui, |ui| self.contents(ui, density, host));
        if back {
            self.interrupt();
            return;
        }
        match step {
            Some(Step::Choose(id)) => self.choose(id),
            Some(Step::Again) => self.queue(Request::List { refresh: true }),
            None => {}
        }
    }

    fn contents(&mut self, ui: &mut Ui, density: Density, host: &str) -> Option<Step> {
        page::heading(ui, density, "Chat model", None);
        if let Some(problem) = &self.problem {
            Words::Problem.show(ui, density, problem);
            let again = button(ui, density, "Try again", ButtonStyle::Secondary, true);
            return again.clicked().then_some(Step::Again);
        }
        let Some(view) = &self.view else {
            Words::Note.show(ui, density, WAIT);
            return None;
        };
        let connection = &view.automatic;
        let about =
            format!("Chat and planning on {host} · {connection}. Other agents keep their models.");
        Words::Note.show(ui, density, about);
        let enabled = !self.writing();
        let search = view.rows.len() > 7;
        let list = List {
            density,
            view,
            filter: self.filter.trim().to_lowercase(),
            enabled,
        };
        // The phone has its search above the card, the desktop below the
        // first row.
        match density {
            Density::Touch => {
                if search {
                    find(ui, density, &mut self.filter);
                }
                Card::Plain.show(ui, density, |ui| list.automatic(ui).or(list.rows(ui)))
            }
            Density::Desktop => {
                let automatic = list.automatic(ui);
                if search {
                    find(ui, density, &mut self.filter);
                }
                automatic.or(list.rows(ui))
            }
        }
        .map(Step::Choose)
    }
}

const WAIT: &str = "Loading available models…";

/// What a press on this page asks for.
enum Step {
    /// A model, or none to follow the connection.
    Choose(Option<String>),
    Again,
}

fn find(ui: &mut Ui, density: Density, filter: &mut String) {
    let label = "Find a model";
    // The phone shows the words above the field.
    let hint = match density {
        Density::Desktop => label,
        Density::Touch => "",
    };
    Field::search(label, hint).show(ui, density, filter);
}

struct List<'a> {
    density: Density,
    view: &'a ModelView,
    filter: String,
    enabled: bool,
}

impl List<'_> {
    fn row(&self, ui: &mut Ui, (title, detail): (&str, &str), chosen: bool, divided: bool) -> bool {
        let row = Item::new(title, detail);
        let row = match self.density {
            Density::Desktop if chosen => row.icon(Icon::Check),
            Density::Desktop => row.icon(Icon::Sparkle),
            Density::Touch => row.check(chosen).divided(divided),
        };
        row.show(ui, self.density, self.enabled).clicked()
    }

    fn automatic(&self, ui: &mut Ui) -> Option<Option<String>> {
        let words = ("Automatic", "Follow the connection default");
        let chosen = self.view.selected.is_none();
        self.row(ui, words, chosen, false).then_some(None)
    }

    fn rows(&self, ui: &mut Ui) -> Option<Option<String>> {
        if let Some(problem) = &self.view.problem {
            Words::Problem.show(ui, self.density, problem);
            return None;
        }
        if self.view.loading {
            Words::Note.show(ui, self.density, WAIT);
            return None;
        }
        let mut chosen = None;
        let mut found = false;
        for model in &self.view.rows {
            let words = format!("{} {}", model.label, model.id).to_lowercase();
            if !words.contains(&self.filter) {
                continue;
            }
            found = true;
            let detail = if model.label == model.id {
                "Chat and planning".to_owned()
            } else {
                format!("{} · Chat and planning", model.id)
            };
            let on = self.view.selected.as_ref() == Some(&model.id);
            let row = ui.push_id(&model.id, |ui| {
                self.row(ui, (&model.label, &detail), on, true)
            });
            if row.inner {
                chosen = Some(Some(model.id.clone()));
            }
        }
        if !found {
            Words::Note.show(ui, self.density, "No matching models.");
        }
        chosen
    }
}

#[cfg(test)]
mod tests;
