//! The AI accounts that Geni can use besides Codex profiles: named keys, compatible servers and models on this
//! computer. One sealed record holds them all. A key is saved only after its service listed a model with it.
use super::{
    Geni,
    account::digest,
    api::{Credential, wire},
    models::{self, Catalog},
    new_context,
    storage::{self, Kept, Kind, Record},
};
use crate::codex::Profiles;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
};
use togle_session::{
    AgentProfile, GeniConnection, Provider, SecretText,
    geni_connections::{
        ADDRESS_LIMIT, Check, Choice, Command, Job, MAX_CONNECTIONS, Models, NAME_LIMIT, Route,
        Row, Service, Source, State, View, host, local,
    },
    geni_manage::MISSING,
    models::ModelOption,
};

mod old;
#[cfg(test)]
mod tests;

/// The connection that came from the single key of earlier versions.
pub(super) const FIRST: &str = "openai";
const FORMAT: u8 = 1;
const CHANGED: &str = "The connection changed. Pick the model again.";
const BUSY: &str = "Wait for Geni to finish before changing its AI connection.";
const NO_CHAT: &str = "Choose a connection with a chat model.";
const REMOVED: &str = "This AI connection was removed. Choose another in Settings.";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub id: String,
    pub name: String,
    pub credential: Credential,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Slot {
    Known(Box<Entry>),
    /// Saved by a newer version. It stays as it is.
    Newer(serde_json::Value),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Book {
    format: u8,
    revision: String,
    entries: Vec<Slot>,
    /// Work that runs on a model of its own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    routes: BTreeMap<Job, Choice>,
    /// Which key of an earlier version is in here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    taken: Option<String>,
}

impl Book {
    fn record(root: &Path) -> Record {
        Record::new(root, Kind::Connections, "")
    }

    pub fn load(root: &Path) -> Result<Self> {
        let record = Self::record(root);
        let saved = record.read(Self::check)?;
        // A store that can't be read now holds back only a workspace without connections of its own.
        let taken = saved.as_ref().and_then(|book| book.taken.as_deref());
        let old = match old::load(root, taken) {
            Err(error) if saved.is_none() => return Err(error),
            Err(_) => {
                old::skip(root);
                None
            }
            Ok(old) => old,
        };
        let mut book = saved.unwrap_or_else(|| Self {
            format: FORMAT,
            revision: "first".into(),
            entries: Vec::new(),
            routes: BTreeMap::new(),
            taken: None,
        });
        if let Some((key, mark)) = old {
            book.join(root, key)?;
            book.taken = Some(mark);
            // Without a device key Geni keeps working with the key in its old place.
            let kept = record.write(&book).and_then(|()| record.read(Self::check));
            if kept.is_ok_and(|kept| kept.is_some_and(|kept| kept.taken == book.taken)) {
                old::skip(root);
                record.settled();
            } else {
                record.keeps_plain(Kept::NotSealed);
            }
        }
        Ok(book)
    }

    /// Takes in the one key of an earlier version, which can run once more after this one. That key stays the one in
    /// use. Another key that came first moves beside it with its own memory.
    fn join(&mut self, root: &Path, mut later: Entry) -> Result<()> {
        if let Some(first) = self.entry(FIRST).map(|first| first.credential.clone()) {
            if first.key.0 == later.credential.key.0 {
                let [from, to] = [&later.credential.context, &first.context]
                    .map(|context| digest(("workspace", context)));
                storage::hand_over(root, &from?, &to?);
                later.credential.context = first.context;
                later.name = self
                    .entry(FIRST)
                    .map_or(later.name, |first| first.name.clone());
            } else {
                self.room()?;
                let id = new_context()?;
                for choice in self.routes.values_mut() {
                    if choice.source == Source::Connection(FIRST.into()) {
                        choice.source = Source::Connection(id.clone());
                    }
                }
                let earlier = self.entry_mut(FIRST)?;
                earlier.id = id;
                if earlier.name == later.name {
                    earlier.name.push_str(" (earlier key)");
                }
            }
        }
        self.put(later)
    }

    fn check(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        ensure!(
            self.format == FORMAT
                && !self.revision.is_empty()
                && self.entries.len() <= MAX_CONNECTIONS
                && self.entries().all(|entry| ids.insert(&entry.id)),
            "Unsupported AI connections."
        );
        Ok(())
    }

    fn save(&mut self, root: &Path) -> Result<()> {
        self.revision = new_context()?;
        Self::record(root).write(self)
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> + Clone {
        self.entries.iter().filter_map(|slot| match slot {
            Slot::Known(entry) => Some(&**entry),
            Slot::Newer(_) => None,
        })
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries().find(|entry| entry.id == id)
    }

    fn entry_mut(&mut self, id: &str) -> Result<&mut Entry> {
        self.entries
            .iter_mut()
            .find_map(|slot| match slot {
                Slot::Known(entry) if entry.id == id => Some(&mut **entry),
                _ => None,
            })
            .context(CHANGED)
    }

    fn put(&mut self, entry: Entry) -> Result<()> {
        if let Ok(kept) = self.entry_mut(&entry.id) {
            *kept = entry;
            return Ok(());
        }
        self.room()?;
        self.entries.push(Slot::Known(Box::new(entry)));
        Ok(())
    }

    /// Work that ran on it follows chat and planning again.
    fn remove(&mut self, id: &str) {
        self.entries
            .retain(|slot| !matches!(slot, Slot::Known(entry) if entry.id == id));
        self.routes
            .retain(|_, choice| choice.source != Source::Connection(id.into()));
    }

    fn room(&self) -> Result<()> {
        ensure!(
            self.entries.len() < MAX_CONNECTIONS,
            "At most {MAX_CONNECTIONS} API and local connections can be saved."
        );
        Ok(())
    }

    fn name(&self, name: &str, except: Option<&str>) -> Result<String> {
        let name = name.trim();
        ensure!(
            !name.is_empty()
                && name.chars().count() <= NAME_LIMIT
                && !name.chars().any(char::is_control)
                && !crate::credentials::contains_secret(name),
            "Choose a connection type and enter a name."
        );
        ensure!(
            !self.entries().any(|entry| Some(entry.id.as_str()) != except
                && entry.name.to_lowercase() == name.to_lowercase()),
            "Choose a different name."
        );
        Ok(name.to_owned())
    }
}

/// OpenAI's key for transcription: the one in use, or else the first.
#[cfg(feature = "voice")]
pub(super) fn openai(
    root: &Path,
    review: Option<&togle_session::geni_connections::CaptionReview>,
) -> Result<Option<Credential>> {
    let book = Book::load(root)?;
    let selected = super::selection(root)?;
    caption_key(&book, &selected, review)
}

/// Read and validate the same snapshot. Never reselect another key between
/// confirming the reviewed connection and handing the credential to voice.
#[cfg(any(feature = "voice", test))]
fn caption_key(
    book: &Book,
    selection: &super::Selection,
    review: Option<&togle_session::geni_connections::CaptionReview>,
) -> Result<Option<Credential>> {
    let selected = selection.source();
    let mut keys = book
        .entries()
        .filter(|entry| entry.credential.service == Service::OpenAi)
        .filter(|entry| review.is_none() || wire::state(&entry.credential.context).usable());
    let used = keys
        .clone()
        .find(|entry| Source::Connection(entry.id.clone()) == selected);
    let key = used.or_else(|| keys.next());
    if let Some(review) = review {
        ensure!(
            review.at == digest((&book.revision, selection))?
                && key.is_some_and(|entry| entry.id == review.connection),
            "The caption account changed. Review the account again before starting."
        );
    }
    Ok(key.map(|entry| entry.credential.clone()))
}

/// The one OpenAI key, saved without a check as the command line does.
pub(super) fn save_openai(root: &Path, model: String, key: SecretText) -> Result<()> {
    let mut book = Book::load(root)?;
    let model = model.trim();
    ensure!(
        models::choices::appropriate(model) && model.len() <= 100,
        "Enter a model ID"
    );
    let saved = book.entry(FIRST).map(|entry| entry.credential.clone());
    let replaced = !key.0.trim().is_empty();
    let (key, context) = if !replaced {
        let saved = saved.context("Enter an OpenAI API key")?;
        (saved.key.clone(), saved.context.clone())
    } else {
        // Another key can belong to another account.
        (SecretText(key.0.trim().to_owned()), new_context()?)
    };
    ensure!(
        key.0.len() >= 16 && valid_key(&key.0),
        "Enter an OpenAI API key"
    );
    let name = book.entry(FIRST).map(|entry| entry.name.clone());
    book.put(Entry {
        id: FIRST.into(),
        name: name.unwrap_or_else(|| Service::OpenAi.label().into()),
        credential: Credential {
            service: Service::OpenAi,
            address: address(Service::OpenAi, "")?,
            model: model.into(),
            key,
            context,
        },
    })?;
    book.save(root)?;
    if replaced {
        let _ = old::forget(root);
    }
    Ok(())
}

fn valid_key(key: &str) -> bool {
    (1..=600).contains(&key.len()) && key.bytes().all(|byte| byte.is_ascii_graphic())
}

fn address(service: Service, typed: &str) -> Result<String> {
    if let Some(known) = service.address() {
        return Ok(known.to_owned());
    }
    let typed = typed.trim().trim_end_matches('/');
    let rest = typed
        .strip_prefix("https://")
        .or_else(|| typed.strip_prefix("http://"))
        .filter(|_| typed.len() <= ADDRESS_LIMIT && host(typed).is_some())
        .context("Enter a valid server URL, including http:// or https://.")?;
    ensure!(
        rest.bytes().all(|byte| byte.is_ascii_graphic()) && !rest.contains(['@', '?', '#', '\\']),
        "Use an HTTP or HTTPS server URL. Put credentials in the API key field."
    );
    Ok(typed.to_owned())
}

/// A key that its service looks at. It is forgotten unless the service lists a model.
pub(super) enum Checking {
    Running {
        entry: Box<Entry>,
        rows: Receiver<Result<Vec<ModelOption>>>,
        place: Place,
    },
    Done(Check),
}

/// What happens to a connection once its key works.
#[derive(Clone, Default)]
pub(super) struct Place {
    default: bool,
    instead_of: Option<String>,
}

/// What the settings page has open on the host.
#[derive(Default)]
pub(super) struct Desk {
    check: Option<Checking>,
    list: Catalog,
    listed: Option<Source>,
}

impl Desk {
    fn begin(&mut self, entry: Entry, place: Place) {
        let (send, rows) = mpsc::sync_channel(1);
        let credential = entry.credential.clone();
        std::thread::spawn(move || {
            let _ = send.send(wire::models(&credential));
        });
        self.check = Some(Checking::Running {
            entry: Box::new(entry),
            rows,
            place,
        });
    }

    fn running(&self) -> bool {
        matches!(self.check, Some(Checking::Running { .. }))
    }

    /// The checked connection once its service has answered.
    fn finished(&mut self) -> Option<(Entry, Place)> {
        let Some(Checking::Running { entry, rows, place }) = &mut self.check else {
            return None;
        };
        let rows = match rows.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("The check stopped.")),
            Ok(rows) => rows,
        };
        let name = entry.name.clone();
        let reason = match rows {
            Err(error) => {
                let service = match entry.credential.service {
                    Service::Other => "The service",
                    service => service.label(),
                };
                format!("{service} did not take this key: {error}")
            }
            Ok(rows) => {
                let kept = rows.iter().any(|row| row.id == entry.credential.model);
                match wire::pick(&rows) {
                    Some(first) => {
                        if !kept {
                            entry.credential.model = first.id.clone();
                        }
                        let done = ((**entry).clone(), std::mem::take(place));
                        self.check = Some(Checking::Done(Check::Added {
                            source: Source::Connection(done.0.id.clone()),
                        }));
                        return Some(done);
                    }
                    None => "This service lists no model Togle can use.".into(),
                }
            }
        };
        self.check = Some(Checking::Done(Check::Refused { name, reason }));
        None
    }

    fn view(&self) -> Option<Check> {
        Some(match self.check.as_ref()? {
            Checking::Running { entry, .. } => Check::Running {
                name: entry.name.clone(),
            },
            Checking::Done(check) => check.clone(),
        })
    }
}

