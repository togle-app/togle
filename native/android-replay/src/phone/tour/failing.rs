//! Frames that fail while the whole phone app runs, and what is left after
//! them. These draw no pictures, so they run with the other tests.
use super::{
    SIZE, WORLDS, World, computers,
    sample::{HERE, Stage},
};
use crate::{
    android_back,
    phone::{ChatDraft, OutgoingReply, Phone, ProjectPage, Record, Vault, goals, navigation::Tab},
};
use eframe::{
    App,
    egui::{
        Context, Event, FontDefinitions, Pos2, RawInput, Rect,
        accesskit::{Action, ActionRequest, Node, NodeId},
    },
};
use std::{
    fmt,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Mutex, MutexGuard, mpsc::sync_channel},
    time::{Duration, Instant},
};
use togle_native_reach::DeviceAction;
use togle_native_terminal::{lend, theme};
use winit::platform::android::activity::AndroidApp;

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
        let alone = lend::lock(&ALONE);
        let (folder, store, work) = computers(Stage::Ready);
        let ctx = Context::default();
        ctx.enable_accesskit();
        theme::apply(&ctx);
        let mut hand = Self {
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
        };
        hand.until(|hand| hand.phone.drafts_scope.is_some());
        hand.rest(1.);
        hand
    }

    /// Draws one frame. After one that failed this says whether the app goes
    /// on.
    fn frame(&mut self, events: Vec<Event>) -> Option<bool> {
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
            ctx.run(input, |ctx| phone.update(ctx, frame))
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

    /// These words are on the screen or in a field.
    fn holds(&self, words: &str) -> bool {
        let mut nodes = self.nodes.iter();
        nodes.any(|(_, node)| {
            let texts = [node.label(), node.value()];
            texts.into_iter().flatten().any(|text| text.contains(words))
        })
    }

    #[track_caller]
    fn focus(&mut self, name: &str) {
        let mut nodes = self.nodes.iter();
        let field = nodes
            .find(|(_, node)| node.supports_action(Action::Focus) && node.label() == Some(name));
        let target = field.expect("the field").0;
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Focus,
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
        let vault = Vault::new(self.store.clone());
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

#[test]
fn a_page_that_fails_keeps_what_someone_writes_and_then_gives_way_to_today() {
    let mut hand = Hand::begin();
    let ctx = hand.ctx.clone();
    hand.phone.select_tab(&ctx, Tab::Geni);
    hand.until(|hand| hand.holds("Temporary chat"));
    hand.rest(0.5);
    hand.focus("Ask on Studio PC…");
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

/// The phone fails while it works in the answer of the computer. The computer
/// may have the reply, so the phone keeps it with its ID.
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
    hand.hears_nonsense();
    drop(slow);

    assert_eq!(hand.frame(Vec::new()), Some(true));
    assert!(!hand.phone.outbox.sends(&id), "nobody waits for it anymore");
    hand.rest(1.);
    let [reply] = &hand.phone.outgoing[..] else {
        panic!("the reply is there once")
    };
    assert!(reply.id == id && reply.draft.text == WORDS && !reply.acknowledged);
    assert!(reply.queued || reply.problem.is_some());
    let asked = work.lock().unwrap().asked.clone();
    let sent = format!("act {HERE} 11 send");
    assert_eq!(
        asked.iter().filter(|line| line.starts_with(&sent)).count(),
        1
    );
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
