//! One phone that knew a service on a computer of a developer, gets the
//! address of a hosted one and goes back again.
use super::*;
use std::{collections::BTreeMap, fs};
use togle_native_reach::Service;
use togle_session::Elsewhere;

/// Nobody calls the first account service, and nothing answers at the relay.
const OLD: (&str, &str) = ("https://earlier.togle.app", "ws://127.0.0.1:9/v1");
const NEW: (&str, &str) = (SERVICE, COURIER);

const RECORDS: [Record; 5] = [
    Record::Account,
    Record::Membership,
    Record::Drafts,
    Record::PictureDrafts,
    Record::GeniDesktop,
];

fn service((origin, relay): (&str, &str)) -> Service {
    Service::new(&device_scope(origin, relay), origin)
}

fn account((origin, _): (&str, &str)) -> Result<Account> {
    Account::new(origin, "test-public")
}

type Files = BTreeMap<std::path::PathBuf, Vec<u8>>;

/// Everything below this folder, byte for byte.
fn files(root: &Path) -> Result<Files> {
    let mut found = Files::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.is_dir() {
            found.extend(files(&path)?);
        } else {
            found.insert(path.clone(), fs::read(path)?);
        }
    }
    Ok(found)
}

fn unchanged(before: &Files, root: &Path) -> Result<()> {
    let after = files(root)?;
    for (path, bytes) in before {
        ensure!(after.get(path) == Some(bytes), "{path:?} is not the same");
    }
    Ok(())
}

fn sign_in(vault: &Vault, (origin, _): (&str, &str)) -> Result<()> {
    let session = serde_json::json!({
        "access": "test", "refresh": "fake", "expires_at": u64::MAX, "user": USER,
        "email": "one@example.com", "origin": origin
    });
    vault.save(Record::Account, &session.to_string())
}

/// Pairs with a new computer and names it.
fn pair(vault: &Vault, of: (&str, &str)) -> Result<String> {
    let at = now()?;
    let mut desk = Desk::new(at)?;
    let (phone, joined) = desk.pair(at)?;
    let saved = joined.store_payload(&phone, &device_scope(of.0, of.1), at)?;
    vault.save(Record::Membership, &saved)?;
    Ok(desk.id())
}

struct Seen {
    saved: bool,
    signed_in: bool,
    computers: Vec<String>,
    elsewhere: Option<Elsewhere>,
}

/// What the app shows with this service.
fn start(root: &Path, of: (&str, &str)) -> Result<Seen> {
    let vault = services::vault_of(root, &service(of))?;
    let session = saved_session(&vault, &account(of)?)?;
    let scope = device_scope(of.0, of.1);
    let Update::Status {
        account,
        devices,
        membership_saved,
        elsewhere,
        ..
    } = kept(&vault, root.to_owned(), session, scope, false)?
    else {
        anyhow::bail!("no status");
    };
    // Without a sign-in the phone keeps its pairing and names nobody.
    ensure!(account.is_none() || membership_saved != devices.is_empty());
    Ok(Seen {
        saved: membership_saved,
        signed_in: account.is_some(),
        computers: devices.into_iter().map(|(id, _)| id).collect(),
        elsewhere,
    })
}

fn is_paired(root: &Path, of: (&str, &str), computer: &str) -> Result<()> {
    let seen = start(root, of)?;
    ensure!(seen.signed_in && seen.computers == [computer] && seen.elsewhere.is_none());
    Ok(())
}

/// A phone as an app from before this change left it.
fn earlier() -> Result<(tempfile::TempDir, String)> {
    let folder = tempfile::tempdir()?;
    let vault = Vault::new(folder.path().to_owned());
    sign_in(&vault, OLD)?;
    let desk = pair(&vault, OLD)?;
    for record in [Record::Drafts, Record::PictureDrafts, Record::GeniDesktop] {
        vault.save(record, "written before")?;
    }
    Ok((folder, desk))
}

#[test]
fn a_saved_pairing_goes_on_without_a_new_sign_in() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let vault = Vault::new(folder.path().to_owned());
    sign_in(&vault, OLD)?;
    let desk = pair(&vault, OLD)?;
    let before = files(folder.path())?;
    is_paired(folder.path(), OLD, &desk)?;
    // It has read its drafts, and nothing went to another name.
    assert_eq!(files(folder.path())?, before);
    let own = services::vault_of(folder.path(), &service(OLD))?;
    for record in RECORDS {
        assert_eq!(own.file(record), vault.file(record));
    }
    Ok(())
}

