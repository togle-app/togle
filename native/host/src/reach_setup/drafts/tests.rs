use super::*;
use togle_native_reach::{Candidate, GroupDraft, Identity};

const NOW: u64 = 1_797_811_200_000;
const USER: &str = "fixture-account";

#[test]
fn scope_changes_with_the_agent_session_and_both_memberships() {
    let binding = PeerBinding {
        account: "fixture-account".into(),
        owner: "fixture-owner".into(),
        local: "local-device".into(),
        local_membership: 1,
        remote: "first-remote".into(),
        remote_membership: 2,
    };
    let thread = "f".repeat(64);
    let scope = binding.scope("41", "codex", &thread).unwrap();
    assert_ne!(scope, binding.scope("42", "codex", &thread).unwrap());
    assert_ne!(scope, binding.scope("41", "acp", &thread).unwrap());
    assert_ne!(
        scope,
        binding.scope("41", "codex", &"e".repeat(64)).unwrap()
    );
    for different in [
        PeerBinding {
            local_membership: 4,
            ..binding.clone()
        },
        PeerBinding {
            remote_membership: 4,
            ..binding.clone()
        },
        PeerBinding {
            remote: "second-remote".into(),
            ..binding.clone()
        },
        PeerBinding {
            owner: "new-owner".into(),
            ..binding.clone()
        },
        PeerBinding {
            account: "new-account".into(),
            ..binding.clone()
        },
    ] {
        assert_ne!(scope, different.scope("41", "codex", &thread).unwrap());
    }
}

