//! Frames that fail while the whole phone app runs, and what is left after
//! them. These draw no pictures, so they run with the other tests.
use super::{
    SIZE, WORLDS, World, computers,
    sample::{HERE, Stage},
};
use crate::{
    android_back,
    phone::{
        ChatDraft, Operation, OutgoingReply, Phone, ProjectPage, Record, attachment::Attempt,
        goals, navigation::Tab, pairing, services,
    },
};
use eframe::{
    App,
    egui::{
        Context, Event, FontDefinitions, Pos2, RawInput, Rect,
        accesskit::{Action, ActionRequest, Node, NodeId},
    },
};
use serde_json::json;
use std::{
    cell::Cell,
    fmt,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Mutex, MutexGuard, mpsc::sync_channel},
    time::{Duration, Instant},
};
use togle_native_reach::DeviceAction;
use togle_native_terminal::{lend, theme, view};
use winit::platform::android::activity::AndroidApp;
use zeroize::Zeroizing;

const WORDS: &str = "Check the export of the storefront";

/// A press on Back belongs to the whole app, so these phones take turns.
static ALONE: Mutex<()> = Mutex::new(());

/// The phone, and what eframe does around each of its frames.
struct Hand {
    phone: Phone,
    ctx: Context,
    frame: eframe::Frame,
    began: Instant,
    /// How many frames failed since the last good one.
    row: u32,
    nodes: Vec<(NodeId, Node)>,
    work: World,
    store: PathBuf,
    _folder: tempfile::TempDir,
    _alone: MutexGuard<'static, ()>,
}

impl Drop for Hand {
    fn drop(&mut self) {
        WORLDS.lock().unwrap().remove(&self.store);
    }
}

impl Hand {
    /// It knows its computers and shows Today.
    fn begin() -> Self {
        let mut hand = Self::open(Stage::Ready);
        hand.until(|hand| hand.phone.drafts_scope.is_some());
        hand.rest(1.);
        hand
    }

    fn open(stage: Stage) -> Self {
        let alone = lend::lock(&ALONE);
        let (folder, store, work) = computers(stage);
        let ctx = Context::default();
        ctx.enable_accesskit();
        theme::apply(&ctx);
        Self {
            phone: Phone::restore(store.clone(), AndroidApp::default()),
            ctx,
            frame: eframe::Frame::_new_kittest(),
            began: Instant::now(),
            row: 0,
            nodes: Vec::new(),
            work,
            store,
            _folder: folder,
            _alone: alone,
        }
    }

    /// Draws one frame. After one that failed this says whether the app goes
    /// on.
    fn frame(&mut self, events: Vec<Event>) -> Option<bool> {
        self.frame_with(events, |_| {})
    }

