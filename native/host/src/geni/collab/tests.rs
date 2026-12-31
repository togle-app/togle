use super::*;
use togle_session::{Provider, collab::Hold};

impl Book {
    /// Simulate traffic in another conversation through the real store, and
    /// reload it from disk so the test cannot depend on process-local state.
    pub(crate) fn unrelated_deliveries(&mut self) -> Result<()> {
        for n in 0..320 {
            let mut other = letter(20_000 + n, 8_800, 8_801, "Unrelated", n);
            other.receipt = Receipt::Received;
            self.add(other, &format!("other-{n}"))?;
        }
        *self = Book::new(&self.root);
        assert_eq!(self.letters()?.len(), LETTERS);
        Ok(())
    }
}

// This half of the paired outbox regression also runs on builders with
// no renderer or terminal fixture. The far-host rehearsal covers dispatch.
#[test]
fn an_outbox_retry_keeps_its_original_source_after_local_reenrollment() -> Result<()> {
    let mut desk = Desk::new();
    let mut old = letter(1, 10, 20, "Only for the original pairing", 1);
    old.to = party(Some("remote"), 20);
    desk.book.join_from("remote", 101, "original")?;
    desk.book.add(old.clone(), "old")?;
    let mut desk = desk.restarted();
    let book = &mut desk.book;
    assert_eq!(book.origin("remote")?.as_deref(), Some("original"));
    book.join_from("remote", 101, "replacement")?;
    let mut desk = desk.restarted();
    let book = &mut desk.book;
    let Earlier::Same(kept) = book.earlier(10, "old", Some(&old.to.key), None, &old.text)? else {
        panic!("Retry lost its original identity");
    };
    assert_eq!(kept.letter.id, old.id);
    assert_eq!(kept.letter.text, old.text);
    assert_eq!(kept.membership, book.joined("remote")?);
    assert_eq!(kept.origin.as_deref(), Some("original"));
    assert_ne!(kept.origin, book.origin("remote")?);
    let route = ReplyRoute::from(kept.as_ref());
    assert_eq!(route.origin, kept.origin);
    book.settle(&old.id, Receipt::Withdrawn)?;
    let mut fresh = letter(2, 10, 20, "After pairing", 2);
    fresh.to = old.to;
    book.add(fresh.clone(), "new")?;
    let row = book.letter(&fresh.id)?.unwrap();
    assert_eq!(row.origin.as_deref(), Some("replacement"));
    assert_eq!(row.membership, Some(101));
    assert_eq!(book.open()?.len(), 1);
    Ok(())
}

#[test]
fn pickup_is_on_by_default_and_an_explicit_pause_survives_restart() -> Result<()> {
    let mut desk = Desk::new();
    let book = &mut desk.book;
    assert!(book.automatic(1)?);
    book.set_automatic(1, false)?;
    *book = Book::new(&book.root);
    assert!(!book.automatic(1)?);
    assert!(book.automatic(2)?);
    book.turn(false)?;
    assert!(!book.automatic(2)?);
    book.turn(true)?;
    assert!(!book.automatic(1)?);
    book.set_automatic(1, true)?;
    assert!(book.automatic(1)?);
    book.set_automatic(2, false)?;
    book.forget(&BTreeSet::from([2]))?;
    assert!(book.automatic(2)?);
    Ok(())
}

