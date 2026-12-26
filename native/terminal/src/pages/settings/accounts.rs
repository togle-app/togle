//! The AI accounts of this computer: the one that Geni uses, the others, and
//! a model of its own for each kind of work. The host keeps the list. A typed
//! key stays here until the host has checked and saved it.
use super::{Block, Button, End, Field, Line, Mark, More, Page, Part, Pick, Row as Setting};
use crate::{
    ui::{AgentMark, Symbol},
    view::Look,
};
use egui::Context;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use togle_session::{
    Provider,
    geni_connections::{Check, Command, Job, NAME_LIMIT, Row, Service, Source, State, View},
};

mod form;
#[cfg(test)]
mod tests;
pub use form::KeyUse;
use form::{Form, KeyForm, Models};

const USAGE: &str = "https://chatgpt.com/settings/usage";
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
    /// Opens this page in the browser.
    Visit(&'static str),
}

enum Under {
    Rename(String),
    Remove,
    /// Removes the key of the live meetings, which has a line of its own.
    Disconnect,
}

/// What a press asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Geni uses this account, also when it still has to sign in.
    Use(Source),
    SignIn(String),
    /// The first ChatGPT account.
    First,
    /// Shows what the plan used.
    Spent,
    AddPlan,
    AddKey(KeyUse),
    /// Another key for a connection.
    NewKey(Source),
    /// The model of a connection.
    Models(Source),
    /// The model of one kind of work.
    Job(Job),
    Rename(Source),
    Remove(Source),
    /// Removes the key that live meetings use.
    Disconnect(Source),
    /// Saves the new name.
    Named,
    /// Removes after the question.
    Removal,
    Form(form::Act),
    Close,
}

#[derive(Default)]
pub struct Connections {
    view: Option<View>,
    problem: Option<String>,
    /// What goes out next, in this order.
    queued: VecDeque<Command>,
    waiting: bool,
    /// The request on its way changes the list.
    changes: bool,
    again: Option<Instant>,
    under: Option<(Source, Under)>,
    form: Option<Form>,
    /// A form that shows for the first time.
    opened: bool,
    /// A field held a key.
    spent: bool,
    /// Someone wants the models of the chat, and the accounts still load.
    chat: bool,
}