/// The account and the model of one question.
pub(super) struct Engine {
    pub profile: Option<String>,
    pub credential: Option<Credential>,
    pub model: Option<String>,
}

fn sign_in(root: &Path, profile: &str) -> State {
    let account = super::account::profile(root, profile);
    match account.and_then(|account| crate::cli::worker_binding(&account)) {
        Ok((_, Some(_))) => State::Connected,
        _ => State::SignedOut,
    }
}

impl Geni {
    fn source(&self) -> Result<Source> {
        Ok(super::selection(&self.root)?.source())
    }

    fn connections_at(&self, book: &Book) -> Result<String> {
        digest((&book.revision, super::selection(&self.root)?))
    }

    /// Nothing goes to a profile that someone took off the launchers, and no other account takes its place.
    pub(super) fn engine(
        &self,
        job: Job,
        active: &GeniConnection,
        credential: Option<Credential>,
    ) -> Result<Engine> {
        let engine = self.engine_for(job, active, credential)?;
        let offered = |id: &String| super::account::offered(&self.root, id);
        ensure!(engine.profile.as_ref().is_none_or(offered), MISSING);
        Ok(engine)
    }

    /// Chat and planning run on the connection that the person sees. Other work can have a model of its own.
    fn engine_for(
        &self,
        job: Job,
        active: &GeniConnection,
        credential: Option<Credential>,
    ) -> Result<Engine> {
        if job == Job::Planning {
            return Ok(Engine {
                model: models::current(&self.root, active)?.id,
                profile: active.profile.clone(),
                credential,
            });
        }
        let mut book = Book::load(&self.root)?;
        let Some(Choice { source, model }) = book.routes.remove(&job) else {
            return Ok(Engine {
                profile: active.profile.clone(),
                credential,
                model: None,
            });
        };
        let (profile, credential) = match source {
            Source::Profile(id) => (Some(id), None),
            Source::Connection(id) => {
                let entry = book.entry(&id).context(REMOVED)?;
                (None, Some(entry.credential.clone()))
            }
        };
        Ok(Engine {
            profile,
            credential,
            model,
        })
    }

