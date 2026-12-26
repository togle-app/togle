//! Both clients edit one host-owned list. Only Save/Start can create a write.
//! A refreshed list can retain a choice only if the exact revision survived.
use crate::{
    pages::settings::{Button, Line, Part, show_parts},
    ui::{Density, page::Page},
    view::{self, Look, h2},
};
use egui::Ui;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use togle_session::checks::{
    Batch, CheckCommand as Request, CheckView, Frequency, ItemRef, MAX_ITEMS, Worker,
};

mod form;
#[cfg(test)]
mod tests;

/// The folder for the agent, where someone can change it.
pub type Folder<'a> = Option<&'a Path>;

/// What someone wants outside the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leads {
    Tasks,
    /// Another folder. [`Checks::moved`] follows once someone chose it.
    Folder,
}

/// The list on screen follows the computer's own list.
const EVERY: Duration = Duration::from_secs(6);

#[derive(Default)]
pub struct Checks {
    open: bool,
    view: Option<CheckView>,
    partial: Option<CheckView>,
    draft: Selection,
    queued: Option<Request>,
    loading: Option<Request>,
    poll: Option<Instant>,
    problem: Option<String>,
}

#[derive(Default)]
struct Selection {
    frequency: Option<Frequency>,
    items: Vec<ItemRef>,
    worker: Option<String>,
}

impl Selection {
    fn toggle(&mut self, item: &ItemRef) {
        if let Some(index) = self.items.iter().position(|selected| selected == item) {
            self.items.remove(index);
        } else if self.items.len() < MAX_ITEMS {
            self.items.push(item.clone());
        }
    }

    fn reconcile(&mut self, view: &CheckView) -> bool {
        let original = self.items.len();
        self.items
            .retain(|item| view.items.iter().any(|row| row.at == *item));
        if self.worker.is_none() {
            self.worker = view.workers.first().map(|worker| worker.key.clone());
        }
        self.items.len() != original
    }

    fn worker<'a>(&self, view: &'a CheckView) -> Option<&'a Worker> {
        view.workers
            .iter()
            .find(|worker| Some(&worker.key) == self.worker.as_ref())
    }

    fn save(&self, view: &CheckView) -> Result<Request, &'static str> {
        if view.starting {
            return Err("Wait for the linked agent to start.");
        }
        let frequency = self.frequency.unwrap_or(view.frequency);
        let batch = if self.items.is_empty() {
            None
        } else {
            if view.meeting {
                return Err("Finish recording before starting an agent.");
            }
            if view.reading_usage {
                return Err("Checking allowance…");
            }
            if self
                .items
                .iter()
                .any(|item| !view.items.iter().any(|row| row.at == *item))
            {
                return Err(togle_session::checks::TASK_CHANGED);
            }
            let worker = self
                .worker(view)
                .ok_or("Choose an available agent with a working folder.")?;
            let batch = Batch {
                worker: worker.key.clone(),
                items: self.items.clone(),
            };
            batch.validate(frequency, worker)?;
            Some(batch)
        };
        Ok(Request::Save {
            at: view.at.clone(),
            frequency,
            batch,
        })
    }
}

pub use togle_session::geni_workspace::commands::checks_command;
impl Checks {
    pub fn open(&mut self, frequency: Option<Frequency>) {
        *self = Self {
            open: true,
            draft: Selection {
                frequency,
                ..Default::default()
            },
            queued: Some(Request::Open),
            ..Default::default()
        };
    }

    pub fn shown(&self) -> bool {
        self.open
    }

    pub fn writing(&self) -> bool {
        matches!(self.queued, Some(Request::Save { .. }))
            || matches!(self.loading, Some(Request::Save { .. }))
    }

    pub fn dirty(&self) -> bool {
        self.open
            && (self.writing()
                || !self.draft.items.is_empty()
                || self.draft.frequency.is_some_and(|value| {
                    self.view
                        .as_ref()
                        .is_none_or(|view| value != view.frequency)
                }))
    }

    pub fn interrupt(&mut self) {
        *self = Self::default();
    }

    /// A request is out, and its answer belongs to this page.
    pub fn waits(&self) -> bool {
        self.loading.is_some()
    }

    /// A change never waits for a list that is still on its way. The caller
    /// drops the request once nothing here [waits](Self::waits) for it.
    pub fn hurry(&mut self) {
        let saves = |request: &Option<Request>| matches!(request, Some(Request::Save { .. }));
        if saves(&self.queued) && !saves(&self.loading) {
            self.loading = None;
            self.partial = None;
        }
    }

    pub fn suspend(&mut self) {
        // Drop a deferred write. Re-read before another deliberate tap.
        if self.open {
            self.view = None;
            self.partial = None;
            self.loading = None;
            self.poll = None;
            self.queued = Some(Request::Open);
        }
    }

    pub fn take_request(&mut self) -> Option<Request> {
        if !self.open || self.loading.is_some() {
            return None;
        }
        if self.poll.is_some_and(|due| due <= Instant::now()) && self.queued.is_none() {
            self.queued = Some(Request::Open);
        }
        let request = self.queued.take()?;
        self.poll = None;
        self.loading = Some(request.clone());
        Some(request)
    }

