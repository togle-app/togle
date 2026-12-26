//! What someone fills in about the AI accounts: another ChatGPT account, a
//! key, and one model of a list.
use super::Wish;
use crate::{
    pages::settings::{self as kit, Block, Button, Choice, Field, Line, Row as Setting},
    view::Look,
};
use egui::Context;
use togle_session::{
    SecretText,
    geni_connections::{
        ADDRESS_LIMIT, Choice as Route, Command, Job, NAME_LIMIT, Row, Service, Source, State,
        View, host, local,
    },
};

const KEY_LIMIT: usize = 600;
const KEY: &str = "Key";
/// A shorter list of models needs no search.
const SEARCHED: usize = 7;

pub(super) enum Form {
    /// The name of another ChatGPT account.
    Plan(String),
    Key(KeyForm),
    Models(Models),
}

/// What a press in a form asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Save,
    Service(Service),
    /// The account that does a kind of work.
    Account(Source),
    /// The same model as for chat and planning.
    Follow,
    /// The usual model of the account.
    Automatic,
    Model(String),
    /// Asks the service for its models again.
    Refresh,
    /// Back to the accounts.
    Others,
}

/// What comes of a press.
#[derive(Default)]
pub(super) struct Done {
    pub close: bool,
    pub command: Option<Command>,
    pub wish: Option<Wish>,
}

impl Done {
    fn sent(command: Command) -> Self {
        Self {
            command: Some(command),
            ..Self::default()
        }
    }

    fn closing(mut self) -> Self {
        self.close = true;
        self
    }
}

/// What a key is for.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyUse {
    /// Geni answers with it.
    Default,
    /// It stands beside the others, under a name of its own.
    Extra,
    /// Live captions and private answers in a meeting. They need OpenAI.
    Live,
    /// It takes the place of this one.
    Instead(Row),
}

pub(super) struct KeyForm {
    kind: KeyUse,
    service: Service,
    name: String,
    address: String,
    pub key: SecretText,
    pub sent: bool,
    pub problem: Option<String>,
}

/// One model for a kind of work, or the model of one connection.
pub(super) struct Models {
    job: Option<Job>,
    source: Option<Source>,
    filter: String,
}

/// The field of a key keeps nothing that was in it.
pub(super) fn forget(ctx: &Context) {
    kit::forget(ctx, KEY);
}

impl Form {
    pub fn edited(&self) -> bool {
        match self {
            Self::Plan(name) => !name.trim().is_empty(),
            Self::Key(form) => {
                let before = match &form.kind {
                    KeyUse::Instead(row) => row.address.as_deref().unwrap_or_default(),
                    _ => "",
                };
                let named = matches!(form.kind, KeyUse::Extra) && !form.name.trim().is_empty();
                named || form.address != before
            }
            Self::Models(_) => false,
        }
    }

    pub fn act(&mut self, act: Act, view: &View) -> Option<Done> {
        match self {
            Self::Plan(name) => (act == Act::Save).then(|| Done {
                close: true,
                command: None,
                wish: Some(Wish::Add {
                    name: name.trim().to_owned(),
                    default: false,
                }),
            }),
            Self::Key(form) => match act {
                Act::Service(service) => {
                    form.service = service;
                    form.problem = None;
                    None
                }
                Act::Save => {
                    form.sent = true;
                    form.problem = None;
                    Some(Done::sent(form.command(view)))
                }
                _ => None,
            },
            Self::Models(models) => models.act(act, view),
        }
    }

    pub fn block<'a, K: Clone + 'a>(
        &'a mut self,
        view: &View,
        wrap: impl Fn(Act) -> K + Copy,
        close: K,
    ) -> Block<'a, K> {
        match self {
            Self::Plan(name) => plan(name, view, wrap, close),
            Self::Key(form) => form.block(view, wrap, close),
            Self::Models(models) => models.block(view, wrap, close),
        }
    }
}

fn plan<'a, K: Clone + 'a>(
    name: &'a mut String,
    view: &View,
    wrap: impl Fn(Act) -> K + Copy,
    close: K,
) -> Block<'a, K> {
    let taken = view.name_taken(name, None);
    let ready = !taken && !name.trim().is_empty();
    let save = wrap(Act::Save);
    let field = Field::new("Account name", name)
        .hint("Work")
        .limit(NAME_LIMIT)
        .start()
        .enter(ready.then(|| save.clone()));
    let words = "Choose the matching ChatGPT account in your browser.";
    Block::form()
        .line(Line::Title("Add ChatGPT".into()))
        .line(field)
        .line(if taken {
            Line::Problem("Choose a different name.".into())
        } else {
            Line::Small(words.into())
        })
        .line(Line::Buttons(vec![
            Button::new(Look::Plain, "Cancel", close),
            Button::new(Look::Primary, "Continue to ChatGPT", save).when(ready),
        ]))
}

