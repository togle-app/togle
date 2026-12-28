use super::{
    Change, Home, Kept, LetterKey, Offer, Sheet, Wish,
    list::{Shown, Trouble, Window},
};
use crate::{
    look::Look,
    made_up_host::Held,
    services::{
        ServicePanel,
        found::{
            Part,
            tests::{found_by, item, panel, share},
        },
        group::Known,
        talks::{Refused, Target},
        tests::{known, source},
    },
};
use chrono::TimeZone;
use eframe::egui::{Context, OutputCommand, Ui, vec2};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};
use togle_native_terminal::pages::inbox::{asks_for, replies, snooze_times, until, when};
use togle_native_terminal::{
    pages::inbox::{
        Card, Detail, Drafting, InboxAction, InboxFields, Mailbox, Message, show_inbox,
    },
    theme::palette,
};
use togle_session::source_links::{LinkChoice, SourceLink};
use togle_session::{
    Action, InboxCommand, InboxDiscussion, InboxItem, InboxRole, InboxTarget, InboxTurn, JobRun,
    JobState, Reply, Service, ServiceReport, group_reports::CheckStatus,
};

const WIDE: Window = Window {
    size: vec2(1200., 800.),
    narrow: false,
    geni: false,
    managing: false,
    talked: false,
    talks: true,
    notes: true,
};

/// The page of a panel, drawn like in the window.
struct Page {
    panel: ServicePanel,
    look: Look,
}

impl Page {
    fn new(panel: ServicePanel) -> Self {
        let mut page = Self {
            panel,
            look: Look::new(1200.),
        };
        page.show();
        page
    }

    fn shown(&mut self) -> Shown {
        self.panel.settle_open();
        self.panel.settle_drafts();
        let p = palette(&self.look.ctx.style().visuals);
        self.panel.shown(p, WIDE)
    }

    fn show(&mut self) {
        let shown = self.shown();
        let mut done = Vec::new();
        let mut paper = self.paper();
        let look = &mut self.look;
        look.show(|ui| draw(ui, &shown, &mut paper, &mut done));
        assert!(done.is_empty(), "{done:?}");
    }

    fn paper(&mut self) -> String {
        let key = self.opened_key();
        let paper = key.and_then(|key| self.panel.desk.papers.get(&key));
        paper.map_or_else(String::new, |paper| paper.reply.clone())
    }

    fn opened_key(&self) -> Option<LetterKey> {
        self.panel.desk.open.as_ref().map(|kept| kept.key.clone())
    }

    /// Presses the control whose name has these words.
    #[track_caller]
    fn press(&mut self, words: &str) -> Vec<InboxAction> {
        let shown = self.shown();
        let mut done = Vec::new();
        let mut paper = self.paper();
        self.look
            .show(|ui| draw(ui, &shown, &mut paper, &mut Vec::new()));
        let mut texts = self.look.texts().into_iter();
        let label = texts.find(|text| text.contains(words) && self.look.offers(text));
        let label = label.unwrap_or_else(|| panic!("no control has “{words}”"));
        self.look
            .press(&label, |ui| draw(ui, &shown, &mut paper, &mut done));
        done
    }

    fn message(&mut self) -> Message {
        match self.shown().page.detail {
            Detail::Message(message) => *message,
            _ => panic!("no letter is open"),
        }
    }

    fn open(&mut self, title: &str) {
        let shown = self.shown();
        let kept = shown.order.iter().find(|kept| kept.title == title);
        let kept = kept.unwrap_or_else(|| panic!("“{title}” is not in the list"));
        self.panel.desk.choose(kept.clone());
    }

    fn opened(&self) -> Option<&str> {
        self.panel
            .desk
            .open
            .as_ref()
            .map(|kept| kept.title.as_str())
    }

    /// The titles in the list, with the names of its parts.
    fn list(&mut self) -> Vec<(String, Vec<String>)> {
        let groups = self.shown().page.list.groups.into_iter();
        let titles = |rows: Vec<togle_native_terminal::pages::inbox::Row>| {
            rows.into_iter().map(|row| row.subject).collect()
        };
        groups
            .map(|group| (group.title, titles(group.rows)))
            .collect()
    }
}

fn draw(ui: &mut Ui, shown: &Shown, reply: &mut String, done: &mut Vec<InboxAction>) {
    let fields = InboxFields {
        search: &mut String::new(),
        reply,
    };
    let rect = ui.max_rect().with_max_y(800.);
    done.extend(show_inbox(ui, rect, &shown.page, fields));
}

fn turn(role: InboxRole, text: &str) -> InboxTurn {
    InboxTurn {
        role,
        text: text.into(),
        at: 100,
        run: None,
    }
}

fn chat(waiting: bool, turns: Vec<InboxTurn>) -> InboxDiscussion {
    InboxDiscussion {
        channel: "letter".into(),
        revision: "one".into(),
        turns,
        waiting,
        can_ask: true,
        ..InboxDiscussion::default()
    }
}

/// Where the conversation about the open letter of this computer is.
fn local(panel: &ServicePanel) -> InboxTarget {
    let kept = panel.desk.open.as_ref().expect("an open letter");
    let found = panel.found();
    let one = kept.find(&found).expect("a letter in the reports");
    match panel.target(one) {
        Some(Target::Here(target)) => target,
        _ => panic!("no conversation of this computer"),
    }
}