#[test]
fn closed_room_pages_are_durable_and_archiving_a_seat_preserves_the_room() -> Result<()> {
    use togle_session::teams::{Channel, Goal, Member, Stage, Team};
    let mut desk = Desk::new();
    let team = Team {
        id: "crew".into(),
        revision: 0,
        name: "Crew".into(),
        members: (1..=3)
            .map(|id| Member {
                session: id,
                role: "Test".into(),
                prompt: "Check".into(),
                level: (id - 1) as u8,
                ..Default::default()
            })
            .collect(),
    };
    desk.book.save_team(team, &[])?;
    let roster = desk.book.teams()?[0].clone();
    desk.book
        .start_direct(&roster, "stale".into(), "Try again")?;
    desk.book.discard_unassigned()?;
    assert!(desk.book.goals()?.is_empty());
    desk.book
        .start_direct(&roster, "stale".into(), "After restart")?;
    let mut desk = desk.restarted();
    assert!(desk.book.goals()?.is_empty());
    let mut rights = desk.book.rights()?.clone();
    let post = |i| Goal {
        sent_at: None,
        channel: Channel::Room,
        id: format!("post-{i}"),
        team: "crew".into(),
        revision: 1,
        text: format!("Private test message {i}"),
        stage: Stage::Pending,
        summary: None,
        activity: vec![],
    };
    for i in 0..530 {
        let mut g = post(i);
        if !matches!(i, 10 | 21 | 233) {
            g.stage = Stage::Finished;
            g.summary = Some(format!("Result {i}"));
        }
        rights.goals.push(g);
    }
    desk.book.keep_rights(rights)?;
    let page = desk.book.rights()?.pages[&32].clone();
    let path = Record::new(desk.root.path(), Kind::TeamHistory, &page).path();
    let bytes = std::fs::read(&path)?;
    assert!(!String::from_utf8_lossy(&bytes).contains("Private test message"));
    desk.book.forget(&[3].into_iter().collect())?;
    let mut desk = desk.restarted();
    assert_eq!(desk.book.teams()?[0].members.len(), 3);
    assert_eq!(desk.book.goals()?.len(), 530);
    for (i, g) in desk.book.goals()?.iter().enumerate() {
        assert_eq!(g.id, format!("post-{i}"));
    }
    assert!(!desk.book.start_goal(post(32))?);
    assert!(desk.book.start_goal(post(530))?);
    desk.book
        .transition(&["post-10".into()], Stage::Cancelled)?;
    let mut desk = desk.restarted();
    assert_eq!(desk.book.goals()?[10].stage, Stage::Cancelled);
    assert_eq!(desk.book.goals()?[32].summary.as_deref(), Some("Result 32"));
    assert_eq!(desk.book.goals()?.len(), 531);
    // A damaged sealed page must never be taken for an empty room.
    std::fs::write(&path, b"incomplete test page")?;
    let mut desk = desk.restarted();
    assert!(desk.book.start_goal(post(32)).is_err());
    std::fs::write(path, bytes)?;
    assert!(!desk.book.start_goal(post(32))?);
    Ok(())
}

#[test]
fn automatic_pickup_is_one_durable_body_claim_for_both_senders() -> Result<()> {
    let mut desk = Desk::new();
    let book = &mut desk.book;
    let mut ids = BTreeSet::new();
    for i in [1, 2] {
        let mut mail = letter(i, i, 3, "Read", 0);
        mail.receipt = Receipt::Waiting;
        ids.insert(mail.id.clone());
        book.add_for_tool(mail, "one", Wake::Quiet)?;
    }
    assert!(book.automatic(3)?);
    assert!(book.signal_batch(4, &ids).is_err());
    book.signal_batch(3, &ids)?;
    book.unwritten_batch(3, &ids)?;
    book.signal_batch(3, &ids)?;
    let keys: Vec<_> = ids.iter().map(|id| format!("m:{id}")).collect();
    book.reserve_reminders(&keys, &[], 10)?;
    *book = Book::new(&book.root);
    assert!(!book.reminder_due(&keys[0], 60_009)?);
    assert!(book.reminder_due(&keys[0], 60_010)?);
    let not_sent = book.reserve_reminders(&[], &keys, 60_010)?;
    assert!(!book.reminder_due(&keys[0], 60_011)?);
    book.return_reminders(not_sent)?;
    book.reserve_reminders(&[], &keys, 60_010)?;
    assert!(!book.reminder_due(&keys[0], 240_009)?);
    assert!(book.reminder_due(&keys[0], 240_010)?);
    book.reserve_reminders(&[], &keys, 240_010)?;
    *book = Book::new(&book.root);
    assert!(!book.reminder_due(&keys[0], u64::MAX)?);
    assert!(book.reminders_spent(&keys[1]));
    assert!(book.reserve_reminders(&[], &keys, 1_000_000).is_err());
    assert!(book.automatic(3)?);
    assert!(book.signal_batch(3, &ids).is_err());
    assert!(
        book.open()?
            .iter()
            .all(|k| k.signalled && !k.offered && k.letter.receipt == Receipt::Waiting)
    );
    book.offer(3, &ids)?;
    assert!(book.unwritten_batch(3, &ids).is_err());
    book.set_automatic(3, false)?;
    assert!(!book.automatic(3)?);
    assert!(book.signal_batch(3, &ids).is_err());
    Ok(())
}