    /// The same, with a step after each pass.
    fn frame_with(&mut self, events: Vec<Event>, after: impl Fn(&Context)) -> Option<bool> {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            time: Some(self.began.elapsed().as_secs_f64()),
            focused: true,
            events,
            ..Default::default()
        };
        let (phone, ctx, frame) = (&mut self.phone, &self.ctx, &mut self.frame);
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            phone.raw_input_hook(ctx, &mut input);
            ctx.run(input, |ctx| {
                phone.update(ctx, frame);
                after(ctx);
            })
        }));
        let Ok(output) = drawn else {
            self.end_pass();
            self.row += 1;
            return Some(self.phone.frame_failed(&self.ctx, self.row));
        };
        self.row = 0;
        if let Some(update) = output.platform_output.accesskit_update {
            self.nodes = update.nodes;
        }
        None
    }

    /// Ends the pass that a failure left open. The field that someone writes
    /// in keeps the keyboard.
    fn end_pass(&self) {
        if let Some(focused) = self.ctx.memory(|memory| memory.focused()) {
            self.ctx.check_for_id_clash(focused, Rect::ZERO, "");
        }
        let _ = self.ctx.end_pass();
    }

    /// From now on every frame fails at its first word, because the letters
    /// are gone.
    fn breaks(&self) {
        self.ctx.set_fonts(FontDefinitions::default());
    }

    fn mends(&self) {
        theme::register_fonts(&self.ctx);
    }

    #[track_caller]
    fn rest(&mut self, time: f32) {
        let end = Instant::now() + Duration::from_secs_f32(time);
        while Instant::now() < end {
            assert_eq!(self.frame(Vec::new()), None, "this frame is good");
            std::thread::sleep(super::FRAME);
        }
    }

    #[track_caller]
    fn until(&mut self, there: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !there(self) {
            assert!(Instant::now() < end, "it never came");
            self.rest(0.05);
        }
    }

    /// Draws until a frame fails, and the app goes on after it.
    #[track_caller]
    fn fails(&mut self) {
        let end = Instant::now() + Duration::from_secs(8);
        while self.frame(Vec::new()) != Some(true) {
            assert!(Instant::now() < end, "no frame failed");
            std::thread::sleep(super::FRAME);
        }
    }

    /// The page for pairing is there, and no request runs.
    fn may_pair(&self) -> bool {
        self.holds("Paste invitation") && self.phone.pending.is_none()
    }

    /// How often this phone asked for something.
    fn asked(&self, what: &str) -> usize {
        let work = self.work.lock().unwrap();
        let asked = work.asked.iter();
        asked.filter(|line| line.starts_with(what)).count()
    }

    /// These words are on the screen or in a field.
    fn holds(&self, words: &str) -> bool {
        let mut nodes = self.nodes.iter();
        nodes.any(|(_, node)| {
            let texts = [node.label(), node.value()];
            texts.into_iter().flatten().any(|text| text.contains(words))
        })
    }

    #[track_caller]
    fn uses(&mut self, action: Action, name: &str) {
        let mut nodes = self.nodes.iter();
        let found =
            nodes.find(|(_, node)| node.supports_action(action) && node.label() == Some(name));
        let target = found.expect("the control").0;
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action,
            target,
            data: None,
        })]);
        self.rest(0.2);
    }

    /// The running request gets an answer that the phone fails at.
    fn hears_nonsense(&mut self) {
        let (send, receive) = sync_channel(1);
        send.send(Err(anyhow::Error::new(Nonsense))).unwrap();
        self.phone.pending = Some(receive);
    }

    fn saved(&self) -> String {
        let vault = services::vault(&self.store).unwrap();
        let drafts = vault.read(Record::Drafts).unwrap();
        drafts.map(|text| text.to_string()).unwrap_or_default()
    }

    /// Someone wrote this to an agent, and the page did not say so yet.
    fn writes(&mut self, task: &str, words: &str) {
        let draft = ChatDraft {
            text: words.into(),
            quote: None,
        };
        let place = (HERE.to_owned(), task.to_owned());
        self.phone.drafts.insert(place, draft);
    }
}

/// An error that can't even say what it is.
#[derive(Debug)]
struct Nonsense;

impl fmt::Display for Nonsense {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        panic!("made up")
    }
}

impl std::error::Error for Nonsense {}

thread_local! {
    /// So many times the phone of this test fails when it opens what it has on
    /// its disk.
    static FAILS_TO_OPEN: Cell<u32> = const { Cell::new(0) };
}

/// The phone logs that it opens it, and this log can fail there.
struct Log;

impl log::Log for Log {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let left = FAILS_TO_OPEN.get();
        if left > 0 && record.args().to_string() == "Native workspace loaded" {
            FAILS_TO_OPEN.set(left - 1);
            panic!("made up");
        }
    }

    fn flush(&self) {}
}

fn fails_to_open(times: u32) {
    // Another test can have set it already.
    let _ = log::set_logger(&Log);
    log::set_max_level(log::LevelFilter::Info);
    FAILS_TO_OPEN.set(times);
}

fn pairs() -> Operation {
    Operation::Pair(pairing::Request {
        invitation: Zeroizing::new("togle://pair?made-up".to_owned()),
        name: "Android".into(),
        replace: false,
        attempt: pairing::Attempt::default(),
    })
}

/// The account and the pairing are on the disk before the phone hears of them.
/// It fails while it works in that answer.
#[test]
fn a_sign_in_and_a_pairing_show_although_their_answers_failed() {
    let mut hand = Hand::open(Stage::SignedOut);
    hand.until(|hand| hand.holds("Email me a code"));
    fails_to_open(1);
    let code = Zeroizing::new("123456".to_owned());
    let email = "alex@northstar.example".to_owned();
    hand.phone.run(Operation::SignIn(email, code));
    hand.fails();
    hand.until(Hand::may_pair);
    assert!(hand.phone.account.is_some() && hand.phone.error.is_none());

    fails_to_open(1);
    hand.phone.run(pairs());
    hand.fails();
    hand.until(|hand| hand.phone.active.is_some());
    assert!(hand.phone.membership_saved && hand.phone.drafts_scope.is_some());
    assert!(hand.phone.error.is_none());
    hand.rest(0.3);
    assert!(!hand.holds("Paste invitation"));
    assert_eq!((hand.asked("sign in"), hand.asked("pair")), (1, 1));
    assert_eq!(
        hand.asked("status"),
        3,
        "at the start and after each failure"
    );
}