/// The conversation about the letter that is open.
fn talked(panel: &mut ServicePanel, view: InboxDiscussion) {
    panel.settle_open();
    let target = Target::Here(local(panel));
    let key = panel.desk.open.as_ref().unwrap().key.clone();
    panel.talks.put(key, target, view);
}

#[test]
fn a_private_draft_waits_and_a_copy_has_only_the_reply() {
    let mut inbox = panel();
    let mail = vec![InboxItem {
        draft: Some("Private draft text.".into()),
        ..item("Email update")
    }];
    found_by(&mut inbox.inbox, 3, 120, mail);
    let mut page = Page::new(inbox);
    talked(&mut page.panel, chat(false, Vec::new()));
    page.show();
    assert!(page.look.says("Next for Email update"));
    assert!(
        !page.look.says("Private draft text."),
        "nobody asked for it"
    );
    assert_eq!(page.press("Draft with Geni"), [InboxAction::Draft]);
    assert_eq!(page.panel.fill(&Context::default()), None);
    page.show();
    assert!(page.look.says("Private draft text."));

    let kept = page.panel.desk.open.clone().unwrap();
    page.panel.desk.sheet = Some(Sheet::Review(kept));
    let mut copied = Vec::new();
    let mut review = |ui: &mut Ui| {
        if let Some(Sheet::Review(kept)) = page.panel.desk.sheet.take() {
            page.panel.show_review(ui.ctx(), kept, &[]);
        }
        ui.ctx().output(|output| {
            let texts = output.commands.iter().filter_map(|command| match command {
                OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            });
            copied.extend(texts);
        });
    };
    page.look.show(&mut review);
    assert!(page.look.says("Togle can’t send it yet."));
    page.look.press("Copy email", &mut review);
    assert_eq!(copied, ["Private draft text."]);
    assert!(page.panel.desk.sheet.is_none());
    let note = page.panel.desk.note.as_ref().unwrap();
    assert_eq!(note.words, "Reply copied. Paste it in your mail.");
}

#[test]
fn a_press_opens_a_letter_and_no_check_puts_another_in_its_place() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 120, vec![item("Email update")]);
    found_by(&mut inbox.inbox, 4, 180, vec![item("Slack update")]);
    let mut page = Page::new(inbox);
    assert_eq!(page.opened(), Some("Slack update"), "the first of the list");
    let shown = page.shown();
    let second = &shown.order[1];
    assert_eq!(second.title, "Email update");
    let pressed = page.press("Email update");
    assert_eq!(pressed, [InboxAction::Open(second.key.0.clone())]);
    page.open("Email update");

    // The same check reports something else at the same place.
    found_by(&mut page.panel.inbox, 3, 180, vec![item("Replacement")]);
    let titles: Vec<_> = page.list().remove(0).1;
    assert_eq!(titles.len(), 2);
    assert!(titles.contains(&"Replacement".into()));
    let Detail::Nothing(gone) = page.shown().page.detail else {
        panic!("another letter took its place");
    };
    assert_eq!(gone.title, "This message left the Inbox");
    assert_eq!(gone.offer.unwrap().1, InboxAction::ShowAll);

    // A reply that someone wrote there is not lost.
    page.panel.desk.paper().unwrap().reply = "Mine".into();
    let Detail::Nothing(gone) = page.shown().page.detail else {
        panic!("another letter took its place");
    };
    assert_eq!(gone.offer.unwrap().1, InboxAction::CopyDraft);
}

#[test]
fn the_first_letter_makes_room_for_a_newer_one_until_someone_uses_it() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 120, vec![item("Old")]);
    let mut page = Page::new(inbox);
    assert_eq!(page.opened(), Some("Old"));
    found_by(&mut page.panel.inbox, 3, 130, vec![item("New")]);
    page.show();
    assert_eq!(page.opened(), Some("New"));
    page.panel.desk.paper().unwrap().writing = true;
    found_by(&mut page.panel.inbox, 3, 140, vec![item("Newer")]);
    page.show();
    assert_eq!(page.opened(), Some("New"), "someone writes there");
}

#[test]
fn a_letter_opens_in_the_inbox_also_after_the_next_check() {
    let mut inbox = panel();
    let mail = |titles: &[&str]| {
        let items = titles.iter().map(|title| InboxItem {
            urgent: true,
            thread: Some(format!("thread of {title}")),
            ..item(title)
        });
        items.collect::<Vec<_>>()
    };
    found_by(&mut inbox.inbox, 3, 100, mail(&["First", "Second"]));
    let key = inbox.your_turn().remove(1).key;
    // The next check found one more, and the update has another place.
    found_by(&mut inbox.inbox, 3, 200, mail(&["New", "First", "Second"]));
    // Someone looked at another part of the Inbox before.
    inbox.desk.mailbox = Mailbox::Handled;
    inbox.desk.account = Some("Home".into());
    inbox.open_letter(&key);
    let opened = |inbox: &ServicePanel| {
        let target = local(inbox).update.unwrap();
        (target.job, target.checked_at, target.index)
    };
    assert_eq!(opened(&inbox), (3, 200, 2));
    assert!(inbox.desk.reading);
    let found = inbox.found();
    assert!(inbox.rows(&found).iter().any(|row| row.key == key));
    // One that is gone changes nothing.
    inbox.open_letter(&LetterKey("gone".into()));
    assert_eq!(opened(&inbox), (3, 200, 2));
}