    /// Only a model that the service listed just now can be chosen.
    fn offered(&self, source: &Source, model: &str) -> Result<()> {
        ensure!(
            self.desk.listed.as_ref() == Some(source) && self.desk.list.offers(model),
            CHANGED
        );
        Ok(())
    }

    pub(crate) fn connections(
        &mut self,
        command: Command,
        phone_busy: bool,
        codex: &[AgentProfile],
        profiles: &mut Profiles,
    ) -> Result<View> {
        let mut book = Book::load(&self.root)?;
        self.desk.list.collect();
        let busy = self.busy() || phone_busy;
        if !busy && let Some((entry, place)) = self.desk.finished() {
            let source = Source::Connection(entry.id.clone());
            let replaced = place.instead_of.as_deref() == Some(FIRST) || entry.id == FIRST;
            if let Some(old) = place.instead_of {
                book.remove(&old);
            }
            book.put(entry)?;
            book.save(&self.root)?;
            if replaced {
                // Its mark keeps the replaced key out when it can't go now.
                let _ = old::forget(&self.root);
            }
            if place.default || !self.connection()?.connected() {
                self.choose(&source)?;
            }
        }
        let current = command.revision().is_none_or(|at| {
            self.connections_at(&book)
                .is_ok_and(|now| now.as_str() == at)
        });
        ensure!(current, CHANGED);
        match command {
            Command::List => {}
            Command::Dismiss => self.desk.check = None,
            Command::Add {
                service,
                name,
                address: typed,
                key,
                default,
                instead_of,
            } => {
                ensure!(
                    !self.desk.running(),
                    "Wait for the key that Geni checks now."
                );
                match &instead_of {
                    Some(id) => ensure!(book.entry(id).is_some(), CHANGED),
                    None => book.room()?,
                }
                let key = SecretText(key.0.trim().to_owned());
                ensure!(
                    valid_key(&key.0) || service == Service::Other && key.0.is_empty(),
                    if service == Service::Claude {
                        "Enter an Anthropic API key to connect this account."
                    } else {
                        "Enter an API key."
                    }
                );
                let entry = Entry {
                    id: new_context()?,
                    name: book.name(&name, instead_of.as_deref())?,
                    credential: Credential {
                        service,
                        address: address(service, &typed)?,
                        model: String::new(),
                        key,
                        context: new_context()?,
                    },
                };
                let place = Place {
                    default,
                    instead_of,
                };
                self.desk.begin(entry, place);
            }
            Command::Replace { id, key, .. } => {
                ensure!(!self.desk.running() && !busy, BUSY);
                let key = SecretText(key.0.trim().to_owned());
                ensure!(valid_key(&key.0), "Enter an API key.");
                let mut entry = book.entry(&id).context(CHANGED)?.clone();
                entry.credential.key = key;
                entry.credential.context = new_context()?;
                self.desk.begin(entry, Place::default());
            }
            Command::Rename { id, name, .. } => {
                let name = book.name(&name, Some(&id))?;
                book.entry_mut(&id)?.name = name;
                book.save(&self.root)?;
            }
            Command::Use { source, .. } => {
                ensure!(!busy, BUSY);
                self.usable(&book, &source)?;
                self.choose(&source)?;
            }
            Command::Models { source, refresh } => {
                let scope = digest((&source, self.context_of(&book, &source)?))?;
                self.desk.list.list(&scope, refresh, || match &source {
                    Source::Profile(id) => models::lookup(Some(id), None, profiles),
                    Source::Connection(id) => {
                        let key = book.entry(id).map(|entry| entry.credential.clone());
                        models::lookup(None, key, profiles)
                    }
                });
                self.desk.listed = Some(source);
            }
            Command::Model { id, model, .. } => {
                ensure!(!busy, BUSY);
                self.offered(&Source::Connection(id.clone()), &model)?;
                book.entry_mut(&id)?.credential.model = model;
                book.save(&self.root)?;
            }
            Command::Route { job, to, .. } => {
                ensure!(!busy, BUSY);
                if let Some(Choice { source, model }) = &to {
                    self.usable(&book, source)?;
                    if let Some(model) = model {
                        self.offered(source, model)?;
                    }
                }
                match (job, to) {
                    (Job::Planning, Some(Choice { source, model })) => {
                        if source != self.source()? {
                            self.choose(&source)?;
                        }
                        let (active, _) = self.active()?;
                        models::set(&self.root, &active, model)?;
                    }
                    (Job::Planning, None) => anyhow::bail!(NO_CHAT),
                    (job, Some(choice)) => {
                        book.routes.insert(job, choice);
                    }
                    (job, None) => {
                        book.routes.remove(&job);
                    }
                }
                book.save(&self.root)?;
            }
            Command::Remove { id, then, .. } => {
                let source = Source::Connection(id.clone());
                book.entry(&id).context(CHANGED)?;
                let then = then.filter(|_| self.source().is_ok_and(|used| used == source));
                if self.source()? == source {
                    ensure!(!busy, BUSY);
                }
                if let Some(next) = &then {
                    ensure!(*next != source, CHANGED);
                    self.usable(&book, next)?;
                }
                if id == FIRST {
                    old::forget(&self.root)?;
                }
                if let Some(next) = &then {
                    self.choose(next)?;
                }
                book.remove(&id);
                book.save(&self.root)?;
                if self.desk.listed == Some(source) {
                    self.desk.list = Catalog::default();
                    self.desk.listed = None;
                }
            }
        }
        self.connections_view(&book, codex)
    }