#[test]
fn reply_metadata_is_bounded_private_and_removed_with_its_endpoints() -> Result<()> {
    let mut desk = Desk::new();
    let book = &mut desk.book;
    book.join("laptop", 37)?;
    for id in 0..6 {
        let mut row = letter(id, 5, 6, "PRIVATE MESSAGE BODY", 0);
        row.receipt = match id {
            1 => Receipt::Unknown,
            2 => Receipt::Withdrawn,
            3 => Receipt::Refused {
                text: "Denied".into(),
            },
            _ => Receipt::Received,
        };
        if id == 1 {
            row.from = party(Some("laptop"), 5);
        }
        row.only_receipt = id == 4;
        if id == 5 {
            row.from = party(Some("unpaired"), 5);
        }
        book.add(row, &format!("original-{id}"))?;
    }
    book.unrelated_deliveries()?;
    let id = |n: u64| format!("m-{n:016x}");
    assert!(book.visible(6, LETTERS)?.is_empty());
    assert!(!serde_json::to_string(book.all()?)?.contains("PRIVATE MESSAGE BODY"));
    assert_eq!(book.old_route(&id(0))?.unwrap().own, "original-0");
    assert_eq!(book.old_route(&id(1))?.unwrap().membership, Some(37));
    for n in 2..6 {
        assert!(book.old_route(&id(n))?.is_none());
    }
    book.leave("laptop")?;
    book.join("laptop", 38)?;
    assert!(book.old_route(&id(1))?.is_none());
    book.forget(&[6].into_iter().collect())?;
    let mut desk = desk.restarted();
    assert!(desk.book.old_route(&id(0))?.is_none());
    Ok(())
}

#[test]
fn reply_routes_have_per_direction_and_total_limits() {
    let mut all = Letters::default();
    let mut row = Kept {
        letter: letter(1, 1, 2, "Test", 0),
        own: "one".into(),
        wake: Wake::Legacy,
        change: 1,
        left: false,
        mailbox_only: false,
        signalled: false,
        offered: false,
        ready: false,
        membership: None,
        origin: None,
        no_answer: None,
    };
    row.letter.receipt = Receipt::Received;
    all.remember_reply(&row);
    row.letter.to.key.session = 3;
    for n in 0..REPLY_ROUTES + 1 {
        row.letter.id = format!("m-{:016x}", 2 + n);
        all.remember_reply(&row);
    }
    assert_eq!(all.routes.len(), 1 + PER_DIRECTION);
    assert_eq!(all.routes[0].to.key.session, 2);
    // The oldest route would normally go first under either limit. It must
    // survive until the outstanding answer no longer needs its correlation.
    let parent = all.routes[0].id.clone();
    let mut answer = row.clone();
    answer.letter = letter(9_999, 2, 1, "Still waiting", 0);
    answer.letter.answers = Some(parent.clone());
    answer.letter.receipt = Receipt::Waiting;
    all.letters.push_back(answer);
    row.letter.to.key.session = 2;
    for n in 0..PER_DIRECTION + 1 {
        row.letter.id = format!("m-{:016x}", 2_000 + n);
        all.remember_reply(&row);
    }
    assert_eq!(all.routes.len(), 2 * PER_DIRECTION);
    assert_eq!(all.routes[0].id, parent);
    for n in 0..REPLY_ROUTES + 1 {
        row.letter.id = format!("m-{:016x}", 5_000 + n);
        row.letter.to.key.session = 5_000 + n as u64;
        all.remember_reply(&row);
    }
    assert_eq!(all.routes.len(), REPLY_ROUTES);
    assert_eq!(all.routes[0].id, parent);
    all.letters[0].letter.receipt = Receipt::Received;
    row.letter.id = "m-0000000000010000".into();
    all.remember_reply(&row);
    assert_eq!(all.routes.len(), REPLY_ROUTES);
    assert!(!all.routes.iter().any(|route| route.id == parent));
}

fn party(host: Option<&str>, session: u64) -> Party {
    Party {
        key: Key {
            host: host.map(str::to_owned),
            session,
        },
        title: format!("Session {session}"),
        provider: Provider::Codex,
        computer: host.unwrap_or("Studio PC").into(),
    }
}

fn letter(id: u64, from: u64, to: u64, text: &str, at: u64) -> Letter {
    let id = format!("m-{id:016x}");
    Letter {
        id,
        from: party(None, from),
        to: party(None, to),
        text: text.into(),
        at,
        answers: None,
        step: 1,
        since: 0,
        only_receipt: false,
        receipt: Receipt::Sending,
    }
}

struct Desk {
    root: tempfile::TempDir,
    book: Book,
}

