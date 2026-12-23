//! The dialogs of the AI accounts: another ChatGPT account, a key, and one model of a list.
use super::{D, Step, Wish};
use crate::ui::{
    Answer, Answers, Dialog,
    page::{ButtonStyle, Field, Item, Select, SmallStyle, Words, actions, small_button},
};
use egui::{Id, Key, ScrollArea, Ui};
use togle_session::{
    SecretText,
    geni_connections::{
        ADDRESS_LIMIT, Choice, Command, Job, NAME_LIMIT, Row, Service, Source, State, View, host,
        local,
    },
};

const KEY_LIMIT: usize = 600;

pub(super) enum Form {
    /// The name of another ChatGPT account.
    Account(String),
    Key(KeyForm),
    Pick(Pick),
}

/// What a key is for.
pub(super) enum KeyUse {
    /// Geni answers with it.
    Default,
    /// It stands beside the others, under a name of its own.
    Extra,
    /// It takes the place of this one.
    Instead(Row),
}

pub(super) struct KeyForm {
    kind: KeyUse,
    service: Service,
    name: String,
    address: String,
    pub key: SecretText,
    pub field: Option<Id>,
    pub sent: bool,
    pub problem: Option<String>,
}

/// One model for a kind of work, or the model of one connection.
pub(super) struct Pick {
    job: Option<Job>,
    source: Option<Source>,
    filter: String,
}

impl Form {
    pub fn edited(&self) -> bool {
        match self {
            Self::Account(name) => !name.trim().is_empty(),
            Self::Key(form) => {
                let before = match &form.kind {
                    KeyUse::Instead(row) => row.address.as_deref().unwrap_or_default(),
                    _ => "",
                };
                !form.name.trim().is_empty() || form.address != before
            }
            Self::Pick(_) => false,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View) -> Option<Step> {
        let keep = self.edited() || matches!(self, Self::Key(form) if !form.key.0.is_empty());
        let shown =
            Dialog::new(Id::new("ai-connection"), D)
                .form()
                .show(ui.ctx(), |ui| match self {
                    Self::Account(name) => account(ui, view, name),
                    Self::Key(form) => form.show(ui, view),
                    Self::Pick(pick) => pick.show(ui, view),
                });
        // A press beside the form never loses what someone typed.
        let left = shown.should_close() && !keep;
        shown.inner.or(left.then_some(Step::Close))
    }
}

fn account(ui: &mut Ui, view: &View, name: &mut String) -> Option<Step> {
    Words::Title.show(ui, D, "Add ChatGPT");
    let field = Field::line("Account name", "Work", NAME_LIMIT).show(ui, D, name);
    start_in(ui, &field);
    Words::Small.show(
        ui,
        D,
        "Choose the matching ChatGPT account in your browser.",
    );
    let taken = view.name_taken(name, None);
    if taken {
        Words::Problem.show(ui, D, "Choose a different name.");
    }
    let ready = !taken && !name.trim().is_empty();
    let answers = Answers::new("Continue to ChatGPT", ButtonStyle::Primary).enabled(ready);
    match answers.show(ui, D) {
        Some(Answer::Cancel) => Some(Step::Close),
        None if !ready || !entered(ui, &field) => None,
        _ => Some(Step::Ask(Wish::Add {
            name: name.trim().to_owned(),
            default: false,
        })),
    }
}

/// The first field has the focus when a form opens.
fn start_in(ui: &Ui, field: &egui::Response) {
    let id = Id::new("ai-connection-start");
    let pass = ui.ctx().cumulative_pass_nr();
    let last: Option<u64> = ui.data(|data| data.get_temp(id));
    ui.data_mut(|data| data.insert_temp(id, pass));
    if last.is_none_or(|last| last + 2 < pass) {
        field.request_focus();
    }
}

fn entered(ui: &Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
}

impl KeyForm {
    pub fn blank(kind: KeyUse) -> Form {
        Form::Key(Self {
            kind,
            service: Service::Claude,
            name: String::new(),
            address: String::new(),
            key: SecretText(String::new()),
            field: None,
            sent: false,
            problem: None,
        })
    }

    pub fn replacing(row: &Row) -> Form {
        let mut form = Self::blank(KeyUse::Instead(row.clone()));
        if let Form::Key(form) = &mut form {
            form.service = row.service.unwrap_or(Service::Claude);
            form.address = row.address.clone().unwrap_or_default();
        }
        form
    }

