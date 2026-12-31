//! Two hosts, each with its own data and its own agents. Every request goes
//! from one to the other in the words that travel, and the test decides which
//! of them arrive.
use super::{
    super::{
        super::tests::{Desk, rehearse_with},
        NOT_SENT, WAKE, name,
        tests::{
            check_when_waiting, everything, gone, log, mail, no, queues_go_on, receipt, reply,
            seen, send, tool, unsaved,
        },
        wire::Wire,
    },
    *,
};
use crate::{
    geni::team::Linked,
    reach_setup::{
        Permission,
        standing::fixture::{self, Group},
    },
    server::Host,
    workspace::Workspace,
};
use std::{fs, path::Path, process::Command, sync::OnceLock, thread};
use togle_session::{
    Action, ManageDevices,
    collab::{Call, FULL, Request, Response, UNKNOWN_MESSAGE, WAITING},
    team::Settings,
};

const TEST: &str = "server::geni_sessions::partners::far::tests::workspace_mail_and_private_progress_on_two_computers";

/// Each computer has a group with the other one in it, and an id for it.
static STUDIO: OnceLock<String> = OnceLock::new();
static LAPTOP: OnceLock<String> = OnceLock::new();

/// The computer `here`, as the other one knows it.
fn studio() -> &'static str {
    STUDIO.get().unwrap()
}

/// The computer `there`, as this one knows it.
fn laptop() -> &'static str {
    LAPTOP.get().unwrap()
}

/// The services of a made-up group and the folder that both computers share.
fn surroundings(child: &mut Command, root: &Path) {
    let shared = root.join("storefront");
    fs::create_dir(&shared).unwrap();
    fixture::surroundings(child, &shared);
}

#[test]
fn rejoining_locally_cannot_rebind_an_unsent_outbox() -> Result<()> {
    let test = "server::geni_sessions::partners::far::tests::rejoining_locally_cannot_rebind_an_unsent_outbox";
    rehearse_with(test, surroundings, |root| {
        crate::cli::tools::offer(root, Path::new("togle-paired-mail-test"))?;
        let mut pair = Pair::new(root)?;
        let one = Pair::agent(&mut pair.here);
        let two = Pair::agent(&mut pair.there);
        assert_eq!(pair.list(one), (1, Vec::new()));
        let stale = gone(pair.send(one, two, "Keep this text", "old-outbox"));
        let book = &mut pair.here.host.leading.partners.book;
        let enrollment = book.joined(laptop())?.unwrap();
        assert!(book.letter(&stale.message)?.unwrap().ready);
        // Simulate the durable outbox belonging to another local enrollment.
        // The destination ID and its membership stay exactly the same.
        book.edit(&stale.message, |k| {
            k.origin = Some("old-local-enrollment".into())
        })?;
        book.join_from(laptop(), enrollment, "old-local-enrollment")?;
        *book = crate::geni::collab::Book::new(book.root());
        pair.here.host.tick_partners();
        let row = pair
            .here
            .host
            .leading
            .partners
            .book
            .letter(&stale.message)?
            .unwrap();
        assert_eq!(row.letter.text, "Keep this text");
        assert_eq!(row.letter.receipt, Receipt::Withdrawn);
        assert_eq!(pair.list(one), (1, Vec::new()));
        let fresh = gone(pair.send(one, two, "After pairing", "new-outbox"));
        pair.until("fresh delivery", |pair| {
            pair.hurry();
            receipt(&mut pair.here, one, &fresh.message) == Receipt::Waiting
        });
        let picked = mail(&mut pair.there, two).1;
        assert!(picked.iter().any(|row| row.message == fresh.message));
        assert!(!picked.iter().any(|row| row.message == stale.message));
        fs::write(root.join("completed"), b"")?;
        Ok(())
    })
}

#[test]
fn a_paired_answer_survives_both_histories_but_not_a_new_pairing() -> Result<()> {
    let test = "server::geni_sessions::partners::far::tests::a_paired_answer_survives_both_histories_but_not_a_new_pairing";
    rehearse_with(test, surroundings, |root| {
        crate::cli::tools::offer(root, Path::new("togle-paired-mail-test"))?;
        let mut pair = Pair::new(root)?;
        let one = Pair::agent(&mut pair.here);
        let two = Pair::agent(&mut pair.there);
        pair.visitor.terminal = false;
        pair.visitor.folder = None;
        assert_eq!(pair.list(one), (1, Vec::new()));
        let sent = gone(pair.send(one, two, "Review once", "quiet-pair"));
        let known = gone(pair.send(one, two, "Also check this", "known"));
        pair.until("the waiting mailbox", |pair| {
            pair.hurry();
            receipt(&mut pair.here, one, &sent.message) == Receipt::Waiting
                && receipt(&mut pair.here, one, &known.message) == Receipt::Waiting
        });
        let picked = mail(&mut pair.there, two).1;
        for request in [&sent.message, &known.message] {
            assert!(picked.iter().any(|row| row.message == *request && row.new));
        }
        // A legacy native delivery can lose the receipt despite the agent
        // actually receiving the message ID. An answer proves it arrived.
        let book = &mut pair.there.host.leading.partners.book;
        book.edit(&sent.message, |kept| kept.letter.receipt = Receipt::Unknown)?;
        book.unrelated_deliveries()?;
        assert!(!book.old_route(&sent.message)?.unwrap().received);
        // Even the first delivery receipt now comes from the compact record.
        pair.until("the delayed receipt", |pair| {
            pair.hurry();
            receipt(&mut pair.here, one, &sent.message) == Receipt::Unknown
                && receipt(&mut pair.here, one, &known.message) == Receipt::Received
        });
        pair.here
            .host
            .leading
            .partners
            .book
            .unrelated_deliveries()?;
        let answer = gone(reply(
            &mut pair.there,
            two,
            &sent.message,
            "Checked once",
            "answer",
        ));
        assert!(
            pair.there
                .host
                .leading
                .partners
                .book
                .old_route(&sent.message)?
                .unwrap()
                .received
        );
        let original = pair
            .there
            .host
            .leading
            .partners
            .book
            .letter(&answer.message)?
            .unwrap()
            .letter
            .clone();
        for (device, from, to) in [
            ("other", two, one),
            (laptop(), two + 1, one),
            (laptop(), two, one + 1),
        ] {
            let mut forged = original.clone();
            forged.id = new_id()?;
            forged.from.key.session = from;
            forged.to.key.session = to;
            assert_eq!(
                pair.here.host.take_answer(device, forged, None)?,
                Receipt::Refused {
                    text: UNKNOWN_MESSAGE.into()
                }
            );
        }
        assert!(
            !pair
                .here
                .host
                .leading
                .partners
                .book
                .old_route(&sent.message)?
                .unwrap()
                .received
        );
        pair.until("the answer via the original computer's poll", |pair| {
            pair.hurry();
            mail(&mut pair.here, one).1.iter().any(|row| {
                row.new
                    && row.message == answer.message
                    && row.answers.as_deref() == Some("quiet-pair")
            })
        });
        assert!(
            pair.here
                .host
                .leading
                .partners
                .book
                .old_route(&sent.message)?
                .unwrap()
                .received
        );
        assert!(!everything(&mut pair.here, one).contains("Checked once"));
        let book = &mut pair.there.host.leading.partners.book;
        let enrollment = book.joined(studio())?.unwrap();
        book.join(studio(), enrollment + 1)?;
        assert_eq!(
            no(reply(&mut pair.there, two, &sent.message, "Stale", "stale")),
            UNKNOWN_MESSAGE
        );
        fs::write(root.join("completed"), b"")?;
        Ok(())
    })
}

