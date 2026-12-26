//! One display name per assistant account. Returning to a profile restores
//! the name, but an old editor can never write to a new connection.
use super::{
    Geni,
    account::{account, digest},
    new_context,
    storage::{Kind, Record},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;
use togle_session::{
    GeniConnection,
    assistant::{self, DEFAULT_NAME, Identity, Rename},
};

const CHANGED: &str = "The assistant changed. Check the current name before saving again.";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: String,
    name: String,
}

struct Preference {
    record: Record,
    scope: String,
    value: Identity,
}

fn validate(name: &str) -> Result<()> {
    ensure!(assistant::valid(name), assistant::INVALID);
    ensure!(
        !crate::credentials::contains_secret(name),
        "Keep credentials out of the assistant name."
    );
    Ok(())
}

pub(super) fn take_over(record: &Record) -> Result<()> {
    Saved::read(record).map(drop)
}

impl Saved {
    fn read(record: &Record) -> Result<Option<Self>> {
        let check = |saved: &Self| {
            ensure!(
                saved.version.len() == 32 && saved.version.bytes().all(|b| b.is_ascii_hexdigit()),
                "Invalid assistant revision."
            );
            validate(&saved.name)
        };
        record.adopt(check, |saved, later| {
            *saved = later;
            true
        })
    }
}

impl Preference {
    fn read(root: &Path, connection: &GeniConnection) -> Result<Self> {
        let context = connection
            .context
            .as_deref()
            .context("Connect an assistant account first.")?;
        let owner = account(root, connection)?;
        let record = Record::new(root, Kind::Name, &owner);
        let scope = digest((&owner, context))?;
        let (revision, name) = match Saved::read(&record)? {
            Some(saved) => (saved.version, saved.name),
            None => ("default".into(), DEFAULT_NAME.into()),
        };
        let at = digest((&scope, &revision, &name))?;
        Ok(Self {
            record,
            scope,
            value: Identity { at, name },
        })
    }

    fn save(self, change: Rename) -> Result<Identity> {
        ensure!(self.value.at == change.at, CHANGED);
        validate(&change.name)?;
        if self.value.name == change.name {
            return Ok(self.value);
        }
        // Resetting to the default still rotates the revision (A -> B -> A).
        let next = Saved {
            version: new_context()?,
            name: change.name,
        };
        let at = digest((&self.scope, &next.version, &next.name))?;
        self.record.write(&next)?;
        Ok(Identity {
            name: next.name,
            at,
        })
    }
}

pub(super) fn current(root: &Path, connection: &GeniConnection) -> Result<Identity> {
    Ok(Preference::read(root, connection)?.value)
}

impl Geni {
    pub(crate) fn rename_assistant(
        &self,
        context: &str,
        change: Rename,
        phone_busy: bool,
    ) -> Result<Identity> {
        ensure!(
            !self.busy() && !phone_busy,
            "Finish the current request before changing the assistant name."
        );
        let (connection, _) = self.active()?;
        ensure!(connection.context.as_deref() == Some(context), CHANGED);
        Preference::read(&self.root, &connection)?.save(change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_follows_only_its_account_and_every_rename_invalidates_old_edits() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let read = |context: &str| {
            Preference::read(
                temp.path(),
                &GeniConnection {
                    available: true,
                    memory: true,
                    history: true,
                    chat_model: None,
                    assistant: None,
                    model: Some("fixture".into()),
                    profile: None,
                    context: Some(context.into()),
                    storage: None,
                    unavailable: false,
                },
            )
        };
        let first = read("first")?.value;
        assert_eq!(first.name, DEFAULT_NAME);
        let stale = Rename {
            at: first.at.clone(),
            name: "Nora".into(),
        };
        for invalid in [" /run", "X\nZ", "sk-test0001234567890000"] {
            assert!(
                read("first")?
                    .save(Rename {
                        name: invalid.into(),
                        ..stale.clone()
                    })
                    .is_err()
            );
        }
        let saved = read("first")?.save(stale.clone())?;
        assert_eq!(read("first")?.value, saved);
        assert_eq!(read("other")?.value.name, DEFAULT_NAME);
        assert!(read("other")?.save(stale.clone()).is_err());
        let reset = read("first")?.save(Rename {
            at: saved.at,
            name: DEFAULT_NAME.into(),
        })?;
        assert_ne!(first.at, reset.at);
        assert!(read("first")?.save(stale).is_err());
        Ok(())
    }
}