/// It fails at the second answer as well. Someone who pairs the phone again
/// would be refused, so the page offers something else.
#[test]
fn a_phone_that_fails_to_open_its_pairing_twice_waits_for_someone() {
    let mut hand = Hand::open(Stage::Unpaired);
    hand.until(Hand::may_pair);
    fails_to_open(2);
    hand.phone.run(pairs());
    hand.fails();
    assert!(hand.phone.pending.is_some(), "it asks once more");
    hand.fails();
    assert!(hand.phone.pending.is_none());
    let asked = hand.asked("status");
    hand.rest(1.);
    assert!(hand.holds("Could not open your account") && !hand.holds("Paste invitation"));
    assert_eq!(hand.asked("status"), asked, "nothing goes on by itself");

    hand.uses(Action::Click, "Try again");
    hand.until(|hand| hand.phone.active.is_some());
    assert!(hand.phone.membership_saved && hand.phone.error.is_none());
    assert_eq!(hand.asked("pair"), 1);
}

#[test]
fn a_page_that_fails_keeps_what_someone_writes_and_then_gives_way_to_today() {
    let mut hand = Hand::begin();
    let ctx = hand.ctx.clone();
    hand.phone.select_tab(&ctx, Tab::Geni);
    hand.until(|hand| hand.holds("Temporary chat"));
    hand.rest(0.5);
    hand.uses(Action::Focus, "Ask on Studio PC…");
    hand.frame(vec![Event::Text(WORDS.into())]);
    hand.rest(0.2);
    assert!(hand.holds(WORDS));

    hand.breaks();
    for _ in 0..2 {
        assert_eq!(hand.frame(vec![Event::Text("?".into())]), Some(true));
        assert!(hand.phone.geni.open);
    }
    // The next letter comes to the same field.
    hand.mends();
    hand.frame(vec![Event::Text("!".into())]);
    hand.rest(0.2);
    assert!(hand.holds(&format!("{WORDS}!")));
    assert!(hand.holds("Togle skipped a step that failed."));

    hand.breaks();
    for _ in 0..3 {
        assert_eq!(hand.frame(Vec::new()), Some(true));
    }
    assert!(hand.phone.project == Some(ProjectPage::Today) && !hand.phone.geni.open);
    assert!(ctx.memory(|memory| memory.focused()).is_none());
    hand.mends();
    hand.rest(0.3);
    assert!(hand.holds("Togle closed a page that failed."));
    assert!(hand.phone.geni.has_input(), "the words wait in Ask Geni");
}

#[test]
fn drafts_are_saved_after_a_failure_and_before_the_app_ends() {
    let mut hand = Hand::begin();
    hand.writes("11", WORDS);
    hand.breaks();
    assert_eq!(hand.frame(Vec::new()), Some(true));
    assert!(!hand.saved().contains(WORDS));
    hand.mends();
    hand.until(|hand| hand.phone.drafts_changed.is_none());
    assert!(hand.saved().contains(WORDS));

    let last = "Ask for the numbers of last week";
    hand.writes("12", last);
    hand.breaks();
    let frames: Vec<_> = (0..7).map(|_| hand.frame(Vec::new())).collect();
    let mut ends = vec![Some(true); 6];
    ends.push(Some(false));
    assert_eq!(frames, ends);
    let saved = hand.saved();
    assert!(saved.contains(WORDS) && saved.contains(last));
}

