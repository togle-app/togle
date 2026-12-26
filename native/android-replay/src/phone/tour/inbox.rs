//! What the made-up computers say about the Inbox, and steps through it.
use super::{Tour, sample::Work};
use crate::phone::{Operation, Update};
use anyhow::{Result, anyhow};
use std::time::Duration;
use togle_session::{
    DeviceInboxResult, InboxAccess, InboxCommand, InboxDiscussion, InboxNote, InboxRole,
    InboxTarget, InboxTurn,
};

/// What the made-up computer keeps with its messages.
#[derive(Default)]
pub struct Letters {
    /// Someone turned Share Inbox with phone off.
    pub withheld: bool,
    /// How often the phone got the permission again.
    pub renewed: usize,
    /// The replies that someone writes get no answer.
    silent: bool,
    kept: Vec<(InboxTarget, Kept)>,
}

#[derive(Default)]
struct Kept {
    note: InboxNote,
    turns: Vec<InboxTurn>,
    task: Option<u64>,
}

impl Letters {
    /// The permission that the phone has now. It is another one every time.
    pub fn grant(&self) -> String {
        ["c", "d", "e"][self.renewed].repeat(32)
    }

    fn kept(&mut self, target: InboxTarget) -> &mut Kept {
        let at = self.kept.iter().position(|(one, _)| *one == target);
        let at = at.unwrap_or_else(|| {
            self.kept.push((target, Kept::default()));
            self.kept.len() - 1
        });
        &mut self.kept[at].1
    }

    /// Links a new task to its message. False without a current permission or
    /// for a message that has a task.
    pub fn makes(&mut self, source: &InboxAccess, task: u64) -> bool {
        let shared = !self.withheld && source.grant == self.grant();
        let kept = self.kept(source.target);
        let makes = shared && kept.task.is_none();
        if makes {
            kept.task = Some(task);
        }
        makes
    }
}

/// Comes before the answers that all areas share. It hands back what it does
/// not answer.
pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    let (host, request) = match operation {
        Operation::Inbox(host, request) => (host, request),
        operation => return Err(Box::new(operation)),
    };
    if work.letters.silent && matches!(request.command, InboxCommand::Write { .. }) {
        return Ok(Err(anyhow!("The computer does not answer.")));
    }
    let at = work.now;
    let kept = work.letters.kept(request.access.target);
    match &request.command {
        InboxCommand::Write { version, text } => {
            kept.note.reply.clone_from(text);
            kept.note.version = version + 1;
        }
        InboxCommand::Ask { draft: true, .. } => kept.turns.push(InboxTurn {
            role: InboxRole::Draft,
            text: "Hi Maya, Friday works. I’ll confirm once the last check passes.".into(),
            at,
            run: None,
        }),
        _ => {}
    }
    let view = InboxDiscussion {
        channel: "tour".into(),
        revision: "r1".into(),
        can_ask: true,
        note: Some(kept.note.clone()),
        turns: kept.turns.clone(),
        task: kept.task,
        ..InboxDiscussion::default()
    };
    let result = DeviceInboxResult::Discussion(view);
    Ok(Ok(Update::Inbox(host, request, result)))
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_the_inbox() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.);
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.picture("inbox-list");
    tour.press("Check status");
    tour.see("Checks only read.");
    tour.picture("inbox-status");
    tour.press("Close dialog");
    tour.press("Compose email");
    tour.see("Review email");
    tour.picture("inbox-compose");
    tour.press("Cancel");
    tour.press("MC Maya Chen");
    tour.picture("inbox-open");

    // The conversation about the message covers its page, as Ask Geni does.
    tour.press("Ask Geni here");
    tour.see("How can I help here?");
    tour.rest(0.5);
    tour.picture("inbox-thread");
    tour.press("Draft a reply");
    tour.see("Use this draft");
    tour.rest(0.5);
    tour.picture("inbox-thread-draft");
    tour.press("Use this draft");
    tour.see("Make task");
    tour.see("Hi Maya, Friday works.");

    // A thread leads to the form of a new task.
    tour.press("Back to list");
    tour.press("SR Sofia Reed");
    tour.press("Ask Geni here");
    tour.see("Summarize this thread");
    tour.rest(0.5);
    tour.picture("inbox-thread-slack");
    tour.press("Create a task");
    tour.see("Work · Studio PC");
    tour.rest(0.5);
    tour.picture("inbox-thread-task");
}