#[test]
fn a_removed_agent_leaves_no_page_no_updates_and_no_badge() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 120, vec![item("Email update")]);
    found_by(&mut inbox.inbox, 4, 120, vec![item("Slack update")]);
    let mut page = Page::new(inbox);
    let titles = |page: &mut Page| page.list().into_iter().flat_map(|(_, rows)| rows).count();
    page.open("Email update");
    page.panel.desk.reading = true;
    page.panel.desk.paper().unwrap().reply = "Mine".into();
    // Another agent goes, and the open letter stays.
    page.panel.removed(5);
    page.show();
    assert_eq!(page.opened(), Some("Email update"));
    assert!(page.panel.desk.reading);
    page.panel.removed(3);
    assert!(page.panel.desk.open.is_none() && !page.panel.desk.reading);
    assert!(page.panel.desk.papers.is_empty());
    assert_eq!(titles(&mut page), 1);
    assert_eq!(
        page.panel.every_letter().len(),
        1,
        "the badge counts the others"
    );
    // The other page removed the last one.
    page.open("Slack update");
    page.panel.jobs = Some(known(Vec::new()));
    page.panel.forget_removed();
    assert!(page.panel.desk.open.is_none());
    assert!(page.panel.inbox.reports.is_empty());
}

#[test]
fn the_tabs_the_filters_and_the_search_choose_what_the_list_shows() {
    let mut inbox = panel();
    let mail = vec![
        InboxItem {
            sender: Some("Maya Chen".into()),
            draft: Some("Yes".into()),
            ..item("Can we ship?")
        },
        InboxItem {
            handled: true,
            ..item("Done")
        },
    ];
    found_by(&mut inbox.inbox, 3, 100, mail);
    found_by(&mut inbox.inbox, 4, 200, vec![item("Lunch")]);
    let shared = serde_json::json!({"items": [
        {"title": "Broken build", "source": "Jira · Home", "next": "Look", "urgent": false,
         "checked_at": 150},
    ]});
    share(&mut inbox, shared);
    let mut page = Page::new(inbox);
    let list = |rows: &[(&str, &[&str])]| {
        let rows = rows.iter().map(|(title, rows)| {
            let rows = rows.iter().map(|row| (*row).to_owned());
            ((*title).to_owned(), rows.collect::<Vec<_>>())
        });
        rows.collect::<Vec<_>>()
    };
    let priority = [
        ("Your turn", &["Can we ship?"][..]),
        ("Worth knowing", &["Lunch", "Broken build"][..]),
    ];
    assert_eq!(page.list(), list(&priority));
    page.panel.desk.turn(Mailbox::All);
    let all = ["Lunch", "Broken build", "Can we ship?", "Done"];
    assert_eq!(page.list(), list(&[("All messages", &all)]));
    page.panel.desk.turn(Mailbox::Handled);
    assert_eq!(page.list(), list(&[("Handled", &["Done"])]));
    page.panel.desk.turn(Mailbox::Later);
    assert!(page.list().is_empty());
    let nothing = page.shown().page.list.nothing.unwrap();
    assert_eq!(nothing.title, "Nothing snoozed");

    page.panel.desk.turn(Mailbox::All);
    let shown = page.shown();
    assert_eq!(shown.accounts, ["Work", "Home"]);
    let all = [Service::Email, Service::Slack, Service::Jira];
    assert_eq!(shown.sources, all);
    page.panel.desk.account = Some("Home".into());
    assert_eq!(page.shown().sources, [Service::Jira]);
    assert_eq!(page.list(), list(&[("All messages", &["Broken build"])]));
    page.panel.desk.account = None;
    page.panel.desk.source = Some(Service::Slack);
    assert_eq!(page.list(), list(&[("All messages", &["Lunch"])]));
    page.panel.desk.source = None;
    for (words, title) in [
        ("maya", "Can we ship?"),
        ("jira", "Broken build"),
        ("next for done", "Done"),
    ] {
        page.panel.desk.search = Some(words.into());
        assert_eq!(page.list(), list(&[("All messages", &[title])]), "{words}");
    }
    page.panel.desk.search = Some("nobody".into());
    let nothing = page.shown().page.list.nothing.unwrap();
    assert_eq!(nothing.title, "No messages found");
}

