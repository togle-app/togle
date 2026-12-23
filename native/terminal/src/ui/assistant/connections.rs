//! The AI accounts of this computer in Settings: the one that Geni uses, the others, and a model of its own for each kind
//! of work. The host keeps the list. A typed key stays here until the host has checked and saved it.
use crate::ui::{
    Density, MenuItem,
    page::{Card, Confirm, Field, Item, Setting, SmallStyle, Words, actions, line, small_button},
};
use egui::{Id, OpenUrl, Stroke, Ui, vec2};
use std::time::{Duration, Instant};
use togle_session::geni_connections::{
    Check, Command, Job, NAME_LIMIT, Row, Service, Source, State, View,
};

mod form;
#[cfg(test)]
mod tests;
use form::{Form, KeyForm, KeyUse, Pick};

const D: Density = Density::Desktop;
const USAGE: &str = "https://chatgpt.com/settings/usage";
const PLAN: &str = "No key and no new bill. What Togle uses counts toward your plan’s limit.";
/// How often the page asks again, with and without a key that is being checked.
const PACE: [Duration; 2] = [Duration::from_millis(600), Duration::from_secs(5)];

/// What only the window can do. A ChatGPT sign-in runs in a terminal of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Adds an account with this name and signs it in. The default is the one that Geni uses from then on.
    Add {
        name: String,
        default: bool,
    },
    SignIn(String),
}

enum Under {
    Rename(String),
    Remove,
}

/// What a press asks for.
enum Step {
    Send(Command),
    Ask(Wish),
    /// Geni uses this account, also when it still has to sign in.
    Switch(Row),
    Open(Form),
    Under(Source, Under),
    Close,
}

#[derive(Default)]
pub struct Connections {
    view: Option<View>,
    problem: Option<String>,
    queued: Option<Command>,
    waiting: bool,
    again: Option<Instant>,
    listed: bool,
    routed: bool,
    under: Option<(Source, Under)>,
    form: Option<Form>,
    /// A field that held a key.
    spent: Option<Id>,
}

impl Connections {
    pub fn take_request(&mut self) -> Option<Command> {
        if self.waiting {
            return None;
        }
        if self.again.is_none_or(|at| at <= Instant::now()) && self.queued.is_none() {
            self.queued = Some(Command::List);
        }
        let command = self.queued.take()?;
        self.waiting = true;
        Some(command)
    }

    fn waited(&mut self, checking: bool) {
        self.waiting = false;
        self.again = Some(Instant::now() + PACE[usize::from(!checking)]);
    }

    /// Returns whether something was saved since the last answer.
    pub fn receive(&mut self, view: View) -> bool {
        self.waited(view.checking());
        let mut answered = true;
        match &view.check {
            None | Some(Check::Running { .. }) => answered = false,
            Some(Check::Refused { reason, .. }) => self.refused(reason.clone()),
            Some(Check::Added { .. }) => {
                if matches!(&self.form, Some(Form::Key(form)) if form.sent) {
                    self.close();
                }
            }
        }
        if answered && self.queued.is_none() {
            self.queued = Some(Command::Dismiss);
        }
        if let Some((source, _)) = &self.under
            && view.row(source).is_none()
        {
            self.under = None;
        }
        let last = self.view.replace(view);
        last.is_some_and(|last| self.view.as_ref().is_some_and(|view| view.at != last.at))
    }

    pub fn failed(&mut self, problem: String) {
        self.waited(false);
        self.refused(problem);
    }

    fn refused(&mut self, problem: String) {
        match &mut self.form {
            Some(Form::Key(form)) if form.sent => {
                form.sent = false;
                form.problem = Some(problem);
            }
            _ => self.problem = Some(problem),
        }
    }

    /// Another host answers from now on. What someone typed stays.
    pub fn interrupt(&mut self) {
        self.waiting = false;
        self.queued = None;
        self.again = None;
        if let Some(Form::Key(form)) = &mut self.form
            && std::mem::take(&mut form.sent)
        {
            form.problem = Some("Togle’s host started again. Send the key once more.".into());
        }
    }

    pub fn key_edited(&self) -> bool {
        matches!(&self.form, Some(Form::Key(form)) if !form.key.0.is_empty())
    }