#[test]
fn another_service_works_beside_the_saved_pairing() -> Result<()> {
    let (folder, desk) = earlier()?;
    let root = folder.path();
    let before = files(root)?;

    // It sees nothing of the other one except that it is there.
    let seen = start(root, NEW)?;
    assert!(!seen.signed_in && seen.computers.is_empty());
    assert_eq!(seen.elsewhere, Some(Elsewhere::Pairing));
    let new = services::vault_of(root, &service(NEW))?;
    for record in RECORDS {
        assert!(new.read(record)?.is_none());
    }
    assert_eq!(files(root)?, before);

    // A stop after any of these steps leaves the old pairing as it was.
    sign_in(&new, NEW)?;
    unchanged(&before, root)?;
    let seen = start(root, NEW)?;
    assert!(seen.signed_in && seen.computers.is_empty());
    assert_eq!(seen.elsewhere, Some(Elsewhere::Pairing));
    let other = pair(&new, NEW)?;
    unchanged(&before, root)?;
    is_paired(root, NEW, &other)?;
    unchanged(&before, root)?;

    // An app from before this change reads the same as ever.
    let first = Vault::new(root.to_owned());
    let session = first.read(Record::Account)?.context("No sign-in")?;
    assert_eq!(account(OLD)?.restore(&session)?.user(), USER);
    let saved = first.read(Record::Membership)?.context("No pairing")?;
    let (_, joined) = JoinedDevice::restore(&saved, &device_scope(OLD.0, OLD.1), now()?)?;
    assert_eq!(joined.roster.owner().device, desk);

    // Both in turn, and leaving the one keeps the other.
    let end = leave(&new, &account(NEW)?, USER)?;
    assert!(end.is_some_and(|session| session.user() == USER));
    unchanged(&before, root)?;
    let seen = start(root, NEW)?;
    assert!(!seen.signed_in && seen.saved && seen.elsewhere.is_none());
    first.set_aside(Record::Drafts);
    is_paired(root, OLD, &desk)?;
    sign_in(&new, NEW)?;
    is_paired(root, NEW, &other)?;
    is_paired(root, OLD, &desk)
}

/// The pairing and the sign-in of one service never open for another one, also
/// if a file gets into the wrong place.
#[test]
fn no_service_takes_the_records_of_another() -> Result<()> {
    let (folder, _) = earlier()?;
    let root = folder.path();
    let first = Vault::new(root.to_owned());
    let session = first.read(Record::Account)?.context("No sign-in")?;
    let pairing = first.read(Record::Membership)?.context("No pairing")?;
    assert!(account(NEW)?.restore(&session).is_err());
    assert!(JoinedDevice::restore(&pairing, &device_scope(NEW.0, NEW.1), now()?).is_err());
    let new = services::vault_of(root, &service(NEW))?;
    new.save(Record::Account, &session)?;
    assert!(saved_session(&new, &account(NEW)?)?.is_none());
    new.save(Record::Membership, &pairing)?;
    let seen = start(root, NEW)?;
    assert!(!seen.signed_in && seen.computers.is_empty());
    sign_in(&new, NEW)?;
    let seen = start(root, NEW);
    assert!(seen.is_err(), "It says that it is saved and shows nobody");
    Ok(())
}

#[test]
fn damage_in_one_service_stays_there() -> Result<()> {
    for damage in [&b"half"[..], &[0xff; 200]] {
        let (folder, desk) = earlier()?;
        let root = folder.path();
        let first = Vault::new(root.to_owned());
        let file = first.file(Record::Membership);
        let whole = fs::read(&file)?;
        fs::write(&file, damage)?;
        let new = services::vault_of(root, &service(NEW))?;
        assert_ne!(new.file(Record::Membership), file);
        sign_in(&new, NEW)?;
        let other = pair(&new, NEW)?;
        is_paired(root, NEW, &other)?;
        assert_eq!(fs::read(&file)?, damage);
        fs::write(&file, whole)?;
        first.set_aside(Record::Drafts);
        is_paired(root, OLD, &desk)?;
        fs::write(new.file(Record::Membership), damage)?;
        assert!(start(root, NEW).is_err());
        is_paired(root, OLD, &desk)?;
    }
    Ok(())
}

/// A phone that nobody used yet writes the names that every app knows.
#[test]
fn a_new_phone_starts_with_the_first_names() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path().join("devices");
    let first = Vault::new(root.clone());
    let own = services::vault_of(&root, &service(NEW))?;
    assert_eq!(own.file(Record::Account), first.file(Record::Account));
    sign_in(&own, NEW)?;
    assert_eq!(start(&root, OLD)?.elsewhere, Some(Elsewhere::SignIn));
    let desk = pair(&own, NEW)?;
    is_paired(&root, NEW, &desk)?;
    let before = files(&root)?;
    let second = services::vault_of(&root, &service(OLD))?;
    sign_in(&second, OLD)?;
    let other = pair(&second, OLD)?;
    unchanged(&before, &root)?;
    is_paired(&root, OLD, &other)?;
    is_paired(&root, NEW, &desk)
}

#[test]
fn this_build_opens_only_a_relay_of_its_channel() {
    assert_eq!(device_channel(), "dev");
    assert!(relay("wss://dev-relay.togle.app/v1").is_ok());
    for url in [
        "wss://togle-courier.togle.app/v1",
        "wss://prod-relay.togle.app/v1",
        "wss://dev-relay.example.com/v1",
        "wss://dev-relay.togle.app:8443/v1",
        "wss://dev-relay.togle.app",
        "ws://dev-relay.togle.app/v1",
    ] {
        assert!(relay(url).is_err(), "{url}");
    }
}
