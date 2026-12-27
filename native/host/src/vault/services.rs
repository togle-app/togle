//! The records of one Togle service on this computer. Those of every other
//! service stay as they are.
use super::{Record, Vault};
use anyhow::{Context, Result};
use std::io::{self, ErrorKind};
use std::path::Path;
use togle_native_reach::{Found, Marked, Named, Place, Service};
use zeroize::Zeroizing;

impl Vault {
    pub fn of(root: &Path, service: &Service) -> Result<Self> {
        let mut vault = Self::new(root)?;
        let mark = service.mark();
        let place = service.place(
            &vault.root,
            || vault.marked(&mark),
            |record| vault.find(record),
        )?;
        if place == Place::Marked {
            vault.mark = Some(mark);
        }
        Ok(vault)
    }

    /// Whether another service has a record of this kind here.
    pub fn elsewhere(&self, record: Record) -> Result<bool> {
        Ok(!self.beside(record)?.is_empty())
    }

    /// Whether any service has one.
    pub fn anywhere(&self, record: Record) -> Result<bool> {
        Ok(self.path(record).try_exists()? || self.elsewhere(record)?)
    }

    /// What the other services have of this kind. One that nobody can read is
    /// an error in the list.
    pub fn others(&self, record: Record) -> Result<Vec<Result<Zeroizing<String>>>> {
        let vaults = self.beside(record)?;
        let read = |vault: Self| vault.read(record)?.context("The record is gone");
        Ok(vaults.into_iter().map(read).collect())
    }

    /// The vaults of all other services that have this record here.
    fn beside(&self, record: Record) -> Result<Vec<Self>> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&self.root)? {
            let name = entry?.file_name();
            let mark = name
                .to_str()
                .and_then(|name| name.strip_prefix("reach-"))
                .and_then(|name| name.strip_suffix(".sealed"))
                .and_then(|name| name.strip_prefix(record.name()));
            let mark = match mark {
                Some("") => None,
                Some(rest) if is_mark(rest) => Some(rest[1..].to_owned()),
                _ => continue,
            };
            if mark != self.mark {
                found.push(Self {
                    root: self.root.clone(),
                    device_key: self.device_key.clone(),
                    mark,
                    #[cfg(test)]
                    system: self.system,
                });
            }
        }
        Ok(found)
    }

    fn marked(&self, mark: &str) -> Result<Marked> {
        let mut found = Marked::default();
        for entry in std::fs::read_dir(&self.root)? {
            let name = entry?.file_name();
            let kind = name
                .to_str()
                .and_then(|name| name.strip_prefix("reach-"))
                .and_then(|name| name.strip_suffix(".sealed"))
                .and_then(|name| name.strip_suffix(mark))
                .and_then(|name| name.strip_suffix('-'));
            found.any |= kind.is_some();
            found.membership |= kind == Some(Record::Membership.name());
        }
        Ok(found)
    }

    /// What is under a first name.
    fn find(&self, record: Named) -> Result<Found> {
        let record = match record {
            Named::Membership => Record::Membership,
            Named::GroupDraft => Record::GroupDraft,
            Named::SignIn => Record::Account,
        };
        match self.read(record) {
            Ok(None) => Ok(Found::Missing),
            Ok(Some(text)) => Ok(Found::Text(text)),
            Err(error) => {
                let file = error.downcast_ref::<io::Error>();
                let unread = file.is_some_and(|error| error.kind() != ErrorKind::UnexpectedEof);
                // Without the file or the key nobody can tell what is in it.
                if unread || self.key(false).is_err() {
                    return Err(error);
                }
                Ok(Found::Damaged)
            }
        }
    }
}

/// The part of a file name that says which Togle service has the record.
fn is_mark(rest: &str) -> bool {
    rest.strip_prefix('-').is_some_and(|mark| {
        mark.len() == 32
            && mark
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}