    /// Whether someone typed something that a closed window would lose.
    pub fn edited(&self) -> bool {
        self.key_edited()
            || self.form.as_ref().is_some_and(Form::edited)
            || matches!(
                (&self.under, &self.view),
                (Some((source, Under::Rename(name))), Some(view))
                    if view.row(source).is_some_and(|row| row.name != *name)
            )
    }

    /// Whether the list of all accounts is open.
    pub fn listed(&self) -> bool {
        self.listed
    }

    pub fn list(&mut self) {
        self.listed = true;
    }

    /// Geni uses this account from now on.
    pub fn switch(&mut self, source: Source) {
        if let Some(view) = &self.view {
            let at = view.at.clone();
            self.queued = Some(Command::Use { at, source });
        }
    }

    fn close(&mut self) {
        if let Some(Form::Key(form)) = self.form.take() {
            self.spent = form.field;
        }
    }

    fn act(&mut self, step: Step) -> Option<Wish> {
        self.problem = None;
        match step {
            Step::Send(command) => {
                if matches!(command, Command::Dismiss) {
                    self.close();
                } else if matches!(self.form, Some(Form::Pick(_)))
                    && !matches!(command, Command::Models { .. })
                {
                    self.form = None;
                }
                self.under = None;
                self.queued = Some(command);
            }
            Step::Ask(wish) => {
                self.form = None;
                self.again = None;
                return Some(wish);
            }
            Step::Switch(row) => {
                self.switch(row.source.clone());
                if let Source::Profile(id) = row.source
                    && row.state == State::SignedOut
                {
                    return Some(Wish::SignIn(id));
                }
            }
            Step::Open(form) => {
                self.under = None;
                if let Form::Pick(pick) = &form {
                    self.queued = pick.wants();
                }
                self.form = Some(form);
            }
            Step::Under(source, under) => self.under = Some((source, under)),
            Step::Close => {
                self.under = None;
                self.close();
            }
        }
        None
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Wish> {
        if let Some(field) = self.spent.take() {
            crate::ui::page::forget(ui, field);
        }
        if let Some(at) = self.again
            && self.view.as_ref().is_some_and(View::checking)
        {
            let wait = at.saturating_duration_since(Instant::now());
            ui.ctx().request_repaint_after(wait);
        }
        let step = ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(8., 8.);
            if let Some(problem) = &self.problem {
                Words::Problem.show(ui, D, problem);
            }
            let Some(view) = self.view.clone() else {
                if self.problem.is_none() {
                    Words::Note.show(ui, D, "Loading AI connections…");
                }
                return None;
            };
            let plan = self.plan(ui, &view);
            let list = self.accounts(ui, &view);
            let jobs = self.jobs(ui, &view);
            let form = self.form.as_mut().and_then(|form| form.show(ui, &view));
            form.or(plan).or(list).or(jobs)
        });
        self.act(step.inner?)
    }

    /// The account that Geni uses.
    fn plan(&mut self, ui: &mut Ui, view: &View) -> Option<Step> {
        let used = view.default_row();
        let Some(row) = used.filter(|row| row.state != State::SignedOut) else {
            return start(ui, view);
        };
        let kind = if row.service.is_some() {
            "key"
        } else {
            "signed in"
        };
        let value = format!("{} · {kind}", row.name);
        let setting = Setting {
            title: (Words::Body, "AI plan"),
            note: "",
            detail: "",
            value: &value,
            label: "Manage the AI plan",
        };
        let chosen = setting.choices(ui, D, true, |ui| match &row.source {
            Source::Profile(id) => {
                if MenuItem::new("Manage usage").show(ui, true) {
                    ui.ctx().open_url(OpenUrl::new_tab(USAGE));
                }
                let again = MenuItem::new("Sign in again").show(ui, true);
                again.then(|| Step::Ask(Wish::SignIn(id.clone())))
            }
            Source::Connection(_) => {
                let mut step = None;
                if MenuItem::new("Use a different key").show(ui, true) {
                    step = Some(Step::Open(KeyForm::replacing(row)));
                }
                if let Some(plan) = view.rows.iter().find(|row| row.service.is_none())
                    && MenuItem::new("Sign in with ChatGPT instead").show(ui, true)
                {
                    step = Some(Step::Switch(plan.clone()));
                }
                if MenuItem::new("Remove the key").danger().show(ui, true) {
                    step = Some(Step::Under(row.source.clone(), Under::Remove));
                }
                step
            }
        });
        let mut step = chosen.flatten();
        if let Some(words) = trouble(row) {
            Words::Problem.show(ui, D, words);
        }
        if row.service.is_some() {
            let setting = Setting {
                title: (Words::Body, "Model"),
                note: "",
                detail: "",
                value: row.model.as_deref().unwrap_or("Choose a model"),
                label: "Model",
            };
            if setting.opens(ui, D, true) {
                step = Some(Step::Open(Form::Pick(Pick::model(&row.source))));
            }
        }
        if !self.listed {
            step = step.or(self.below(ui, view, row));
        }
        step
    }

    fn accounts(&mut self, ui: &mut Ui, view: &View) -> Option<Step> {
        let link = small_button(ui, D, "Manage AI connections", SmallStyle::Quiet, true);
        if link.clicked() {
            self.listed = !self.listed;
        }
        if !self.listed {
            return None;
        }
        Card::Plain.show(ui, D, |ui| {
            Words::Small.show(
                ui,
                D,
                "Add accounts for Geni workspaces. Your Togle default stays the same until you switch it.",
            );
            let mut step = None;
            for row in &view.rows {
                rule(ui);
                let shown = ui.push_id(&row.name, |ui| self.account(ui, view, row));
                step = step.or(shown.inner);
            }
            rule(ui);
            actions(ui, D, |ui| {
                if small_button(ui, D, "Add ChatGPT", SmallStyle::Plain, true).clicked() {
                    step = Some(Step::Open(Form::Account(String::new())));
                }
                if small_button(ui, D, "Add API key", SmallStyle::Plain, true).clicked() {
                    step = Some(Step::Open(KeyForm::blank(KeyUse::Extra)));
                }
            });
            step
        })
    }

    fn account(&mut self, ui: &mut Ui, view: &View, row: &Row) -> Option<Step> {
        let mut detail = row.detail();
        if !row.spaces.is_empty() {
            detail = format!("{detail} · Used by {}", row.spaces.join(", "));
        }
        let setting = Setting {
            title: (Words::Title, &row.name),
            note: if row.default { "Default" } else { "" },
            detail: &detail,
            value: "Manage",
            label: &format!("Manage {}", row.name),
        };
        let chosen = setting.choices(ui, D, true, |ui| {
            let mut step = None;
            let ready = row.state != State::SignedOut;
            if !row.default && ready && MenuItem::new("Use as default").show(ui, true) {
                step = Some(Step::Switch(row.clone()));
            }
            let source = || row.source.clone();
            if let Source::Profile(id) = &row.source {
                let label = if ready { "Sign in again" } else { "Sign in" };
                if MenuItem::new(label).show(ui, true) {
                    step = Some(Step::Ask(Wish::SignIn(id.clone())));
                }
                return step;
            }
            if MenuItem::new("Choose model").show(ui, true) {
                step = Some(Step::Open(Form::Pick(Pick::model(&row.source))));
            }
            if MenuItem::new("Use a different key").show(ui, true) {
                step = Some(Step::Open(KeyForm::replacing(row)));
            }
            if MenuItem::new("Rename").show(ui, true) {
                step = Some(Step::Under(source(), Under::Rename(row.name.clone())));
            }
            if !row.default && MenuItem::new("Remove").danger().show(ui, true) {
                step = Some(Step::Under(source(), Under::Remove));
            }
            step
        });
        chosen.flatten().or_else(|| self.below(ui, view, row))
    }

    /// What a choice of the row's menu still asks.
    fn below(&mut self, ui: &mut Ui, view: &View, row: &Row) -> Option<Step> {
        let (_, under) = self
            .under
            .as_mut()
            .filter(|(source, _)| *source == row.source)?;
        let Source::Connection(id) = &row.source else {
            return None;
        };
        let (at, id) = (view.at.clone(), id.clone());
        match under {
            Under::Remove => {
                let then = row
                    .default
                    .then(|| view.next_default(&row.source))
                    .flatten();
                let mut text = format!(
                    "Remove {} from this computer? Archived workspaces using this connection will lose access.",
                    row.name
                );
                if row.default {
                    text.push_str(&match then {
                        Some(next) => format!(" Geni then uses {}.", next.name),
                        None => " Geni then waits for another AI account.".into(),
                    });
                }
                let confirm = Confirm {
                    title: "",
                    text: &text,
                    yes: "Remove connection",
                    no: "Keep",
                };
                Some(match confirm.show(ui, D, true)? {
                    true => Step::Send(Command::Remove {
                        at,
                        id,
                        then: then.map(|next| next.source.clone()),
                    }),
                    false => Step::Close,
                })
            }
            Under::Rename(name) => {
                Field::line("Connection name", "Work", NAME_LIMIT).show(ui, D, name);
                let taken = view.name_taken(name, Some(&row.source));
                if taken {
                    Words::Problem.show(ui, D, "Choose a different name.");
                }
                let ready = !taken && !name.trim().is_empty() && name.trim() != row.name;
                actions(ui, D, |ui| {
                    if small_button(ui, D, "Save name", SmallStyle::Main, ready).clicked() {
                        let name = name.trim().to_owned();
                        return Some(Step::Send(Command::Rename { at, id, name }));
                    }
                    let leave = small_button(ui, D, "Cancel", SmallStyle::Plain, true);
                    leave.clicked().then_some(Step::Close)
                })
            }
        }
    }

    /// The model of each kind of work.
    fn jobs(&mut self, ui: &mut Ui, view: &View) -> Option<Step> {
        if view.routes.is_empty() {
            return None;
        }
        let link = small_button(ui, D, "Models by task", SmallStyle::Quiet, true);
        if link.clicked() {
            self.routed = !self.routed;
        }
        if !self.routed {
            return None;
        }
        Card::Rows.show(ui, D, |ui| {
            let mut step = None;
            for route in &view.routes {
                let mut detail = route.label();
                if route.follows {
                    detail = format!("Same as {}", Job::Planning.label());
                } else if !route.usable {
                    detail.push_str(" · Offline");
                }
                let item = Item::new(route.job.label(), &detail);
                if item.show(ui, D, true).clicked() {
                    step = Some(Step::Open(Form::Pick(Pick::job(route.job))));
                }
            }
            step
        })
    }
}