    pub fn receive(&mut self, mut view: CheckView) {
        let Some(request) = self.loading.take() else {
            return;
        };
        if matches!(request, Request::Save { .. }) && !view.starting {
            self.interrupt();
            return;
        }
        if matches!(request, Request::Save { .. }) {
            self.draft = Selection::default();
        }
        if let Request::More { page } = request {
            let Some(mut previous) = self.partial.take().filter(|part| {
                part.at == view.at
                    && part.more.as_ref() == Some(&page)
                    && view.more.as_ref().is_none_or(|next| {
                        next.stamp == page.stamp && page.index.checked_add(1) == Some(next.index)
                    })
            }) else {
                self.failed(togle_session::checks::CHANGED.into());
                return;
            };
            previous.items.append(&mut view.items);
            previous.workers.append(&mut view.workers);
            view.items = previous.items;
            view.workers = previous.workers;
        } else {
            self.partial = None;
        }
        if let Some(page) = &view.more {
            self.problem = None;
            // When a pending launch or allowance scan completes the whole
            // list changes. Wait for a stable first page before continuing.
            if view.starting || view.reading_usage {
                self.poll = Some(Instant::now() + Duration::from_millis(750));
            } else {
                self.queued = Some(Request::More { page: page.clone() });
                self.partial = Some(view);
            }
            return;
        }
        let changed = self.draft.reconcile(&view);
        self.problem =
            changed.then(|| "A to-do changed. Refresh to review the remaining choices.".into());
        let next = if view.reading_usage || view.starting {
            Duration::from_millis(750)
        } else {
            EVERY
        };
        self.poll = self.problem.is_none().then(|| Instant::now() + next);
        self.view = Some(view);
    }

    pub fn failed(&mut self, error: String) {
        self.view = None;
        self.partial = None;
        self.loading = None;
        self.queued = None;
        self.poll = None;
        self.problem = Some(error);
    }

    /// The agent works in another folder now. Which agents can is another
    /// question to the computer.
    pub fn moved(&mut self) {
        self.draft.worker = None;
        // The list on its way is about the other folder.
        self.loading = None;
        self.partial = None;
        self.queued = Some(Request::Open);
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        host: &str,
        folder: Folder<'_>,
    ) -> Option<Leads> {
        if let Some(due) = self.poll {
            ui.ctx()
                .request_repaint_after(due.saturating_duration_since(Instant::now()));
        }
        let busy = self.loading.is_some() || self.queued.is_some();
        let page = Page {
            density,
            id: ui.id().with(("task-checks", host)),
            back: "Back to Ask Geni",
            locked: self.writing(),
            busy: self.writing() || (busy && self.view.is_none()),
        };
        let (back, press) = page.show(ui, |ui| self.contents(ui, density, host, folder));
        if back {
            self.interrupt();
            return None;
        }
        self.press(press?)
    }

    fn press(&mut self, press: Press) -> Option<Leads> {
        match press {
            Press::Refresh => self.queued = Some(Request::Open),
            Press::Every(frequency) => self.draft.frequency = Some(frequency),
            Press::Toggle(item) => self.draft.toggle(&item),
            Press::Agent(worker) => self.draft.worker = Some(worker),
            Press::Send(request) => self.queued = Some(request),
            Press::Folder => return Some(Leads::Folder),
            Press::Tasks => {
                self.interrupt();
                return Some(Leads::Tasks);
            }
        }
        None
    }

    fn contents(
        &self,
        ui: &mut Ui,
        density: Density,
        host: &str,
        folder: Folder<'_>,
    ) -> Option<Press> {
        ui.spacing_mut().item_spacing.y = 17.;
        let p = view::colors(ui);
        let mut head = vec![Part::Own(h2(p, "Automatic tasks"))];
        if let Some(problem) = &self.problem {
            head.push(Part::Line(Line::Warning(problem.clone())));
            head.push(Button::new(Look::Outline, "Refresh", Press::Refresh).into());
        } else if self.view.is_none() {
            head.push(small("Checking the desktop list…"));
        }
        let pressed = put(ui, "head", head);
        let Some(view) = &self.view else {
            return pressed;
        };
        let around = form::Around {
            density,
            host,
            view,
            folder,
        };
        let enabled = !self.writing() && !view.starting;
        let parts = self.draft.parts(&around);
        let changed = ui
            .add_enabled_ui(enabled, |ui| put(ui, "form", parts))
            .inner;
        let done = put(ui, "actions", vec![self.actions(density, view)]);
        pressed.or(changed).or(done)
    }

    /// The one action that writes names what it starts.
    fn actions(&self, density: Density, view: &CheckView) -> Part<'static, Press> {
        let mut buttons = Vec::new();
        if density == Density::Desktop {
            let tasks = Button::new(Look::Plain, "Open Tasks", Press::Tasks);
            buttons.push(tasks.when(!self.writing()));
        }
        let save = self.draft.save(view).ok();
        let save = save.filter(|_| !self.writing() && self.problem.is_none());
        let label = self.draft.label(view);
        buttons.push(Button::new(Look::Primary, label, save.map(Press::Send)));
        Part::Actions(buttons)
    }
}

/// Shows some parts of the page and returns the first press.
fn put(ui: &mut Ui, key: &str, parts: Vec<Part<'_, Press>>) -> Option<Press> {
    show_parts(ui, key, parts).into_iter().next()
}

fn small<'a>(words: impl Into<String>) -> Part<'a, Press> {
    Part::Line(Line::Small(words.into()))
}

/// What a press on this page asks for.
#[derive(Clone, Debug)]
enum Press {
    Refresh,
    Every(Frequency),
    Toggle(ItemRef),
    Agent(String),
    Folder,
    /// Goes to the computer as it stood on the screen.
    Send(Request),
    Tasks,
}