#[test]
fn what_someone_writes_stays_with_the_letter() {
    let mut inbox = panel();
    let mail = |title: &str| {
        vec![InboxItem {
            draft: Some("From the agent".into()),
            ..item(title)
        }]
    };
    found_by(&mut inbox.inbox, 3, 100, mail("Question"));
    let mut page = Page::new(inbox);
    assert!(!page.panel.has_unfinished_input());
    page.panel.fill(&Context::default());
    assert_eq!(page.paper(), "From the agent");
    assert!(
        !page.panel.has_unfinished_input(),
        "the report still has it"
    );
    page.panel.desk.paper().unwrap().reply = "Mine".into();
    assert!(page.panel.has_unfinished_input());
    let row = page.shown().page.list.groups.remove(0).rows.remove(0);
    assert!(row.draft && row.words == "Mine");

    // The next check gives the letter another key.
    let key = page.opened_key().unwrap();
    found_by(&mut page.panel.inbox, 3, 200, mail("Question"));
    assert_eq!(page.message().subject, "Question");
    assert_ne!(page.opened_key().unwrap(), key);
    assert_eq!(page.paper(), "Mine");
    // With words in the box, the agent gets them.
    let (words, drafts) = page.panel.fill(&Context::default()).unwrap();
    assert_eq!(words, "Improve this reply and keep what it says:\nMine");
    assert_eq!(drafts, 0);
}

#[test]
fn a_finished_draft_never_replaces_words_without_a_press() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 100, vec![item("Question")]);
    let mut page = Page::new(inbox);
    let paper = page.panel.desk.paper().unwrap();
    paper.reply = "Mine".into();
    paper.drafting = Some(1);
    let first = turn(InboxRole::Draft, "First");
    talked(&mut page.panel, chat(true, vec![first.clone()]));
    let message = page.message();
    assert!(message.reply.unwrap().drafting == Drafting::Busy);
    assert_eq!(page.paper(), "Mine");

    let second = turn(InboxRole::Draft, "Second");
    talked(&mut page.panel, chat(false, vec![first, second]));
    page.show();
    assert_eq!(page.paper(), "Mine");
    let notices = page.message().notices;
    let offered = notices.last().unwrap();
    assert_eq!(offered.words, "Geni suggests: “Second”");
    assert_eq!(offered.actions[0].1, InboxAction::Suggestion(true));
    let pressed = page.press("Replace my draft");
    assert_eq!(pressed, [InboxAction::Suggestion(true)]);
    let key = page.opened_key().unwrap();
    page.panel.suggestion(key.clone(), true);
    assert_eq!(page.paper(), "Second");
    let (words, offer) = page.panel.desk.note.take().unwrap().offer.unwrap();
    assert_eq!((words, offer), ("Undo", Offer::Write(key, "Mine".into())));

    // One that never came leaves the box alone.
    page.panel.desk.paper().unwrap().drafting = Some(2);
    page.show();
    assert_eq!(page.paper(), "Second");
    assert!(page.panel.desk.paper().unwrap().drafting.is_none());
}

/// INB-03. A press in the conversation about a letter fills only its box, and
/// the words that were there can come back.
#[test]
fn a_reply_from_the_conversation_goes_into_the_box_of_its_letter() {
    let mut inbox = panel();
    let rows = vec![item("Question"), item("Another")];
    found_by(&mut inbox.inbox, 3, 100, rows);
    let mut page = Page::new(inbox);
    let first = page.opened_key().unwrap();
    let other = {
        let found = page.panel.found();
        let other = found.iter().find(|one| one.key != first);
        other.unwrap().key.clone()
    };
    assert!(!page.panel.find_letter(&other).unwrap().drafted);
    page.panel.use_reply(&other, "Yes, Friday.");
    page.show();
    assert_eq!(page.opened_key(), Some(other.clone()));
    assert_eq!(page.paper(), "Yes, Friday.");
    assert!(page.panel.find_letter(&other).unwrap().drafted);
    assert!(!page.panel.find_letter(&first).unwrap().drafted);

    page.panel.desk.paper().unwrap().reply = "Mine".into();
    page.panel.use_reply(&other, "Geni’s");
    assert_eq!(page.paper(), "Geni’s");
    let (_, offer) = page.panel.desk.note.take().unwrap().offer.unwrap();
    assert_eq!(offer, Offer::Write(other.clone(), "Mine".into()));

    // Its own computer has to change a draft that holds something private.
    page.panel.desk.paper().unwrap().locked = true;
    page.panel.use_reply(&other, "Other words");
    assert_eq!(page.paper(), "Geni’s");
    page.panel.use_reply(&LetterKey::from_id("9/gone"), "Lost");
    assert_eq!(page.paper(), "Geni’s");
}

#[test]
fn a_read_that_fails_says_so_and_offers_to_try_again() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 100, vec![item("Question")]);
    let mut page = Page::new(inbox);
    talked(&mut page.panel, chat(false, Vec::new()));
    assert!(page.message().notices.is_empty());
    let key = page.opened_key().unwrap();
    page.panel.talks.fail(&key, "No answer");
    let notices = page.message().notices;
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].words, "No answer");
    assert_eq!(notices[0].actions[0].1, InboxAction::Retry);
    assert_eq!(page.press("Try again"), [InboxAction::Retry]);

    // Another device wrote something else than what stands here.
    let paper = page.panel.desk.paper().unwrap();
    paper.reply = "Mine".into();
    paper.other = Some("Theirs".into());
    let notices = page.message().notices;
    let changed = notices.last().unwrap();
    assert_eq!(changed.words, "Another device changed this draft.");
    let actions: Vec<_> = changed.actions.iter().map(|one| one.1.clone()).collect();
    assert_eq!(actions, [InboxAction::Keep(false), InboxAction::Keep(true)]);
}