#[test]
fn a_quote_is_a_draft_even_before_typing_and_survives_a_restart() {
    let mut store = Store::new();
    let quote = togle_session::Quote::from_visible_text("A visible line").unwrap();
    let entry = store
        .write(
            "scope",
            Entry {
                quote: Some(quote.clone()),
                ..Entry::default()
            },
        )
        .unwrap();
    assert_ne!(entry.version, 0);
    let mut reopened: Store = serde_json::from_slice(&serde_json::to_vec(&store).unwrap()).unwrap();
    assert_eq!(reopened.entries["scope"].quote.as_ref(), Some(&quote));
    assert_eq!(
        reopened.write("scope", Entry::default()).unwrap().version,
        0
    );
    assert!(reopened.entries.is_empty());
    let old: Entry =
        serde_json::from_str(r#"{"version":12,"text":"legacy","pending":null}"#).unwrap();
    assert!(old.quote.is_none());
}

#[test]
fn different_drafts_have_independent_revisions_and_a_recreated_row_is_new() {
    let mut store = Store::new();
    let entry = || Entry {
        text: "fixture".into(),
        ..Entry::default()
    };
    let first = store.write("one", entry()).unwrap();
    let second = store.write("two", entry()).unwrap();
    assert_ne!(first.version, second.version);
    assert_eq!(store.entries["one"].version, first.version);
    assert_eq!(store.write("one", Entry::default()).unwrap().version, 0);
    assert_ne!(store.write("one", entry()).unwrap().version, first.version);
    assert_eq!(store.entries["two"].version, second.version);
}

/// The group of the computer that manages it.
struct Desk {
    manager: Identity,
    joined: JoinedDevice,
}

impl Desk {
    fn new() -> Result<Self> {
        let (manager, joined) = GroupDraft::new("dev", USER, "Desk")?.preview(NOW)?;
        Ok(Self { manager, joined })
    }

    /// Adds a computer with new keys, as every pairing does.
    fn pair(&mut self, name: &str, at: u64) -> Result<String> {
        let keys = Identity::generate()?.public_keys();
        let device = keys.device.clone();
        let candidate = Candidate {
            keys,
            kind: DeviceKind::Computer,
            name: name.into(),
            presence: None,
        };
        let roster = &mut self.joined.roster;
        roster.add_approved(&self.manager, candidate, at)?;
        Ok(device)
    }

    fn remove(&mut self, device: &str, at: u64) -> Result<()> {
        let roster = &mut self.joined.roster;
        roster.remove(&self.manager, device, at).map(drop)
    }

    fn group(&self, at: u64) -> Result<Group> {
        let saved = self.joined.store_payload(&self.manager, "dev", at)?;
        let (own, joined) = JoinedDevice::restore(&saved, "dev", at)?;
        let own = own.public_keys().device;
        Ok(Group { joined, own, at })
    }

    fn talk(&self, device: &str, conversation: char, at: u64) -> Result<Talk> {
        let local = self.manager.public_keys().device;
        let roster = &self.joined.roster;
        let member = |device: &str| {
            let pass = roster.trusted(device, at).context("not paired")?;
            anyhow::Ok(pass.membership())
        };
        Ok(Talk {
            binding: PeerBinding {
                account: USER.into(),
                owner: roster.owner().device.clone(),
                local_membership: member(&local)?,
                local,
                remote_membership: member(device)?,
                remote: device.into(),
            },
            task: "41".into(),
            runner: "codex".into(),
            conversation: conversation.to_string().repeat(64),
        })
    }
}

#[test]
fn server_binding_is_only_for_mail_to_a_current_desktop() -> Result<()> {
    let mut desk = Desk::new()?;
    let now = NOW + 1;
    let server = Identity::generate()?.public_keys();
    let id = server.device.clone();
    let candidate = Candidate {
        keys: server,
        kind: DeviceKind::Server,
        name: "VPS".into(),
        presence: None,
    };
    desk.joined
        .roster
        .add_approved(&desk.manager, candidate, now)?;
    let mut binding = desk.talk(&id, 'f', now)?.binding;
    std::mem::swap(&mut binding.local, &mut binding.remote);
    std::mem::swap(
        &mut binding.local_membership,
        &mut binding.remote_membership,
    );
    let roster = &desk.joined.roster;
    assert!(!binding.matches(roster, &id, USER, now));
    assert!(binding.matches_route(roster, &id, USER, now, true));
    assert!(!binding.matches_route(roster, &id, "other-account", now, true));
    binding.local_membership += 1;
    assert!(!binding.matches_route(roster, &id, USER, now, true));
    binding.local_membership -= 1;
    desk.remove(&id, now + 1)?;
    assert!(!binding.matches_route(&desk.joined.roster, &id, USER, now + 1, true));
    Ok(())
}

fn nobody() -> Result<Group> {
    anyhow::bail!("nobody asks for the group here")
}

fn save(root: &Path, talk: Talk, text: &str) -> Result<PairedChatDraft> {
    let version = read(root, &talk)?;
    edit(root, talk, version, nobody, |entry| {
        entry.text = text.into();
        Ok(())
    })
}

/// The version that the store has under exactly this scope.
fn read(root: &Path, talk: &Talk) -> Result<u64> {
    let scope = talk.scope()?;
    with_store(root, |store| {
        let entry = store.entries.get(&scope);
        Ok((entry.map_or(0, |entry| entry.version), None))
    })
}

fn texts(root: &Path) -> Result<Vec<String>> {
    with_store(root, |store| {
        let texts = store.entries.values().map(|entry| entry.text.clone());
        let mut texts: Vec<_> = texts.collect();
        texts.sort();
        Ok((texts, None))
    })
}

#[test]
fn a_computer_that_is_paired_again_has_its_drafts_and_sends_nothing() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    let mut desk = Desk::new()?;
    let old = desk.pair("Server", NOW)?;
    save(root, desk.talk(&old, 'a', NOW)?, "Half a thought")?;
    let waits = PairedDraftReply {
        id: "b".repeat(24),
        text: "It waited".into(),
        quote: None,
    };
    let talk = desk.talk(&old, 'b', NOW)?;
    edit(root, talk, 0, nobody, |entry| {
        entry.pending = Some(waits.clone());
        Ok(())
    })?;
    desk.remove(&old, NOW + 1)?;
    let new = desk.pair("Server", NOW + 2)?;
    let at = NOW + 3;
    let open = |desk: &Desk, conversation| {
        let talk = desk.talk(&new, conversation, at)?;
        reconcile(root, talk, &[], || desk.group(at))
    };
    let draft = open(&desk, 'a')?;
    assert_eq!(draft.text, "Half a thought");
    assert_eq!(draft.scope, desk.talk(&new, 'a', at)?.scope()?);
    // It waits for the person as before.
    assert_eq!(open(&desk, 'b')?.pending, Some(waits));
    // Everything stays there, and works as every other draft.
    let again = open(&desk, 'a')?;
    assert_eq!(
        (again.version, again.text.as_str()),
        (draft.version, "Half a thought")
    );
    save(root, desk.talk(&new, 'a', at)?, "A whole thought")?;
    assert_eq!(texts(root)?, ["", "A whole thought"]);
    Ok(())
}

#[test]
fn this_computer_has_its_drafts_after_its_own_new_pairing() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let mut desk = Desk::new()?;
    let server = desk.pair("Server", NOW)?;
    let talk = desk.talk(&server, 'a', NOW)?;
    let mut before = desk.talk(&server, 'a', NOW)?;
    before.binding.local = "old-key".into();
    before.binding.local_membership = 7;
    save(folder.path(), before, "Half a thought")?;
    // The other device is the same one, so nobody has to look at the group.
    let draft = reconcile(folder.path(), talk, &[], nobody)?;
    assert_eq!(draft.text, "Half a thought");
    Ok(())
}