#[test]
fn workspace_mail_and_private_progress_on_two_computers() -> Result<()> {
    rehearse_with(TEST, surroundings, |root| {
        crate::cli::tools::offer(root, Path::new("togle-paired-mail-test"))?;
        let mut pair = Pair::new(root)?;
        let (one, two) = the_other_computer_has_the_last_word(&mut pair);
        server_mail_never_opens_the_desktop(root, &mut pair, one)?;
        a_lost_frame_never_doubles_a_message(&mut pair, one, two);
        an_answer_comes_back_once(&mut pair, one, two);
        another_computer_learns_and_changes_nothing(&mut pair, one, two);
        agent_mail_works_without_terminal_input(&mut pair, one, two);
        progress_visibility_ends_on_either_side(&mut pair, one, two);
        a_computer_that_may_not_write_takes_its_words_along(&mut pair, one, two);
        nothing_goes_in_after_the_last_check(&mut pair, one, two);
        nothing_of_a_removed_computer_remains(&mut pair, one, two);
        a_computer_that_is_paired_again_begins_anew(&mut pair, one, two);
        requests_are_paced_and_small(&mut pair, one, two);
        an_older_computer_refuses(&mut pair, one, two);
        made_up_sessions_leave_room_for_the_others(&mut pair, two);
        fs::write(root.join("completed"), b"")?;
        Ok(())
    })
}

/// A registered server can initiate mail, even without a shared folder.
/// Only ordinary desktop agents appear. No PTY, history or phone routing.
fn server_mail_never_opens_the_desktop(root: &Path, pair: &mut Pair, one: u64) -> Result<()> {
    let data = root.join("agent-mail");
    fs::create_dir(&data)?;
    let mut desk = pair
        .here
        .beside(Host::new(Workspace::open(&data)?, data.clone())?);
    let account = Group::of_server(&data)?;
    account.pair()?;
    let to = Pair::agent(&mut desk);
    let letter = Letter {
        id: new_id()?,
        from: pair.here.host.own_party(one)?,
        to: desk.host.own_party(to)?,
        text: "Run the release checks".into(),
        at: now_millis(),
        answers: None,
        step: 1,
        since: now_millis(),
        only_receipt: false,
        receipt: Receipt::Sending,
    };
    account.connected(|visitor| -> Result<()> {
        let mut ask = |op: Ask, phone: Option<peer::Viewer>| {
            let request = peer::Request {
                binding: "e".repeat(64),
                phone,
                query: peer::Query::Partners { ask: Box::new(op) },
            };
            desk.host.partner_request_from_device(
                None,
                visitor,
                peer::Fresh {
                    id: "000000000000000000000012",
                    at: visitor.now,
                    request,
                },
            )
        };
        let list = Ask::Sessions { session: one };
        let peer::Report::Partners { says } = ask(list.clone(), None)? else {
            panic!("No list")
        };
        let FarSays::Sessions { sessions } = *says else {
            panic!("No directory")
        };
        assert!(
            sessions.iter().any(|row| row.party.key.session == to
                && !row.can_read_progress
                && row.mailbox_only)
        );
        assert!(
            ask(
                list,
                Some(peer::Viewer {
                    device: "phone".into(),
                    membership: 1
                })
            )
            .is_err()
        );
        assert!(
            ask(
                Ask::Progress {
                    session: one,
                    of: to,
                    cursor: None
                },
                None
            )
            .is_err()
        );
        assert!(
            ask(
                Ask::Allow {
                    from: letter.from.clone(),
                    to,
                    right: Some(Right::Read)
                },
                None
            )
            .is_err()
        );
        let peer::Report::Partners { says } = ask(
            Ask::Deliver {
                letter: Box::new(letter.clone()),
            },
            None,
        )?
        else {
            panic!("No receipt")
        };
        assert_eq!(
            *says,
            FarSays::Receipt {
                receipt: Receipt::Waiting
            }
        );
        Ok(())
    })??;
    assert_eq!(queued(&desk, to), 0);
    assert!(!everything(&mut desk, to).contains(&letter.text));
    assert!(
        mail(&mut desk, to)
            .1
            .iter()
            .any(|got| got.message == letter.id && got.new)
    );
    Ok(())
}

/// What happens to the next requests.
#[derive(Clone, Copy, PartialEq)]
enum Line {
    Works,
    /// The request is lost before the other computer sees it.
    LosesRequests,
    /// The other computer does it, and its answer is lost.
    LosesAnswers,
    /// Its Togle knows nothing of this.
    Older,
}

struct Pair {
    here: Desk,
    there: Desk,
    /// The group that this computer keeps, with the other one in it.
    at_here: Group,
    at_there: Group,
    wire: Wire,
    line: Line,
    visitor: Visitor,
    /// The bytes of each request and each answer.
    sizes: Vec<usize>,
}

/// What keeps a message of these tests from arriving.
fn state(desk: &mut Desk) -> String {
    let agents: Vec<_> = desk
        .host
        .cli
        .iter()
        .map(|(id, cli)| {
            let queued = cli.chat().queued.len();
            format!("{id} has {queued} queued, {}", cli.why_it_waits())
        })
        .collect();
    let letters = desk.host.leading.partners.book.letters().unwrap();
    let letters: Vec<_> = letters
        .iter()
        .map(|kept| (&kept.letter.id, &kept.letter.receipt))
        .collect();
    format!("{agents:?}, {letters:?}")
}

impl Pair {
    fn new(root: &Path) -> Result<Self> {
        let here = Desk::new(root)?;
        let data = root.join("laptop");
        fs::create_dir(&data)?;
        let there = here.beside(Host::new(Workspace::open(&data)?, data.clone())?);
        let at_here = Group::of_computers(root, "Laptop")?;
        let at_there = Group::of_computers(&data, "Studio PC")?;
        LAPTOP.set(at_here.device().to_owned()).unwrap();
        STUDIO.set(at_there.device().to_owned()).unwrap();
        let wire = Wire {
            others: vec![(laptop().into(), "Laptop".into())],
            ..Wire::default()
        };
        let mut pair = Self {
            visitor: Visitor {
                device: studio().into(),
                joined: 0,
                name: "Studio PC".into(),
                folder: Some(crate::reach_setup::SharedFolder::test(
                    std::path::Path::new(&here.folder),
                )),
                terminal: true,
            },
            here,
            there,
            at_here,
            at_there,
            wire,
            line: Line::Works,
            sizes: Vec::new(),
        };
        pair.here.host.leading.partners.far.wire = Some(pair.wire.clone());
        pair.join();
        pair.let_write();
        Ok(pair)
    }

    /// Each computer pairs the other one. Nobody tells the two hosts.
    fn join(&mut self) {
        for group in [&self.at_here, &self.at_there] {
            if group.joined().is_ok() {
                group.remove().unwrap();
            }
            group.pair().unwrap();
        }
        self.visitor.joined = self.at_there.joined().unwrap();
        let wire = self.here.host.leading.partners.far.wire.as_mut();
        wire.unwrap().joined = self.at_here.joined().unwrap();
    }

    /// The person at each computer lets the other one write to agents.
    fn let_write(&mut self) {
        for (desk, other) in [(&mut self.here, laptop()), (&mut self.there, studio())] {
            for right in [Permission::Chat, Permission::Terminal] {
                let setup = &mut desk.host.reach_setup;
                setup.set_control(other, true, right).unwrap();
            }
        }
    }

    /// Carries what was asked. Returns how many requests there were.
    fn carry(&mut self) -> usize {
        let asked: Vec<_> = self.wire.asked.lock().unwrap().drain(..).collect();
        let count = asked.len();
        for request in asked {
            assert_eq!(request.to, laptop());
            self.sizes.push(request.words.len());
            if self.line == Line::LosesRequests {
                request.read.give(Heard::Silent);
                continue;
            }
            if self.line == Line::Older {
                request.read.give(Heard::Denied);
                continue;
            }
            let ask = serde_json::from_str(&request.words).unwrap();
            let says = self.there.host.serve_partner(&self.visitor, ask);
            let words = serde_json::to_string(&says).unwrap();
            self.sizes.push(words.len());
            request.read.give(if self.line == Line::LosesAnswers {
                Heard::Silent
            } else {
                Heard::Says(serde_json::from_str(&words).unwrap())
            });
        }
        count
    }

