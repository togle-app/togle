//! What a phone still has after it was paired again.
use super::*;
use crate::phone::{
    attachment::{Attachment, Pending},
    chat_draft::{ChatDraft, DraftMap, OutgoingReply, Restored},
};
use std::path::Path;
use togle_native_reach::{
    GroupDraft, Identity, Invitation, InviteExchange, InviteProgress, JoinExchange, JoinProgress,
};

#[path = "tests/other_service.rs"]
mod other_service;

const USER: &str = "fixture-account";
const DAY: u64 = 86_400_000;
const TASK: &str = "thread/one";
const CHANNEL: &str = "dev-scope";
/// Both only have names. Nothing here goes to a network.
const SERVICE: &str = "https://fixture.togle.app";
const COURIER: &str = "wss://fixture.togle.app/v1";

/// The computer that manages the group.
struct Desk {
    manager: Identity,
    group: JoinedDevice,
}

impl Desk {
    fn new(at: u64) -> Result<Self> {
        let draft = GroupDraft::new(CHANNEL, USER, "Studio PC")?;
        let (manager, group) = draft.preview(at)?;
        Ok(Self { manager, group })
    }

    fn id(&self) -> String {
        self.manager.public_keys().device
    }

    /// The computer was off until its own pass had run out as well.
    fn back(self, was: u64, at: u64) -> Result<Self> {
        let saved = self.group.store_payload(&self.manager, CHANNEL, was)?;
        let (manager, group) = JoinedDevice::restore_manager(&saved, CHANNEL, at)?;
        Ok(Self { manager, group })
    }

    /// A phone scans the invitation and someone accepts it.
    fn pair(&mut self, at: u64) -> Result<(Identity, JoinedDevice)> {
        let phone = Identity::generate()?;
        let code = format!("togle-pair:v2:eA.{}:{}", "A".repeat(86), "AB".repeat(32));
        let (mut invite, frame) = InviteExchange::open(Invitation::parse(&code)?, &[7; 16])?;
        let mut join = JoinExchange::new(
            Invitation::parse(&code)?,
            &[7; 16],
            &phone,
            DeviceKind::Phone,
            "Phone",
            None,
        )?;
        let JoinProgress::Reply(frame) = join.receive(&frame, &phone, at)? else {
            anyhow::bail!("no offer");
        };
        let InviteProgress::Reply(frame) = invite.receive(&frame)? else {
            anyhow::bail!("no confirmation");
        };
        let JoinProgress::Reply(frame) = join.receive(&frame, &phone, at)? else {
            anyhow::bail!("no identity");
        };
        ensure!(matches!(invite.receive(&frame)?, InviteProgress::Review));
        let seen = invite.candidate().context("nobody to review")?.clone();
        let roster = &mut self.group.roster;
        let pass = roster.add_approved(&self.manager, seen, at)?;
        let frame = invite.welcome(roster, &pass, USER, &self.manager, at)?;
        let JoinProgress::Joined(joined) = join.receive(&frame, &phone, at)? else {
            anyhow::bail!("no welcome");
        };
        Ok((phone, *joined))
    }
}

fn picture() -> Vec<u8> {
    let mut data = std::io::Cursor::new(Vec::new());
    let blank = image::RgbaImage::new(2, 2);
    blank
        .write_to(&mut data, image::ImageFormat::Png)
        .expect("a picture");
    data.into_inner()
}

/// The folder of a phone whose owner is signed in and paired with this desk.
struct Handset {
    folder: tempfile::TempDir,
    saved: zeroize::Zeroizing<String>,
}

impl Handset {
    fn new(desk: &mut Desk, at: u64) -> Result<Self> {
        let folder = tempfile::tempdir()?;
        let vault = Vault::new(folder.path().to_owned());
        let account = serde_json::json!({
            "access": "test", "refresh": "fake", "expires_at": u64::MAX, "user": USER,
            "email": "one@example.com", "origin": SERVICE
        });
        vault.save(Record::Account, &account.to_string())?;
        let (phone, joined) = desk.pair(at)?;
        let saved = joined.store_payload(&phone, CHANNEL, at)?;
        vault.save(Record::Membership, &saved)?;
        Ok(Self { folder, saved })
    }

    fn root(&self) -> &Path {
        self.folder.path()
    }

    /// What [`Request::join`](super::super::pairing::Request) keeps.
    fn pair_again(&mut self, desk: &mut Desk) -> Result<()> {
        let at = now()?;
        let (phone, joined) = desk.pair(at)?;
        let relay = RelayEndpoint::parse(COURIER)?;
        joined.verify_saved_replacement(&self.saved, CHANNEL, &relay, at)?;
        self.save(&joined.store_payload(&phone, CHANNEL, at)?)
    }

