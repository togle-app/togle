//! One installation that knew a service on this computer, gets the address of
//! a hosted one and goes back again. Nothing here asks a service.
use super::super::{Operation, Setup, Signal, execute, now, saved_session, signed_in};
use super::*;
use anyhow::Context;
use std::{collections::BTreeMap, env, fs, path::PathBuf, process::Command};
use togle_native_reach::{Account, Candidate, DeviceKind, GroupDraft, Identity, JoinedDevice};
use togle_session::{Elsewhere, FromDevice, SecretText};

type Files = BTreeMap<String, Vec<u8>>;

const HOSTED: [&str; 3] = [
    "https://dev-account.togle.app",
    "sb_publishable_fixture",
    "wss://dev-relay.togle.app/v1",
];

/// The records that each service has for itself.
const EACH: [Record; 9] = [
    Record::Account,
    Record::GroupDraft,
    Record::Membership,
    Record::ChatGrants,
    Record::ProjectTaskGrants,
    Record::GeniGrants,
    Record::ReplyReceipts,
    Record::PairedChatDrafts,
    Record::ServerRegistration,
];

fn connection([account_origin, public_key, relay]: [&str; 3]) -> Connection {
    Connection {
        account_origin: account_origin.into(),
        public_key: public_key.into(),
        relay: relay.into(),
    }
}

fn local() -> Connection {
    connection([
        "http://127.0.0.1:55431",
        "sb_publishable_fixture",
        "ws://127.0.0.1:18787/v1",
    ])
}

fn hosted() -> Connection {
    connection(HOSTED)
}

/// Everything in this folder, byte for byte.
fn files(root: &Path) -> Result<Files> {
    let mut files = Files::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            files.insert(name, fs::read(entry.path())?);
        }
    }
    Ok(files)
}

fn unchanged(before: &Files, root: &Path) -> Result<()> {
    let after = files(root)?;
    for (name, bytes) in before {
        ensure!(after.get(name) == Some(bytes), "{name} is not the same");
    }
    Ok(())
}

fn sign_in(vault: &Vault, of: &Connection) -> Result<()> {
    let session = serde_json::json!({"access": "access", "refresh": "refresh",
        "expires_at": now()? + 3_600_000, "email": "fixture@example.com",
        "user": "fixture-account", "origin": of.account_origin});
    vault.save(Record::Account, &session.to_string())
}

/// Makes a group with a phone and names the phone.
fn pair(vault: &Vault, of: &Connection) -> Result<String> {
    let (scope, at) = (of.scope(), now()?);
    let draft = GroupDraft::new(&scope, "fixture-account", "Desk")?;
    vault.save(Record::GroupDraft, &draft.store_payload()?)?;
    let (manager, mut group) = draft.preview(at)?;
    let phone = Candidate {
        keys: Identity::generate()?.public_keys(),
        kind: DeviceKind::Phone,
        name: "Pocket".into(),
        presence: None,
    };
    let device = phone.keys.device.clone();
    group.roster.add_approved(&manager, phone, at)?;
    let saved = group.store_payload(&manager, &scope, at)?;
    vault.save(Record::Membership, &saved)?;
    for record in [
        Record::ChatGrants,
        Record::ProjectTaskGrants,
        Record::GeniGrants,
        Record::ReplyReceipts,
        Record::PairedChatDrafts,
    ] {
        vault.save(record, "{}")?;
    }
    Ok(device)
}

fn has(vault: &Vault, of: &Connection, device: &str) -> Result<bool> {
    let saved = vault.read(Record::Membership)?.context("No group")?;
    let at = now()?;
    let (_, group) = JoinedDevice::restore(&saved, &of.scope(), at)?;
    Ok(group.roster.trusted(device, at).is_some())
}

/// What a Togle from before this change reads: these files, sealed with these
/// words. It is written out here, so it fails if a file or a seal moves.
#[cfg(feature = "geni-api")]
fn earlier_togle_reads(root: &Path, of: &Connection, device: &str) -> Result<()> {
    let key = Vault::new(root)?.sealer(false)?;
    let read = |name: &str| -> Result<String> {
        let file = root.join(format!("reach-{name}.sealed"));
        let text = key.read(&file, name, 256 * 1024)?.context("Not there")?;
        Ok(String::from_utf8(text.to_vec())?)
    };
    let scope = format!("native-dev|{}|{}", of.account_origin, of.relay);
    let account = Account::new(&of.account_origin, &of.public_key)?;
    ensure!(account.restore(&read("account")?)?.email() == "fixture@example.com");
    GroupDraft::restore(&read("group-draft")?, &scope, "fixture-account")?;
    let (_, group) = JoinedDevice::restore(&read("membership")?, &scope, now()?)?;
    ensure!(group.roster.trusted(device, now()?).is_some());
    for name in [
        "chat-grants",
        "project-task-grants",
        "geni-grants",
        "reply-receipts",
        "paired-chat-drafts",
    ] {
        ensure!(read(name)? == "{}", "{name}");
    }
    Ok(())
}