#[test]
fn a_letter_that_waits_is_in_later_until_someone_brings_it_back() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 100, vec![item("Question")]);
    let mut page = Page::new(inbox);
    let key = page.opened_key().unwrap();
    let ctx = Context::default();
    let tomorrow = chrono::Utc::now().timestamp() + 86_400;
    let words = "Snoozed until Tomorrow · 9 AM".to_owned();
    page.panel.snooze(&ctx, key.clone(), Some(tomorrow), words);
    assert!(page.list().is_empty(), "it left Priority");
    let note = page.panel.desk.note.take().unwrap();
    assert_eq!(note.words, "Snoozed until Tomorrow · 9 AM");
    let undo = Offer::Restore(key.clone(), Change::Later(None));
    assert_eq!(note.offer.unwrap(), ("Undo", undo));
    page.panel.desk.turn(Mailbox::Later);
    assert_eq!(page.list()[0], ("Snoozed".into(), vec!["Question".into()]));
    page.panel.restore(&ctx, key, Change::Later(None));
    assert!(page.list().is_empty());
    page.panel.desk.turn(Mailbox::Priority);
    assert_eq!(page.list().len(), 1);
}

#[test]
fn a_letter_marked_as_handled_leaves_priority_and_can_come_back() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 100, vec![item("Question")]);
    let mut page = Page::new(inbox);
    let key = page.opened_key().unwrap();
    let ctx = Context::default();
    page.panel.handle(&ctx, key.clone(), true);
    assert!(page.list().is_empty());
    let note = page.panel.desk.note.take().unwrap();
    assert_eq!(note.words, "Marked as handled");
    page.panel.desk.turn(Mailbox::Handled);
    assert_eq!(page.list()[0].1, ["Question"]);
    let Some((_, Offer::Restore(key, before))) = note.offer else {
        panic!("no way back");
    };
    page.panel.restore(&ctx, key, before);
    assert!(page.list().is_empty());
    page.panel.desk.turn(Mailbox::Priority);
    assert_eq!(page.list().len(), 1);
}

#[test]
fn matches_of_another_view_are_one_press_away() {
    let mut inbox = panel();
    let mail = vec![InboxItem {
        handled: true,
        ..item("Old invoice")
    }];
    found_by(&mut inbox.inbox, 3, 100, mail);
    let mut page = Page::new(inbox);
    page.panel.desk.search = Some("invoice".into());
    let nothing = page.shown().page.list.nothing.unwrap();
    assert_eq!(nothing.title, "No matches in this view");
    let (words, action) = nothing.offer.unwrap();
    assert_eq!(words, "Show matching messages");
    assert_eq!(action, InboxAction::ShowMatches);
    page.panel.desk.turn(Mailbox::All);
    assert_eq!(page.list()[0].1, ["Old invoice"]);
}

#[test]
fn a_mark_shows_at_once_and_goes_back_when_the_computer_refuses() {
    let host = Held::start(|_| Some(Reply::Error("This message changed.".into())));
    let (mut client, _window) = host.client();
    // A window asks first what its host can do.
    client.call(togle_session::Action::HostInfo).unwrap();
    let ctx = Context::default();
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 150, vec![item("Invoice")]);
    let mut page = Page::new(inbox);
    page.open("Invoice");
    let key = page.opened_key().unwrap();
    let inbox = &mut page.panel;
    for wanted in [Change::Handled(true), Change::Handled(false)] {
        inbox.restore(&ctx, key.clone(), wanted);
        for _ in 0..20 {
            inbox.settle_wishes(&ctx, &mut client);
            inbox.marked(&ctx, &mut client);
            assert_eq!(inbox.desk.wished(&key), Some(wanted));
        }
    }
    // The second mark is about what comes of the first.
    assert_eq!(inbox.desk.marked.len(), 1);
    host.hold(false);
    Held::until(|| {
        inbox.marked(&ctx, &mut client);
        inbox.desk.marked.is_empty().then_some(())
    });
    assert_eq!(host.asked(), ["SetInboxHandled"; 2]);
    assert_eq!(inbox.desk.wished(&key), None);
    assert_eq!(inbox.error.as_deref(), Some("This message changed."));
}

/// The letter of a made-up computer. Like the real one, it refuses a change that
/// is about another state of the letter.
#[derive(Default)]
struct Letter {
    version: u64,
    handled: bool,
    snoozed: Option<i64>,
    task: Option<u64>,
    refused: usize,
}

impl Letter {
    fn report(&self) -> ServiceReport {
        let mut inbox = panel().inbox;
        let one = InboxItem {
            state_version: self.version,
            handled: self.handled,
            snoozed: self.snoozed,
            ..item("Invoice")
        };
        found_by(&mut inbox, 3, 150, vec![one]);
        inbox.reports.remove(&3).unwrap().report.unwrap()
    }

    fn talk(&self) -> InboxDiscussion {
        InboxDiscussion {
            revision: format!("{} {:?}", self.version, self.task),
            task: self.task,
            ..chat(false, Vec::new())
        }
    }