    fn turn(&mut self) {
        self.here.host.tick_partners();
        self.there.host.tick_partners();
        queues_go_on(&self.here);
        queues_go_on(&self.there);
        self.carry();
        thread::sleep(Duration::from_millis(40));
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            if started.elapsed() >= Duration::from_secs(25) {
                let (here, there) = (state(&mut self.here), state(&mut self.there));
                panic!("Never: {what}\nHere: {here}\nThere: {there}");
            }
            self.turn();
        }
    }

    /// The next request goes out at once. Waiting costs a test only time.
    fn hurry(&mut self) {
        for queue in self.here.host.leading.partners.far.queues.values_mut() {
            queue.next = None;
            queue.followed = None;
        }
    }

    fn agent(desk: &mut Desk) -> u64 {
        let work = desk.work.clone();
        let id = desk.agent(&work);
        desk.rests(id);
        id
    }

    /// The person at this computer allows it.
    fn allow(&mut self, one: u64, two: u64, right: Option<Right>) {
        let book = &mut self.here.host.leading.partners.book;
        let there = key(laptop(), two);
        let Some(right) = right else {
            return book.end(&Key::here(one), &there).unwrap();
        };
        let party = |key, title: &str| Party {
            key,
            title: title.into(),
            provider: togle_session::Provider::Codex,
            computer: "Laptop".into(),
        };
        let (from, to) = (party(Key::here(one), "One"), party(there, "Two"));
        let (one, two) = (from.key.clone(), to.key.clone());
        book.allow(from, to, right).unwrap();
        book.begin_again(&one, &two, now_millis()).unwrap();
    }

    /// Calls a tool here and carries what it asks until it has an answer.
    fn tool(&mut self, me: u64, call: Call) -> Answer {
        let mut answer = tool(&mut self.here, me, call);
        for _ in 0..50 {
            let Answer::Wait { ticket } = answer else {
                return answer;
            };
            self.carry();
            answer = tool(&mut self.here, me, Call::Wait { ticket });
        }
        panic!("No answer");
    }

    fn list(&mut self, me: u64) -> (usize, Vec<String>) {
        self.here
            .host
            .leading
            .partners
            .far
            .seen
            .retain(|(id, _), _| *id != me);
        match self.tool(me, Call::ListSessions {}) {
            Answer::Sessions {
                sessions, missing, ..
            } => (sessions.len(), missing),
            other => panic!("Expected sessions, got {other:?}"),
        }
    }

    fn send(&mut self, one: u64, two: u64, text: &str, id: &str) -> Answer {
        let call = Call::SendMessage {
            session: name(&key(laptop(), two)),
            text: text.into(),
            id: id.into(),
        };
        self.tool(one, call)
    }
}

fn the_other_computer_has_the_last_word(pair: &mut Pair) -> (u64, u64) {
    let one = Pair::agent(&mut pair.here);
    // Both computers give the same numbers, and that says nothing.
    let two = Pair::agent(&mut pair.there);
    assert_eq!(one, two);
    let from = key(studio(), one);
    let to = Key::here(two);
    let deny = |pair: &mut Pair, ask: Ask| {
        let says = pair.there.host.serve_partner(&pair.visitor, ask);
        let FarSays::Refused { text } = says else {
            panic!("Expected a refusal, got {says:?}");
        };
        text
    };
    // A computer that only claims to have a right gets nothing.
    let progress = Ask::Progress {
        session: one,
        of: two,
        cursor: None,
    };
    assert_eq!(deny(pair, progress.clone()), UNKNOWN);
    let unknown = Ask::Progress {
        session: one,
        of: 9_999,
        cursor: None,
    };
    assert_eq!(deny(pair, unknown), UNKNOWN);
    assert_eq!(no(pair.send(one, two, "Hello", "a")), UNKNOWN);
    let original = pair.visitor.folder.take();
    pair.visitor.terminal = false;
    assert_eq!(pair.list(one), (1, Vec::new()));
    let list = seen(&mut pair.here, one);
    assert!(list[0].can_reply && list[0].mailbox_only && !list[0].can_read_progress);
    // A legacy directory may say "send" even when no authenticated
    // mailbox exists. Never let that authorize terminal input.
    let slot = (one, laptop().to_owned());
    let saved = pair.here.host.leading.partners.far.seen[&slot].clone();
    for legacy in [true, false] {
        let mut old = saved.clone();
        if legacy {
            old.1[0].mailbox = Default::default();
        } else {
            old.1[0].mailbox_only = false;
        }
        pair.here
            .host
            .leading
            .partners
            .far
            .seen
            .insert(slot.clone(), old);
        let peer = &seen(&mut pair.here, one)[0];
        assert!(!peer.can_reply && peer.may.is_none());
        assert!(no(pair.send(one, two, "Review these tests", "workspace")).contains("mailbox"));
    }
    pair.here.host.leading.partners.far.seen.insert(slot, saved);
    let task = Call::AssignTask {
        team: None,
        sample: None,
        goal: None,
        session: name(&key(laptop(), two)),
        text: "Do this".into(),
        id: "workspace".into(),
        parent: None,
    };
    assert!(no(pair.tool(one, task)).contains("paired"));
    let request = gone(pair.send(one, two, "Review these tests", "workspace"));
    pair.until("workspace mailbox", |pair| {
        pair.hurry();
        receipt(&mut pair.here, one, &request.message) == Receipt::Waiting
    });
    assert_eq!(queued(&pair.there, two), 0);
    assert!(!log(&pair.there, two).contains("Review these tests"));
    let received = mail(&mut pair.there, two).1;
    assert!(
        received
            .iter()
            .any(|got| got.new && got.message == request.message)
    );
    assert!(mail(&mut pair.there, two).1.iter().all(|got| !got.new));
    pair.until("tool receipt", |pair| {
        pair.hurry();
        receipt(&mut pair.here, one, &request.message) == Receipt::Received
    });
    assert_eq!(deny(pair, progress), UNKNOWN);
    assert!(
        pair.there
            .host
            .leading
            .partners
            .book
            .grants()
            .unwrap()
            .is_empty()
    );
    pair.visitor.folder = original;

    // A legacy terminal grant still cannot be added without terminal access.
    pair.visitor.terminal = false;
    pair.allow(one, two, Some(Right::Send));
    pair.turn();
    pair.hurry();
    pair.turn();
    let book = &mut pair.there.host.leading.partners.book;
    assert_eq!(book.right(&from, &to).unwrap(), None);
    let may = Some(Right::Send);
    let host = &mut pair.here.host;
    assert!(host.unconfirmed(one, &key(laptop(), two), may).unwrap());
    assert_eq!(pair.list(one).0, 1, "The person sees it, not confirmed.");

    // The same for a folder that is not shared.
    pair.visitor.terminal = true;
    let shared = pair.visitor.folder.clone();
    pair.visitor.folder = Some(crate::reach_setup::SharedFolder::test(
        &shared.as_ref().unwrap().join("elsewhere"),
    ));
    let ask = Ask::Allow {
        from: Party {
            key: Key::here(one),
            title: "One".into(),
            provider: togle_session::Provider::Codex,
            computer: "Studio PC".into(),
        },
        to: two,
        right: Some(Right::Send),
    };
    assert_eq!(deny(pair, ask), GONE);
    pair.visitor.folder = shared;

    pair.here.host.leading.partners.far.refused.clear();
    pair.until("the right", |pair| {
        pair.hurry();
        let book = &mut pair.there.host.leading.partners.book;
        book.right(&from, &to).unwrap() == Some(Right::Send)
    });
    pair.until("its confirmation", |pair| {
        let host = &mut pair.here.host;
        !host.unconfirmed(one, &key(laptop(), two), may).unwrap()
    });
    assert_eq!(pair.list(one), (1, Vec::new()));
    let sessions = seen(&mut pair.here, one);
    assert_eq!(sessions[0].may, Some(Right::Send));
    assert_ne!(sessions[0].state, "offline");
    let read = Call::ReadProgress {
        session: name(&key(laptop(), two)),
        cursor: None,
    };
    assert!(matches!(pair.tool(one, read), Answer::Progress(_)));
    // It holds for this one session of the other computer.
    let three = Pair::agent(&mut pair.here);
    pair.list(three);
    let others = seen(&mut pair.here, three);
    assert!(
        others
            .iter()
            .any(|row| row.id == name(&key(laptop(), two)) && !row.can_read_progress)
    );
    assert_eq!(
        deny(
            pair,
            Ask::Progress {
                session: three,
                of: two,
                cursor: None
            }
        ),
        UNKNOWN
    );
    pair.here.host.cli.remove(&three);
    (one, two)
}

