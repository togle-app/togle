//! The model for the chat with Geni, in the settings of a phone that looks
//! after a server. Reading the list never sends a prompt. A change needs a
//! press on the version that someone saw.
use super::{Button, Choice, Field, Line, Row};
use crate::view::Look;
use egui::Context;
use std::time::{Duration, Instant};
use togle_session::models::{ModelCommand as Request, ModelView};

/// The field of the search.
pub const SEARCH: &str = "Find a model";
/// More models than this get a search.
const SEARCHED: usize = 7;
/// How soon the list is read again while the computer still loads it.
const PACE: Duration = Duration::from_millis(600);

#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Open,
    Close,
    /// A model, or none to follow the connection.
    Choose(Option<String>),
    /// Loads the list again after a problem.
    Again,
}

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

    pub fn act(&mut self, press: Press) {
        match press {
            _ if !self.available || self.writing() => {}
            Press::Open => {
                self.interrupt();
                self.open = true;
                self.queue(Request::List { refresh: false });
            }
            Press::Close => self.interrupt(),
            Press::Choose(id) => self.choose(id),
            Press::Again => self.queue(Request::List { refresh: true }),
        }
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
        self.poll = view.loading.then(|| Instant::now() + PACE);
        if view.rows.len() <= SEARCHED {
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

    /// Looks again while the computer still loads the list.
    pub fn settle(&self, ctx: &Context) {
        if let Some(at) = self.poll {
            ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
        }
    }

    /// The row with the model, and the list below it once someone opens it.
    /// `free` says whether the computer can answer.
    pub fn lines<'a, K: 'a>(
        &'a mut self,
        now: Option<&str>,
        free: bool,
        wrap: impl Fn(Press) -> K + Copy,
    ) -> Vec<Line<'a, K>> {
        if !self.available {
            return Vec::new();
        }
        let row = Row::new("Chat model").note(now.unwrap_or("Automatic"));
        if !self.open {
            let change = Button::new(Look::Text, "Change", wrap(Press::Open));
            let change = change.label("Change the chat model").when(free);
            return vec![row.button(change).into()];
        }
        vec![row.into(), Line::Review(self.list(free, wrap))]
    }

    fn list<'a, K: 'a>(
        &'a mut self,
        free: bool,
        wrap: impl Fn(Press) -> K + Copy,
    ) -> Vec<Line<'a, K>> {
        let cancel = Button::new(Look::Plain, "Cancel", wrap(Press::Close));
        let free = free && !self.writing();
        if let Some(problem) = &self.problem {
            let again = Button::new(Look::Soft, "Try again", wrap(Press::Again));
            return vec![
                Line::Problem(problem.clone()),
                Line::Buttons(vec![cancel, again.when(free)]),
            ];
        }
        let Some(view) = self.view.as_ref().filter(|view| !view.loading) else {
            let words = "Loading available models…";
            return vec![Line::Text(words.into()), Line::Buttons(vec![cancel])];
        };
        let about = format!("{}. Agent profiles keep their own models.", view.automatic);
        let mut lines = vec![Line::Text(about)];
        lines.extend(view.problem.clone().map(Line::Problem));
        let filter = self.filter.trim().to_lowercase();
        if view.rows.len() > SEARCHED {
            let field = Field::new(SEARCH, &mut self.filter);
            lines.push(field.limit(100).into());
        }
        let automatic = Choice::new("Automatic", wrap(Press::Choose(None)))
            .note("Follow the connection default")
            .on(view.selected.is_none())
            .when(free);
        let mut choices = vec![automatic];
        let found = view.rows.iter().filter(|model| {
            let words = format!("{} {}", model.label, model.id).to_lowercase();
            words.contains(&filter)
        });
        choices.extend(found.map(|model| {
            let press = wrap(Press::Choose(Some(model.id.clone())));
            let choice = Choice::new(model.label.clone(), press)
                .on(view.selected.as_ref() == Some(&model.id))
                .when(free);
            if model.id == model.label {
                choice
            } else {
                choice.note(model.id.clone())
            }
        }));
        let none = choices.len() == 1 && view.problem.is_none();
        lines.push(Line::List(choices));
        if none {
            lines.push(Line::Small("No matching models.".into()));
        }
        lines.push(Line::Buttons(vec![cancel]));
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Block, Place, tests::whole};
    use super::*;
    use crate::ui::{Density, probe::Probe};
    use togle_session::models::ModelOption;

    fn ready() -> ModelView {
        ModelView {
            at: "shown".into(),
            selected: None,
            automatic: "Default".into(),
            rows: (0..10)
                .map(|i| ModelOption {
                    id: format!("model-{i}"),
                    label: format!("Model {i} {}", "L".repeat(200)),
                })
                .collect(),
            loading: false,
            problem: None,
        }
    }

    #[test]
    fn only_an_explicit_choice_writes_and_it_is_never_replayed() {
        let mut models = Models::default();
        models.act(Press::Open);
        assert!(!models.open, "this connection offers none");
        models.configure(true);
        models.act(Press::Open);
        let list = Request::List { refresh: false };
        assert_eq!(models.take_request(), Some(list));
        assert!(models.take_request().is_none());
        models.receive(ready());
        models.act(Press::Choose(Some("model-2".into())));
        assert!(models.writing());
        let choice = Request::Choose {
            at: "shown".into(),
            id: Some("model-2".into()),
        };
        assert_eq!(models.take_request(), Some(choice));
        models.interrupt();
        models.receive(ready());
        assert!(!models.writing() && !models.open && models.take_request().is_none());
        models.act(Press::Open);
        models.take_request();
        models.receive(ready());
        models.act(Press::Choose(None));
        assert!(!models.open && models.take_request().is_none());
    }

    #[test]
    fn loading_and_revocation_cannot_commit_old_selections() {
        let mut models = Models::default();
        models.configure(true);
        models.act(Press::Open);
        models.take_request();
        models.receive(ModelView {
            loading: true,
            ..ready()
        });
        assert!(models.take_request().is_none());
        models.poll = Some(Instant::now());
        let list = Request::List { refresh: false };
        assert_eq!(models.take_request(), Some(list));
        models.receive(ready());
        models.act(Press::Choose(Some("model-5".into())));
        models.configure(false);
        assert!(models.take_request().is_none() && models.view.is_none());
    }

    #[test]
    fn the_list_can_be_searched_and_long_names_fit() {
        for density in [Density::Desktop, Density::Touch] {
            let mut models = Models::default();
            models.configure(true);
            models.act(Press::Open);
            models.take_request();
            models.receive(ready());
            let (mut probe, mut place) = (Probe::new(density), Place::default());
            let mut frame = |ui: &mut egui::Ui, models: &mut Models| {
                let lines = models.lines(Some("Default"), true, |press| press);
                let page = vec![Block::default().lines(lines).into()];
                for press in whole(ui, &mut place, page) {
                    models.act(press);
                }
            };
            probe.show(|ui| frame(ui, &mut models));
            assert!(probe.is_on("Automatic") && probe.says("Follow the connection default"));
            probe.write("Find a model", "model 7", |ui| frame(ui, &mut models));
            assert_eq!(models.filter, "model 7");
        }
    }
}
