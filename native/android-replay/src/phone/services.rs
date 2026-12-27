//! What this phone keeps for each Togle service.
//!
//! The first service that a phone knew has its records in the folder of the
//! app. An older app looks only there. Every other service has a folder of its
//! own in it. The tasks of this phone name their service themselves, so all of
//! them stay in the first folder.
use super::{
    ACCOUNT, RELAY, device_scope,
    vault::{Record, Vault},
};
use anyhow::Result;
use std::{
    io::{self, ErrorKind},
    path::Path,
};
use togle_native_reach::{Found, Marked, Named, Place, Service, service_folders};
use togle_session::Elsewhere;

/// What one service has: a sign-in, a pairing and what goes with them.
const OWN: [Record; 5] = [
    Record::Account,
    Record::Membership,
    Record::Drafts,
    Record::PictureDrafts,
    Record::GeniDesktop,
];

/// The service that this build uses.
pub(super) fn configured() -> Option<Service> {
    let (origin, relay) = (ACCOUNT?, RELAY?);
    Some(Service::new(&device_scope(origin, relay), origin))
}

/// Its records.
pub(super) fn vault(root: &Path) -> Result<Vault> {
    configured().map_or_else(
        || Ok(Vault::new(root.to_owned())),
        |service| vault_of(root, &service),
    )
}

pub(super) fn vault_of(root: &Path, service: &Service) -> Result<Vault> {
    let first = Vault::new(root.to_owned());
    let own = Vault::new(service.folder(root));
    let has = |record| own.file(record).try_exists();
    let marked = || {
        let mut any = false;
        for record in OWN {
            any |= has(record)?;
        }
        Ok(Marked {
            membership: has(Record::Membership)?,
            any,
        })
    };
    let place = service.place(root, marked, |record| find(&first, record))?;
    Ok(match place {
        Place::First => first,
        Place::Marked => own,
    })
}

/// What is under a first name.
fn find(first: &Vault, record: Named) -> Result<Found> {
    let record = match record {
        Named::Membership => Record::Membership,
        Named::SignIn => Record::Account,
        // Only a computer starts a group.
        Named::GroupDraft => return Ok(Found::Missing),
    };
    match first.read(record) {
        Ok(None) => Ok(Found::Missing),
        Ok(Some(text)) => Ok(Found::Text(text)),
        Err(error) if is_damage(&error) => Ok(Found::Damaged),
        // Without the file or the key nobody can tell what is in it.
        Err(error) => Err(error),
    }
}

/// Whether a record is there and nobody can ever read it.
pub(super) fn is_damage(error: &anyhow::Error) -> bool {
    let error = error.downcast_ref::<io::Error>();
    error.is_some_and(|error| error.kind() == ErrorKind::InvalidData)
}

/// What another service has here, for someone who sees nothing of it.
pub(super) fn elsewhere(root: &Path, own: &Vault, signed_in: bool) -> Result<Option<Elsewhere>> {
    let mut found = None;
    for folder in service_folders(root)? {
        let other = Vault::new(folder);
        if other.file(Record::Account) == own.file(Record::Account) {
            continue;
        }
        if other.file(Record::Membership).try_exists()? {
            return Ok(Some(Elsewhere::Pairing));
        }
        if !signed_in && other.file(Record::Account).try_exists()? {
            found = Some(Elsewhere::SignIn);
        }
    }
    Ok(found)
}