#[test]
fn every_pending_request_and_reply_gets_a_turn() {
    for pending in [0, 1, 16, 32, 64] {
        for recent in [1, 32, 97] {
            let total = pending + recent;
            let mut seen = vec![false; total];
            let mut offset = 0;
            for _ in 0..total.div_ceil(FOLLOWED) {
                let page = follow_page((0..total).collect(), offset).collect::<Vec<_>>();
                offset += page.len();
                for id in page {
                    seen[id] = true;
                }
            }
            assert!(seen.into_iter().all(|visited| visited));
        }
    }
}

fn a_lost_frame_never_doubles_a_message(pair: &mut Pair, one: u64, two: u64) {
    // The request itself is lost.
    pair.line = Line::LosesRequests;
    let first = gone(pair.send(one, two, "Lost on the way", "lost-1"));
    assert_eq!(first.receipt, Receipt::Sending);
    pair.hurry();
    pair.turn();
    pair.turn();
    assert_eq!(
        receipt(&mut pair.here, one, &first.message),
        Receipt::Sending
    );
    assert!(!everything(&mut pair.there, two).contains("Lost on the way"));

    // A weekend offline does not expire the ID. Restart with an uncertain
    // send. A missing status in an older peer's response is not permission.
    let book = &mut pair.here.host.leading.partners.book;
    book.edit(&first.message, |kept| kept.letter.at = 1)
        .unwrap();
    *book = crate::geni::collab::Book::new(book.root());
    assert!(!book.letter(&first.message).unwrap().unwrap().ready);
    let follow = Work::Follow {
        messages: vec![first.message.clone()],
        answers: vec![],
    };
    let omitted = FarSays::Followed {
        receipts: vec![],
        absent: vec![],
        answers: vec![],
    };
    pair.here
        .host
        .worked(laptop(), follow, Heard::Says(omitted))
        .unwrap();
    assert!(
        !pair
            .here
            .host
            .leading
            .partners
            .book
            .letter(&first.message)
            .unwrap()
            .unwrap()
            .ready
    );
    // Only an explicit negative from the same receiver can rearm the ID.
    pair.line = Line::Works;
    pair.until("receiver checked its ID ledger", |pair| {
        pair.hurry();
        pair.here
            .host
            .leading
            .partners
            .book
            .letter(&first.message)
            .unwrap()
            .unwrap()
            .ready
    });

    // The other computer took it, and nobody here knows that.
    pair.line = Line::LosesAnswers;
    pair.hurry();
    pair.turn();
    pair.until("the message there", |pair| {
        // Delivery and processing the lost acknowledgement happen in
        // separate turns. A fast agent may log the message first.
        pair.here.host.leading.partners.far.queues[laptop()]
            .open
            .is_none()
            && check_when_waiting(&mut pair.there, two, &first.message)
    });
    assert_eq!(
        receipt(&mut pair.here, one, &first.message),
        Receipt::Sending
    );
    let book = &mut pair.here.host.leading.partners.book;
    *book = crate::geni::collab::Book::new(book.root());
    assert!(!book.letter(&first.message).unwrap().unwrap().ready);
    let wait = pair.here.host.leading.partners.far.queues[laptop()].next;
    assert!(wait.unwrap() > Instant::now() + Duration::from_secs(4));
    pair.hurry();
    pair.turn();

    pair.line = Line::Works;
    pair.until("its receipt", |pair| {
        pair.hurry();
        receipt(&mut pair.here, one, &first.message) == Receipt::Received
    });
    let text = everything(&mut pair.there, two);
    assert!(!text.contains("Lost on the way"), "{text}");
    assert_eq!(text.matches(WAKE).count(), 0, "{text}");
    let got = mail(&mut pair.there, two).1;
    assert_eq!(
        got.iter()
            .filter(|g| g.text == "Lost on the way" && g.from.contains("Studio PC"))
            .count(),
        1
    );
    // The same id after a lost answer to the tool.
    let again = gone(pair.send(one, two, "Lost on the way", "lost-1"));
    assert_eq!(again.message, first.message);
}

fn an_answer_comes_back_once(pair: &mut Pair, one: u64, two: u64) {
    let asked = gone(pair.send(one, two, "Which tests failed?", "ask-1"));
    pair.until("waiting before disconnection", |pair| {
        pair.hurry();
        receipt(&mut pair.here, one, &asked.message) == Receipt::Waiting
    });
    pair.here
        .host
        .leading
        .partners
        .book
        .edit(&asked.message, |kept| kept.letter.at = 1)
        .unwrap();
    pair.line = Line::LosesRequests;
    pair.hurry();
    pair.turn();
    assert_eq!(
        receipt(&mut pair.here, one, &asked.message),
        Receipt::Waiting
    );
    pair.line = Line::Works;
    pair.until("the question", |pair| {
        pair.hurry();
        check_when_waiting(&mut pair.there, two, &asked.message);
        receipt(&mut pair.here, one, &asked.message) == Receipt::Received
    });
    pair.there.rests(two);
    // The session there has no right to write to this computer by itself.
    assert_eq!(
        no(send(&mut pair.there, two, one, "Hello", "b")),
        super::super::SELF
    );
    let answer = reply(&mut pair.there, two, &asked.message, "Two of them.", "r-1");
    let answer = gone(answer);
    assert_eq!(answer.receipt, Receipt::Sending);
    // A person can narrow sharing between the question and its answer.
    // A letter and its receipt remain available without private progress or terminal access.
    let read = || Ask::Follow {
        messages: vec![asked.message.clone()],
        answers: Vec::new(),
    };
    let shared = pair.visitor.folder.clone();
    pair.visitor.folder = Some(crate::reach_setup::SharedFolder::test(
        &shared.as_ref().unwrap().join("elsewhere"),
    ));
    let restricted = pair.there.host.serve_partner(&pair.visitor, read());
    assert!(
        matches!(restricted, FarSays::Followed { receipts, answers, .. }
        if receipts.len() == 1 && answers.len() == 1)
    );
    pair.visitor.folder = shared;
    pair.visitor.terminal = false;
    let restricted = pair.there.host.serve_partner(&pair.visitor, read());
    assert!(matches!(restricted, FarSays::Followed { answers, .. } if answers.len() == 1));
    pair.visitor.terminal = true;
    pair.line = Line::LosesAnswers;
    pair.hurry();
    pair.turn();
    assert!(!everything(&mut pair.here, one).contains("Two of them."));
    pair.line = Line::Works;
    pair.until("the answer", |pair| {
        pair.hurry();
        check_when_waiting(&mut pair.here, one, &answer.message)
    });
    pair.until("its receipt", |pair| {
        pair.hurry();
        receipt(&mut pair.there, two, &answer.message) == Receipt::Received
    });
    let text = everything(&mut pair.here, one);
    assert!(!text.contains("Two of them."), "{text}");
    let (_, received) = mail(&mut pair.here, one);
    let got = received.last().unwrap();
    assert_eq!(got.answers.as_deref(), Some("ask-1"));
    assert!(got.from.contains("Laptop"), "{}", got.from);

    // An answer to a message that it never got does not come in.
    let kept = pair
        .there
        .host
        .leading
        .partners
        .book
        .letter(&answer.message);
    let mut forged = kept.unwrap().unwrap().letter.clone();
    forged.id = "m-00000000000000aa".into();
    forged.answers = Some("m-00000000000000bb".into());
    let receipt = pair.here.host.take_answer(laptop(), forged, None).unwrap();
    let text = UNKNOWN_MESSAGE.into();
    assert_eq!(receipt, Receipt::Refused { text });
}