/// Geni's wording waits for a choice when the box has words already.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_second_wording() {
    const MINE: &str = "Friday is fine by me";
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.);
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("MC Maya Chen");
    tour.see("Make task");
    tour.focus("Reply to Maya Chen");
    tour.write(MINE);
    tour.press("Improve draft");
    tour.see("Geni suggests: “Hi Maya, Friday works.");
    tour.see(MINE);
    tour.rest(0.5);
    tour.picture("inbox-suggests");
    tour.press("Keep mine");
    tour.see(MINE);
    let there = |tour: &Tour, words: &str| tour.texts().iter().any(|text| text.contains(words));
    assert!(!there(&tour, "Geni suggests"));

    tour.press("Improve draft");
    tour.press("Replace my draft");
    tour.see("Draft added");
    assert!(!there(&tour, MINE), "{:#?}", tour.texts());
    tour.picture("inbox-replaced");
    tour.press("Undo");
    tour.see(MINE);
}

/// A reply reaches its computer before the mark. One that got no answer is
/// there after a stop of the app, and goes out from any page.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_replies_that_wait() {
    const WRITE: &str = "inbox studio-pc Write";
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.);
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("MC Maya Chen");
    tour.see("Make task");
    tour.focus("Reply to Maya Chen");
    tour.write("Friday is fine by me");
    tour.press("Mark handled");
    tour.asks("inbox studio-pc SetHandled", 0, Duration::ZERO);
    let asked = tour.asked("inbox studio-pc");
    let first = |kind: &str| asked.iter().position(|line| line.contains(kind));
    let reply = first("Write").expect("the reply");
    assert!(Some(reply) < first("SetHandled"), "{asked:#?}");
    tour.see("Marked as handled");
    tour.picture("inbox-reply-handled");

    tour.work.lock().unwrap().letters.silent = true;
    tour.press("AL Avery Lin");
    tour.see("Make task");
    tour.focus("Reply to Avery Lin");
    tour.write("Juniper at seven works");
    let before = tour.asked(WRITE).len();
    tour.press("Back to list");
    tour.asks(WRITE, before, Duration::ZERO);
    tour.rest(1.);
    tour.work.lock().unwrap().letters.silent = false;
    let before = tour.asked(WRITE).len();
    tour.restart();
    let asked = tour.asks(WRITE, before, Duration::from_secs(20));
    let last = asked.last().expect("the reply");
    assert!(last.contains("version: 0") && last.contains("Juniper at seven works"));
    tour.press("Inbox");
    tour.see("Juniper at seven works");
    tour.rest(1.);
    tour.picture("inbox-reply-after-restart");
    assert_eq!(tour.asked(WRITE).len(), asked.len());
}

/// A task from a message opens on its computer. A form that was open while the
/// computer stopped sharing its Inbox can't make one, also not later.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_a_task_from_a_message() {
    const GONE: &str = "Task source unavailable";
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let set = |tour: &Tour, change: &dyn Fn(&mut Work)| change(&mut tour.work.lock().unwrap());
    set(&tour, &|work| work.asked.push(super::tasks::MARK.into()));
    tour.rest(1.);
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("MC Maya Chen");
    tour.see("Make task");
    tour.rest(0.5);
    tour.picture("inbox-make-task");
    tour.press("Make task");
    tour.see("Work · Studio PC");
    tour.press("Task details");
    tour.rest(0.5);
    tour.picture("task-from-message");

    // The computer stops sharing its Inbox while the form is open.
    set(&tour, &|work| work.letters.withheld = true);
    tour.see(GONE);
    let there = |tour: &Tour, words: &str| tour.texts().iter().any(|text| text.contains(words));
    assert!(!there(&tour, "Create task") && !there(&tour, "Can we ship on Friday?"));
    tour.rest(0.5);
    tour.picture("task-source-gone");
    // It shares again, which is a new permission. The form stays closed.
    set(&tour, &|work| {
        work.letters.withheld = false;
        work.letters.renewed += 1;
    });
    tour.see("Can we ship on Friday?");
    tour.rest(6.);
    tour.see(GONE);
    assert!(!there(&tour, "Create task"));
    tour.picture("task-source-back");
    tour.press("Close");
    assert_eq!(tour.asked("task change"), Vec::<String>::new());

    // The message itself opens again and makes its task.
    tour.press("MC Maya Chen");
    tour.press("Make task");
    tour.press("Create task");
    tour.see("Task added on Studio PC");
    tour.see("Can we ship on Friday?");
    tour.rest(1.);
    tour.picture("task-from-message-made");
    let sent = tour.asked("task change studio-pc add");
    assert_eq!(sent.len(), 1, "{sent:#?}");
    assert!(sent[0].contains(&"d".repeat(32)), "{}", sent[0]);

    tour.press("Inbox");
    tour.press("MC Maya Chen");
    tour.see("Open task");
    tour.rest(0.5);
    tour.picture("inbox-open-task");
    tour.press("Open task");
    tour.see("Back");
    assert_eq!(tour.asked("task change").len(), 1);
}