    fn answer(&mut self, action: Action) -> Reply {
        let here = self.talk().revision;
        let update = match &action {
            Action::Inbox { target, .. } => target.update,
            Action::SetInboxHandled { update, .. } => Some(*update),
            _ => None,
        };
        let about = match &action {
            Action::Inbox {
                command:
                    InboxCommand::Snooze { revision, .. }
                    | InboxCommand::SetHandled { revision, .. }
                    | InboxCommand::CreateTask { revision, .. },
                ..
            } => Some(revision.clone()),
            _ => None,
        };
        let old = update.is_some_and(|update| update.version != self.version);
        if old || about.is_some_and(|about| about != here) {
            self.refused += usize::from(!matches!(
                action,
                Action::Inbox {
                    command: InboxCommand::Read,
                    ..
                }
            ));
            return Reply::Error("The update changed. Open it again.".into());
        }
        match action {
            Action::ScheduledJobs => Reply::ScheduledJobs(panel().jobs.unwrap()),
            Action::ServiceReports { .. } => Reply::ServiceReports(vec![self.report()]),
            Action::SetInboxHandled { handled, .. } => {
                self.version += 1;
                (self.handled, self.snoozed) = (handled, None);
                Reply::InboxHandled {
                    report: self.report(),
                    unread: 0,
                }
            }
            Action::Inbox { command, .. } => {
                match command {
                    InboxCommand::Snooze { until, .. } => {
                        self.version += 1;
                        (self.handled, self.snoozed) = (false, until);
                    }
                    InboxCommand::CreateTask { .. } => self.task = Some(9),
                    _ => {}
                }
                Reply::InboxDiscussion(self.talk())
            }
            _ => Reply::Ok,
        }
    }
}

/// Someone presses again while the computer still works on the first change of
/// the letter, and nobody else changes anything.
#[test]
fn a_second_change_of_a_letter_waits_for_the_first_and_is_not_refused() {
    let later = Change::Later(Some(chrono::Utc::now().timestamp() + 86_400));
    let back = Change::Later(None);
    let done = Change::Handled(true);
    // Without a first mark, someone makes a task of the letter.
    for (first, then) in [
        (Some(later), back),
        (Some(later), done),
        (Some(done), later),
        (Some(done), Change::Handled(false)),
        (None, later),
    ] {
        let letter = Arc::new(Mutex::new(Letter::default()));
        let kept = Arc::clone(&letter);
        let host = Held::start(move |action| Some(kept.lock().unwrap().answer(action)));
        let (mut client, _window) = host.client();
        client.call(Action::HostInfo).unwrap();
        let ctx = Context::default();
        let mut inbox = panel();
        found_by(&mut inbox.inbox, 3, 150, vec![item("Invoice")]);
        let mut page = Page::new(inbox);
        page.open("Invoice");
        let key = page.opened_key().unwrap();
        let view = letter.lock().unwrap().talk();
        let revision = view.revision.clone();
        talked(&mut page.panel, view);

        let inbox = &mut page.panel;
        match first {
            Some(first) => {
                inbox.restore(&ctx, key.clone(), first);
                inbox.settle_wishes(&ctx, &mut client);
                assert!(inbox.desk.wishes[&key].told.is_some());
            }
            None => {
                let title = None;
                let task = InboxCommand::CreateTask { revision, title };
                assert!(inbox.tell(&ctx, &mut client, task));
            }
        }
        inbox.restore(&ctx, key.clone(), then);
        for _ in 0..20 {
            inbox.settle(&ctx, &mut client);
            inbox.settle_wishes(&ctx, &mut client);
            assert_eq!(inbox.desk.wished(&key), Some(then));
            assert!(inbox.desk.wishes[&key].told.is_none());
            assert!(inbox.saving(), "someone who quits now loses it");
        }

        // Another page is open now, which only settles what is on its way.
        host.hold(false);
        Held::until(|| {
            inbox.settle(&ctx, &mut client);
            let letter = letter.lock().unwrap();
            assert_eq!(letter.refused, 0, "{first:?}, {then:?}");
            let real = match then {
                Change::Handled(handled) => letter.handled == handled,
                Change::Later(until) => letter.snoozed == until,
            };
            let changes = if first.is_some() { 2 } else { 1 };
            (real && letter.version == changes).then_some(())
        });
        Held::until(|| {
            inbox.settle(&ctx, &mut client);
            (!inbox.saving()).then_some(())
        });
        assert_eq!(inbox.desk.wished(&key), Some(then));
        assert!(inbox.error.is_none());
        assert_eq!(letter.lock().unwrap().task.is_some(), first.is_none());
    }
}

/// A computer refuses the first mark. The one that someone made meanwhile is
/// about what is true now, so it still goes out.
#[test]
fn a_refused_mark_leaves_the_next_one() {
    let mut page = Page::new({
        let mut inbox = panel();
        found_by(&mut inbox.inbox, 3, 150, vec![item("Invoice")]);
        inbox
    });
    page.open("Invoice");
    let key = page.opened_key().unwrap();
    let refuse = |inbox: &mut ServicePanel| {
        inbox.refused(Refused {
            key: key.clone(),
            command: InboxCommand::Snooze {
                revision: "one".into(),
                until: None,
            },
            words: "The update changed.".into(),
        });
    };
    let inbox = &mut page.panel;
    let change = Change::Handled(true);
    inbox.restore(&Context::default(), key.clone(), change);
    refuse(inbox);
    assert_eq!(inbox.desk.wished(&key), Some(change));
    let told = Some(Instant::now());
    inbox.desk.wishes.insert(key.clone(), Wish { change, told });
    refuse(inbox);
    assert_eq!(inbox.desk.wished(&key), None);
}