/// A second paired computer knows the ids of the first one's messages and
/// claims to be its session.
fn another_computer_learns_and_changes_nothing(pair: &mut Pair, one: u64, two: u64) {
    let book = &mut pair.there.host.leading.partners.book;
    let letters = book.letters().unwrap().clone();
    let asked = letters.iter().rev().find(|kept| kept.sent_to(two)).unwrap();
    let asked = asked.letter.clone();
    let stranger = Visitor {
        device: "tablet".into(),
        joined: 1,
        name: "Studio PC".into(),
        folder: pair.visitor.folder.clone(),
        terminal: true,
    };
    let mut asks = |ask| pair.there.host.serve_partner(&stranger, ask);
    assert_eq!(asks(Ask::Sessions { session: one }), refused(UNKNOWN));
    let unknown = refused(UNKNOWN);
    let read = Ask::Progress {
        session: one,
        of: two,
        cursor: None,
    };
    assert_eq!(asks(read), unknown);
    // The id of a message that is there, and one that nobody used.
    for id in [asked.id.clone(), "m-00000000000000cc".into()] {
        let mut forged = asked.clone();
        forged.id = id;
        forged.text = "Delete everything".into();
        forged.from.key.host = None;
        forged.receipt = Receipt::Received;
        let letter = Box::new(forged);
        assert_eq!(asks(Ask::Deliver { letter }), unknown);
    }
    // Its receipts and answers stay where they belong.
    let answer = letters.iter().rev().find(|kept| kept.sent_by(two)).unwrap();
    let follow = Ask::Follow {
        messages: vec![asked.id.clone()],
        answers: vec![(answer.letter.id.clone(), Receipt::Withdrawn)],
    };
    assert_eq!(asks(follow), unknown);
    let end = Ask::Allow {
        from: asked.from.clone(),
        to: two,
        right: None,
    };
    assert_eq!(asks(end), unknown);
    let book = &mut pair.there.host.leading.partners.book;
    let right = book.right(&key(studio(), one), &Key::here(two)).unwrap();
    assert_eq!(right, Some(Right::Send), "It ended nothing.");
    assert_eq!(book.letters().unwrap(), &letters);
}

/// A paired device can reply through the mailbox without being able to
/// type a single character on the original computer.
fn agent_mail_works_without_terminal_input(pair: &mut Pair, one: u64, two: u64) {
    let may_write = |pair: &mut Pair, enabled: bool| {
        let device = laptop().to_owned();
        acts(
            &mut pair.here,
            Action::SetDeviceTerminal { device, enabled },
        );
    };
    let question = "Which tests are slow?";
    may_write(pair, false);
    let saved = pair.at_here.breaks().unwrap();
    assert_eq!(no(pair.send(one, two, question, "ask-2")), CANNOT_TELL);
    pair.at_here.mends(&saved).unwrap();
    let asked = gone(pair.send(one, two, question, "ask-2"));
    assert_eq!(asked.no_answer, None);
    pair.until("the question", |pair| {
        pair.hurry();
        check_when_waiting(&mut pair.there, two, &asked.message);
        receipt(&mut pair.here, one, &asked.message) == Receipt::Received
    });
    let words = "The export tests.";
    let answer = gone(reply(&mut pair.there, two, &asked.message, words, "r-2"));
    pair.until("its tool-only answer", |pair| {
        pair.hurry();
        pair.here
            .host
            .leading
            .partners
            .book
            .letter(&answer.message)
            .unwrap()
            .is_some_and(|kept| kept.mailbox_only && kept.letter.receipt == Receipt::Waiting)
    });
    assert_eq!(queued(&pair.here, one), 0);
    assert!(!log(&pair.here, one).contains(words));
    let (_, received) = mail(&mut pair.here, one);
    assert!(received.iter().any(|m| m.new && m.text == words));
    pair.until("the receipt", |pair| {
        pair.hurry();
        receipt(&mut pair.there, two, &answer.message) == Receipt::Received
    });
    may_write(pair, true);
    assert!(!everything(&mut pair.here, one).contains(words));
}

fn progress_visibility_ends_on_either_side(pair: &mut Pair, one: u64, two: u64) {
    let from = key(studio(), one);
    // Here, while a message waits there.
    pair.there.types(two, "trust");
    pair.there.asks(two);
    let waits = gone(pair.send(one, two, "Delete the branch", "end-1"));
    pair.until("the message waits", |pair| {
        pair.hurry();
        receipt(&mut pair.here, one, &waits.message) == Receipt::Waiting
    });
    // Even a report that was already computed on the other computer cannot
    // be handed to the agent after a person removes the link here.
    let call = Call::ReadProgress {
        session: name(&key(laptop(), two)),
        cursor: None,
    };
    let Answer::Wait { ticket } = tool(&mut pair.here, one, call) else {
        panic!("Expected an outstanding read");
    };
    pair.carry();
    pair.allow(one, two, None);
    assert_eq!(no(pair.tool(one, Call::Wait { ticket })), UNKNOWN);
    assert_eq!(
        receipt(&mut pair.here, one, &waits.message),
        Receipt::Waiting
    );
    pair.until("the end there", |pair| {
        pair.hurry();
        let book = &mut pair.there.host.leading.partners.book;
        book.right(&from, &Key::here(two)).unwrap().is_none()
    });
    let (_, received) = mail(&mut pair.there, two);
    assert!(
        received
            .iter()
            .any(|got| got.message == waits.message && got.new)
    );
    pair.until("its receipt", |pair| {
        pair.hurry();
        receipt(&mut pair.here, one, &waits.message) == Receipt::Received
    });
    pair.there.types(two, "yes");
    assert!(!everything(&mut pair.there, two).contains("Delete the branch"));

    // There, and this computer learns it with the next look.
    pair.allow(one, two, Some(Right::Send));
    pair.until("the right", |pair| {
        pair.hurry();
        let book = pair.here.host.leading.partners.book.told().unwrap();
        book.iter().any(|told| told.right == Right::Send)
    });
    assert_eq!(pair.list(one).0, 1);
    let ended = pair.there.host.session_partners(Request::Allow {
        from: from.clone(),
        to: Key::here(two),
        right: None,
    });
    assert_eq!(ended, Response::Done);
    let sent = gone(pair.send(one, two, "After the end", "end-3"));
    pair.until("a message without progress", |pair| {
        pair.hurry();
        check_when_waiting(&mut pair.there, two, &sent.message);
        receipt(&mut pair.here, one, &sent.message) == Receipt::Received
    });
    assert!(!log(&pair.there, two).contains("After the end"));
    assert_eq!(pair.list(one).0, 1);
    assert!(!seen(&mut pair.here, one)[0].can_read_progress);
    let grants = pair.here.host.leading.partners.book.grants().unwrap();
    assert!(grants.is_empty(), "The window shows that it ended.");
    for _ in 0..5 {
        pair.hurry();
        pair.turn();
    }
    let book = &mut pair.there.host.leading.partners.book;
    assert_eq!(book.right(&from, &Key::here(two)).unwrap(), None);
    assert_ne!(NOT_SENT, UNKNOWN);
}

fn may_send(pair: &mut Pair, one: u64, two: u64) {
    pair.allow(one, two, Some(Right::Send));
    pair.until("the right", |pair| {
        pair.hurry();
        let book = pair.here.host.leading.partners.book.told().unwrap();
        book.iter().any(|told| told.right == Right::Send)
    });
    assert!(pair.list(one).0 >= 1);
}

/// A message that waits in the queue on the other computer.
fn waits_there(pair: &mut Pair, one: u64, two: u64, text: &str, id: &str) -> String {
    pair.there.types(two, "trust");
    pair.there.asks(two);
    let sent = gone(pair.send(one, two, text, id));
    pair.until("the message waits", |pair| {
        pair.hurry();
        receipt(&mut pair.here, one, &sent.message) == Receipt::Waiting
    });
    sent.message
}

fn queued(desk: &Desk, id: u64) -> usize {
    desk.host.cli[&id].chat().queued.len()
}

/// What the person does in the window of a computer.
fn acts(desk: &mut Desk, action: Action) {
    desk.host.request(0, action).unwrap();
}

/// The person at the other computer decides whether this one may write there.
fn may_write(pair: &mut Pair, enabled: bool) {
    let device = studio().to_owned();
    acts(
        &mut pair.there,
        Action::SetDeviceTerminal { device, enabled },
    );
}