impl Desk {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let book = Book::new(root.path());
        Self { root, book }
    }

    /// The host starts again and reads what it kept.
    fn restarted(self) -> Self {
        let book = Book::new(self.root.path());
        Self { book, ..self }
    }

    fn sends(&mut self, id: u64, from: u64, to: u64, at: u64) {
        let letter = letter(id, from, to, "Go on", at);
        self.book.add(letter, &format!("own-{id}")).unwrap();
    }

    fn right(&mut self, from: u64, to: u64) -> Option<Right> {
        self.book.right(&Key::here(from), &Key::here(to)).unwrap()
    }

    fn receipt(&mut self, id: u64) -> Receipt {
        let id = format!("m-{id:016x}");
        self.book
            .letter(&id)
            .unwrap()
            .unwrap()
            .letter
            .receipt
            .clone()
    }
}

#[test]
fn an_older_review_survives_a_full_page_only_for_its_sender() {
    let mut desk = Desk::new();
    let mut waiting = letter(1, 7, 9, "Read this first", 12);
    waiting.receipt = Receipt::Held { why: Hold::Review };
    let id = waiting.id.clone();
    desk.book.add(waiting, "old-review").unwrap();
    desk.sends(2, 7, 9, 13);
    desk.sends(3, 9, 7, 14);
    desk.sends(4, 20, 21, 15);
    let page = desk.book.visible(7, 2).unwrap();
    assert_eq!(page.len(), 3);
    assert_eq!(page.last().unwrap().id, id);
    assert_eq!(desk.book.visible(9, 2).unwrap().len(), 2);
    assert_eq!(desk.book.visible(9, 40).unwrap().len(), 2);
    assert!(desk.book.visible(8, 2).unwrap().is_empty());
    desk.book.settle(&id, Receipt::Withdrawn).unwrap();
    assert_eq!(desk.book.visible(7, 2).unwrap().len(), 2);
}

#[test]
fn a_busy_history_keeps_unresolved_messages_for_their_own_sessions() {
    let mut desk = Desk::new();
    for (id, receipt) in [
        (1, Receipt::Waiting),
        (2, Receipt::Sending),
        (3, Receipt::Unknown),
        (4, Receipt::Received),
        (5, Receipt::Withdrawn),
        (6, Receipt::Received),
    ] {
        let (from, to) = if id % 2 == 0 { (9, 7) } else { (7, 9) };
        let mut row = letter(id, from, to, &format!("Request {id}"), id);
        row.receipt = receipt;
        desk.book.add(row, &format!("own-{id}")).unwrap();
    }
    // A session on another computer can have the same number as one here.
    let mut abroad = letter(7, 7, 10, "For another session", 7);
    abroad.from = party(Some("laptop"), 7);
    desk.book.add_to_inbox(abroad, "").unwrap();
    let mut desk = desk.restarted();
    for session in [7, 9] {
        let rows = desk.book.visible(session, 1).unwrap();
        let texts: Vec<_> = rows.iter().map(|row| row.text.as_str()).collect();
        assert_eq!(texts, ["Request 6", "Request 3", "Request 2", "Request 1"]);
    }
    assert_eq!(desk.book.visible(10, 0).unwrap().len(), 1);
    assert!(desk.book.visible(11, 40).unwrap().is_empty());
}

#[test]
fn a_right_holds_one_way_between_two_sessions_until_it_is_taken_back() {
    let mut desk = Desk::new();
    assert_eq!(desk.right(1, 2), None, "Nothing is allowed at first.");
    let allow = |desk: &mut Desk, right| {
        desk.book
            .allow(party(None, 1), party(None, 2), right)
            .unwrap();
    };
    allow(&mut desk, Right::Read);
    assert_eq!(desk.right(1, 2), Some(Right::Read));
    assert_eq!(desk.right(2, 1), None, "The other way is another right.");
    assert_eq!(desk.right(1, 3), None);
    allow(&mut desk, Right::Send);
    let mut desk = desk.restarted();
    assert_eq!(desk.right(1, 2), Some(Right::Send));
    assert_eq!(desk.book.grants().unwrap().len(), 1);
    let (from, to) = (Key::here(1), Key::here(2));
    desk.book.end(&from, &to).unwrap();
    assert_eq!(desk.restarted().right(1, 2), None);
}

#[test]
fn a_session_of_another_computer_is_not_the_one_with_the_same_number_here() {
    let mut desk = Desk::new();
    desk.book
        .allow(party(Some("vega"), 1), party(None, 2), Right::Send)
        .unwrap();
    assert_eq!(desk.right(1, 2), None);
    let far = party(Some("vega"), 1).key;
    assert_eq!(
        desk.book.right(&far, &Key::here(2)).unwrap(),
        Some(Right::Send)
    );
    let own = desk.book.allow(party(None, 2), party(None, 2), Right::Read);
    assert!(own.is_err(), "No session works with itself.");
}