#[test]
fn another_computer_never_gets_a_draft() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    let mut desk = Desk::new()?;
    let server = desk.pair("Server", NOW)?;
    let other = desk.pair("Laptop", NOW)?;
    save(root, desk.talk(&server, 'a', NOW)?, "For the server")?;
    let open = |desk: &Desk, conversation, at| {
        let talk = desk.talk(&other, conversation, at)?;
        reconcile(root, talk, &[], || desk.group(at))
    };
    // It can repeat the name of a conversation that it once read.
    assert!(open(&desk, 'a', NOW)?.text.is_empty());
    desk.remove(&server, NOW + 1)?;
    // Its own conversation has another name.
    assert!(open(&desk, 'c', NOW + 2)?.text.is_empty());
    assert_eq!(texts(root)?, ["For the server"]);
    // Nor does another Togle account on this computer.
    let mut stranger = desk.talk(&other, 'a', NOW + 2)?;
    stranger.binding.account = "another-account".into();
    let draft = reconcile(root, stranger, &[], || desk.group(NOW + 2))?;
    assert!(draft.text.is_empty());
    Ok(())
}

#[test]
fn a_full_store_lets_go_only_of_what_no_device_can_have() -> Result<()> {
    const LONG: usize = 40 * 1024;
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    // The store dates the drafts with the clock of this computer.
    let at = super::super::now()?;
    let long_ago = at - 24 * 60 * 60 * 1000;
    let (manager, joined) = GroupDraft::new("dev", USER, "Desk")?.preview(long_ago)?;
    let mut desk = Desk { manager, joined };
    let gone = desk.pair("Old server", long_ago)?;
    let here = desk.pair("Laptop", long_ago)?;
    let text = |conversation: char| conversation.to_string().repeat(LONG);
    let kept = |root: &Path| {
        let texts = texts(root)?;
        anyhow::Ok(
            texts
                .iter()
                .map(|text| text[..1].to_owned())
                .collect::<String>(),
        )
    };
    // The oldest draft is for a computer whose pass ran out.
    let mut ended = desk.talk(&gone, 'a', at)?;
    ended.binding.remote = "a-pass-that-ran-out".into();
    save(root, ended, &text('a'))?;
    for conversation in ['b', 'c'] {
        save(
            root,
            desk.talk(&gone, conversation, at)?,
            &text(conversation),
        )?;
    }
    for conversation in ['d', 'e', 'f'] {
        save(
            root,
            desk.talk(&here, conversation, at)?,
            &text(conversation),
        )?;
    }
    let more = |desk: &Desk, conversation| {
        let talk = desk.talk(&here, conversation, at)?;
        let group = || desk.group(at);
        edit(root, talk, 0, group, |entry| {
            entry.text = text(conversation);
            Ok(())
        })
    };
    // Every one of them can still come for its drafts.
    let full = more(&desk, '7').err().context("it has space")?;
    assert_eq!(full.to_string(), FULL);
    assert_eq!(kept(root)?, "abcdef");
    // The owner removes one of them. Its oldest draft makes room.
    desk.remove(&gone, at)?;
    more(&desk, '7')?;
    assert_eq!(kept(root)?, "7acdef");
    // A computer that comes later can be the removed one with new keys.
    let back = desk.pair("Old server", at)?;
    let full = more(&desk, '8').err().context("it has space")?;
    assert_eq!(full.to_string(), FULL);
    let talk = desk.talk(&back, 'c', at)?;
    let draft = reconcile(root, talk, &[], || desk.group(at))?;
    assert_eq!(draft.text, text('c'));
    assert_eq!(kept(root)?, "7acdef");
    Ok(())
}

#[test]
fn a_draft_of_an_older_version_gets_its_place_when_someone_opens_it() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    let mut desk = Desk::new()?;
    let old = desk.pair("Server", NOW)?;
    let scope = desk.talk(&old, 'a', NOW)?.scope()?;
    let stored = serde_json::json!({
        "format": 1, "revision": 3,
        "entries": {scope: {"version": 3, "text": "From before", "pending": null}}
    });
    Vault::new(root)?.save(Record::PairedChatDrafts, &stored.to_string())?;
    let talk = desk.talk(&old, 'a', NOW)?;
    assert_eq!(reconcile(root, talk, &[], nobody)?.version, 3);
    desk.remove(&old, NOW + 1)?;
    let new = desk.pair("Server", NOW + 2)?;
    let talk = desk.talk(&new, 'a', NOW + 3)?;
    let draft = reconcile(root, talk, &[], || desk.group(NOW + 3))?;
    assert_eq!(draft.text, "From before");
    Ok(())
}