    /// The key goes to the host and stays here until the service has taken it.
    fn command(&self, view: &View) -> Command {
        let address = self.address.trim().trim_end_matches('/');
        if let KeyUse::Instead(row) = &self.kind
            && let Source::Connection(id) = &row.source
            && row.service == Some(self.service)
            && row.address.as_deref().unwrap_or_default() == address
            && !self.key.0.trim().is_empty()
        {
            return Command::Replace {
                at: view.at.clone(),
                id: id.clone(),
                key: self.key.clone(),
            };
        }
        let (default, instead_of) = match &self.kind {
            KeyUse::Default => (true, None),
            KeyUse::Extra => (false, None),
            KeyUse::Instead(row) => match &row.source {
                Source::Connection(id) => (row.default, Some(id.clone())),
                Source::Profile(_) => (row.default, None),
            },
        };
        let name = match &self.kind {
            KeyUse::Extra => self.name.trim().to_owned(),
            _ => view.free_name(match self.service {
                Service::Other => host(address).unwrap_or("My service"),
                service => service.label(),
            }),
        };
        Command::Add {
            service: self.service,
            name,
            address: address.to_owned(),
            key: self.key.clone(),
            default,
            instead_of,
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View) -> Option<Step> {
        let extra = matches!(self.kind, KeyUse::Extra);
        let title = if extra { "Add API key" } else { "Use a key" };
        Words::Title.show(ui, D, title);
        let taken = extra && view.name_taken(&self.name, None);
        let fields = ui.add_enabled_ui(!self.sent, |ui| {
            if extra {
                self.named(ui, taken);
            }
            self.fields(ui, !extra)
        });
        if let Some(problem) = &self.problem {
            Words::Problem.show(ui, D, problem);
        }
        let filled = match self.service {
            Service::Other => !self.address.trim().is_empty(),
            _ => !self.key.0.trim().is_empty(),
        };
        let named = !extra || !taken && !self.name.trim().is_empty();
        let ready = !self.sent && filled && named;
        let label = match (self.sent, extra) {
            (true, _) => "Checking the key…",
            (_, true) => "Add key",
            _ => "Use this key",
        };
        let answers = Answers::new(label, ButtonStyle::Primary).enabled(ready);
        let send = match answers.show(ui, D) {
            Some(Answer::Cancel) if self.sent => return Some(Step::Send(Command::Dismiss)),
            Some(Answer::Cancel) => return Some(Step::Close),
            answer => answer.is_some() || ready && fields.inner,
        };
        send.then(|| {
            self.sent = true;
            self.problem = None;
            Step::Send(self.command(view))
        })
    }

    fn named(&mut self, ui: &mut Ui, taken: bool) {
        let field = Field::line("Connection name", "Work", NAME_LIMIT);
        let field = field.show(ui, D, &mut self.name);
        start_in(ui, &field);
        if taken {
            Words::Problem.show(ui, D, "Choose a different name.");
        } else {
            Words::Small.show(ui, D, "Use this name when choosing an AI for Geni.");
        }
    }

    /// Returns whether Enter was pressed after the key.
    fn fields(&mut self, ui: &mut Ui, first: bool) -> bool {
        let choices = Service::ALL.map(|service| (service, service.label()));
        let select = Select {
            label: "Service",
            choices: &choices,
        };
        if select.show(ui, D, &mut self.service) {
            self.problem = None;
        }
        if self.service == Service::Other {
            let field = Field::line("Address", "https://openrouter.ai/api/v1", ADDRESS_LIMIT);
            field.show(ui, D, &mut self.address);
            Words::Small.show(ui, D, "An OpenAI-compatible service, such as OpenRouter, Groq, or a model on this computer with Ollama.");
        }
        let field = Field::line("Key", "", KEY_LIMIT).secret();
        let field = field.show(ui, D, &mut self.key.0);
        if first {
            start_in(ui, &field);
        }
        self.field = Some(field.id);
        let words = match (self.service, local(&self.address)) {
            (Service::Other, true) => "A model on this computer works without a key.",
            _ => "Saved encrypted on this computer. The service bills you for what Togle uses.",
        };
        Words::Small.show(ui, D, words);
        entered(ui, &field)
    }
}

impl Pick {
    pub fn model(source: &Source) -> Self {
        Self {
            job: None,
            source: Some(source.clone()),
            filter: String::new(),
        }
    }

    pub fn job(job: Job) -> Self {
        Self {
            job: Some(job),
            source: None,
            filter: String::new(),
        }
    }

    /// The list that the host has to read first.
    pub fn wants(&self) -> Option<Command> {
        self.source.clone().map(|source| Command::Models {
            source,
            refresh: false,
        })
    }