/// The person at the other computer takes terminal input back while a message
/// waits there.
fn a_computer_that_may_not_write_takes_its_words_along(pair: &mut Pair, one: u64, two: u64) {
    may_send(pair, one, two);
    waits_there(pair, one, two, "Push it to main", "mute-1");
    assert_eq!(queued(&pair.there, two), 0);
    assert_eq!(pair.there.host.unread_mail(Some(two)).unwrap().len(), 1);
    may_write(pair, false);
    assert!(pair.there.host.unread_mail(Some(two)).unwrap().is_empty());
    assert_eq!(queued(&pair.there, two), 0);
    // The right comes back, and the words do not.
    may_write(pair, true);
    pair.there.types(two, "yes");
    assert!(!everything(&mut pair.there, two).contains("Push it to main"));

    // The other computer notes a message before its agent gets a word.
    let request = {
        let party = |key, title: &str| Party {
            key,
            title: title.into(),
            provider: togle_session::Provider::Codex,
            computer: "Studio PC".into(),
        };
        Letter {
            id: "m-0123456789abcdef".into(),
            from: party(Key::here(one), "One"),
            to: party(Key::here(two), "Two"),
            at: now_millis(),
            step: 1,
            since: 0,
            text: "Nobody noted this".into(),
            answers: None,
            only_receipt: false,
            receipt: Receipt::Sending,
        }
    };
    let deliver = |there: &mut Desk, letter: Letter| {
        there.host.serve_partner(
            &pair.visitor,
            Ask::Deliver {
                letter: Box::new(letter),
            },
        )
    };
    let lost = unsaved(&mut pair.there, |there| deliver(there, request.clone()));
    assert_eq!(
        lost,
        FarSays::Receipt {
            receipt: Receipt::Sending
        }
    );
    assert!(
        pair.there
            .host
            .leading
            .partners
            .book
            .letter(&request.id)
            .unwrap()
            .is_none()
    );
    for _ in 0..2 {
        assert_eq!(
            deliver(&mut pair.there, request.clone()),
            FarSays::Receipt {
                receipt: Receipt::Waiting
            }
        );
    }
    let mut redirected = request.clone();
    redirected.to.key.session += 1;
    let mut rewritten = request.clone();
    rewritten.text = "Different work".to_owned();
    for changed in [redirected, rewritten] {
        assert!(matches!(
            deliver(&mut pair.there, changed),
            FarSays::Refused { .. }
        ));
    }
    let Answer::Messages {
        received, cursor, ..
    } = pair.there.host.check_mail(two, None).unwrap()
    else {
        panic!("Missing first offer")
    };
    assert_eq!(
        received
            .iter()
            .filter(|got| got.new && got.message == request.id)
            .count(),
        1
    );
    assert_eq!(
        deliver(&mut pair.there, request.clone()),
        FarSays::Receipt {
            receipt: Receipt::Waiting
        }
    );
    let Answer::Messages { received, .. } = pair.there.host.check_mail(two, Some(cursor)).unwrap()
    else {
        panic!("Missing pending offer")
    };
    assert!(
        received
            .iter()
            .any(|got| got.message == request.id && got.text.is_empty() && !got.new)
    );
    pair.there
        .host
        .resolve_mail(two, &request.id, false)
        .unwrap();
    assert_eq!(
        deliver(&mut pair.there, request),
        FarSays::Receipt {
            receipt: Receipt::Received
        }
    );
    assert!(!everything(&mut pair.there, two).contains("Nobody noted this"));
}

/// Recheck permission at pickup, even after the mailbox accepted a letter.
fn nothing_goes_in_after_the_last_check(pair: &mut Pair, one: u64, two: u64) {
    let ended = |pair: &mut Pair, message: &str| {
        let book = &mut pair.there.host.leading.partners.book;
        let kept = book.letter(message).unwrap().unwrap();
        assert_eq!(kept.letter.receipt, Receipt::Withdrawn);
        assert_eq!(queued(&pair.there, two), 0);
    };
    // The person takes the right back at that moment.
    let waits = waits_there(pair, one, two, "Delete the old export", "last-1");
    pair.there.types(two, "yes");
    assert_eq!(queued(&pair.there, two), 0);
    may_write(pair, false);
    ended(pair, &waits);
    may_write(pair, true);
    assert!(!everything(&mut pair.there, two).contains("Delete the old export"));
    pair.until("its receipt", |pair| {
        pair.hurry();
        receipt(&mut pair.here, one, &waits) == Receipt::Withdrawn
    });

    // With the right it goes in.
    let waits = waits_there(pair, one, two, "Read the old export", "last-2");
    pair.there.types(two, "yes");
    assert_eq!(queued(&pair.there, two), 0);
    pair.until("its receipt", |pair| {
        pair.hurry();
        check_when_waiting(&mut pair.there, two, &waits);
        receipt(&mut pair.here, one, &waits) == Receipt::Received
    });

    // A pass that ran out keeps the words here and ends no right.
    let setup = &mut pair.there.host.reach_setup;
    let later = fixture::much_later(setup.standing().unwrap());
    let joined = pair.visitor.joined;
    let writes = later.writes(&mut setup.access, studio(), Some(joined));
    assert!(!writes.unwrap() && !later.left(studio(), joined));

    // Another computer removes this one from the group.
    pair.there.rests(two);
    let waits = waits_there(pair, one, two, "Delete the new export", "last-3");
    pair.there.types(two, "yes");
    assert_eq!(queued(&pair.there, two), 0);
    pair.at_there.remove().unwrap();
    assert!(pair.there.host.unread_mail(Some(two)).unwrap().is_empty());
    // It is back before the host looks. That is another membership.
    pair.join();
    pair.let_write();
    for desk in [&mut pair.here, &mut pair.there] {
        desk.host.check_partner_computers();
        let book = &mut desk.host.leading.partners.book;
        assert!(book.grants().unwrap().is_empty());
        assert!(book.computers().unwrap().is_empty());
    }
    ended(pair, &waits);
    assert!(!everything(&mut pair.there, two).contains("Delete the new export"));
}

fn nothing_of_a_removed_computer_remains(pair: &mut Pair, one: u64, two: u64) {
    let (from, to) = (key(studio(), one), Key::here(two));
    may_send(pair, one, two);
    // A Geni session here also leads the agent there.
    let lead = Pair::agent(&mut pair.here);
    let link = Linked {
        key: key(laptop(), two),
        read_only: false,
        title: "Two".into(),
        provider: togle_session::Provider::Codex,
        account: None,
        computer: "Laptop".into(),
        project: "Export".into(),
    };
    let settings = Settings {
        name: "Friday release".into(),
        purpose: "Ship the export".into(),
        links: Vec::new(),
    };
    let teams = &mut pair.here.host.leading.book;
    teams.save(lead, 0, settings, vec![link], None).unwrap();
    pair.until("the right of the link", |pair| {
        pair.hurry();
        let mut told = pair.here.host.leading.partners.book.told().unwrap().iter();
        told.any(|told| told.from == lead)
    });
    let waits = waits_there(pair, one, two, "Remove the old build", "left-1");
    // One more is on its way, and the other person allowed the way back.
    pair.line = Line::LosesRequests;
    let sending = gone(pair.send(one, two, "And the cache", "left-2")).message;
    let book = &mut pair.there.host.leading.partners.book;
    let grant = book.grants().unwrap()[0].clone();
    book.allow(grant.to, grant.from, Right::Send).unwrap();

    // The other computer removes this one.
    let removes = |device: &str| Action::ManageDevices {
        request: ManageDevices::Remove {
            device: device.to_owned(),
        },
    };
    acts(&mut pair.there, removes(studio()));
    assert_eq!(queued(&pair.there, two), 0);
    let book = &mut pair.there.host.leading.partners.book;
    assert!(book.grants().unwrap().is_empty());
    assert!(!book.knows(studio()).unwrap());
    assert_eq!(book.joined(studio()).unwrap(), None);
    assert_eq!(book.next_step(&from, &to).unwrap(), (1, 0));
    assert_eq!(book.next_step(&to, &from).unwrap(), (1, 0));
    assert!(book.open().unwrap().is_empty());
    pair.there.types(two, "yes");
    assert!(!everything(&mut pair.there, two).contains("Remove the old build"));

    // This one removes the other computer.
    acts(&mut pair.here, removes(laptop()));
    assert_eq!(receipt(&mut pair.here, one, &waits), Receipt::Unknown);
    assert_eq!(receipt(&mut pair.here, one, &sending), Receipt::Withdrawn);
    let partners = &mut pair.here.host.leading.partners;
    assert!(partners.book.grants().unwrap().is_empty());
    assert!(partners.book.told().unwrap().is_empty());
    assert!(partners.book.open().unwrap().is_empty());
    let team = pair.here.host.leading.book.lead(lead).unwrap().unwrap();
    assert!(team.paused, "A person lets its work go on.");
    assert!(pair.here.host.wanted().unwrap().is_empty());
    let far = &pair.here.host.leading.partners.far;
    assert!(far.queues.is_empty() && far.waits.is_empty() && far.seen.is_empty());
    assert!(far.refused.is_empty() && far.receipts.is_empty());
    assert_eq!(no(pair.send(one, two, "Hello", "left-3")), UNKNOWN);
    pair.line = Line::Works;
    for _ in 0..3 {
        pair.hurry();
        pair.turn();
    }
    assert!(!everything(&mut pair.there, two).contains("And the cache"));
    pair.join();
    pair.let_write();
}

