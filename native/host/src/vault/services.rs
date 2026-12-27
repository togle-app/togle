//! The records of one Togle service on this computer. Those of every other
//! service stay as they are.
use super::{Record, Vault};
use anyhow::Result;
use std::io::{self, ErrorKind};
use std::path::Path;
use togle_native_reach::{Found, Marked, Named, Place, Service};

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
        self.kept(record, Some(&self.path(record)))
    }

    /// Whether any service has one.
    pub fn anywhere(&self, record: Record) -> Result<bool> {
        self.kept(record, None)
    }

    fn kept(&self, record: Record, except: Option<&Path>) -> Result<bool> {
        let first = format!("reach-{}", record.name());
        for entry in std::fs::read_dir(&self.root)? {
            let path = entry?.path();
            let name = path.file_name().and_then(|name| name.to_str());
            let rest = name
                .and_then(|name| name.strip_prefix(&first))
                .and_then(|rest| rest.strip_suffix(".sealed"));
            if rest.is_some_and(|rest| rest.is_empty() || is_mark(rest))
                && except != Some(path.as_path())
            {
                return Ok(true);
            }
        }
        Ok(false)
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

/// The part of a file name that says whose record it is.
fn is_mark(rest: &str) -> bool {
    rest.strip_prefix('-').is_some_and(|mark| {
        mark.len() == 32
            && mark
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}