#[cfg(not(feature = "geni-api"))]
fn earlier_togle_reads(root: &Path, of: &Connection, device: &str) -> Result<()> {
    ensure!(has(&Vault::new(root)?, of, device)?);
    Ok(())
}

fn refusal(root: &Path, of: Connection, operation: Operation) -> String {
    match execute(root, of, operation, &Signal::default()) {
        Ok(done) => panic!("It went through: {done}"),
        Err(error) => error.to_string(),
    }
}

/// The steps that a person tries first with the new address. They get to
/// their own answer and leave the old records alone.
fn first_steps(root: &Path) -> Result<()> {
    let before = files(root)?;
    let join = |replace| Operation::Join {
        invitation: SecretText("fixture-only invitation".into()),
        name: "Desk".into(),
        replace,
    };
    let out = "Sign in to your Togle account first";
    let refused = refusal(root, hosted(), Operation::Create("Desk".into()));
    ensure!(refused == out, "{refused}");
    let refused = refusal(root, hosted(), join(false));
    ensure!(refused == out, "{refused}");
    let refused = refusal(root, hosted(), join(true));
    ensure!(
        refused == "This device does not have an existing device group",
        "{refused}"
    );
    let refused = refusal(root, hosted(), Operation::SignOut);
    ensure!(
        refused == "This computer is signed out already",
        "{refused}"
    );
    ensure!(files(root)? == before, "A refused step wrote something");
    Ok(())
}

fn both_in_turn(root: &Path) -> Result<()> {
    // An earlier Togle wrote this. It knows only the first names.
    let earlier = Vault::new(root)?;
    sign_in(&earlier, &local())?;
    let phone = pair(&earlier, &local())?;
    let before = files(root)?;

    // The first start of this Togle at the same address. Nobody signs in or
    // pairs again, and not one byte changes.
    let mut setup = Setup::new(root.to_owned());
    let status = setup.status_at(&local())?;
    assert!(status.paired && status.membership_saved && status.manager.is_some());
    assert_eq!(status.email.as_deref(), Some("fixture@example.com"));
    assert!(status.notice.is_none() && status.elsewhere.is_none());
    assert!(has(
        &Vault::of(root, &local().service())?,
        &local(),
        &phone
    )?);
    assert_eq!(files(root)?, before);
    earlier_togle_reads(root, &local(), &phone)?;

    let status = setup.status()?;
    assert!(status.available && status.email.is_none() && status.notice.is_none());
    assert!(!status.paired && !status.membership_saved && status.manager.is_none());
    assert_eq!(status.elsewhere, Some(Elsewhere::Pairing));
    assert_eq!(files(root)?, before);
    first_steps(root)?;

    // The new service gets nothing of the old one, so it can send none of it.
    let new = Vault::of(root, &hosted().service())?;
    for record in EACH {
        assert!(new.read(record)?.is_none());
    }
    // A stop after any of the next steps leaves the old group as it was. The
    // first one ends inside of a write.
    let stopped = |what: &str| -> Result<()> {
        unchanged(&before, root).context(what.to_owned())?;
        let status = Setup::new(root.to_owned()).status_at(&local())?;
        ensure!(status.paired && status.email.is_some(), "{what}");
        earlier_togle_reads(root, &local(), &phone).context(what.to_owned())
    };
    let half = root.join(".tmpA1b2C3");
    fs::write(&half, [7; 40])?;
    stopped("inside of a write")?;
    fs::remove_file(half)?;
    sign_in(&new, &hosted())?;
    stopped("after the sign-in")?;
    let draft = GroupDraft::new(&hosted().scope(), "fixture-account", "Desk")?;
    new.save(Record::GroupDraft, &draft.store_payload()?)?;
    stopped("before the group was there")?;
    let status = setup.status()?;
    assert_eq!(status.email.as_deref(), Some("fixture@example.com"));
    assert_eq!(status.elsewhere, Some(Elsewhere::Pairing));
    let tablet = pair(&new, &hosted())?;
    let status = setup.status()?;
    assert!(status.paired && status.membership_saved && status.manager.is_some());
    assert_eq!(status.elsewhere, None);
    assert!(has(&new, &hosted(), &tablet)? && !has(&new, &hosted(), &phone)?);
    unchanged(&before, root)?;

    // The work of the old phone waits for its group. It does not end.
    let standing = setup.standing()?;
    let from = |device: &str| FromDevice {
        device: device.into(),
        membership: 1,
    };
    assert!(!standing.has(&phone) && !standing.knows(&phone));
    assert!(standing.has(&tablet) && standing.knows(&tablet));
    let access = &mut setup.access;
    assert!(standing.starts(access, &from(&phone), root).is_err());
    assert_eq!(standing.starts(access, &from(&tablet), root)?, None);
    assert!(!standing.writes(access, &phone, None)?);
    assert!(!setup.no_device_started()?);

    // Back at the old address everything is as it was, also for the earlier
    // Togle in the same folder.
    let status = setup.status_at(&local())?;
    assert!(status.paired && status.email.is_some() && status.manager.is_some());
    assert_eq!(status.elsewhere, None);
    stopped("after the new group")?;

    // Both go on writing. Each reaches only its own files.
    let mark = hosted().service().mark();
    for (of, device, names) in [
        (local(), &phone, ["account", "membership"].map(String::from)),
        (
            hosted(),
            &tablet,
            ["account", "membership"].map(|name| format!("{name}-{mark}")),
        ),
        (local(), &phone, ["account", "membership"].map(String::from)),
    ] {
        let before = files(root)?;
        let vault = Vault::of(root, &of.service())?;
        let saved = vault.read(Record::Membership)?.context("No group")?;
        vault.save(Record::Membership, &saved)?;
        sign_in(&vault, &of)?;
        assert!(has(&vault, &of, device)?);
        let after = files(root)?;
        let changed: Vec<_> = after
            .iter()
            .filter(|(name, bytes)| before.get(*name) != Some(*bytes))
            .map(|(name, _)| name.clone())
            .collect();
        assert_eq!(changed, names.map(|name| format!("reach-{name}.sealed")));
        assert_eq!(before.len(), after.len());
    }

    // Leaving the one account leaves the other alone.
    new.clear(Record::Account)?;
    let status = setup.status()?;
    assert!(status.paired && status.email.is_none());
    let status = setup.status_at(&local())?;
    assert!(status.paired && status.email.is_some());

    // An even older sign-in can stand in the place of this group. The group
    // stays, and the person signs in again.
    sign_in(&Vault::new(root)?, &hosted())?;
    let status = setup.status_at(&local())?;
    assert!(status.paired && status.email.is_none() && status.elsewhere.is_none());
    let notice = status.notice.context("No word about the sign-in")?;
    assert_eq!(notice, "Sign in to your Togle account again");
    earlier.remove_test_key()
}