impl KeyForm {
    pub fn blank(kind: KeyUse, view: &View) -> Self {
        let live = kind == KeyUse::Live;
        Self {
            name: if live {
                view.free_name(Service::OpenAi.label())
            } else {
                String::new()
            },
            service: if live {
                Service::OpenAi
            } else {
                Service::Claude
            },
            kind,
            address: String::new(),
            key: SecretText(String::new()),
            sent: false,
            problem: None,
        }
    }

    pub fn replacing(row: &Row) -> Self {
        Self {
            service: row.service.unwrap_or(Service::Claude),
            name: String::new(),
            address: row.address.clone().unwrap_or_default(),
            kind: KeyUse::Instead(row.clone()),
            key: SecretText(String::new()),
            sent: false,
            problem: None,
        }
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
            KeyUse::Extra | KeyUse::Live => (false, None),
            KeyUse::Instead(row) => match &row.source {
                Source::Connection(id) => (row.default, Some(id.clone())),
                Source::Profile(_) => (row.default, None),
            },
        };
        let name = match &self.kind {
            KeyUse::Extra | KeyUse::Live => self.name.trim().to_owned(),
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

    fn block<'a, K: Clone + 'a>(
        &'a mut self,
        view: &View,
        wrap: impl Fn(Act) -> K + Copy,
        close: K,
    ) -> Block<'a, K> {
        let named = matches!(self.kind, KeyUse::Extra | KeyUse::Live);
        let taken = named && view.name_taken(&self.name, None);
        let open = !self.sent;
        let filled = match self.service {
            Service::Other => !self.address.trim().is_empty(),
            _ => !self.key.0.trim().is_empty(),
        };
        let ready = open && filled && (!named || !taken && !self.name.trim().is_empty());
        let (title, save) = match self.kind {
            KeyUse::Extra => ("Add API key", "Add key"),
            KeyUse::Live => ("Connect live meeting AI", "Connect"),
            _ => ("Use a key", "Use this key"),
        };
        let mut block = Block::form().line(Line::Title(title.into()));
        if self.kind == KeyUse::Live {
            let words = "Live captions, transcripts of recordings and online dictation use this OpenAI key. Geni’s other work keeps its account.";
            block = block.line(Line::Small(words.into()));
        }
        if named {
            let first = self.kind == KeyUse::Extra;
            let field = Field::new("Connection name", &mut self.name).hint("Work");
            let field = field.limit(NAME_LIMIT).enabled(open);
            block = block.line(if first { field.start() } else { field });
            block = block.line(if taken {
                Line::Problem("Choose a different name.".into())
            } else {
                Line::Small("Use this name when choosing an AI for Geni.".into())
            });
        }
        if self.kind != KeyUse::Live {
            let chosen = Service::ALL.iter().position(|own| *own == self.service);
            let services =
                Service::ALL.map(|own| (own.label().to_owned(), wrap(Act::Service(own))));
            let row = Setting::new("Service");
            block = block.line(if open {
                row.pick(chosen, services.into())
            } else {
                row.note(self.service.label())
            });
        }
        let cost = match self.service {
            Service::Other if local(&self.address) => {
                "A model on this computer works without a key."
            }
            _ => "Saved encrypted on this computer. The service bills you for what Togle uses.",
        };
        if self.service == Service::Other {
            let field = Field::new("Address", &mut self.address);
            let field = field.hint("https://openrouter.ai/api/v1");
            block = block.line(field.limit(ADDRESS_LIMIT).enabled(open));
            let words = "An OpenAI-compatible service, such as OpenRouter, Groq, or a model on this computer with Ollama.";
            block = block.line(Line::Small(words.into()));
        }
        let save_act = wrap(Act::Save);
        let field = Field::new(KEY, &mut self.key.0).secret().limit(KEY_LIMIT);
        let field = field.enabled(open).enter(ready.then(|| save_act.clone()));
        block = block.line(if self.kind == KeyUse::Extra {
            field
        } else {
            field.start()
        });
        block = block.line(Line::Small(cost.into()));
        block = block.lines(self.problem.clone().map(Line::Problem));
        let save = if open { save } else { "Checking the key…" };
        block.line(Line::Buttons(vec![
            Button::new(Look::Plain, "Cancel", close),
            Button::new(Look::Primary, save, save_act).when(ready),
        ]))
    }
}

impl Models {
    pub fn of(source: Source) -> Self {
        Self {
            job: None,
            source: Some(source),
            filter: String::new(),
        }
    }

    pub fn for_job(job: Job) -> Self {
        Self {
            job: Some(job),
            source: None,
            filter: String::new(),
        }
    }

    /// Starts with the models of this account.
    pub fn with(mut self, source: Source) -> Self {
        self.source = Some(source);
        self
    }

    /// The account that shows is gone.
    pub fn lost(&self, view: &View) -> bool {
        let source = self.source.as_ref();
        source.is_some_and(|source| view.row(source).is_none())
    }

    /// The list that the host has to read first.
    pub fn wants(&self) -> Option<Command> {
        self.source.clone().map(|source| Command::Models {
            source,
            refresh: false,
        })
    }