#[test]
fn another_computer_decides_who_can_answer_its_letters() {
    let mut inbox = panel();
    let access = serde_json::json!({"grant": "grant", "target": {"job": 8, "version": 1,
        "update": {"job": 8, "checked_at": 150, "published_run": 2, "index": 0, "version": 1}}});
    let shared = serde_json::json!({"items": [
        {"title": "Open", "source": "Jira · Home", "next": "Look", "urgent": true,
         "checked_at": 150, "access": access},
        {"title": "Sealed", "source": "Email · Home", "next": "Read", "urgent": false,
         "checked_at": 140},
    ]});
    share(&mut inbox, shared);
    let mut page = Page::new(inbox);
    page.open("Sealed");
    let Detail::Summary(sealed) = page.shown().page.detail else {
        panic!("only its summary is shared");
    };
    assert_eq!(
        sealed.note,
        "To open the conversation or reply, enable Allow Inbox conversations on VEGA."
    );
    assert_eq!(sealed.words, "Read");

    page.open("Open");
    let open = page.message();
    assert_eq!(open.reply.unwrap().target, "Comment on this issue");
    assert_eq!(open.handled, Some(false));
    assert!(open.task.is_none(), "only its own computer makes a task");
    assert!(matches!(open.card, Some(Card::Said(said)) if said.task.is_none()));

    // The list shows what someone marked before the other computer says so.
    let key = page.opened_key().unwrap();
    let wish = Wish {
        change: Change::Handled(true),
        told: Some(Instant::now()),
    };
    page.panel.desk.wishes.insert(key.clone(), wish);
    assert_eq!(page.list()[0].1, ["Sealed"]);
    assert!(page.panel.your_turn().is_empty());
    // It refused, and the letter is back.
    page.panel.refused(Refused {
        key,
        command: InboxCommand::SetHandled {
            revision: "one".into(),
            handled: true,
        },
        words: "Inbox access or this message changed. Open the latest report.".into(),
    });
    assert!(page.panel.desk.wishes.is_empty());
    assert_eq!(page.panel.your_turn().len(), 1);
}

#[test]
fn a_problem_leads_to_the_agent_or_to_its_computer() {
    let mut inbox = panel();
    found_by(&mut inbox.inbox, 3, 100, vec![item("Question")]);
    inbox.jobs.as_mut().unwrap().jobs[0].latest = Some(JobRun {
        id: 9,
        at: 0,
        state: JobState::Failed,
        session: None,
        notice: Some("Sign in again. Open a terminal".into()),
    });
    let check = CheckStatus {
        source: "Slack · Home".into(),
        service: Service::Slack,
        state: Some(JobState::Finished),
        checked_at: Some(100),
        enabled: true,
        next_at: None,
        partial: false,
        assignment: 0,
        job: None,
        paused: false,
        github: None,
        held: true,
    };
    let known = Known {
        name: "VEGA".into(),
        checks: vec![check],
        away: true,
        scope: "scope".into(),
    };
    inbox.group.known.insert("vps".into(), known);
    let mut page = Page::new(inbox);
    let shown = page.shown();
    assert_eq!(
        shown.page.list.trouble,
        [
            "Work · Email · Sign in again",
            "Home · Slack · VEGA is offline",
        ]
    );
    let leads = [
        Trouble::Ask("Check my Work inbox".into()),
        Trouble::Device("vps".into()),
    ];
    assert_eq!(shown.troubles, leads);
    page.panel.desk.account = Some("Home".into());
    assert_eq!(page.shown().troubles, leads[1..]);
    // There are no messages, and no agent can read anything now.
    let nobody = |page: &mut Page| {
        let nobody = page.shown().page.list.nobody;
        nobody.map(|one| (one.what, one.why))
    };
    assert_eq!(nobody(&mut page), Some(("inbox".into(), None)));
    page.panel.desk.source = Some(Service::Slack);
    let away = Some("VEGA is offline".to_owned());
    assert_eq!(nobody(&mut page), Some(("Slack".into(), away)));
    // What an agent said before stays there to read.
    page.panel.desk.source = None;
    page.panel.desk.account = None;
    assert_eq!(nobody(&mut page), None);
}

#[test]
fn a_check_that_waits_for_a_choice_says_what_to_choose() {
    let mut inbox = panel();
    let choice = LinkChoice {
        key: "first".into(),
        name: "ada@example.org".into(),
    };
    let link = SourceLink::Choose {
        offer: "shown".into(),
        choices: vec![choice],
    };
    inbox.jobs.as_mut().unwrap().source_links.insert(3, link);
    let mut page = Page::new(inbox);
    // The line names the check once.
    assert_eq!(
        page.shown().page.list.trouble,
        ["Work · Email · Choose a mailbox"]
    );
    page.panel.desk.account = Some("Work".into());
    page.panel.desk.source = Some(Service::Email);
    let nobody = page.shown().page.list.nobody.expect("Nothing to read");
    let (title, words) = nobody.list;
    assert_eq!(title, "Choose a mailbox");
    assert_eq!(words, "Pick one to run the check.");
    // Togle keeps no conversation yet, so there is no terminal to offer.
    assert!(!nobody.recover[0].terminal);
    let jobs = page.panel.jobs.as_mut().unwrap();
    jobs.account_terminals.insert(3);
    let nobody = page.shown().page.list.nobody.expect("Nothing to read");
    assert!(nobody.recover[0].terminal);
}

