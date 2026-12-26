use super::*;
use togle_session::{
    AgentStatus,
    team::{Link, MESSAGE},
};

fn settings(name: &str, links: &[Linked]) -> Settings {
    Settings {
        name: name.into(),
        purpose: "Ship the storefront on Friday.".into(),
        links: links
            .iter()
            .map(|link| Link {
                key: link.key.clone(),
                read_only: link.read_only,
            })
            .collect(),
    }
}

fn linked(host: Option<&str>, session: u64, title: &str) -> Linked {
    Linked {
        key: Key {
            host: host.map(str::to_owned),
            session,
        },
        read_only: false,
        title: title.into(),
        provider: Provider::Codex,
        account: None,
        computer: host.unwrap_or("Studio PC").into(),
        project: "storefront".into(),
    }
}

/// A computer with one session that leads two agents.
struct Desk {
    root: tempfile::TempDir,
    book: Book,
}

const LEAD: u64 = 4;

impl Desk {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let mut book = Book::new(root.path());
        let links = vec![
            linked(None, 5, "Storefront"),
            linked(Some("vega"), 41, "Release checks"),
        ];
        let set = settings("Friday release", &links);
        book.save(LEAD, 0, set, links, None).unwrap();
        Self { root, book }
    }

    /// The host starts again and reads what it kept.
    fn restarted(self) -> Self {
        let book = Book::new(self.root.path());
        Self { book, ..self }
    }

    fn team(&mut self) -> Team {
        self.book.lead(LEAD).unwrap().unwrap().clone()
    }

    fn sent(&mut self, receipt: Receipt) -> Talk {
        let item = Item {
            key: Key::here(5),
            title: "Storefront".into(),
            provider: Provider::Codex,
            computer: "Studio PC".into(),
            said: Said::Sent {
                text: "Go on with the tests".into(),
                receipt,
            },
        };
        let talk = Talk::new("one".into(), 1_000, [item]);
        self.book.add(LEAD, talk.clone()).unwrap();
        talk
    }

    fn receipt(&mut self) -> Receipt {
        let talks = self.book.talks(LEAD).unwrap();
        let Said::Sent { receipt, .. } = &talks[0].entries[0].item.said else {
            panic!("a message");
        };
        receipt.clone()
    }
}

#[test]
fn a_session_lasts_with_its_links_and_messages() {
    let mut desk = Desk::new();
    desk.sent(Receipt::Queued);
    let before = desk.team();
    let mut desk = desk.restarted();
    assert_eq!(desk.team(), before);
    assert_eq!(before.revision, 1);
    assert_eq!(desk.book.talks(LEAD).unwrap().len(), 1);
    let names: Vec<_> = desk.root.path().read_dir().unwrap().collect();
    assert!(names.len() >= 2);
    for file in names {
        let text = std::fs::read(file.unwrap().path()).unwrap();
        let text = String::from_utf8_lossy(&text);
        assert!(
            !text.contains("Friday") && !text.contains("tests"),
            "It is sealed."
        );
    }
}

#[test]
fn an_old_window_can_not_change_a_session() {
    let mut desk = Desk::new();
    desk.book.pause(LEAD, 1, true).unwrap();
    assert!(desk.team().paused);
    let links = desk.team().links;
    // Pausing and resuming leaves everything as it was, but not the number.
    desk.book.pause(LEAD, 2, false).unwrap();
    assert_eq!(desk.team().revision, 3);
    for old in [0, 1, 2] {
        let set = settings("Another name", &links);
        let error = desk
            .book
            .save(LEAD, old, set, links.clone(), None)
            .unwrap_err();
        assert_eq!(error.to_string(), CHANGED);
        assert!(desk.book.retire(LEAD, old).is_err());
        assert!(desk.book.pause(LEAD, old, true).is_err());
    }
    let set = settings("Another name", &links);
    desk.book.save(LEAD, 3, set, links, None).unwrap();
    assert_eq!(desk.team().name, "Another name");
}