/// The phone fails while it works in the answer of the computer, before it
/// looks for the reply. The computer may have the reply, so the phone keeps it
/// with its ID.
#[test]
fn a_reply_whose_answer_fails_stays_once_and_goes_out_once() {
    let mut hand = Hand::begin();
    let action = DeviceAction::reply(WORDS.into()).unwrap();
    let DeviceAction::Send { id, at, .. } = action.clone() else {
        panic!("it is a reply")
    };
    hand.phone.outgoing.push(OutgoingReply {
        host: HERE.into(),
        task: "11".into(),
        session: Some("11".into()),
        id: id.clone(),
        at: Some(at),
        draft: ChatDraft {
            text: WORDS.into(),
            quote: None,
        },
        ..OutgoingReply::default()
    });
    hand.until(|hand| hand.phone.pending.is_none());
    let work = hand.work.clone();
    let slow = work.lock().unwrap();
    hand.phone.answer_listed(HERE.into(), "11".into(), action);
    assert!(hand.phone.pending.is_some() && hand.phone.outbox.sends(&id));
    // A photo that waits for the same answer wants to know the problem first.
    let chat = serde_json::from_value(json!({"task": "11", "activity": []})).unwrap();
    let photo = Attempt::new(HERE.into(), &chat, "photo".into());
    hand.phone.picture_upload = Some(photo);
    hand.hears_nonsense();
    drop(slow);

    assert_eq!(hand.frame(Vec::new()), Some(true));
    assert!(!hand.phone.outbox.sends(&id), "nobody waits for it anymore");
    assert!(hand.phone.picture_upload.is_none());
    hand.rest(1.);
    let [reply] = &hand.phone.outgoing[..] else {
        panic!("the reply is there once")
    };
    assert!(reply.id == id && reply.draft.text == WORDS && !reply.acknowledged);
    assert!(reply.queued || reply.problem.is_some());
    assert_eq!(hand.asked(&format!("act {HERE} 11 send")), 1);
}

/// The page of a goal waits for the agents of a computer. It would wait
/// forever if nobody told it.
#[test]
fn whoever_waits_for_an_answer_that_fails_hears_about_it() {
    let mut hand = Hand::begin();
    hand.until(|hand| hand.phone.pending.is_none());
    hand.phone.asked = Some(HERE.into());
    hand.phone.goals.sent = Some(goals::Sent::Setup {
        device: HERE.into(),
    });
    hand.hears_nonsense();
    assert_eq!(hand.frame(Vec::new()), Some(true));
    assert!(hand.phone.goals.sent.is_none() && hand.phone.asked.is_none());
    hand.rest(0.3);
}

/// Today leaves the app for a press on Back. This one was for another page.
#[test]
fn a_press_on_back_goes_away_with_the_page_that_failed() {
    let mut hand = Hand::begin();
    let ctx = hand.ctx.clone();
    let comes = || {
        let mut input = RawInput::default();
        android_back::apply(&ctx, &mut input);
        !input.events.is_empty()
    };
    hand.phone
        .select_tab(&ctx, Tab::Project(ProjectPage::Devices));
    android_back::press();
    assert!(hand.phone.frame_failed(&ctx, 1) && comes());
    android_back::press();
    assert!(hand.phone.frame_failed(&ctx, 3) && !comes());
    assert!(hand.phone.project == Some(ProjectPage::Today));
}

/// The first pass drew the form of a goal, and the second one failed before
/// it. The keys still belong to that form.
#[test]
fn a_sheet_keeps_the_keys_when_only_the_second_pass_fails() {
    let mut hand = Hand::begin();
    let ctx = hand.ctx.clone();
    hand.phone.plan_goal(&ctx, WORDS, false);
    hand.rest(0.3);
    assert!(hand.holds(WORDS) && view::under_dialog(&ctx));
    let again = hand.frame_with(Vec::new(), |ctx| {
        ctx.request_discard("the test wants a second pass");
        ctx.set_fonts(FontDefinitions::default());
    });
    assert_eq!(again, Some(true));
    assert!(view::under_dialog(&ctx));
    hand.mends();
    hand.rest(0.3);
    assert!(hand.holds(WORDS));
}

#[test]
fn a_goal_that_someone_writes_stays_and_waits_while_today_fails() {
    let mut hand = Hand::begin();
    let ctx = hand.ctx.clone();
    hand.phone.plan_goal(&ctx, WORDS, false);
    hand.rest(0.3);
    assert!(hand.holds(WORDS));
    hand.breaks();
    let phone = &mut hand.phone;
    let drawn = catch_unwind(AssertUnwindSafe(|| {
        ctx.run(RawInput::default(), |ctx| phone.show_goals(ctx))
    }));
    assert!(drawn.is_err());
    hand.end_pass();
    hand.mends();
    hand.rest(0.3);
    assert!(hand.holds(WORDS));

    // Today is open already and still fails, so it goes on without dialogs.
    for nth in 4..=5 {
        assert!(hand.phone.frame_failed(&ctx, nth));
    }
    hand.rest(0.3);
    assert!(!hand.holds(WORDS));
    hand.phone.mishap = Default::default();
    hand.rest(0.3);
    assert!(hand.holds(WORDS));
}