impl Connections {
    pub fn take_request(&mut self) -> Option<Command> {
        if self.waiting {
            return None;
        }
        if self.again.is_none_or(|at| at <= Instant::now()) && self.queued.is_empty() {
            self.queued.push_back(Command::List);
        }
        let command = self.queued.pop_front()?;
        self.waiting = true;
        self.changes = command.revision().is_some();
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
        if answered && self.queued.is_empty() {
            self.queued.push_back(Command::Dismiss);
        }
        if let Some(last) = self.view.as_ref().filter(|_| self.changes) {
            for command in &mut self.queued {
                command.follow(&last.at, &view.at);
            }
        }
        if let Some((source, _)) = &self.under
            && view.row(source).is_none()
        {
            self.under = None;
        }
        // Another window removed the account whose models show.
        if let Some(Form::Models(models)) = &self.form
            && models.lost(&view)
        {
            self.form = None;
        }
        let last = self.view.replace(view);
        if std::mem::take(&mut self.chat) {
            self.chat_models();
        }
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
        self.queued.clear();
        self.again = None;
        if let Some(Form::Key(form)) = &mut self.form
            && std::mem::take(&mut form.sent)
        {
            form.problem = Some("Togle started again. Send the key once more.".into());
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

    /// Opens the models for the chat with Geni. A form with words that nobody
    /// saved stays.
    pub fn chat_models(&mut self) {
        let Some(view) = &self.view else {
            self.chat = true;
            return;
        };
        let mut routes = view.routes.iter();
        let Some(route) = routes.find(|route| route.job == Job::Planning) else {
            return;
        };
        let models = Models::for_job(Job::Planning).with(route.source.clone());
        if !self.edited() {
            self.queued.extend(models.wants());
            self.open(Form::Models(models));
        }
    }

    /// Geni uses this account from now on.
    pub fn switch(&mut self, source: Source) {
        if let Some(view) = &self.view {
            let at = view.at.clone();
            self.queued.push_back(Command::Use { at, source });
        }
    }

    pub fn view(&self) -> Option<&View> {
        self.view.as_ref()
    }

    /// What went wrong last, for a page without the list.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The key that live captions and private answers in a meeting use.
    pub fn live(&self) -> Option<&Row> {
        let view = self.view.as_ref()?;
        let mut keys = view
            .rows
            .iter()
            .filter(|row| row.service == Some(Service::OpenAi));
        keys.clone().find(|row| row.default).or_else(|| keys.next())
    }

    fn close(&mut self) {
        if let Some(Form::Key(_)) = self.form.take() {
            self.spent = true;
        }
    }

    fn open(&mut self, form: Form) {
        self.under = None;
        self.opened = true;
        self.form = Some(form);
    }

    fn row(&self, source: &Source) -> Option<Row> {
        self.view.as_ref()?.row(source).cloned()
    }

    pub fn act(&mut self, step: Step) -> Option<Wish> {
        self.problem = None;
        match step {
            Step::Use(source) => {
                let row = self.row(&source)?;
                self.switch(source);
                if let Source::Profile(id) = row.source
                    && row.state == State::SignedOut
                {
                    self.again = None;
                    return Some(Wish::SignIn(id));
                }
            }
            Step::SignIn(id) => {
                self.again = None;
                return Some(Wish::SignIn(id));
            }
            Step::First => {
                self.again = None;
                return Some(Wish::Add {
                    name: "ChatGPT".into(),
                    default: true,
                });
            }
            Step::Spent => return Some(Wish::Visit(USAGE)),
            Step::AddPlan => self.open(Form::Plan(String::new())),
            Step::AddKey(kind) => {
                let form = KeyForm::blank(kind, self.view.as_ref()?);
                self.open(Form::Key(form));
            }
            Step::NewKey(source) => {
                let row = self.row(&source)?;
                self.open(Form::Key(KeyForm::replacing(&row)));
            }
            Step::Models(source) => {
                let models = Models::of(source);
                self.queued.extend(models.wants());
                self.open(Form::Models(models));
            }
            Step::Job(job) => self.open(Form::Models(Models::for_job(job))),
            Step::Rename(source) => {
                let name = self.row(&source)?.name;
                self.under = Some((source, Under::Rename(name)));
            }
            Step::Remove(source) => self.under = Some((source, Under::Remove)),
            Step::Disconnect(source) => self.under = Some((source, Under::Disconnect)),
            Step::Named => {
                let view = self.view.as_ref()?;
                let (source, Under::Rename(name)) = self.under.as_ref()? else {
                    return None;
                };
                let Source::Connection(id) = source else {
                    return None;
                };
                let (at, id) = (view.at.clone(), id.clone());
                let name = name.trim().to_owned();
                self.queued.push_back(Command::Rename { at, id, name });
                self.under = None;
            }
            Step::Removal => {
                let view = self.view.as_ref()?;
                let (source, Under::Remove | Under::Disconnect) = self.under.as_ref()? else {
                    return None;
                };
                let Source::Connection(id) = source else {
                    return None;
                };
                let used = view.row(source)?.default;
                let then = used.then(|| view.next_default(source)).flatten();
                self.queued.push_back(Command::Remove {
                    at: view.at.clone(),
                    id: id.clone(),
                    then: then.map(|next| next.source.clone()),
                });
                self.under = None;
            }
            Step::Form(act) => {
                let view = self.view.as_ref()?;
                let done = self.form.as_mut()?.act(act, view)?;
                if done.close {
                    self.close();
                }
                self.queued.extend(done.command);
                if done.wish.is_some() {
                    self.again = None;
                }
                return done.wish;
            }
            Step::Close => {
                self.under = None;
                // The host still looks at the key.
                if matches!(&self.form, Some(Form::Key(form)) if form.sent) {
                    self.queued.push_back(Command::Dismiss);
                }
                self.close();
            }
        }
        None
    }

    /// Forgets a used key in the memory of its field, and looks again while
    /// the host checks one.
    pub fn settle(&mut self, ctx: &Context) {
        if std::mem::take(&mut self.spent) {
            form::forget(ctx);
        }
        if let Some(at) = self.again
            && self.view.as_ref().is_some_and(View::checking)
        {
            ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
        }
    }

    /// The accounts, or the form that someone fills in about them.
    pub fn parts<'a, K: Clone + 'a>(&'a mut self, wrap: impl Fn(Step) -> K + Copy) -> Page<'a, K> {
        let problem = self.problem.clone();
        let opened = std::mem::take(&mut self.opened);
        let Some(view) = &self.view else {
            let line = match problem {
                Some(problem) => Line::Problem(problem),
                None => Line::Small("Reading the AI accounts…".into()),
            };
            return vec![Block::new("AI accounts").line(line).into()];
        };
        if let Some(form) = &mut self.form {
            let form = form.block(view, move |act| wrap(Step::Form(act)), wrap(Step::Close));
            return vec![form.reveal(opened).into()];
        }
        let mut block = Block::new("AI accounts");
        let used = view.default_row();
        if used.is_none_or(|row| row.state == State::SignedOut) {
            block = block.lines(start(view, wrap));
        }
        let mut under = self.under.as_mut();
        for row in &view.rows {
            block = block.line(account(row, wrap));
            if row.default {
                block = block.lines(trouble(row).map(Line::Problem));
            }
            if under.as_ref().is_some_and(|under| under.0 == row.source)
                && let Some((_, under)) = under.take()
            {
                match under {
                    Under::Rename(name) => block = block.line(rename(view, row, name, wrap)),
                    Under::Remove => block = block.line(removal(view, row, wrap)),
                    Under::Disconnect => {}
                }
            }
        }
        block = block.line(Line::Buttons(vec![
            Button::new(Look::Soft, "Add ChatGPT", wrap(Step::AddPlan)),
            Button::new(Look::Soft, "Add API key", wrap(Step::AddKey(KeyUse::Extra))),
        ]));
        if !view.routes.is_empty() {
            block = block.line(More::new("Models by task", jobs(view, wrap)).key("models-by-task"));
        }
        let mut page: Page<'a, K> = vec![block.into()];
        page.extend(problem.map(Part::Problem));
        page
    }

    /// The question before the key of the live meetings goes.
    pub fn disconnecting<'a, K: 'a>(&self, wrap: impl Fn(Step) -> K + Copy) -> Option<Line<'a, K>> {
        let view = self.view.as_ref()?;
        let (source, Under::Disconnect) = self.under.as_ref()? else {
            return None;
        };
        Some(removal(view, view.row(source)?, wrap))
    }
}

fn mark(row: &Row) -> Mark {
    match row.service {
        None => Mark::Agent(AgentMark::from(Provider::Codex)),
        Some(Service::Claude) => Mark::Agent(AgentMark::from(Provider::Claude)),
        Some(_) if row.local => Mark::Symbol(Symbol::Laptop),
        Some(_) => Mark::Symbol(Symbol::Lock),
    }
}

/// An account with everything that can be done with it.
fn account<'a, K>(row: &Row, wrap: impl Fn(Step) -> K + Copy) -> Setting<'a, K> {
    let mut detail = row.detail();
    if row.default {
        detail.push_str(" · Geni uses it");
    }
    if !row.spaces.is_empty() {
        detail = format!("{detail} · Used by {}", row.spaces.join(", "));
    }
    let ready = row.state != State::SignedOut;
    let source = || row.source.clone();
    let mut options = Vec::new();
    let mut option = |words: &str, step| options.push((words.to_owned(), wrap(step)));
    if !row.default && ready {
        option("Use for Geni", Step::Use(source()));
    }
    let mut danger = false;
    match &row.source {
        Source::Profile(id) => {
            let label = if ready { "Sign in again" } else { "Sign in" };
            option(label, Step::SignIn(id.clone()));
            option("Manage usage", Step::Spent);
        }
        Source::Connection(_) => {
            option("Choose model", Step::Models(source()));
            option("Use a different key", Step::NewKey(source()));
            option("Rename", Step::Rename(source()));
            option("Remove", Step::Remove(source()));
            danger = true;
        }
    }
    let menu = Pick::new(format!("Manage {}", row.name), None, options).hint("Manage");
    let menu = if danger { menu.danger() } else { menu };
    Setting::new(row.name.clone())
        .mark(mark(row))
        .note(detail)
        .end(End::Menu(menu))
}

/// The question before an account goes.
fn removal<'a, K: 'a>(view: &View, row: &Row, wrap: impl Fn(Step) -> K + Copy) -> Line<'a, K> {
    let name = &row.name;
    let mut text = "Togle deletes this connection and its key from this computer.".to_owned();
    if row.default {
        text.push_str(&match view.next_default(&row.source) {
            Some(next) => format!(" Geni then uses {}.", next.name),
            None => " Geni then waits for another AI account.".into(),
        });
    }
    Line::Review(vec![
        Line::Strong(format!("Remove {name} from this computer?")),
        Line::Text(text),
        Line::Buttons(vec![
            Button::new(Look::Outline, "Keep", wrap(Step::Close)),
            Button::new(Look::Danger, "Remove connection", wrap(Step::Removal)),
        ]),
    ])
}

fn rename<'a, K: 'a>(
    view: &View,
    row: &Row,
    name: &'a mut String,
    wrap: impl Fn(Step) -> K + Copy,
) -> Line<'a, K> {
    let taken = view.name_taken(name, Some(&row.source));
    let ready = !taken && !name.trim().is_empty() && name.trim() != row.name;
    let field = Field::new("Connection name", name)
        .hint("Work")
        .limit(NAME_LIMIT)
        .start()
        .enter(ready.then(|| wrap(Step::Named)));
    let mut lines = vec![Line::Field(field)];
    if taken {
        lines.push(Line::Problem("Choose a different name.".into()));
    }
    lines.push(Line::Buttons(vec![
        Button::new(Look::Plain, "Cancel", wrap(Step::Close)),
        Button::new(Look::Primary, "Save name", wrap(Step::Named)).when(ready),
    ]));
    Line::Review(lines)
}