/// A sign-in and a pairing never work for another service, also when their
/// records get into its place. So nothing of them can go to its address.
fn a_wrong_place_opens_nothing(root: &Path) -> Result<()> {
    let old = Vault::of(root, &local().service())?;
    sign_in(&old, &local())?;
    let phone = pair(&old, &local())?;
    let new = Vault::of(root, &hosted().service())?;
    for record in [Record::Account, Record::GroupDraft, Record::Membership] {
        let text = old.read(record)?.context("No record")?;
        new.save(record, &text)?;
    }
    let account = Account::new(HOSTED[0], HOSTED[1])?;
    assert!(saved_session(&new, &account)?.is_none());
    assert!(signed_in(&new, &account, now()?).is_err());
    assert!(has(&new, &hosted(), &phone).is_err());
    let saved = new.read(Record::GroupDraft)?.context("No draft")?;
    assert!(GroupDraft::restore(&saved, &hosted().scope(), "fixture-account").is_err());
    // A file under another name does not even open.
    let mark = hosted().service().mark();
    for name in ["account", "membership"] {
        let from = root.join(format!("reach-{name}.sealed"));
        fs::copy(from, root.join(format!("reach-{name}-{mark}.sealed")))?;
    }
    assert!(new.read(Record::Account).is_err() && new.read(Record::Membership).is_err());
    let mut setup = Setup::new(root.to_owned());
    assert!(!setup.status().is_ok_and(|status| status.paired));
    assert!(setup.status_at(&local())?.paired);
    old.remove_test_key()
}

/// The damage of one group reaches only this group.
fn damaged(root: &Path, damage: &[u8]) -> Result<()> {
    let earlier = Vault::new(root)?;
    sign_in(&earlier, &local())?;
    let phone = pair(&earlier, &local())?;
    let first = root.join("reach-membership.sealed");
    let whole = fs::read(&first)?;
    fs::write(&first, damage)?;

    let mut setup = Setup::new(root.to_owned());
    let status = setup.status()?;
    assert!(status.available && !status.membership_saved);
    assert_eq!(status.elsewhere, Some(Elsewhere::Pairing));
    first_steps(root)?;
    let new = Vault::of(root, &hosted().service())?;
    sign_in(&new, &hosted())?;
    let tablet = pair(&new, &hosted())?;
    assert!(setup.status()?.paired);

    // The old address says that its group is damaged. It starts no new one
    // over it.
    assert!(setup.status_at(&local()).is_err());
    refusal(root, local(), Operation::Create("Desk".into()));
    assert_eq!(fs::read(&first)?, damage);
    fs::write(&first, whole)?;
    assert!(setup.status_at(&local())?.paired);
    assert!(has(&earlier, &local(), &phone)?);

    let mark = hosted().service().mark();
    fs::write(root.join(format!("reach-membership-{mark}.sealed")), damage)?;
    assert!(setup.status().is_err() && has(&new, &hosted(), &tablet).is_err());
    assert!(setup.status_at(&local())?.paired);
    earlier.remove_test_key()
}