    fn usable(&self, book: &Book, source: &Source) -> Result<()> {
        match source {
            Source::Profile(id) => {
                super::account::profile(&self.root, id)?;
                ensure!(super::account::offered(&self.root, id), super::HIDDEN);
                Ok(())
            }
            Source::Connection(id) => {
                let entry = book.entry(id).context(CHANGED)?;
                ensure!(!entry.credential.model.is_empty(), NO_CHAT);
                Ok(())
            }
        }
    }

    fn context_of(&self, book: &Book, source: &Source) -> Result<String> {
        Ok(match source {
            Source::Connection(id) => book.entry(id).context(CHANGED)?.credential.context.clone(),
            Source::Profile(id) => {
                let account = super::account::profile(&self.root, id)?;
                crate::cli::assistant_generation(&account)?
            }
        })
    }

    fn connections_view(&self, book: &Book, codex: &[AgentProfile]) -> Result<View> {
        let default = self.source()?;
        let mut rows: Vec<Row> = codex
            .iter()
            .filter(|profile| profile.provider == Provider::Codex)
            .map(|profile| {
                let source = Source::Profile(profile.id.clone());
                Row {
                    default: source == default,
                    source,
                    name: profile.name.clone(),
                    service: None,
                    local: false,
                    address: None,
                    model: None,
                    state: sign_in(&self.root, &profile.id),
                    spaces: Vec::new(),
                }
            })
            .collect();
        rows.extend(book.entries().map(|entry| {
            let source = Source::Connection(entry.id.clone());
            let to = &entry.credential;
            Row {
                default: source == default,
                source,
                name: entry.name.clone(),
                service: Some(to.service),
                local: local(&to.address),
                address: (to.service == Service::Other).then(|| to.address.clone()),
                model: (!to.model.is_empty()).then(|| to.model.clone()),
                state: wire::state(&to.context),
                spaces: Vec::new(),
            }
        }));
        // The one in use comes first.
        rows.sort_by_key(|row| !row.default);
        let routes = self.routes(book, &default, &rows)?;
        let models = self.desk.listed.as_ref().map(|source| Models {
            source: source.clone(),
            rows: self.desk.list.rows().to_vec(),
            loading: self.desk.list.loading(),
            problem: self.desk.list.problem(),
        });
        Ok(View {
            at: self.connections_at(book)?,
            rows,
            routes,
            check: self.desk.view(),
            models,
            space: None,
        })
    }

    fn routes(&self, book: &Book, default: &Source, rows: &[Row]) -> Result<Vec<Route>> {
        let Some(main) = rows.iter().find(|row| row.source == *default) else {
            return Ok(Vec::new());
        };
        let (active, _) = self.active()?;
        let chat = models::current(&self.root, &active)?.id;
        Ok(Job::ALL
            .into_iter()
            .map(|job| {
                let choice = book.routes.get(&job).filter(|_| job != Job::Planning);
                let row = choice.map_or(Some(main), |choice| {
                    rows.iter().find(|row| row.source == choice.source)
                });
                let model = match choice {
                    Some(choice) => choice.model.clone(),
                    None => chat.clone().filter(|_| job == Job::Planning),
                };
                Route {
                    job,
                    source: choice.map_or(default, |choice| &choice.source).clone(),
                    name: row.map_or("Removed", |row| &row.name).into(),
                    chosen: model.clone(),
                    model: model.or_else(|| row.and_then(|row| row.model.clone())),
                    usable: row.is_some_and(|row| row.state.usable()),
                    follows: choice.is_none() && job != Job::Planning,
                }
            })
            .collect())
    }
}
