use super::*;
use std::{
    sync::{Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

/// A test that waits longer than this has failed.
const STUCK: Duration = Duration::from_secs(20);

/// Stands in for the dialogs of a window. One stays open until the test
/// answers for the person.
#[derive(Clone)]
pub(crate) struct MadeUp {
    seen: Arc<(Mutex<Seen>, Condvar)>,
    /// The same as in [`Shared`].
    open: Arc<AtomicBool>,
}

#[derive(Default)]
struct Seen {
    asked: Vec<String>,
    answer: Option<Vec<PathBuf>>,
}

impl MadeUp {
    pub fn over(ctx: &Context) -> Self {
        Shared::with(ctx, |shared| {
            let made_up = Self {
                seen: Arc::default(),
                open: shared.open.clone(),
            };
            shared.made_up = Some(made_up.clone());
            made_up
        })
    }

    pub(super) fn ask(&self, dialog: &FileDialog) -> Vec<PathBuf> {
        let (seen, changed) = &*self.seen;
        let mut seen = seen.lock().unwrap();
        seen.asked.push(format!("{dialog:?}"));
        let waits = |seen: &mut Seen| seen.answer.is_none();
        let (mut seen, _) = changed.wait_timeout_while(seen, STUCK, waits).unwrap();
        seen.answer.take().unwrap_or_default()
    }

    /// Someone chooses these in the open dialog. It is gone after that, and
    /// its place can take them.
    pub fn choose(&self, paths: impl IntoIterator<Item = impl Into<PathBuf>>) {
        assert!(self.open.load(Ordering::Acquire), "no dialog is open");
        let (seen, changed) = &*self.seen;
        let paths: Vec<PathBuf> = paths.into_iter().map(Into::into).collect();
        seen.lock().unwrap().answer = Some(paths);
        changed.notify_all();
        let began = Instant::now();
        while self.open.load(Ordering::Acquire) {
            assert!(began.elapsed() < STUCK, "the dialog never closed");
            thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn cancel(&self) {
        self.choose(Vec::<PathBuf>::new());
    }

    /// Every dialog that someone answered, in its order.
    pub fn asked(&self) -> Vec<String> {
        self.seen.0.lock().unwrap().asked.clone()
    }
}

fn frame(ctx: &Context) {
    let _ = ctx.run(Default::default(), |_| {});
}

#[test]
fn frames_go_on_while_a_dialog_is_open_and_the_answer_wakes_the_window() {
    let ctx = Context::default();
    let made_up = MadeUp::over(&ctx);
    let mut place = Choosing::default();
    place.open(&ctx, FileDialog::files(), "terminal");
    for _ in 0..5 {
        frame(&ctx);
        assert!(place.waits() && is_open(&ctx) && place.take().is_none());
    }
    let (wakes, woken) = mpsc::channel();
    ctx.set_request_repaint_callback(move |_| {
        let _ = wakes.send(());
    });
    made_up.choose(["a.txt", "b.txt"]);
    assert!(woken.recv_timeout(STUCK).is_ok() && !is_open(&ctx));
    // It waits for its place, also over many frames.
    frame(&ctx);
    assert_eq!(place.place(), Some(&"terminal"));
    let answer = place.take().unwrap();
    assert_eq!(answer.place, "terminal");
    assert_eq!(answer.paths, ["a.txt", "b.txt"].map(PathBuf::from));
    assert!(!place.waits() && place.take().is_none());
}

#[test]
fn a_window_has_one_dialog_at_a_time() {
    let ctx = Context::default();
    let made_up = MadeUp::over(&ctx);
    let (mut first, mut second) = (Choosing::default(), Choosing::default());
    first.open(&ctx, FileDialog::folder(), 1);
    first.open(&ctx, FileDialog::file(), 2);
    second.open(&ctx, FileDialog::file(), 3);
    assert!(!second.waits());
    made_up.choose(["project"]);
    assert!(second.take_path().is_none());
    assert_eq!(first.take_path(), Some((1, "project".into())));
    let asked = made_up.asked();
    assert_eq!(asked, [format!("{:?}", FileDialog::folder())]);
    // Another window has its own.
    let other = Context::default();
    second.open(&ctx, FileDialog::file(), 3);
    assert!(is_open(&ctx) && !is_open(&other));
    made_up.choose(["tool.exe"]);
    assert_eq!(second.take_path(), Some((3, "tool.exe".into())));
}

#[test]
fn a_cancelled_dialog_and_one_without_a_place_change_nothing() {
    let ctx = Context::default();
    let made_up = MadeUp::over(&ctx);
    let mut place = Choosing::default();
    place.open(&ctx, FileDialog::folder(), ());
    made_up.cancel();
    assert!(place.take_path().is_none() && !place.waits());

    place.open(&ctx, FileDialog::folder(), ());
    drop(place);
    // The dialog is still there, so nobody can open the next one.
    let mut next = Choosing::default();
    next.open(&ctx, FileDialog::folder(), ());
    assert!(!next.waits());
    made_up.choose(["project"]);
    next.open(&ctx, FileDialog::folder(), ());
    assert!(next.waits() && next.take().is_none());
    made_up.choose(["other"]);
    assert_eq!(next.take_path(), Some(((), "other".into())));
}

#[test]
fn a_dialog_that_fails_frees_its_window() {
    let ctx = Context::default();
    let shared = Shared::with(&ctx, |shared| shared.clone());
    let turn = Turn::take(&ctx, &shared).unwrap();
    assert!(Turn::take(&ctx, &shared).is_none() && is_open(&ctx));
    let (send, answer) = mpsc::sync_channel(1);
    let mut place = Choosing(Some(((), answer)));
    // Its thread is gone before anyone answered.
    drop((send, turn));
    assert!(place.take().unwrap().paths.is_empty() && !is_open(&ctx));
    // No test shows a dialog of the system.
    place.open(&ctx, FileDialog::file(), ());
    let began = Instant::now();
    while is_open(&ctx) {
        assert!(began.elapsed() < STUCK);
        thread::sleep(Duration::from_millis(1));
    }
    assert!(place.take().unwrap().paths.is_empty());
}

#[test]
fn the_system_gets_everything_that_a_place_says() {
    let shared = Shared::default();
    let dialog = FileDialog::save("Garden.png")
        .title("Save the picture")
        .only("Images", &["png", "jpg"])
        .starts_in("pictures");
    let system = format!("{:?}", dialog.prepared(&shared));
    for words in [
        "Garden.png",
        "Save the picture",
        "Images",
        "jpg",
        "pictures",
    ] {
        assert!(system.contains(words), "{words} in {system}");
    }
    let plain = format!("{:?}", FileDialog::files().prepared(&shared));
    assert!(plain.contains("title: None") && plain.contains("parent: None"));
}