/// The first service on a computer gets the names that an earlier Togle knows.
fn hosted_first(root: &Path) -> Result<()> {
    let vault = Vault::of(root, &hosted().service())?;
    sign_in(&vault, &hosted())?;
    let mut setup = Setup::new(root.to_owned());
    assert_eq!(setup.status()?.elsewhere, None);
    let status = setup.status_at(&local())?;
    assert!(status.email.is_none());
    assert_eq!(status.elsewhere, Some(Elsewhere::SignIn));
    let phone = pair(&vault, &hosted())?;
    assert!(has(&Vault::new(root)?, &hosted(), &phone)?);
    let before = files(root)?;
    let beside = Vault::of(root, &local().service())?;
    sign_in(&beside, &local())?;
    pair(&beside, &local())?;
    unchanged(&before, root)?;
    let paired = (setup.status()?.paired, setup.status_at(&local())?.paired);
    assert_eq!(paired, (true, true));

    // A record of any service needs the key. No new key takes its place.
    for name in before.keys() {
        fs::remove_file(root.join(name))?;
    }
    vault.remove_test_key()?;
    assert!(sign_in(&vault, &hosted()).is_err());
    assert!(sign_in(&Vault::new(root)?, &hosted()).is_err());
    Ok(())
}

/// A server starts at the new address like a server without a group.
fn on_a_server(root: &Path) -> Result<()> {
    let earlier = Vault::new(root)?;
    pair(&earlier, &local())?;
    earlier.save(Record::ServerRegistration, "registration")?;
    let before = files(root)?;
    let mut setup = Setup::new(root.to_owned());
    let status = setup.status()?;
    assert!(status.available && status.headless && status.email.is_none());
    assert!(!status.paired && !status.membership_saved && status.manager.is_none());
    assert_eq!(status.elsewhere, Some(Elsewhere::Pairing));
    let new = Vault::of(root, &hosted().service())?;
    sign_in(&new, &hosted())?;
    assert!(new.read(Record::ServerRegistration)?.is_none());
    new.clear(Record::ServerRegistration)?;
    assert!(setup.status()?.email.is_some());
    unchanged(&before, root)?;
    let status = setup.status_at(&local())?;
    assert!(status.paired && status.membership_saved);
    earlier.remove_test_key()
}

const NAME: &str = "reach_setup::vault::tests::each_togle_service_keeps_its_own_group";

/// The addresses come from the surroundings, so each part has a process of its
/// own, with a made-up home.
#[test]
fn each_togle_service_keeps_its_own_group() -> Result<()> {
    if let Some(root) = env::var_os("TOGLE_TEST_SERVICES_CHILD") {
        let root = PathBuf::from(root);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        let home = |name: &str| -> Result<PathBuf> {
            let home = root.join(name);
            fs::create_dir(&home)?;
            Ok(home)
        };
        if env::var_os("TOGLE_NATIVE_HEADLESS").is_some() {
            on_a_server(&home("server")?)?;
        } else {
            both_in_turn(&home("in-turn")?)?;
            a_wrong_place_opens_nothing(&home("wrong-place")?)?;
            damaged(&home("cut-off")?, b"short")?;
            damaged(&home("damaged")?, &[7; 4096])?;
            hosted_first(&home("hosted-first")?)?;
        }
        return Ok(fs::write(root.join("completed"), b"")?);
    }
    for headless in [false, true] {
        let root = tempfile::tempdir()?;
        let mut child = Command::new(env::current_exe()?);
        child
            .args(["--exact", NAME, "--nocapture"])
            .env("TOGLE_TEST_SERVICES_CHILD", root.path())
            .env("TOGLE_NATIVE_DEV_DATA", root.path())
            .env("TOGLE_NATIVE_ACCOUNT_URL", HOSTED[0])
            .env("TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY", HOSTED[1])
            .env("TOGLE_NATIVE_RELAY_URL", HOSTED[2])
            .env_remove("TOGLE_NATIVE_SHARED_FOLDER")
            .env_remove("TOGLE_NATIVE_HEADLESS");
        if headless {
            child.env("TOGLE_NATIVE_HEADLESS", "1");
        }
        let done = child.status()?.success() && root.path().join("completed").exists();
        ensure!(done, "The old group did not stay (headless: {headless})");
    }
    Ok(())
}
