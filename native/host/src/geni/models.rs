//! An account-scoped preference for Ask Geni. The CLI, saved connection,
//! meetings and inbox workers never read or modify this preference.
use super::{
    Geni,
    account::{account, digest},
    api, new_context,
};
use crate::codex::Profiles;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use togle_session::{
    GeniConnection,
    models::{ChatModel, ModelCommand, ModelOption, ModelView},
};

pub(crate) mod choices;

const FOLDER: &str = "geni-chat-models";
const LIFETIME: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(25);
const CHANGED: &str = "The chat model changed. Refresh the list before choosing again.";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preference {
    revision: String,
    id: Option<String>,
}

struct Settings {
    file: PathBuf,
    scope: String,
    value: Preference,
}

impl Settings {
    fn read(root: &Path, connection: &GeniConnection) -> Result<Self> {
        let owner = account(root, connection)?;
        let file = root.join(FOLDER).join(format!("{owner}.json"));
        let scope = digest((&owner, &connection.context))?;
        let value = match super::account::read_setting::<Preference>(&file)
            .context("Could not read the chat model setting.")?
        {
            None => Preference {
                revision: "default".into(),
                id: None,
            },
            Some(value) => {
                ensure!(
                    value.revision.len() == 32
                        && value.revision.bytes().all(|b| b.is_ascii_hexdigit())
                        && value.id.as_deref().is_none_or(choices::appropriate),
                    "Invalid chat model setting."
                );
                value
            }
        };
        Ok(Self { file, scope, value })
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
        // Keep a fresh revision on reset too, including A -> B -> A changes.
        let value = Preference {
            revision: new_context()?,
            id,
        };
        super::account::write_setting(&self.file, &value)?;
        self.value = value;
        Ok(())
    }
}

pub(super) fn current(root: &Path, connection: &GeniConnection) -> Result<ChatModel> {
    if !root.join(FOLDER).try_exists()? {
        return Ok(ChatModel::default());
    }
    Ok(ChatModel {
        id: Settings::read(root, connection)?.value.id,
    })
}

type Listing = Result<Vec<ModelOption>>;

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

    fn list(
        &mut self,
        scope: &str,
        refresh: bool,
        provider: &GeniConnection,
        credential: Option<api::Credential>,
        profiles: &mut Profiles,
    ) {
        if self.scope == scope
            && let Some(rx) = &self.loading
        {
            match rx.try_recv() {
                Ok(result) => self.finish(result),
                Err(TryRecvError::Empty) if self.valid(scope) => return,
                Err(_) => self.finish(Err(anyhow::anyhow!("Model lookup expired"))),
            }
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
        let profile = provider.profile.as_deref().map(|id| profiles.geni(id));
        let (tx, rx) = mpsc::sync_channel(1);
        self.loading = Some(rx);
        std::thread::spawn(move || {
            let result = match profile {
                Some(profile) => profile.and_then(|value| value.models()),
                None => credential
                    .context("Missing connection")
                    .and_then(api::models),
            };
            let _ = tx.send(result);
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
                self.catalog
                    .list(&settings.scope, refresh, &connection, credential, profiles)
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
