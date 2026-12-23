//! An account-scoped preference for Ask Geni. The CLI, saved connection,
//! meetings and inbox workers never read or modify this preference.
use super::{
    Geni,
    account::{account, digest},
    api::{Credential, wire},
    new_context,
    storage::{Kind, Record},
};
use crate::codex::Profiles;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use togle_session::{
    GeniConnection,
    models::{ChatModel, ModelCommand, ModelOption, ModelView},
};

pub(crate) mod choices;

const LIFETIME: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(25);
const CHANGED: &str = "The chat model changed. Refresh the list before choosing again.";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preference {
    revision: String,
    id: Option<String>,
}

pub(super) fn take_over(record: &Record) -> Result<()> {
    Preference::read(record).map(drop)
}

impl Preference {
    fn read(record: &Record) -> Result<Option<Self>> {
        let check = |value: &Self| {
            ensure!(
                value.revision.len() == 32
                    && value.revision.bytes().all(|b| b.is_ascii_hexdigit())
                    && value.id.as_deref().is_none_or(choices::appropriate),
                "Invalid chat model setting."
            );
            Ok(())
        };
        record.adopt(check, |saved, later| {
            *saved = later;
            true
        })
    }
}

struct Settings {
    record: Record,
    scope: String,
    value: Preference,
}

impl Settings {
    fn read(root: &Path, connection: &GeniConnection) -> Result<Self> {
        let owner = account(root, connection)?;
        let record = Record::new(root, Kind::Model, &owner);
        let scope = digest((&owner, &connection.context))?;
        let value = Preference::read(&record)?.unwrap_or_else(|| Preference {
            revision: "default".into(),
            id: None,
        });
        Ok(Self {
            record,
            scope,
            value,
        })
    }

    fn at(&self) -> Result<String> {
        digest((&self.scope, &self.value))
    }

    fn save(&mut self, at: &str, id: Option<String>, catalog: &Catalog) -> Result<()> {
        ensure!(self.at()? == at, CHANGED);
        if let Some(id) = &id {
            ensure!(
                catalog.valid(&self.scope) && catalog.rows.iter().any(|row| row.id == *id),
                "Refresh the list and choose a model offered by this connection."
            );
        }
        self.set(id)
    }

    fn set(&mut self, id: Option<String>) -> Result<()> {
        // Keep a fresh revision on reset too, including A -> B -> A changes.
        let value = Preference {
            revision: new_context()?,
            id,
        };
        self.record.write(&value)?;
        self.value = value;
        Ok(())
    }
}

pub(super) fn current(root: &Path, connection: &GeniConnection) -> Result<ChatModel> {
    Ok(ChatModel {
        id: Settings::read(root, connection)?.value.id,
    })
}

/// The caller has checked that the account offers this model.
pub(super) fn set(root: &Path, connection: &GeniConnection, id: Option<String>) -> Result<()> {
    Settings::read(root, connection)?.set(id)
}

type Listing = Result<Vec<ModelOption>>;
/// Asks an account for its models. It can take a while, so it runs on a thread of its own.
pub(super) type Lookup = Box<dyn FnOnce() -> Listing + Send>;

pub(super) fn lookup(
    profile: Option<&str>,
    credential: Option<Credential>,
    profiles: &mut Profiles,
) -> Lookup {
    let profile = profile.map(|id| profiles.geni(id));
    Box::new(move || match profile {
        Some(profile) => profile.and_then(|value| value.models()),
        None => wire::models(&credential.context("Missing connection")?),
    })
}

/// Only one listing is held, and it is valid only for the connection and
/// account generation which produced it. Never wait on a provider in the host loop.
#[derive(Default)]
pub(super) struct Catalog {
    scope: String,
    expires: Option<Instant>,
    loading: Option<Receiver<Listing>>,
    rows: Vec<ModelOption>,
    problem: Option<String>,
}

impl Catalog {
    fn valid(&self, scope: &str) -> bool {
        scope == self.scope && self.expires.is_some_and(|end| Instant::now() < end)
    }

    fn finish(&mut self, result: Listing) {
        self.loading = None;
        self.expires = Some(Instant::now() + LIFETIME);
        match result {
            Ok(rows) if !rows.is_empty() => self.rows = rows,
            Ok(_) => self.problem = Some("This connection listed no chat models.".into()),
            Err(_) => {
                self.problem =
                    Some("Could not load models. Check this connection and try Refresh.".into())
            }
        }
    }

    pub(super) fn offers(&self, id: &str) -> bool {
        self.valid(&self.scope) && self.rows.iter().any(|row| row.id == *id)
    }

    pub(super) fn rows(&self) -> &[ModelOption] {
        &self.rows
    }

    pub(super) fn loading(&self) -> bool {
        self.loading.is_some()
    }

    pub(super) fn problem(&self) -> Option<String> {
        self.problem.clone()
    }

    /// Takes in an answer that has arrived.
    pub(super) fn collect(&mut self) {
        let Some(rx) = &self.loading else {
            return;
        };
        match rx.try_recv() {
            Ok(result) => self.finish(result),
            Err(TryRecvError::Empty) if self.valid(&self.scope) => {}
            Err(_) => self.finish(Err(anyhow::anyhow!("Model lookup expired"))),
        }
    }

    pub(super) fn list(&mut self, scope: &str, refresh: bool, ask: impl FnOnce() -> Lookup) {
        if self.scope == scope && self.loading.is_some() {
            self.collect();
            return;
        }
        if self.valid(scope) && !refresh {
            return;
        }
        *self = Self {
            scope: scope.to_owned(),
            expires: Some(Instant::now() + TIMEOUT),
            ..Default::default()
        };
        let ask = ask();
        let (tx, rx) = mpsc::sync_channel(1);
        self.loading = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(ask());
        });
    }
}

impl Geni {
    pub(crate) fn models(
        &mut self,
        context: &str,
        command: ModelCommand,
        phone_busy: bool,
        profiles: &mut Profiles,
    ) -> Result<ModelView> {
        let (connection, credential) = self.active()?;
        ensure!(
            connection.context.as_deref() == Some(context),
            "The Geni connection changed. Open Ask Geni again."
        );
        let automatic = connection
            .display_model()
            .context("Connect an AI model in Settings")?
            .to_owned();
        let mut settings = Settings::read(&self.root, &connection)?;
        match command {
            ModelCommand::List { refresh } => {
                let profile = connection.profile.as_deref();
                self.catalog.list(&settings.scope, refresh, || {
                    lookup(profile, credential, profiles)
                })
            }
            ModelCommand::Choose { at, id } => {
                ensure!(
                    !phone_busy && !self.busy(),
                    "Wait for Geni to finish before switching models."
                );
                settings.save(&at, id, &self.catalog)?;
            }
        }
        let catalog = (self.catalog.scope == settings.scope).then_some(&self.catalog);
        Ok(ModelView {
            at: settings.at()?,
            automatic,
            selected: settings.value.id,
            rows: catalog.map(|data| data.rows.clone()).unwrap_or_default(),
            loading: catalog.is_some_and(|data| data.loading.is_some()),
            problem: catalog.and_then(|data| data.problem.clone()),
        })
    }
}

#[cfg(test)]
mod tests;