/// The model of each kind of work.
fn jobs<'a, K>(view: &View, wrap: impl Fn(Step) -> K + Copy) -> Vec<Line<'a, K>> {
    let rows = view.routes.iter().map(|route| {
        let mut detail = route.label();
        if route.follows {
            detail = format!("Same as {}", Job::Planning.label());
        } else if !route.usable {
            detail.push_str(" · Offline");
        }
        let name = route.job.label();
        let change = Button::new(Look::Text, "Change", wrap(Step::Job(route.job)));
        Setting::new(name)
            .note(detail)
            .button(change.label(format!("Change the model for {name}")))
            .into()
    });
    rows.collect()
}

/// Nothing answers for Geni yet.
fn start<'a, K>(view: &View, wrap: impl Fn(Step) -> K + Copy) -> Vec<Line<'a, K>> {
    let plan = view
        .default_row()
        .filter(|row| row.service.is_none())
        .or_else(|| view.rows.iter().find(|row| row.service.is_none()));
    let words = format!("Sign in with {}", plan.map_or("ChatGPT", |row| &row.name));
    let step = plan.map_or(Step::First, |row| Step::Use(row.source.clone()));
    let sign_in = Setting::new("ChatGPT plan")
        .mark(Mark::Agent(AgentMark::from(Provider::Codex)))
        .note("No key and no new bill. What Togle uses counts toward your plan’s limit.")
        .button(Button::new(Look::Primary, words, wrap(step)));
    let key = Setting::new("No ChatGPT plan?")
        .mark(Mark::Symbol(Symbol::Lock))
        .note("Geni also works with a key from Claude, OpenAI, Gemini, Grok, Kimi or another service.")
        .button(Button::new(
            Look::Soft,
            "Use a key",
            wrap(Step::AddKey(KeyUse::Default)),
        ));
    vec![sign_in.into(), key.into()]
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
