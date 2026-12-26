use super::*;
use togle_session::Provider;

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

    /// Why the next message of a session waits for a person.
    fn limit(&mut self, from: u64, step: u32, at: u64) -> Option<Hold> {
        let next = letter(u64::MAX, from, 2, "Next", at);
        self.book.limit(&Letter { step, ..next }).unwrap()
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
    assert!(desk.book.visible(8, 2).unwrap().is_empty());
    desk.book.settle(&id, Receipt::Withdrawn).unwrap();
    assert_eq!(desk.book.visible(7, 2).unwrap().len(), 2);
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
fn one_session_has_a_limited_number_of_others() {
    let mut desk = Desk::new();
    for to in 0..PARTNERS as u64 {
        desk.book
            .allow(party(None, 100), party(None, to), Right::Read)
            .unwrap();
    }
    let more = |desk: &mut Desk, to| {
        desk.book
            .allow(party(None, 100), party(None, to), Right::Send)
    };
    assert!(more(&mut desk, 99).is_err());
    assert!(more(&mut desk, 3).is_ok(), "A change needs no room.");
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

/// One more message, as the host keeps it. The number says how many went before.
fn exchange(desk: &mut Desk, id: u64, from: u64, to: u64) -> Option<Hold> {
    let mut next = letter(id, from, to, "And this", id * RATE_TIME);
    (next.step, next.since) = desk.book.next_step(&next.from.key, &next.to.key).unwrap();
    let hold = desk.book.limit(&next).unwrap();
    next.receipt = hold.map_or(Receipt::Received, |why| Receipt::Held { why });
    desk.book.add(next, &format!("own-{id}")).unwrap();
    hold
}

#[test]
fn a_long_exchange_waits_for_a_person_and_goes_on_from_the_start() {
    let mut desk = Desk::new();
    let steps = u64::from(STEPS);
    for id in 0..steps {
        assert_eq!(exchange(&mut desk, 2 * id, 1, 2), None);
        assert_eq!(exchange(&mut desk, 2 * id + 1, 2, 1), None);
    }
    // It goes on after a restart, and the held ones do not count.
    let mut desk = desk.restarted();
    for id in [100, 101] {
        assert_eq!(exchange(&mut desk, id, 1, 2), Some(Hold::Chain));
    }
    assert_eq!(exchange(&mut desk, 102, 2, 1), Some(Hold::Chain));
    assert_eq!(exchange(&mut desk, 103, 1, 3), None, "Another pair.");
    // A person lets one go, and both may go on.
    let kept = desk.book.let_go(&format!("m-{:016x}", 100), 5).unwrap();
    let kept = kept.unwrap().letter;
    assert_eq!((kept.step, kept.receipt), (1, Receipt::Sending));
    assert_eq!(desk.book.let_go(&kept.id, 6).unwrap(), None, "Only once.");
    for id in 1..steps {
        assert_eq!(exchange(&mut desk, 200 + id, 1, 2), None);
    }
    assert_eq!(exchange(&mut desk, 220, 1, 2), Some(Hold::Chain));
    assert_eq!(exchange(&mut desk, 221, 2, 1), None);
}

#[test]
fn only_a_person_begins_an_exchange_again() {
    let mut desk = Desk::new();
    let next = |desk: &mut Desk, from: u64| {
        let next = desk.book.next_step(&Key::here(from), &Key::here(2));
        next.unwrap().0
    };
    let tire = |desk: &mut Desk, from: u64| {
        for id in 0..2 * u64::from(STEPS) {
            exchange(desk, from * 1_000 + id, from, 2);
        }
        assert!(next(desk, from) > STEPS);
    };
    tire(&mut desk, 1);
    tire(&mut desk, 3);
    // A person wrote to another session, then to one of the two.
    desk.book.person(9, 1).unwrap();
    desk.book.person(1, 2).unwrap();
    assert_eq!(next(&mut desk, 1), 1);
    assert!(next(&mut desk, 3) > STEPS);
    desk.book.person(2, 3).unwrap();
    assert_eq!(next(&mut desk, 3), 1);
    // A choice about the two is a new start too.
    tire(&mut desk, 4);
    let (one, two) = (Key::here(2), Key::here(4));
    desk.book.begin_again(&one, &two, 5).unwrap();
    assert_eq!(next(&mut desk, 4), 1);
}

/// One of two computers, with session 1 here or session 2 there.
struct Side {
    desk: Desk,
    own: u64,
    other: Party,
}

impl Side {
    fn new(own: u64, other: Party) -> Self {
        let desk = Desk::new();
        Self { desk, own, other }
    }

    /// Its session answers whatever comes. `None` when a person has to look.
    fn sends(&mut self, id: u64) -> Option<Letter> {
        let mut next = letter(id, self.own, 0, "And you?", id * RATE_TIME);
        next.to = self.other.clone();
        let book = &mut self.desk.book;
        (next.step, next.since) = book.next_step(&next.from.key, &next.to.key).unwrap();
        if let Some(why) = book.limit(&next).unwrap() {
            assert_eq!(why, Hold::Chain);
            return None;
        }
        next.receipt = Receipt::Received;
        book.add(next.clone(), &format!("own-{id}")).unwrap();
        Some(next)
    }

    fn takes(&mut self, mut letter: Letter) {
        letter.from = self.other.clone();
        letter.to = party(None, self.own);
        self.desk.book.add(letter, "").unwrap();
    }
}

/// How many messages two sessions write until a person has to look.
fn talk(sides: &mut [Side; 2], ids: &mut std::ops::RangeFrom<u64>) -> u32 {
    for sent in 0..100 {
        let [from, to] = sides;
        let Some(letter) = from.sends(ids.next().unwrap()) else {
            return sent;
        };
        to.takes(letter);
        sides.swap(0, 1);
    }
    panic!("They went on.");
}

/// Each computer counts for its own session. A person at one of them begins
/// the exchange again on both, and the two sessions alone never do.
#[test]
fn two_computers_stop_an_exchange_and_a_person_at_one_of_them_goes_on() {
    let mut sides = [
        Side::new(1, party(Some("laptop"), 2)),
        Side::new(2, party(Some("desktop"), 1)),
    ];
    let mut ids = 1..;
    assert_eq!(talk(&mut sides, &mut ids), 2 * STEPS);
    assert_eq!(talk(&mut sides, &mut ids), 0);
    // The one whose turn it is hears from its person.
    let own = sides[0].own;
    sides[0].desk.book.person(own, 70).unwrap();
    assert_eq!(talk(&mut sides, &mut ids), 2 * STEPS);
    // The other one does. Its next message says so.
    let own = sides[1].own;
    sides[1].desk.book.person(own, 80).unwrap();
    assert_eq!(talk(&mut sides, &mut ids), 0);
    sides.swap(0, 1);
    assert_eq!(talk(&mut sides, &mut ids), 2 * STEPS);
    // An old message that comes late begins nothing.
    let mut late = letter(9_000, 0, 0, "Late", 1);
    (late.step, late.since, late.receipt) = (1, 70, Receipt::Received);
    sides[0].takes(late.clone());
    sides[1].takes(late);
    assert_eq!(talk(&mut sides, &mut ids), 0);
}

#[test]
fn a_fast_sender_waits_for_a_person_or_for_the_time_to_pass() {
    let mut desk = Desk::new();
    let start = 100 * RATE_TIME;
    for id in 0..RATE as u64 {
        desk.sends(id, 1, 2, start + id);
    }
    let now = start + 1_000;
    assert_eq!(desk.limit(1, 1, now), Some(Hold::Rate));
    assert_eq!(
        desk.limit(3, 1, now),
        None,
        "Every session has its own count."
    );
    let later = start + RATE_TIME + 1_000;
    assert_eq!(desk.limit(1, 1, later), None);
    let mut held = letter(90, 1, 2, "One more", now);
    held.receipt = Receipt::Held { why: Hold::Rate };
    let id = held.id.clone();
    desk.book.add(held, "own-90").unwrap();
    desk.book.let_go(&id, now).unwrap().unwrap();
    let mut desk = desk.restarted();
    assert_eq!(desk.limit(1, 1, now + 1), None);
}

#[test]
fn unread_messages_to_one_session_are_limited() {
    let mut desk = Desk::new();
    let (from, to) = (Key::here(1), Key::here(2));
    for id in 0..WAITING as u64 {
        assert!(!desk.book.full(&from, &to).unwrap());
        desk.sends(id, 1, 2, id);
    }
    assert!(desk.book.full(&from, &to).unwrap());
    assert!(!desk.book.full(&from, &Key::here(3)).unwrap());
    let first = format!("m-{:016x}", 0);
    desk.book.settle(&first, Receipt::Received).unwrap();
    assert!(!desk.book.full(&from, &to).unwrap());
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