#[test]
fn the_start_page_shows_while_nobody_reads_a_message() {
    let mut page = Page::new(panel());
    assert!(!page.panel.starts());
    page.panel.jobs = Some(known(vec![source(5, Service::Calendar)]));
    assert!(page.panel.starts(), "a calendar has no messages");
}

#[test]
fn a_kept_letter_is_found_again_only_when_nothing_else_has_its_title() {
    let mut inbox = panel();
    let kept = Kept {
        key: LetterKey("old".into()),
        home: Home::Here(3),
        title: "Twice".into(),
    };
    found_by(&mut inbox.inbox, 3, 100, vec![item("Twice")]);
    found_by(&mut inbox.inbox, 4, 100, vec![item("Twice")]);
    assert!(kept.find(&inbox.found()).is_some());
    let both = vec![item("Twice"), item("Twice")];
    found_by(&mut inbox.inbox, 3, 100, both);
    assert!(kept.find(&inbox.found()).is_none());
}

#[test]
fn times_and_the_words_around_a_reply_fit_the_service() {
    let now = chrono::DateTime::from_timestamp(1_800_000_000, 0).unwrap();
    let hours = |hours: i64| when(Some(now.timestamp() - hours * 3600), &chrono_tz::UTC, now);
    assert_eq!(now.to_rfc3339(), "2027-01-15T08:00:00+00:00");
    assert_eq!(hours(1), "7:00 AM");
    assert_eq!(hours(9), "Yesterday");
    assert_eq!(hours(24 * 6), "Sat");
    assert_eq!(hours(24 * 7), "Jan 8");
    assert_eq!(when(None, &chrono_tz::UTC, now), "");

    let morning = chrono::DateTime::from_timestamp(1_800_003_600 + 86_400, 0).unwrap();
    assert_eq!(
        until(morning.timestamp(), &chrono_tz::UTC, now),
        "Tomorrow · 9 AM"
    );

    let mail = replies(Some(Service::Email), Some("Maya Chen"), None);
    assert_eq!(
        (&*mail.target, &*mail.hint),
        ("Reply to Maya Chen", "Reply to Maya…")
    );
    assert_eq!(mail.to, "To Maya Chen");
    let slack = replies(Some(Service::Slack), Some("Maya Chen"), None);
    assert_eq!(slack.to, "Reply in this thread");
    let channel = replies(Some(Service::Slack), Some("Maya Chen"), Some("#launch"));
    assert_eq!(channel.target, "Reply in #launch");
    let jira = replies(Some(Service::Jira), None, None);
    assert_eq!(
        (&*jira.target, &*jira.review),
        ("Comment on this issue", "Review comment")
    );
    assert_eq!(asks_for(Some(Service::Jira), ""), "Draft a comment");
    let long = asks_for(Some(Service::Email), &"ä".repeat(3000));
    assert_eq!(long.chars().count(), 2000);
}

#[test]
fn the_card_of_a_letter_says_that_it_is_a_summary() {
    let mut inbox = panel();
    let mail = InboxItem {
        due: Some("3 PM".into()),
        sender: Some("Maya Chen".into()),
        ..item("Question")
    };
    found_by(&mut inbox.inbox, 3, 100, vec![mail]);
    let mut page = Page::new(inbox);
    let message = page.message();
    let Some(Card::Said(said)) = message.card else {
        panic!("no card");
    };
    assert_eq!(said.words, "Next for Question");
    let (_, note) = message.note.unwrap();
    assert_eq!(
        note,
        "This is your agent’s summary. The full email stays in your mail."
    );
    assert_eq!(message.handled, Some(false));
    let found = page.panel.found();
    assert_eq!(found[0].part, Part::Turn);
}

#[test]
fn the_snooze_offers_times_that_are_still_to_come() {
    let at = |day: u32, hour: u32| {
        chrono_tz::Europe::Berlin
            .with_ymd_and_hms(2026, 9, day, hour, 0, 0)
            .unwrap()
    };
    // Tuesday morning.
    let words: Vec<_> = snooze_times(at(15, 9))
        .into_iter()
        .map(|one| one.0)
        .collect();
    assert_eq!(
        words,
        [
            "Later today · 3 PM",
            "Tomorrow · 9 AM",
            "Next Monday · 9 AM"
        ]
    );
    let evening = snooze_times(at(15, 17));
    assert_eq!(evening[0].0, "Later today · 8 PM");
    assert!(evening.iter().all(|one| one.1 > at(15, 17).timestamp()));
    // Sunday: tomorrow is Monday, so the third offer is the one after.
    let sunday = snooze_times(at(20, 10));
    assert_eq!(sunday[2].1, at(28, 9).timestamp());
    let late = snooze_times(at(15, 23));
    assert_eq!(late.len(), 2);
}