    fn save(&mut self, membership: &str) -> Result<()> {
        self.saved = zeroize::Zeroizing::new(membership.to_owned());
        Vault::new(self.root().to_owned()).save(Record::Membership, membership)
    }

    fn scope(&self, desk: &Desk) -> Result<[String; 3]> {
        let joined = JoinedDevice::restore(&self.saved, CHANNEL, now()?);
        // The key of a phone whose pass ran out is only in its record.
        let own = joined.map(|(phone, _)| phone.public_keys().device);
        Ok([USER.into(), desk.id(), own.unwrap_or("old-phone".into())])
    }

    /// A draft, three replies and two photos for the sessions of the desk.
    fn write(&self, desk: &Desk) -> Result<()> {
        let scope = self.scope(desk)?;
        let mut drafts = DraftMap::new();
        let half = ChatDraft {
            text: "Half a thought".into(),
            quote: togle_session::Quote::from_visible_text("What next?"),
        };
        drafts.insert((desk.id(), TASK.into()), half);
        let reply = |id: char, text: &str| OutgoingReply {
            host: desk.id(),
            task: TASK.into(),
            session: Some("1".into()),
            id: id.to_string().repeat(24),
            draft: ChatDraft {
                text: text.into(),
                quote: None,
            },
            ..OutgoingReply::default()
        };
        let waits = OutgoingReply {
            queued: true,
            ..reply('a', "Never left")
        };
        let maybe = OutgoingReply {
            queued: true,
            at: Some(now()?),
            ..reply('b', "May be there")
        };
        let took = OutgoingReply {
            at: Some(now()?),
            acknowledged: true,
            ..reply('c', "The computer has it")
        };
        let saved = Drafts::capture(scope.clone(), &drafts, &[waits, maybe, took], &[])?;
        let vault = Vault::new(self.root().to_owned());
        vault.save(Record::Drafts, &serde_json::to_string(&saved)?)?;
        let mut pictures = attachment::Drafts::restore(self.root(), &scope)?;
        for task in [TASK, "thread/two"] {
            let image = Attachment::new(desk.id(), task.into(), "Desk.png", &picture())?;
            pictures.set(self.root(), image)?;
        }
        let sent = Pending {
            id: "d".repeat(24),
            draft: ChatDraft::default(),
            acknowledged: true,
        };
        pictures.pending(self.root(), &desk.id(), "thread/two", Some(sent))
    }

    fn read(&self) -> Result<Update> {
        let vault = Vault::new(self.root().to_owned());
        let account = vault.read(Record::Account)?.context("signed out")?;
        let session = Account::new(SERVICE, "test-public")?.restore(&account)?;
        let root = self.root().to_owned();
        kept(&vault, root, Some(session), CHANNEL.into(), false)
    }

    /// What the app has after it read its records.
    fn open(&self) -> Result<Opened> {
        let Update::Status {
            devices,
            drafts,
            picture_drafts,
            membership_saved,
            account,
            ..
        } = self.read()?
        else {
            anyhow::bail!("no status");
        };
        ensure!(membership_saved && account.is_some());
        let scope = drafts.as_ref().map(|drafts| drafts.scope.clone());
        Ok(Opened {
            paired: !devices.is_empty(),
            kept: drafts.map(|drafts| drafts.restore(&devices)),
            scope,
            pictures: picture_drafts,
        })
    }
}

struct Opened {
    paired: bool,
    scope: Option<[String; 3]>,
    kept: Option<Restored>,
    pictures: Option<attachment::Drafts>,
}

/// The phone has everything again, and nothing of it goes out by itself.
fn keeps_everything(phone: &Handset, desk: &Desk) -> Result<()> {
    let open = phone.open()?;
    assert!(open.paired);
    assert_eq!(open.scope, Some(phone.scope(desk)?), "for the new key");
    let kept = open.kept.unwrap();
    let draft = &kept.drafts[&(desk.id(), TASK.to_owned())];
    assert_eq!(draft.text, "Half a thought");
    assert_eq!(draft.quote.as_ref().unwrap().as_str(), "What next?");
    let texts: Vec<_> = kept
        .outgoing
        .iter()
        .map(|r| r.draft.text.as_str())
        .collect();
    assert_eq!(texts, ["Never left", "May be there", "The computer has it"]);
    for reply in &kept.outgoing {
        assert!(
            !reply.waits() && !reply.acknowledged,
            "{}",
            reply.draft.text
        );
    }
    let pictures = open.pictures.unwrap();
    let ready = pictures.get(&desk.id(), TASK).unwrap();
    assert!(ready.pending.is_none() && ready.name == "Desk.png");
    // Its computer doesn't tell this phone any more what became of it.
    let sent = pictures.get(&desk.id(), "thread/two").unwrap();
    assert!(!sent.pending.as_ref().unwrap().acknowledged);
    Ok(())
}

