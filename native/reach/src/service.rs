//! Where a device keeps what it saved for each Togle service.
//!
//! A sign-in belongs to one account service, and a group to one account service
//! and one relay. There are several of them, and a Dev build can use some on
//! this computer. A device can know more than one, so each has its own records.
//!
//! The records from before keep their names, and they stay those of the service
//! that wrote them. Every other service gets names with a mark of its own.
//! Nothing here moves, copies or deletes a record. An older Togle reads only
//! the first names, so it still finds what it wrote there.

use anyhow::Result;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use zeroize::Zeroizing;

/// An account service together with a relay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    scope: String,
    origin: String,
}

/// The records that say which service they belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    Membership,
    GroupDraft,
    SignIn,
}

/// What a device finds under a name.
pub enum Found {
    Missing,
    /// It is there, but nobody can read it.
    Damaged,
    Text(Zeroizing<String>),
}

/// What a device has under the names with the mark of a service.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marked {
    pub membership: bool,
    /// Any record at all, the membership included.
    pub any: bool,
}

/// The names that the records of a service have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The ones that every Togle knows.
    First,
    /// The ones with the mark of the service.
    Marked,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Nobody,
    Unknown,
    This,
    Another,
}

/// How the folder of another service starts on a phone.
const FOLDER: &str = "service-";

/// A saved group never changes its service, so its place is known for good.
static SETTLED: Mutex<BTreeMap<(PathBuf, String), Place>> = Mutex::new(BTreeMap::new());