#[test]
fn a_deleted_session_leaves_no_right_behind() {
    let mut desk = Desk::new();
    for (from, to) in [(1, 2), (2, 1), (1, 3)] {
        desk.book
            .allow(party(None, from), party(None, to), Right::Read)
            .unwrap();
    }
    desk.book.forget(&BTreeSet::from([2])).unwrap();
    assert_eq!(desk.right(1, 2), None);
    assert_eq!(desk.right(2, 1), None);
    assert_eq!(desk.right(1, 3), Some(Right::Read));
}

#[test]
fn one_session_can_share_progress_with_more_than_twenty_four_others() {
    let mut desk = Desk::new();
    for to in 1..=36 {
        desk.book
            .allow(party(None, 100), party(None, to), Right::Read)
            .unwrap();
    }
    let mut desk = desk.restarted();
    assert_eq!(desk.book.grants().unwrap().len(), 36);
    assert_eq!(desk.right(100, 36), Some(Right::Read));
    assert_eq!(desk.right(36, 100), None);
}

#[test]
fn a_paired_computer_uses_up_only_its_own_share() {
    let mut desk = Desk::new();
    let allow = |desk: &mut Desk, host: Option<&str>, from: u64, right| {
        desk.book.allow(party(host, from), party(None, 1), right)
    };
    let fill = |desk: &mut Desk, host: &str| {
        (1..=1_000)
            .take_while(|from| allow(desk, Some(host), *from, Right::Send).is_ok())
            .count()
    };
    assert_eq!(fill(&mut desk, "laptop"), COMPUTER);
    let full = allow(&mut desk, Some("laptop"), 1_001, Right::Read);
    assert!(full.unwrap_err().to_string().contains("up to 64"));
    // The other computers and the sessions here have theirs.
    assert_eq!(fill(&mut desk, "vega"), COMPUTER);
    assert!(allow(&mut desk, None, 2, Right::Send).is_ok());
    // A right that is there can get lower.
    assert!(allow(&mut desk, Some("laptop"), 1, Right::Read).is_ok());
    for host in ["a", "b", "c", "d", "e"] {
        fill(&mut desk, host);
    }
    let theirs = |desk: &mut Desk| {
        let grants = desk.book.grants().unwrap().iter();
        grants.filter(|grant| grant.from.key.host.is_some()).count()
    };
    assert_eq!(theirs(&mut desk), THEIRS);
    assert!(allow(&mut desk, None, 3, Right::Send).is_ok());
    // An end makes room again.
    let from = party(Some("laptop"), 5).key;
    desk.book.end(&from, &Key::here(1)).unwrap();
    let mut desk = desk.restarted();
    assert!(allow(&mut desk, Some("laptop"), 1_001, Right::Read).is_ok());
}

#[test]
fn an_id_sends_once_also_after_a_restart() {
    let mut desk = Desk::new();
    let to = Key::here(2);
    let check = |desk: &mut Desk, own: &str, to: &Key, text: &str| {
        desk.book.earlier(1, own, Some(to), None, text).unwrap()
    };
    assert_eq!(check(&mut desk, "own-1", &to, "Go on"), Earlier::New);
    desk.sends(1, 1, 2, 1_000);
    let mut desk = desk.restarted();
    let Earlier::Same(kept) = check(&mut desk, "own-1", &to, "Go on") else {
        panic!("The host knows the message.")
    };
    assert_eq!(kept.letter.receipt, Receipt::Sending);
    assert_eq!(check(&mut desk, "own-1", &to, "Stop"), Earlier::Other);
    let other = Key::here(3);
    assert_eq!(check(&mut desk, "own-1", &other, "Go on"), Earlier::Other);
    // Every session has ids of its own.
    let own = desk.book.earlier(5, "own-1", Some(&to), None, "Go on");
    assert_eq!(own.unwrap(), Earlier::New);
}

#[test]
fn an_id_stays_used_when_its_message_is_gone() {
    let mut desk = Desk::new();
    for id in 0..=LETTERS as u64 {
        desk.sends(id, 1, 2, id);
        let id = format!("m-{id:016x}");
        desk.book.settle(&id, Receipt::Received).unwrap();
    }
    assert_eq!(desk.book.letters().unwrap().len(), LETTERS);
    let mut desk = desk.restarted();
    let first = desk
        .book
        .earlier(1, "own-0", Some(&Key::here(2)), None, "Go on");
    assert_eq!(first.unwrap(), Earlier::Other);
}