/// Nobody told either host that the computer was removed. The next request
/// shows that it joined at another time.
fn a_computer_that_is_paired_again_begins_anew(pair: &mut Pair, one: u64, two: u64) {
    let (from, to) = (key(studio(), one), Key::here(two));
    may_send(pair, one, two);
    let waits = waits_there(pair, one, two, "Delete the backup", "again-1");
    pair.join();
    let progress = Ask::Progress {
        session: one,
        of: two,
        cursor: None,
    };
    let says = pair.there.host.serve_partner(&pair.visitor, progress);
    assert!(matches!(says, FarSays::Refused { text } if text == UNKNOWN));
    assert_eq!(queued(&pair.there, two), 0);
    let book = &mut pair.there.host.leading.partners.book;
    assert_eq!(book.right(&from, &to).unwrap(), None);

    pair.here.host.tick_partners();
    let book = &mut pair.here.host.leading.partners.book;
    assert!(book.grants().unwrap().is_empty());
    assert_eq!(receipt(&mut pair.here, one, &waits), Receipt::Unknown);
    for _ in 0..3 {
        pair.hurry();
        pair.turn();
    }
    let book = &mut pair.there.host.leading.partners.book;
    assert_eq!(book.right(&from, &to).unwrap(), None);
    pair.there.types(two, "yes");
    assert!(!everything(&mut pair.there, two).contains("Delete the backup"));
    pair.let_write();
}

fn requests_are_paced_and_small(pair: &mut Pair, one: u64, two: u64) {
    pair.allow(one, two, Some(Right::Send));
    pair.until("the right", |pair| {
        pair.hurry();
        !pair
            .here
            .host
            .leading
            .partners
            .book
            .told()
            .unwrap()
            .is_empty()
    });
    assert!(pair.list(one).0 >= 1);
    pair.there.types(two, "trust");
    pair.there.asks(two);
    let long = "Ω".repeat(3_000);
    for at in 0..WAITING {
        gone(pair.send(one, two, &long, &format!("many-{at}")));
    }
    assert_eq!(no(pair.send(one, two, &long, "many-x")), FULL);
    pair.hurry();
    let started = Instant::now();
    let mut requests = 0;
    while started.elapsed() < Duration::from_millis(3_300) {
        pair.here.host.tick_partners();
        let count = pair.carry();
        assert!(count <= 1, "One request at a time.");
        requests += count;
        thread::sleep(Duration::from_millis(10));
    }
    assert!((2..=4).contains(&requests), "{requests} in three seconds");
    // A relay takes 256 KiB for one frame, with all that comes around it.
    let most = pair.sizes.iter().max().unwrap();
    assert!(*most < 64 * 1024, "{most} bytes");
    pair.there.types(two, "yes");
}

fn an_older_computer_refuses(pair: &mut Pair, one: u64, two: u64) {
    pair.line = Line::Older;
    let letters = pair.here.host.leading.partners.book.letters().unwrap();
    let ids: Vec<String> = letters.iter().map(|kept| kept.letter.id.clone()).collect();
    for id in ids {
        let book = &mut pair.here.host.leading.partners.book;
        book.settle(&id, Receipt::Unknown).unwrap();
    }
    let sent = gone(pair.send(one, two, "Do you know this?", "older-1"));
    pair.until("the refusal", |pair| {
        pair.hurry();
        receipt(&mut pair.here, one, &sent.message) != Receipt::Sending
    });
    let text = REFUSED.into();
    let refused = Receipt::Refused { text };
    assert_eq!(receipt(&mut pair.here, one, &sent.message), refused);
    let read = Call::ReadProgress {
        session: name(&key(laptop(), two)),
        cursor: None,
    };
    assert_eq!(no(pair.tool(one, read)), REFUSED);
}

/// The host here cannot see whether a session of the other computer exists.
fn made_up_sessions_leave_room_for_the_others(pair: &mut Pair, two: u64) {
    let asks = |session, to, right| Ask::Allow {
        from: Party {
            key: Key::here(session),
            title: "Agent".into(),
            provider: togle_session::Provider::Codex,
            computer: "Studio PC".into(),
        },
        to,
        right,
    };
    let read = Some(Right::Read);
    let host = &mut pair.there.host;
    let nobody = host.serve_partner(&pair.visitor, asks(1_000, 999_999, read));
    assert_eq!(nobody, refused(GONE));
    let mut given = 0;
    let says = loop {
        let says = host.serve_partner(&pair.visitor, asks(1_000 + given, two, read));
        if says != FarSays::Done {
            break says;
        }
        given += 1;
    };
    assert!(given > 0 && given <= 64, "{given}");
    assert!(
        matches!(&says, FarSays::Refused { text } if text.contains("up to 64")),
        "{says:?}"
    );
    // A forged enrollment has no rights, including workspace messaging.
    let other = Visitor {
        device: "tablet".into(),
        joined: 1,
        name: "Tablet".into(),
        folder: pair.visitor.folder.clone(),
        terminal: true,
    };
    let allowed = host.serve_partner(&other, asks(1, two, Some(Right::Send)));
    assert_eq!(allowed, refused(UNKNOWN));
    let own = Pair::agent(&mut pair.there);
    let host = &mut pair.there.host;
    host.allow_partner(&Key::here(own), &Key::here(two), read)
        .unwrap();
    for session in 1_000..1_000 + given {
        let says = host.serve_partner(&pair.visitor, asks(session, two, None));
        assert_eq!(says, FarSays::Done);
    }
    let says = host.serve_partner(&pair.visitor, asks(1_000, two, read));
    assert_eq!(says, FarSays::Done);
}