impl Service {
    /// `scope` is what a membership is saved with, and `origin` the address of
    /// the account service in it.
    pub fn new(scope: &str, origin: &str) -> Self {
        Self {
            scope: scope.into(),
            origin: origin.trim_end_matches('/').into(),
        }
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    /// Stands in the names of its own records. It has no letters that a file
    /// system could take for others.
    pub fn mark(&self) -> String {
        let digest = Sha256::digest(self.scope.as_bytes());
        digest[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// Where a phone keeps the records of another service: in a folder of their
    /// own, under the names that they always have.
    pub fn folder(&self, root: &Path) -> PathBuf {
        root.join(format!("{FOLDER}{}", self.mark()))
    }

    /// Where the records of this service are in the folder `root`. `first`
    /// reads one of the first names. An error of it ends the search, because
    /// nobody can tell then whose records these are.
    pub fn place(
        &self,
        root: &Path,
        marked: impl FnOnce() -> Result<Marked>,
        first: impl FnMut(Named) -> Result<Found>,
    ) -> Result<Place> {
        let key = (root.to_owned(), self.scope.clone());
        let settled = || SETTLED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(place) = settled().get(&key) {
            return Ok(*place);
        }
        let (place, group) = self.find(marked()?, first)?;
        if group {
            settled().insert(key, place);
        }
        Ok(place)
    }

    /// The place, and whether a saved group decided about it. Two services
    /// with the same account address and different relays share a sign-in until
    /// one of them has a group. It is the same account for both.
    fn find(
        &self,
        marked: Marked,
        mut first: impl FnMut(Named) -> Result<Found>,
    ) -> Result<(Place, bool)> {
        if marked.membership {
            return Ok((Place::Marked, true));
        }
        let mut owner = |record| Ok::<_, anyhow::Error>(self.owner(record, first(record)?));
        let group = owner(Named::Membership)?;
        match group {
            Owner::This => return Ok((Place::First, true)),
            Owner::Another => return Ok((Place::Marked, true)),
            Owner::Nobody | Owner::Unknown => {}
        }
        // A draft holds the keys of a group whose creation did not finish.
        let draft = owner(Named::GroupDraft)?;
        let place = match draft {
            Owner::This => Place::First,
            Owner::Another => Place::Marked,
            Owner::Nobody | Owner::Unknown if marked.any => Place::Marked,
            Owner::Nobody | Owner::Unknown => match owner(Named::SignIn)? {
                Owner::This | Owner::Nobody => Place::First,
                Owner::Another => Place::Marked,
                // Without a group beside it, a sign-in that nobody can read
                // stays where it is. A damaged group is shown as such to
                // whoever it may belong to, so that nobody writes over it.
                Owner::Unknown if group == Owner::Nobody && draft == Owner::Nobody => Place::Marked,
                Owner::Unknown => Place::First,
            },
        };
        Ok((place, false))
    }

    fn owner(&self, record: Named, found: Found) -> Owner {
        #[derive(Deserialize)]
        struct Scoped {
            scope: String,
        }
        #[derive(Deserialize)]
        struct SignedIn {
            origin: String,
        }
        let text = match found {
            Found::Missing => return Owner::Nobody,
            Found::Damaged => return Owner::Unknown,
            Found::Text(text) => text,
        };
        let own = match record {
            Named::Membership | Named::GroupDraft => {
                serde_json::from_str::<Scoped>(&text).map(|saved| saved.scope == self.scope)
            }
            Named::SignIn => {
                serde_json::from_str::<SignedIn>(&text).map(|saved| saved.origin == self.origin)
            }
        };
        match own {
            Ok(true) => Owner::This,
            Ok(false) => Owner::Another,
            Err(_) => Owner::Unknown,
        }
    }
}

/// Every folder in which a phone keeps records, the first one included. `own`
/// is any of them.
pub fn service_folders(own: &Path) -> io::Result<Vec<PathBuf>> {
    let named = |path: &Path| {
        let name = path.file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with(FOLDER))
    };
    let root = own.parent().filter(|_| named(own)).unwrap_or(own);
    let mut folders = vec![root.to_owned()];
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(folders),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        if named(&entry.path()) && entry.file_type()?.is_dir() {
            folders.push(entry.path());
        }
    }
    Ok(folders)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GroupDraft;
    use anyhow::anyhow;

    const LOCAL: (&str, &str) = ("http://127.0.0.1:55431", "ws://127.0.0.1:18787/v1");
    const HOSTED: (&str, &str) = (
        "https://dev-account.togle.app",
        "wss://dev-relay.togle.app/v1",
    );
    const NOW: u64 = 1_800_000_000_000;

    fn service((origin, relay): (&str, &str)) -> Service {
        Service::new(&format!("native-dev|{origin}|{relay}"), origin)
    }

    /// The first names of a made-up device.
    #[derive(Clone, Default)]
    struct First {
        membership: Option<Option<String>>,
        draft: Option<Option<String>>,
        sign_in: Option<Option<String>>,
    }

    impl First {
        fn read(&self, record: Named) -> Result<Found> {
            let saved = match record {
                Named::Membership => &self.membership,
                Named::GroupDraft => &self.draft,
                Named::SignIn => &self.sign_in,
            };
            Ok(match saved {
                None => Found::Missing,
                Some(None) => Found::Damaged,
                Some(Some(text)) => Found::Text(Zeroizing::new(text.clone())),
            })
        }
    }

    fn draft(of: &Service) -> GroupDraft {
        GroupDraft::new(of.scope(), "fixture-account", "Desk").unwrap()
    }

    fn drafted(of: &Service) -> Option<Option<String>> {
        Some(Some(draft(of).store_payload().unwrap().to_string()))
    }

    fn paired(of: &Service) -> Option<Option<String>> {
        let (manager, group) = draft(of).preview(NOW).unwrap();
        let saved = group.store_payload(&manager, of.scope(), NOW).unwrap();
        Some(Some(saved.to_string()))
    }

    fn signed_in(of: &Service) -> Option<Option<String>> {
        let session = serde_json::json!({"access": "access", "refresh": "refresh",
            "expires_at": NOW, "email": "fixture@example.com", "user": "test-id",
            "origin": of.origin});
        Some(Some(session.to_string()))
    }

    fn found(of: &Service, marked: Marked, first: &First) -> Place {
        of.find(marked, |record| first.read(record)).unwrap().0
    }

    const NONE: Marked = Marked {
        membership: false,
        any: false,
    };
    const SIGNED_IN: Marked = Marked {
        membership: false,
        any: true,
    };
    const PAIRED: Marked = Marked {
        membership: true,
        any: true,
    };

    #[test]
    fn a_service_finds_its_own_records_and_leaves_those_of_another() {
        let (local, hosted) = (service(LOCAL), service(HOSTED));
        let old = First {
            membership: paired(&local),
            draft: drafted(&local),
            sign_in: signed_in(&local),
        };
        // Every part of the old group alone says whose names these are.
        let parts = [
            old.clone(),
            First {
                membership: old.membership.clone(),
                ..First::default()
            },
            First {
                draft: old.draft.clone(),
                ..First::default()
            },
            First {
                sign_in: old.sign_in.clone(),
                ..First::default()
            },
        ];
        for first in &parts {
            assert_eq!(found(&local, NONE, first), Place::First);
            assert_eq!(found(&hosted, NONE, first), Place::Marked);
            assert_eq!(found(&hosted, SIGNED_IN, first), Place::Marked);
            assert_eq!(found(&hosted, PAIRED, first), Place::Marked);
        }
    }

    #[test]
    fn a_new_device_writes_the_names_that_every_togle_knows() {
        let (local, hosted) = (service(LOCAL), service(HOSTED));
        let empty = First::default();
        assert_eq!(found(&hosted, NONE, &empty), Place::First);
        // The next service goes beside it, and both stay where they are.
        let first = First {
            sign_in: signed_in(&hosted),
            ..First::default()
        };
        assert_eq!(found(&hosted, NONE, &first), Place::First);
        assert_eq!(found(&local, NONE, &first), Place::Marked);
        // Also after the first one signed out.
        assert_eq!(found(&local, SIGNED_IN, &empty), Place::Marked);
        assert_eq!(found(&local, PAIRED, &empty), Place::Marked);
        assert_eq!(found(&hosted, NONE, &empty), Place::First);
    }

    /// The account of both is the same, and only the relay is another one.
    #[test]
    fn another_relay_is_another_service() {
        let local = service(LOCAL);
        let moved = service((LOCAL.0, HOSTED.1));
        let first = First {
            membership: paired(&local),
            draft: drafted(&local),
            sign_in: signed_in(&local),
        };
        assert_eq!(found(&local, NONE, &first), Place::First);
        assert_eq!(found(&moved, NONE, &first), Place::Marked);
        assert_ne!(local.mark(), moved.mark());
    }

    #[test]
    fn a_damaged_record_is_never_taken_for_a_free_place() {
        let (local, hosted) = (service(LOCAL), service(HOSTED));
        // What is left of the old group says that it is not the new one's.
        for beside in [
            First {
                draft: drafted(&local),
                ..First::default()
            },
            First {
                sign_in: signed_in(&local),
                ..First::default()
            },
        ] {
            for broken in [None, Some("{}".into())] {
                let first = First {
                    membership: Some(broken),
                    ..beside.clone()
                };
                assert_eq!(found(&local, NONE, &first), Place::First);
                assert_eq!(found(&hosted, NONE, &first), Place::Marked);
            }
        }
        // Nothing says whose group it was, so everyone sees that it is damaged.
        let first = First {
            membership: Some(None),
            ..First::default()
        };
        assert_eq!(found(&hosted, NONE, &first), Place::First);
        assert_eq!(found(&hosted, SIGNED_IN, &first), Place::Marked);
        // A damaged sign-in alone holds nobody up.
        let first = First {
            sign_in: Some(None),
            ..First::default()
        };
        assert_eq!(found(&hosted, NONE, &first), Place::Marked);
        // The damage of the one never reaches the names of the other.
        let first = First {
            membership: Some(None),
            draft: Some(None),
            sign_in: Some(None),
        };
        assert_eq!(found(&hosted, PAIRED, &first), Place::Marked);
    }

    #[test]
    fn a_store_that_does_not_open_gives_no_place() {
        let hosted = service(HOSTED);
        let locked = |_| Err(anyhow!("The key is locked"));
        assert!(hosted.find(NONE, locked).is_err());
        assert_eq!(hosted.find(PAIRED, locked).unwrap().0, Place::Marked);
    }

    /// Only a group settles it. A sign-in can still end.
    #[test]
    fn a_group_settles_the_place_for_this_folder_and_service() -> Result<()> {
        let (local, hosted) = (service(LOCAL), service(HOSTED));
        let root = Path::new("/a/folder/of/this/test/only");
        let asks =
            |of: &Service, first: &First| of.place(root, || Ok(NONE), |record| first.read(record));
        let signed = First {
            sign_in: signed_in(&local),
            ..First::default()
        };
        assert_eq!(asks(&hosted, &signed)?, Place::Marked);
        assert_eq!(asks(&hosted, &First::default())?, Place::First);
        let old = First {
            membership: paired(&local),
            ..First::default()
        };
        assert_eq!(asks(&hosted, &old)?, Place::Marked);
        assert_eq!(asks(&local, &old)?, Place::First);
        // It reads nothing for this any more.
        let none = |_| Err(anyhow!("Read again"));
        assert_eq!(hosted.place(root, || Ok(NONE), none)?, Place::Marked);
        assert_eq!(local.place(root, || Ok(NONE), none)?, Place::First);
        assert!(
            hosted
                .place(Path::new("/another"), || Ok(NONE), none)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn a_phone_finds_the_folder_of_every_service_from_any_of_them() -> Result<()> {
        let root = std::env::temp_dir().join(format!("togle-services-{}", std::process::id()));
        assert_eq!(service_folders(&root)?, std::slice::from_ref(&root));
        let own = [LOCAL, HOSTED].map(|of| service(of).folder(&root));
        assert_ne!(own[0], own[1]);
        for folder in &own {
            fs::create_dir_all(folder)?;
        }
        fs::create_dir(root.join("pictures"))?;
        fs::write(root.join("service-note"), b"")?;
        for from in [&root, &own[0], &own[1]] {
            let mut found = service_folders(from)?;
            found.sort();
            let mut all = vec![root.clone(), own[0].clone(), own[1].clone()];
            all.sort();
            assert_eq!(found, all);
        }
        Ok(fs::remove_dir_all(&root)?)
    }

    #[test]
    fn a_mark_fits_every_file_system_and_differs_for_each_service() {
        let marks = [LOCAL, HOSTED].map(|of| service(of).mark());
        assert_ne!(marks[0], marks[1]);
        for mark in marks {
            assert_eq!(mark.len(), 32);
            assert!(
                mark.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
        }
        // A later version has to find the same files.
        let known = "59aea333345dc7c60b49854a51cd1011";
        assert_eq!(service(HOSTED).mark(), known);
    }
}