#[test]
fn a_message_that_waits_outlives_the_ones_that_are_settled() {
    let mut desk = Desk::new();
    desk.sends(0, 1, 2, 0);
    for id in 1..=LETTERS as u64 {
        desk.sends(id, 1, 3, id);
        let id = format!("m-{id:016x}");
        desk.book.settle(&id, Receipt::Received).unwrap();
    }
    assert_eq!(desk.receipt(0), Receipt::Sending);
}

#[test]
fn trimming_history_preserves_pending_replies_and_remembers_paired_ids() {
    let mut desk = Desk::new();
    let mut kept = desk.book.all().unwrap().clone();
    for id in 0..LETTERS as u64 {
        let mut row = letter(id, 1, 2, "Question", id);
        if id == 0 {
            row.receipt = Receipt::Received;
        }
        if id == 1 {
            row.answers = Some("m-0000000000000000".into());
        }
        kept.letters.push_back(Kept {
            letter: row,
            own: format!("own-{id}"),
            change: id,
            left: false,
            mailbox_only: false,
            signalled: false,
            offered: false,
            ready: false,
            wake: Wake::Legacy,
            membership: None,
            origin: None,
            no_answer: None,
        });
        kept.change = id;
    }
    desk.book.letters = Some(kept);
    let next = letter(999, 1, 2, "One more", 999);
    assert!(desk.book.add(next.clone(), "next").is_err());
    assert_eq!(desk.receipt(0), Receipt::Received);
    assert_eq!(desk.receipt(1), Receipt::Sending);

    let incoming = "m-0000000000000002";
    desk.book
        .edit(incoming, |kept| {
            kept.letter.from = party(Some("laptop"), 1);
            kept.letter.receipt = Receipt::Received;
        })
        .unwrap();
    desk.book.add(next, "next").unwrap();
    let mut again = desk.restarted();
    assert_eq!(again.receipt(0), Receipt::Received);
    assert_eq!(again.receipt(1), Receipt::Sending);
    assert!(again.book.letter(incoming).unwrap().is_none());
    assert!(again.book.received_before(incoming).unwrap());
}

#[cfg(feature = "reach-setup")]
#[test]
fn expired_legacy_dedup_history_never_proves_absence() {
    let mut desk = Desk::new();
    let id = "m-0000000000000001";
    let mut all = desk.book.all().unwrap().clone();
    all.complete_ids = None;
    all.used = (0..OLD_WINDOW)
        .map(|n| format!("m-{:016x}", n + 2))
        .collect();
    desk.book.keep_letters(all).unwrap();
    let mut desk = desk.restarted();
    assert!(!desk.book.definitely_absent(id).unwrap());
    assert!(!desk.book.definitely_absent("m-0000000000000002").unwrap());
}

#[test]
fn old_mail_is_read_but_older_hosts_cannot_replay_an_offer() -> Result<()> {
    let mut desk = Desk::new();
    desk.sends(1, 1, 2, 0);
    let mut legacy = serde_json::to_value(desk.book.all()?)?;
    legacy["format"] = 1.into();
    legacy["letters"][0]["wake"] = "follows".into();
    legacy["letters"][0]
        .as_object_mut()
        .unwrap()
        .remove("ready");
    Record::new(desk.book.root(), Kind::Letters, "").write(&legacy)?;
    let mut desk = desk.restarted();
    let id = "m-0000000000000001";
    assert_eq!(desk.book.letter(id)?.unwrap().wake, Wake::Quiet);
    desk.book.offer(2, &BTreeSet::from([id.to_owned()]))?;
    let mut desk = desk.restarted();
    assert_eq!(desk.book.all()?.format, 2);
    let kept = desk.book.letter(id)?.unwrap();
    assert!(kept.offered && !kept.ready && kept.letter.receipt == Receipt::Waiting);
    Ok(())
}

#[test]
fn a_receipt_settles_once() {
    let mut desk = Desk::new();
    desk.sends(1, 1, 2, 0);
    let id = "m-0000000000000001";
    let first = desk.book.change().unwrap();
    assert!(desk.book.settle(id, Receipt::Waiting).unwrap());
    assert!(!desk.book.settle(id, Receipt::Waiting).unwrap());
    assert!(desk.book.settle(id, Receipt::Withdrawn).unwrap());
    assert!(!desk.book.settle(id, Receipt::Received).unwrap());
    assert_eq!(desk.receipt(1), Receipt::Withdrawn);
    assert_eq!(desk.book.change().unwrap(), first + 2);
    assert!(
        !desk
            .book
            .settle("m-ffffffffffffffff", Receipt::Received)
            .unwrap()
    );
}