#[test]
fn a_pause_stays_when_someone_changes_the_links() {
    let mut desk = Desk::new();
    desk.book.pause(LEAD, 1, true).unwrap();
    let links = vec![linked(None, 5, "Storefront")];
    let set = settings("Friday release", &links);
    desk.book.save(LEAD, 2, set, links, None).unwrap();
    assert!(desk.team().paused);
}

#[test]
fn an_agent_leads_or_is_led() {
    let mut desk = Desk::new();
    // Nobody leads another lead, or itself.
    for session in [LEAD, 9] {
        let links = vec![linked(None, LEAD, "Friday release")];
        let set = settings("Next release", &links);
        assert!(
            desk.book
                .save(session, u64::from(session == LEAD), set, links, None)
                .is_err()
        );
    }
    // The agent that starts to lead leaves the session that led it.
    let origin = Origin {
        title: "Storefront".into(),
        asked: Some("Fix the dates in CSV exports".into()),
        report: None,
    };
    let set = settings("Storefront launch", &[]);
    desk.book
        .save(5, 0, set, Vec::new(), Some(origin.clone()))
        .unwrap();
    let team = desk.team();
    assert_eq!(team.revision, 2);
    assert_eq!(team.links.len(), 1);
    assert_eq!(team.links[0].title, "Release checks");
    // An open review of the first session is out of date now.
    assert_eq!(desk.book.lead(5).unwrap().unwrap().origin, Some(origin));
}

#[test]
fn an_agent_can_return_and_lead_again() {
    let mut desk = Desk::new();
    desk.sent(Receipt::Received);
    desk.book.retire(LEAD, 1).unwrap();
    assert!(desk.book.lead(LEAD).unwrap().is_none());
    assert_eq!(desk.book.leads().unwrap().count(), 0);
    // The editor finds the earlier name, goal and links.
    let earlier = desk.book.earlier(LEAD).unwrap().unwrap().clone();
    assert_eq!(earlier.name, "Friday release");
    assert_eq!(earlier.links.len(), 2);
    // It is an ordinary agent for everyone, so the number counts from nothing.
    let set = settings("Friday release", &earlier.links);
    assert!(
        desk.book
            .save(LEAD, 2, set.clone(), earlier.links.clone(), None)
            .is_err()
    );
    desk.book.save(LEAD, 0, set, earlier.links, None).unwrap();
    assert_eq!(desk.team().revision, 3);
    assert_eq!(desk.book.talks(LEAD).unwrap().len(), 1);
}

#[test]
fn the_last_known_names_change_without_a_new_revision() {
    let mut desk = Desk::new();
    let mut name = linked(None, 5, "Storefront checkout");
    name.read_only = true;
    desk.book
        .rename(LEAD, &[name, linked(None, 77, "Someone else")])
        .unwrap();
    let team = desk.restarted().team();
    assert_eq!(team.links[0].title, "Storefront checkout");
    assert!(!team.links[0].read_only, "A name changes no right.");
    assert_eq!((team.links.len(), team.revision), (2, 1));
}

#[test]
fn a_receipt_that_is_final_stays() {
    let mut desk = Desk::new();
    let talk = desk.sent(Receipt::Sending);
    assert!(talk.open());
    let key = Key::here(5);
    assert!(
        desk.book
            .settle(LEAD, "one", &key, Receipt::Queued)
            .unwrap()
    );
    assert!(
        !desk
            .book
            .settle(LEAD, "one", &key, Receipt::Queued)
            .unwrap()
    );
    assert!(
        !desk
            .book
            .settle(LEAD, "one", &Key::here(6), Receipt::Received)
            .unwrap()
    );
    let lost = Receipt::Unconfirmed { dismissed: false };
    assert!(desk.book.settle(LEAD, "one", &key, lost.clone()).unwrap());
    // The computer came back. Nobody knows more about this message.
    assert!(
        !desk
            .book
            .settle(LEAD, "one", &key, Receipt::Received)
            .unwrap()
    );
    let mut desk = desk.restarted();
    assert_eq!(desk.receipt(), lost);
    assert!(!desk.book.talks(LEAD).unwrap()[0].open());
}