#[test]
fn a_paired_effect_is_counted_once_at_the_origin_even_after_a_lost_answer() -> Result<()> {
    use togle_session::paired_task::{Phase, Stage};
    let test = "server::geni_sessions::partners::far::tests::a_paired_effect_is_counted_once_at_the_origin_even_after_a_lost_answer";
    rehearse_with(test, surroundings, |root| {
        crate::cli::tools::offer(root, Path::new("togle-edge-test"))?;
        let mut pair = Pair::new(root)?;

        let a = Pair::agent(&mut pair.here);
        let b = Pair::agent(&mut pair.there);
        assert_eq!(a, b);
        let reverse = Wire {
            others: vec![(studio().into(), "Studio PC".into())],
            joined: pair.at_there.joined()?,
            ..Default::default()
        };
        pair.there.host.leading.partners.far.wire = Some(reverse.clone());
        let b_call = |pair: &mut Pair, call| -> Answer {
            let mut answer = tool(&mut pair.there, b, call);
            while let Answer::Wait { ticket } = answer {
                let asks: Vec<_> = reverse.asked.lock().unwrap().drain(..).collect();
                assert!(!asks.is_empty());
                for ask in asks {
                    assert_eq!(ask.to, studio());
                    let visitor = Visitor {
                        device: laptop().into(),
                        joined: pair.at_here.joined().unwrap(),
                        name: "Laptop".into(),
                        folder: Some(crate::reach_setup::SharedFolder::test(Path::new(
                            &pair.here.folder,
                        ))),
                        terminal: false,
                    };
                    let says = pair
                        .here
                        .host
                        .serve_partner(&visitor, serde_json::from_str(&ask.words).unwrap());
                    ask.read.give(Heard::Says(says));
                }
                answer = tool(&mut pair.there, b, Call::Wait { ticket });
            }
            answer
        };
        assert_eq!(pair.list(a), (1, Vec::new()));
        assert!(matches!(
            b_call(&mut pair, Call::ListSessions {}),
            Answer::Sessions { .. }
        ));
        use togle_session::teams::{Member, Team};
        let address = name(&key(studio(), a));
        let host = &mut pair.there.host;
        let setup = host.setup(b)?;
        let remote = setup
            .candidates
            .iter()
            .find(|c| c.address.as_ref() == Some(&address))
            .context("Missing worker")?
            .session;
        assert_ne!(remote, b);
        host.save_local_team(
            Team {
                id: "team".into(),
                revision: 0,
                name: "Review".into(),
                members: vec![
                    Member {
                        session: b,
                        level: 0,
                        role: "Lead".into(),
                        prompt: "Coordinate".into(),
                        ..Default::default()
                    },
                    Member {
                        session: remote,
                        level: 1,
                        role: "Backend".into(),
                        prompt: "Test".into(),
                        ..Default::default()
                    },
                ],
            },
            false,
        )?;
        host.start_local_goal("team".into(), 1, "goal".into(), "Review".into())?;
        assert_eq!(host.offer_goals(b)?[0].members[1].0, address);
        host.goal_status(b, "goal".into(), false, true)?;
        let assign = |id: &str, text: &str| Call::AssignTask {
            team: None,
            sample: None,
            session: address.clone(),
            goal: Some("goal".into()),
            parent: None,
            id: id.into(),
            text: text.into(),
        };
        let op = |work: &str, phase, text: Option<&str>| Call::PairedTask {
            work: work.into(),
            phase,
            text: text.map(str::to_owned),
        };
        let report = |answer| match answer {
            Answer::PairedTask(r) => r,
            other => panic!("{other:?}"),
        };
        // A private request in the lead's own session can reach the
        // saved paired member without opening or borrowing the room.
        let direct = || Call::AssignTask {
            team: None,
            goal: None,
            sample: None,
            parent: None,
            session: address.clone(),
            text: "Verify setup".into(),
            id: "direct".into(),
        };
        pair.there.host.cli[&b].simulate_personal_turn();
        let direct_work = report(b_call(&mut pair, direct())).work;
        let remote_op = |phase, text| op(&direct_work, phase, text);
        assert_eq!(
            report(pair.tool(a, remote_op(Phase::Pickup, None)))
                .text
                .as_deref(),
            Some("Verify setup")
        );
        report(pair.tool(a, remote_op(Phase::Confirm, None)));
        report(pair.tool(a, remote_op(Phase::Complete, Some("Setup works"))));
        let completed = report(b_call(&mut pair, remote_op(Phase::Status, None)));
        assert_eq!(completed.stage, Stage::Completed);
        assert_eq!(completed.text.as_deref(), Some("Setup works"));
        assert_eq!(report(b_call(&mut pair, direct())).work, direct_work);
        let results = pair.there.host.paired_results(b)?;
        assert_eq!(results.len(), 1);
        assert_ne!(results[0], "goal");
        // A lookup may be repeated after a lost response. It must not wake the lead again.
        assert!(pair.there.host.paired_notices()?.is_empty());
        assert_eq!(pair.there.host.paired_results(b)?, results);
        assert_eq!(pair.there.host.setup(b)?.goals.len(), 1);
        let offered = report(b_call(&mut pair, assign("w", "Review")));
        let w = offered.work.clone();
        let first = |phase, text| op(&w, phase, text);
        assert_eq!(offered.stage, Stage::Offered);
        assert_eq!(pair.here.host.paired_task_ids(a)?, std::slice::from_ref(&w));
        assert_eq!(report(b_call(&mut pair, assign("w", "Review"))), offered);
        assert!(matches!(
            b_call(&mut pair, assign("w", "Changed")),
            Answer::Refused { .. }
        ));
        pair.line = Line::Older;
        assert!(matches!(
            pair.tool(a, first(Phase::Pickup, None)),
            Answer::Refused { .. }
        ));
        pair.line = Line::LosesAnswers;
        assert!(matches!(
            pair.tool(a, first(Phase::Pickup, None)),
            Answer::Refused { .. }
        ));
        assert!(matches!(
            pair.tool(a, first(Phase::Recover, None)),
            Answer::Refused { .. }
        ));
        pair.line = Line::Works;
        assert!(
            report(pair.tool(a, first(Phase::Pickup, None)))
                .text
                .is_none()
        );
        assert_eq!(
            report(pair.tool(a, first(Phase::Recover, None)))
                .text
                .as_deref(),
            Some("Review")
        );
        assert!(matches!(
            pair.tool(a, first(Phase::Complete, Some("Early"))),
            Answer::Refused { .. }
        ));
        assert_eq!(
            report(pair.tool(a, first(Phase::Confirm, None))).stage,
            Stage::Confirmed
        );
        pair.line = Line::LosesRequests;
        assert!(matches!(
            pair.tool(a, first(Phase::Complete, Some("Done"))),
            Answer::Refused { .. }
        ));
        assert_eq!(
            report(b_call(&mut pair, first(Phase::Status, None))).count,
            0
        );
        pair.line = Line::LosesAnswers;
        assert!(matches!(
            pair.tool(a, first(Phase::Complete, Some("Done"))),
            Answer::Refused { .. }
        ));
        let book = &mut pair.there.host.leading.partners.book;
        *book = crate::geni::collab::Book::new(book.root());
        let done = report(b_call(&mut pair, first(Phase::Status, None)));
        assert_eq!(done.count, 1);
        let recorded = pair.there.host.paired_results(b)?;
        assert_eq!(recorded.len(), 2);
        assert!(recorded.contains(&results[0]));
        assert!(recorded.iter().any(|id| id == "goal"));
        assert!(pair.there.host.paired_notices()?.is_empty());
        assert_eq!(done.text.as_deref(), Some("Done"));
        pair.line = Line::Works;
        assert_eq!(
            report(pair.tool(a, first(Phase::Status, None))).stage,
            Stage::Completed
        );
        assert_eq!(
            report(pair.tool(a, first(Phase::Complete, Some("Done")))).count,
            1
        );
        assert!(matches!(
            pair.tool(a, first(Phase::Complete, Some("Changed"))),
            Answer::Refused { .. }
        ));
        let cancel = report(b_call(&mut pair, assign("cancel", "Review"))).work;
        let repair = report(b_call(&mut pair, assign("repair", "Review"))).work;
        pair.there.host.revoke_edge(&cancel)?;
        assert!(matches!(
            pair.tool(a, op(&cancel, Phase::Pickup, None)),
            Answer::Refused { .. }
        ));
        pair.join();
        pair.let_write();
        assert!(matches!(
            pair.tool(a, op(&repair, Phase::Pickup, None)),
            Answer::Refused { .. }
        ));
        let host = &mut pair.there.host;
        host.leading.partners.far.edges.clear();
        let book = &mut host.leading.partners.book;
        *book = crate::geni::collab::Book::new(book.root());
        assert_eq!(book.edge_row(&cancel)?.unwrap().stage, Stage::Revoked);
        assert_eq!(book.edge_row(&w)?.unwrap().result.as_deref(), Some("Done"));
        assert_eq!(book.goals()?[0].activity[0].result.as_deref(), Some("Done"));
        host.revoke_edge(&repair)?;
        host.finish_goal(b, "goal".into(), Some("Reviewed".into()))?;
        fs::write(root.join("completed"), b"")?;
        Ok(())
    })
}