#[test]
fn a_fast_exchange_continues_across_a_restart_and_keeps_wire_sequence_numbers() {
    let mut desk = Desk::new();
    for id in 0..88 {
        let (from, to) = if id % 2 == 0 { (1, 2) } else { (2, 1) };
        let mut next = letter(id, from, to, "Check this", 1_000 + id);
        (next.step, next.since) = desk.book.next_step(&next.from.key, &next.to.key).unwrap();
        assert_eq!(u64::from(next.step), id / 2 + 1);
        assert!(!desk.book.full(&next.to.key).unwrap());
        next.receipt = Receipt::Received;
        desk.book.add(next, &format!("own-{id}")).unwrap();
        if id == 20 {
            desk = desk.restarted();
        }
    }
    assert_eq!(desk.book.held(1).unwrap(), 0);
    assert_eq!(desk.book.held(2).unwrap(), 0);
    assert!(desk.book.open().unwrap().is_empty());
    desk.book.person(1, 5_000).unwrap();
    for (from, to) in [(1, 2), (2, 1)] {
        let step = desk.book.next_step(&Key::here(from), &Key::here(to));
        assert_eq!(step.unwrap(), (1, 5_000));
    }
}

#[test]
fn an_old_hold_is_visible_and_only_released_once_after_an_upgrade() {
    let mut desk = Desk::new();
    for (id, why) in [(1, Hold::Chain), (2, Hold::Rate), (3, Hold::Review)] {
        let mut held = letter(id, 1, 2, "Read this first", 100 + id);
        held.receipt = Receipt::Held { why };
        desk.book.add(held, &format!("saved-{id}")).unwrap();
    }
    let mut desk = desk.restarted();
    assert_eq!(desk.book.held(1).unwrap(), 3);
    assert_eq!(desk.book.visible(1, 0).unwrap().len(), 3);
    desk.sends(4, 1, 2, 200);
    assert_eq!(desk.receipt(4), Receipt::Sending);
    assert_eq!(desk.book.held(1).unwrap(), 3);
    for id in 1..=3 {
        let name = format!("m-{id:016x}");
        desk.book.confirm_arrival(&name).unwrap();
        assert!(matches!(desk.receipt(id), Receipt::Held { .. }));
        let kept = desk.book.let_go(&name, 500).unwrap().unwrap();
        assert_eq!(kept.letter.receipt, Receipt::Sending);
        assert_eq!(kept.letter.text, "Read this first");
        assert_eq!(desk.book.let_go(&name, 501).unwrap(), None);
        desk = desk.restarted();
        assert_eq!(desk.book.let_go(&name, 502).unwrap(), None);
    }
}

#[test]
fn several_senders_share_the_destination_queue_and_keep_a_slot_for_a_person() {
    let mut desk = Desk::new();
    let to = Key::here(2);
    assert_eq!(WAITING + 1, togle_session::PairedQueue::MOST);
    let mut receipt = letter(90, 1, 2, "Acknowledged", 0);
    receipt.only_receipt = true;
    desk.book.add(receipt, "ack").unwrap();
    for id in 0..WAITING as u64 {
        assert!(!desk.book.full(&to).unwrap());
        desk.sends(id, if id % 2 == 0 { 1 } else { 3 }, 2, id);
    }
    let mut desk = desk.restarted();
    assert!(desk.book.full(&to).unwrap());
    assert!(!desk.book.full(&Key::here(3)).unwrap());
    assert!(!desk.book.full(&party(Some("another"), 2).key).unwrap());
    let first = format!("m-{:016x}", 0);
    desk.book.settle(&first, Receipt::Waiting).unwrap();
    assert!(desk.book.full(&to).unwrap());
    desk.book.settle(&first, Receipt::Received).unwrap();
    assert!(!desk.book.full(&to).unwrap());
    desk.sends(100, 4, 2, 100);
    assert!(desk.book.full(&to).unwrap());
    assert_eq!(desk.receipt(1), Receipt::Sending);
}