#[test]
fn a_notice_goes_only_on_the_device_where_someone_read_it() {
    let mut desk = Desk::new();
    desk.sent(Receipt::Unconfirmed { dismissed: false });
    let read = |talk: &mut Talk| {
        talk.entries[0].read_on.insert("phone".into());
    };
    assert!(desk.book.edit(LEAD, "one", read).unwrap());
    let talk = desk.book.talks(LEAD).unwrap()[0].clone();
    for (device, dismissed) in [("phone", true), ("", false)] {
        let turn = talk.seen_on(device);
        let Said::Sent { receipt, .. } = &turn.items[0].said else {
            panic!("a message");
        };
        assert_eq!(*receipt, Receipt::Unconfirmed { dismissed });
    }
}

#[test]
fn old_messages_leave_the_record_and_stay_readable() {
    let mut desk = Desk::new();
    for at in 0..50 {
        desk.book
            .add(LEAD, Talk::new(format!("talk-{at}"), at, []))
            .unwrap();
    }
    let talks = desk.book.talks(LEAD).unwrap();
    assert_eq!(talks.len(), TURNS);
    assert_eq!(talks.last().unwrap().id, "talk-49");
    let first = talks[0].id.clone();
    assert!(desk.book.has_older_talks(LEAD));
    let (older, more) = desk.book.older_talks(LEAD, &first).unwrap();
    let ids: Vec<_> = older.iter().map(|talk| talk.id.as_str()).collect();
    assert_eq!(
        (ids.len(), ids[0], ids[9], more),
        (10, "talk-0", "talk-9", false)
    );
}

#[test]
fn agents_of_two_named_accounts_stay_apart() {
    use Provider::{Claude, Codex};
    let fits = |one: &str, other: &str| same_account((Claude, Some(one)), (Codex, Some(other)));
    assert!(fits("Work", "work"));
    assert!(fits("Work", "Work 2"));
    assert!(!fits("Work", "Personal"));
    assert!(!fits("Work 2", "Personal"));
    assert!(!fits("Work", "Work laptop"));
    // Most people have one account per program and never name it.
    assert!(fits("Work", "Codex"));
    assert!(fits("Claude Code", "Personal"));
    assert!(fits("Claude", "Codex"));
    assert!(same_account((Claude, None), (Codex, Some("Personal"))));
}

#[test]
fn a_review_starts_with_words_that_make_sense() {
    assert_eq!(
        draft("Release checks", " "),
        "Report progress and any blockers on Release checks."
    );
    assert_eq!(
        draft("Release checks", " Run them again\n"),
        "Run them again"
    );
    assert_eq!(
        handoff(
            "Release checks",
            "VEGA",
            "Staging passed…",
            "Update the notes."
        ),
        "Release checks on VEGA reported “Staging passed”\n\nUpdate the notes."
    );
}

#[test]
fn a_question_fits_into_one_message() {
    let reports: Vec<_> = (0..MEMBERS)
        .map(|at| {
            (
                format!("Agent {at} (Codex on VEGA), working"),
                "word ".repeat(200),
            )
        })
        .collect();
    let asked = "a".repeat(QUESTION);
    let text = question(&asked, &"p".repeat(480), &reports, 4_000);
    assert!(text.chars().count() <= 4_000, "{}", text.chars().count());
    assert!(text.starts_with(&asked) && text.contains("Agent 11"));
    let short = question("What is ready?", "", &reports[..1], 4_000);
    assert!(!short.contains("Goal:"));
}

#[test]
fn a_list_shows_only_what_its_reader_may_see() {
    let mut desk = Desk::new();
    let team = desk.team();
    let seen = summary(
        LEAD,
        &team,
        vec![Key::here(5)],
        AgentStatus::Idle,
        Provider::Claude,
        None,
    );
    assert!(seen.valid());
    assert_eq!(seen.members.len(), 1);
    const { assert!(MESSAGE < 4_000) };
}