#[test]
fn a_phone_whose_pass_ran_out_has_its_drafts_after_pairing_again() -> Result<()> {
    let at = now()?;
    let long_ago = at - 8 * DAY;
    let mut desk = Desk::new(long_ago)?;
    let mut phone = Handset::new(&mut desk, long_ago)?;
    phone.write(&desk)?;
    let ended = phone.open()?;
    assert!(!ended.paired && ended.kept.is_none() && ended.pictures.is_none());
    let mut desk = desk.back(long_ago, at)?;
    phone.pair_again(&mut desk)?;
    keeps_everything(&phone, &desk)
}

#[test]
fn drafts_that_nobody_can_read_do_not_stop_the_phone() -> Result<()> {
    let at = now()?;
    let mut desk = Desk::new(at)?;
    let phone = Handset::new(&mut desk, at)?;
    phone.write(&desk)?;
    let file = Vault::new(phone.root().to_owned()).file(Record::Drafts);
    let lost = || -> Result<bool> {
        let Update::Status {
            devices, drafts, ..
        } = phone.read()?
        else {
            anyhow::bail!("no status");
        };
        let drafts = drafts.context("no drafts")?;
        let lost = drafts.lost;
        let kept = drafts.restore(&devices);
        ensure!(!devices.is_empty() && (!lost || kept.drafts.is_empty()));
        Ok(lost)
    };
    assert!(!lost()?);
    for damaged in [&b"half"[..], &[0xff; 200]] {
        std::fs::write(&file, damaged)?;
        assert!(lost()?);
        assert_eq!(std::fs::read(file.with_extension("unread"))?, damaged);
        // The next start has nothing to say about it.
        assert!(!lost()?);
    }
    Ok(())
}

#[test]
fn a_phone_that_the_owner_removed_has_its_drafts_after_pairing_again() -> Result<()> {
    let at = now()? - 1_000;
    let mut desk = Desk::new(at)?;
    let mut phone = Handset::new(&mut desk, at)?;
    phone.write(&desk)?;
    let (own, joined) = JoinedDevice::restore(&phone.saved, CHANNEL, at)?;
    let own = own.public_keys().device;
    let roster = &mut desk.group.roster;
    roster.remove(&desk.manager, &own, at + 1)?;
    // The phone keeps this once its computer says so.
    phone.save(&joined.ended_payload(CHANNEL)?)?;
    assert!(!phone.open()?.paired);
    phone.pair_again(&mut desk)?;
    keeps_everything(&phone, &desk)
}

#[test]
fn another_computer_gets_nothing_that_was_written_for_the_first() -> Result<()> {
    let at = now()?;
    let mut desk = Desk::new(at)?;
    let mut phone = Handset::new(&mut desk, at)?;
    phone.write(&desk)?;
    let mut other = Desk::new(at)?;
    assert!(phone.pair_again(&mut other).is_err(), "it proves nothing");
    let (own, joined) = other.pair(at)?;
    phone.save(&joined.store_payload(&own, CHANNEL, at)?)?;
    let open = phone.open()?;
    let kept = open.kept.unwrap();
    assert!(open.paired && kept.drafts.is_empty() && kept.outgoing.is_empty());
    let pictures = open.pictures.unwrap();
    for host in [desk.id(), other.id()] {
        assert!(pictures.get(&host, TASK).is_none());
    }
    Ok(())
}

/// PLN outage: nobody stays signed in because the service is away. Saved
/// sessions name no real service here, and nothing goes to the network.
#[test]
fn signing_out_needs_no_answer_and_spares_another_account() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let vault = Vault::new(folder.path().to_owned());
    let origin = "https://fixture.togle.app";
    let account = Account::new(origin, "test-public")?;
    let sign_in = |user: &str| {
        let session = serde_json::json!({
            "access": "test", "refresh": "fake", "expires_at": 1, "user": user,
            "email": "one@example.com", "origin": origin
        });
        vault.save(Record::Account, &session.to_string())
    };
    sign_in("two")?;
    assert!(leave(&vault, &account, "one").is_err());
    assert!(vault.read(Record::Account)?.is_some());
    sign_in("one")?;
    vault.save(Record::Membership, "group")?;
    // The sign-in ran out as well, and the phone still forgets it.
    let left = leave(&vault, &account, "one")?.context("a session to end")?;
    assert!(left.access(1_000).is_none());
    assert!(vault.read(Record::Account)?.is_none());
    assert!(vault.read(Record::Membership)?.is_some());
    assert!(leave(&vault, &account, "one")?.is_none());
    Ok(())
}