    fn act(&mut self, act: Act, view: &View) -> Option<Done> {
        let at = view.at.clone();
        match act {
            Act::Account(source) => {
                self.source = Some(source);
                self.wants().map(Done::sent)
            }
            Act::Others => {
                self.source = None;
                self.filter.clear();
                None
            }
            Act::Refresh => {
                let source = self.source.clone()?;
                let refresh = true;
                Some(Done::sent(Command::Models { source, refresh }))
            }
            Act::Follow => {
                let (job, to) = (self.job?, None);
                Some(Done::sent(Command::Route { at, job, to }).closing())
            }
            Act::Automatic | Act::Model(_) => {
                let model = match act {
                    Act::Model(model) => Some(model),
                    _ => None,
                };
                let source = self.source.clone()?;
                let command = match (self.job, source) {
                    (Some(job), source) => {
                        let to = Some(Route { source, model });
                        Command::Route { at, job, to }
                    }
                    (None, Source::Connection(id)) => {
                        let model = model?;
                        Command::Model { at, id, model }
                    }
                    (None, Source::Profile(_)) => return Some(Done::default().closing()),
                };
                Some(Done::sent(command).closing())
            }
            Act::Save | Act::Service(_) => None,
        }
    }

    fn block<'a, K: Clone + 'a>(
        &'a mut self,
        view: &View,
        wrap: impl Fn(Act) -> K + Copy,
        close: K,
    ) -> Block<'a, K> {
        let title = self.job.map_or("Choose a model", Job::label);
        let mut block = Block::form().line(Line::Title(title.into()));
        let mut buttons = vec![Button::new(Look::Plain, "Cancel", close)];
        let row = self.source.as_ref().and_then(|source| view.row(source));
        let Some(row) = row else {
            block = block.line(Line::List(self.accounts(view, wrap)));
            return block.line(Line::Buttons(buttons));
        };
        if self.job.is_some() {
            buttons.push(Button::new(
                Look::Soft,
                "Another account",
                wrap(Act::Others),
            ));
        }
        buttons.push(Button::new(
            Look::Soft,
            "Refresh the list",
            wrap(Act::Refresh),
        ));
        block = block.line(Line::Small(format!("{} · {}", row.name, row.detail())));
        let list = view
            .models
            .as_ref()
            .filter(|list| list.source == row.source);
        let Some(list) = list.filter(|list| !list.loading) else {
            block = block.line(Line::Small("Loading models…".into()));
            return block.line(Line::Buttons(buttons));
        };
        block = block.lines(list.problem.clone().map(Line::Problem));
        let used = match self.job {
            None => row.model.as_deref(),
            Some(job) => {
                let mut routes = view.routes.iter();
                let route = routes
                    .find(|route| route.job == job && !route.follows && route.source == row.source);
                route.and_then(|route| route.chosen.as_deref())
            }
        };
        let filter = self.filter.trim().to_lowercase();
        if list.rows.len() > SEARCHED {
            let field = Field::new("Find a model", &mut self.filter);
            block = block.line(field.limit(100).start());
        }
        let mut lines = Vec::new();
        if self.job.is_some() {
            let own = row.model.as_deref().unwrap_or_default();
            let detail = if own.is_empty() {
                "The usual model of this account".to_owned()
            } else {
                format!("The model of this account · {own}")
            };
            let press = wrap(Act::Automatic);
            lines.push(
                Choice::new("Automatic", press)
                    .note(detail)
                    .on(used.is_none()),
            );
        }
        let found = list.rows.iter().filter(|model| {
            let words = format!("{} {}", model.label, model.id).to_lowercase();
            words.contains(&filter)
        });
        lines.extend(found.map(|model| {
            let press = wrap(Act::Model(model.id.clone()));
            let choice = Choice::new(model.label.clone(), press);
            let choice = choice.on(used == Some(model.id.as_str()));
            if model.id == model.label {
                choice
            } else {
                choice.note(model.id.clone())
            }
        }));
        let none = lines.is_empty() && list.problem.is_none();
        block = block.line(Line::List(lines));
        if none {
            block = block.line(Line::Small("No matching models.".into()));
        }
        block.line(Line::Buttons(buttons))
    }

    /// The accounts that can do this work.
    fn accounts<K>(&self, view: &View, wrap: impl Fn(Act) -> K + Copy) -> Vec<Choice<K>> {
        let now = view.routes.iter().find(|route| Some(route.job) == self.job);
        let mut lines = Vec::new();
        if self.job != Some(Job::Planning) {
            let same = format!("Same as {}", Job::Planning.label());
            let on = now.is_some_and(|route| route.follows);
            lines.push(Choice::new(same, wrap(Act::Follow)).on(on));
        }
        lines.extend(view.rows.iter().map(|row| {
            let on = now.is_some_and(|route| !route.follows && route.source == row.source);
            let press = wrap(Act::Account(row.source.clone()));
            Choice::new(row.name.clone(), press)
                .note(row.detail())
                .on(on)
                .when(row.state != State::SignedOut)
        }));
        lines
    }
}