#[test]
fn a_continuous_reply_chain_can_outgrow_the_retained_history() {
    let mut desk = Desk::new();
    let mut kept = desk.book.all().unwrap().clone();
    let mut parent = None;
    for id in 0..LETTERS as u64 {
        let (from, to) = if id % 2 == 0 { (1, 2) } else { (2, 1) };
        let mut row = letter(id, from, to, "Review", id);
        row.receipt = Receipt::Received;
        row.answers = parent.take();
        parent = Some(row.id.clone());
        kept.letters.push_back(Kept {
            letter: row,
            own: format!("own-{id}"),
            change: id,
            left: false,
            mailbox_only: false,
            signalled: false,
            offered: false,
            ready: false,
            wake: Wake::Legacy,
            membership: None,
            origin: None,
            no_answer: None,
        });
        kept.change = id;
    }
    desk.book.letters = Some(kept);
    let mut next = letter(999, 1, 2, "Continue", 999);
    next.answers = parent.clone();
    desk.book.add(next, "next").unwrap();
    let mut desk = desk.restarted();
    assert_eq!(desk.receipt(999), Receipt::Sending);
    assert!(
        desk.book
            .letter(parent.as_deref().unwrap())
            .unwrap()
            .is_some()
    );
    assert_eq!(desk.book.letters().unwrap().len(), LETTERS);
    assert_eq!(
        desk.book.earlier(1, "own-0", None, None, "Review").unwrap(),
        Earlier::Other
    );
}

#[test]
fn a_wake_is_saved_with_the_original_membership_and_never_changes_on_repairing() {
    let mut desk = Desk::new();
    desk.book.join("laptop", 9).unwrap();
    let states = [Wake::Queued, Wake::Prompted, Wake::Unconfirmed, Wake::Quiet];
    for (index, wake) in states.into_iter().enumerate() {
        let mut row = letter(index as u64, 1, 2, "Please review this", 11);
        row.receipt = Receipt::Waiting;
        if index % 2 == 0 {
            row.from = party(Some("laptop"), 1);
        } else {
            row.to = party(Some("laptop"), 2);
        }
        desk.book.add_for_tool(row, "", wake).unwrap();
    }
    desk.book.leave("laptop").unwrap();
    desk.book.join("laptop", 23).unwrap();
    let mut fresh = letter(90, 1, 2, "New request", 24);
    fresh.to = party(Some("laptop"), 2);
    desk.book.add(fresh, "fresh").unwrap();
    desk.sends(91, 1, 2, 25);
    let mut desk = desk.restarted();
    let kept = desk.book.letters().unwrap();
    assert_eq!(kept.len(), states.len() + 2);
    for (index, wake) in states.into_iter().enumerate() {
        assert_eq!(kept[index].wake, wake);
        assert_eq!(kept[index].membership, Some(9));
        assert_eq!(kept[index].letter.receipt, Receipt::Waiting);
    }
    assert_eq!(kept[4].membership, Some(23));
    assert_eq!(kept[5].membership, None);
    let mut old = serde_json::to_value(&kept[4]).unwrap();
    old.as_object_mut().unwrap().remove("wake");
    old.as_object_mut().unwrap().remove("membership");
    let old = serde_json::from_value::<Kept>(old).unwrap();
    assert_eq!(old.wake, Wake::Legacy);
    assert_eq!(old.membership, None);
}

#[test]
fn a_tool_only_message_keeps_its_route_across_restart_and_uses_no_terminal_slot() {
    let mut desk = Desk::new();
    for id in 1..=WAITING as u64 {
        let mut incoming = letter(id, 8, 2, "Read this in the mailbox", id);
        incoming.from = party(Some("laptop"), 8);
        incoming.receipt = Receipt::Waiting;
        desk.book.add_to_inbox(incoming, "").unwrap();
    }
    desk.sends(100, 1, 2, 100);
    let mut desk = desk.restarted();
    assert!(!desk.book.full(&Key::here(2)).unwrap());
    let open = desk.book.open().unwrap();
    assert_eq!(open.len(), WAITING + 1);
    assert!(open[..WAITING].iter().all(|row| row.mailbox_only));
    let old = serde_json::to_value(&open[WAITING]).unwrap();
    assert!(old.get("mailbox_only").is_none());
    assert!(!serde_json::from_value::<Kept>(old).unwrap().mailbox_only);
    let id = &open[0].letter.id;
    assert!(desk.book.settle(id, Receipt::Received).unwrap());
    let mut desk = desk.restarted();
    assert!(desk.book.letter(id).unwrap().unwrap().mailbox_only);
    assert!(
        !desk
            .book
            .open()
            .unwrap()
            .iter()
            .any(|row| &row.letter.id == id)
    );
}

#[test]
fn what_is_saved_shows_no_words() {
    let mut desk = Desk::new();
    desk.book
        .add(letter(1, 1, 2, "The plan for Friday", 0), "own-1")
        .unwrap();
    for file in std::fs::read_dir(desk.root.path()).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("Friday"));
    }
}