/// Nothing answers for Geni yet.
fn start(ui: &mut Ui, view: &View) -> Option<Step> {
    let plan = view
        .default_row()
        .filter(|row| row.service.is_none())
        .or_else(|| view.rows.iter().find(|row| row.service.is_none()));
    let value = format!("Sign in with {}", plan.map_or("ChatGPT", |row| &row.name));
    let setting = Setting {
        title: (Words::Body, "AI plan"),
        note: "",
        detail: "",
        value: &value,
        label: &value,
    };
    if setting.primary(ui, D, PLAN) {
        return Some(match plan {
            Some(row) => Step::Switch(row.clone()),
            None => Step::Ask(Wish::Add {
                name: "ChatGPT".into(),
                default: true,
            }),
        });
    }
    let words = "No ChatGPT plan? Geni also works with a key from Claude, OpenAI, Gemini, Grok, Kimi or another service.";
    let action = Some(("Use a key", SmallStyle::Quiet, true));
    let key = line(ui, D, (Words::Small, words), action);
    key.then(|| Step::Open(KeyForm::blank(KeyUse::Default)))
}

/// What is wrong with the account in use.
fn trouble(row: &Row) -> Option<String> {
    let name = match row.service {
        None => "ChatGPT",
        Some(Service::Other) => "The service",
        Some(service) => service.label(),
    };
    match row.state {
        State::Connected | State::SignedOut => None,
        State::KeyRefused => Some(format!(
            "{name} did not take this key. Use a different key."
        )),
        State::Limited => Some(format!(
            "{name} says this account is at its limit. Geni needs another account until it resets."
        )),
        State::Offline => Some(format!(
            "Togle could not reach {name} at the last question."
        )),
    }
}

fn rule(ui: &mut Ui) {
    let (_, place) = ui.allocate_space(vec2(ui.available_width(), 1.));
    let line = Stroke::new(1_f32, crate::theme::palette(ui.visuals()).line);
    ui.painter().hline(place.x_range(), place.center().y, line);
}