    fn show(&mut self, ui: &mut Ui, view: &View) -> Option<Step> {
        Words::Title.show(ui, D, self.job.map_or("Choose a model", Job::label));
        let row = self.source.as_ref().map(|source| view.row(source));
        let step = match row {
            None => self.accounts(ui, view),
            // Another window removed it.
            Some(None) => return Some(Step::Close),
            Some(Some(row)) => {
                Words::Small.show(ui, D, format!("{} · {}", row.name, row.detail()));
                self.models(ui, view, row)
            }
        };
        let foot = actions(ui, D, |ui| {
            let cancel = small_button(ui, D, "Cancel", SmallStyle::Plain, true);
            if cancel.clicked() {
                return Some(Step::Close);
            }
            let source = self.source.clone()?;
            let again = small_button(ui, D, "Refresh the list", SmallStyle::Quiet, true);
            if again.clicked() {
                let refresh = true;
                return Some(Step::Send(Command::Models { source, refresh }));
            }
            if self.job.is_some()
                && small_button(ui, D, "Another account", SmallStyle::Quiet, true).clicked()
            {
                self.source = None;
                self.filter.clear();
            }
            None
        });
        step.or(foot)
    }

    /// The account that does this work.
    fn accounts(&mut self, ui: &mut Ui, view: &View) -> Option<Step> {
        let job = self.job?;
        let now = view.routes.iter().find(|route| route.job == job);
        let route = |to| Command::Route {
            at: view.at.clone(),
            job,
            to,
        };
        let mut step = None;
        if job != Job::Planning {
            let same = format!("Same as {}", Job::Planning.label());
            let on = now.is_some_and(|route| route.follows);
            let item = Item::new(&same, "").check(on);
            if item.show(ui, D, true).clicked() {
                step = Some(Step::Send(route(None)));
            }
        }
        for row in &view.rows {
            let on = now.is_some_and(|route| !route.follows && route.source == row.source);
            let detail = row.detail();
            let shown = ui.push_id(&row.name, |ui| {
                let item = Item::new(&row.name, &detail).check(on);
                item.show(ui, D, row.state != State::SignedOut)
            });
            if shown.inner.clicked() {
                self.source = Some(row.source.clone());
                step = self.wants().map(Step::Send);
            }
        }
        step
    }

    fn models(&mut self, ui: &mut Ui, view: &View, row: &Row) -> Option<Step> {
        let source = &row.source;
        let list = view.models.as_ref().filter(|list| list.source == *source);
        let Some(list) = list.filter(|list| !list.loading) else {
            Words::Note.show(ui, D, "Loading models…");
            return None;
        };
        if let Some(problem) = &list.problem {
            Words::Problem.show(ui, D, problem);
        }
        let used = match self.job {
            None => row.model.as_deref(),
            Some(job) => {
                let mut routes = view.routes.iter();
                let route = routes
                    .find(|route| route.job == job && !route.follows && route.source == *source);
                route.and_then(|route| route.chosen.as_deref())
            }
        };
        let own = row.model.as_deref().unwrap_or_default();
        let mut choice = None;
        if self.job.is_some() {
            let detail = if own.is_empty() {
                "The usual model of this account".to_owned()
            } else {
                format!("The model of this account · {own}")
            };
            let item = Item::new("Automatic", &detail).check(used.is_none());
            if item.show(ui, D, true).clicked() {
                choice = Some(None);
            }
        }
        if list.rows.len() > 7 {
            Field::search("Find a model", "Find a model").show(ui, D, &mut self.filter);
        }
        let filter = self.filter.trim().to_lowercase();
        let mut found = list.rows.iter().filter(|model| {
            let words = format!("{} {}", model.label, model.id).to_lowercase();
            words.contains(&filter)
        });
        let area = ScrollArea::vertical()
            .max_height(300.)
            .auto_shrink([false, true]);
        area.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let mut none = true;
            for model in &mut found {
                none = false;
                let detail = if model.id == model.label {
                    ""
                } else {
                    &model.id
                };
                let item = Item::new(&model.label, detail);
                let item = item.check(used == Some(model.id.as_str()));
                let shown = ui.push_id(&model.id, |ui| item.show(ui, D, true));
                if shown.inner.clicked() {
                    choice = Some(Some(model.id.clone()));
                }
            }
            if none && list.problem.is_none() {
                Words::Note.show(ui, D, "No matching models.");
            }
        });
        let at = view.at.clone();
        let (model, source) = (choice?, source.clone());
        Some(Step::Send(match (self.job, source) {
            (Some(job), source) => {
                let to = Some(Choice { source, model });
                Command::Route { at, job, to }
            }
            (None, Source::Connection(id)) => {
                let model = model?;
                Command::Model { at, id, model }
            }
            (None, Source::Profile(_)) => return Some(Step::Close),
        }))
    }
}
