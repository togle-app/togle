//! The keyboard button in the foot of a terminal opens the shortcuts over the
//! session. In a short or narrow window some of its rows are out of sight.
use super::Tour;
use crate::voice::Pretend;
use eframe::egui::{Key, Modifiers, vec2};
use togle_native_terminal::ui::keys::{Hotkey, KeyChange, Keys};
use togle_session::voice::{SpeechState, VoiceSettings, VoiceState};

const BUTTON: &str = "Terminal shortcuts";
const USUAL: &str = "Change Dictate: Ctrl+Shift+F9";

/// What would end or disturb the session behind the page.
const HARM: [&str; 8] = [
    "stop",
    "shutdown",
    "finish_agent",
    "end_commands",
    "take_over",
    "hand_back_agent",
    "codex_interrupt",
    "interrupt_and_send",
];

pub(super) fn voice() -> VoiceState {
    VoiceState {
        settings: VoiceSettings::default(),
        vocabulary: Default::default(),
        speech: SpeechState::Asleep,
        online: None,
        editor: None,
        setup: None,
    }
}

#[track_caller]
fn types(tour: &mut Tour) {
    tour.until("the terminal types", |tour| {
        crate::launcher::keys::terminal_types(&tour.ctx)
    });
}

/// Scrolls the page from its top until this row is in sight.
#[track_caller]
fn find(tour: &mut Tour, row: &str) {
    let middle = [tour.size.x / 2. + 60., tour.size.y / 2. + 40.];
    tour.scroll_over(middle, -4000.);
    for _ in 0..12 {
        if tour.named(row) {
            return;
        }
        tour.scroll_over(middle, 30.);
    }
    panic!("“{row}” is not there: {:#?}", tour.texts());
}

/// A session with its terminal, in a window of this size.
fn session(size: [f32; 2]) -> Option<(Tour, Pretend)> {
    let mut tour = Tour::begin()?;
    // The session is in sight in a high window. Then someone makes it smaller.
    tour.size = vec2(size[0], 900.);
    tour.session("Storefront, Linked task");
    let (voice, host) = Pretend::start(&tour.ctx, voice(), Vec::new());
    tour.window.voice = Some(voice);
    tour.size = size.into();
    tour.rest(0.5);
    Some((tour, host))
}

fn shortcuts(size: [f32; 2], name: &str) {
    let Some((mut tour, mut host)) = session(size) else {
        return;
    };
    let typed = tour.host.asked("input").len();

    tour.press(BUTTON);
    tour.see("Desktop shortcuts");
    tour.picture(&format!("shortcuts-{name}"));
    let usual = USUAL;
    find(&mut tour, usual);

    // Down to the end: every row leaves the sight on the way.
    let middle = [size[0] / 2. + 60., size[1] / 2. + 40.];
    for _ in 0..8 {
        tour.scroll_over(middle, 60.);
    }
    tour.scroll_over(middle, 4000.);
    tour.see("Command history");
    assert!(!tour.named(usual) || size[1] > 700., "{:#?}", tour.texts());
    find(&mut tour, usual);

    // New keys, and the usual ones again.
    tour.press(usual);
    tour.until("it waits", |tour| tour.named("Change Dictate: Press keys…"));
    tour.key(Key::F7, Modifiers::ALT);
    host.answer();
    tour.until("the new keys", |tour| tour.named("Change Dictate: Alt+F7"));
    tour.press("Reset Dictate");
    host.answer();
    tour.until("the usual keys", |tour| tour.named(usual));
    let set = |keys: &str| KeyChange::Set(Hotkey::Talk, Some(Keys::parse(keys)));
    let changes = std::mem::take(&mut host.changes);
    assert_eq!(
        changes,
        [KeyChange::Listen, set("Alt+F7"), set("Ctrl+Shift+F9")]
    );

    // A row that waits for keys and leaves the sight gives them back.
    if size[1] < 700. {
        tour.press(usual);
        tour.scroll_over(middle, 4000.);
        host.answer();
        let changes = std::mem::take(&mut host.changes);
        assert_eq!(changes, [KeyChange::Listen, KeyChange::Stop]);
        find(&mut tour, usual);
    }

    // Escape keeps the keys, and the page stays. The next one closes it.
    tour.press(usual);
    tour.key(Key::Escape, Modifiers::NONE);
    host.answer();
    let changes = std::mem::take(&mut host.changes);
    assert_eq!(changes, [KeyChange::Listen, KeyChange::Stop]);
    assert!(tour.named(usual), "{:#?}", tour.texts());
    tour.key(Key::Escape, Modifiers::NONE);
    tour.until("the page is closed", |tour| !tour.named(usual));

    // The session behind it went on, and its terminal has the keyboard.
    types(&mut tour);
    assert!(tour.named(BUTTON), "{:#?}", tour.texts());
    assert_eq!(tour.host.asked("input").len(), typed);
    let names = tour.host.names();
    let harm: Vec<_> = names
        .iter()
        .filter(|name| HARM.contains(&name.as_str()))
        .collect();
    assert!(harm.is_empty(), "{harm:?}");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_opens_the_shortcuts_from_a_terminal() {
    shortcuts([960., 820.], "usual");
}

/// The smallest window that Togle allows.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_opens_the_shortcuts_in_the_smallest_window() {
    shortcuts([400., 420.], "smallest");
}

/// The window crashed here: rows are out of sight as soon as the page opens.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_opens_the_shortcuts_in_a_short_window() {
    shortcuts([780., 340.], "short");
}

/// Nothing is drawn while the window is minimized. The walk itself checks in
/// each frame that the focus is on something that a screen reader knows.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_minimizes_and_closes_the_window_over_the_shortcuts() {
    let Some((mut tour, mut host)) = session([960., 820.]) else {
        return;
    };
    types(&mut tour);
    tour.press(BUTTON);
    tour.see("Desktop shortcuts");
    // A row waits for keys when the window goes away. It doesn't afterwards.
    tour.press(USUAL);
    tour.window.sight.minimized = true;
    tour.rest(0.5);
    host.answer();
    let changes = std::mem::take(&mut host.changes);
    assert_eq!(changes, [KeyChange::Listen, KeyChange::Stop]);
    tour.window.sight.minimized = false;
    tour.until("the page is back", |tour| tour.named(USUAL));
    tour.key(Key::Escape, Modifiers::NONE);
    tour.until("the page is closed", |tour| !tour.named(USUAL));
    types(&mut tour);

    // Close the window over the shortcuts while an agent works.
    tour.host.work.lock().unwrap().answered = true;
    tour.until("an agent works", |tour| {
        let mut sessions = tour.window.sessions.iter();
        sessions.any(|session| session.working && !session.ended)
    });
    tour.press(BUTTON);
    tour.see("Desktop shortcuts");
    tour.crossed = true;
    if !cfg!(windows) {
        // eframe closes the native window unless the app cancels the
        // request. Only the Windows tray presents its own quit dialog.
        let output = tour.frame(Vec::new());
        let root = &output.viewport_output[&eframe::egui::ViewportId::ROOT];
        assert!(tour.ctx.input(|input| input.viewport().close_requested()));
        assert!(
            !root
                .commands
                .contains(&eframe::egui::ViewportCommand::CancelClose)
        );
        for action in tour.host.names() {
            assert!(!HARM.contains(&action.as_str()), "{action}");
        }
        return;
    }
    tour.see("Quit Togle Dev?");
    tour.press("Keep working");
    assert!(!tour.closed && tour.named(USUAL), "{:#?}", tour.texts());
    tour.press(USUAL);
    tour.key(Key::Escape, Modifiers::NONE);
    tour.key(Key::Escape, Modifiers::NONE);
    tour.until("the page is closed", |tour| !tour.named(USUAL));
    types(&mut tour);

    tour.press(BUTTON);
    tour.see("Desktop shortcuts");
    tour.crossed = true;
    tour.see("Quit Togle Dev?");
    tour.press("Quit Togle Dev");
    assert!(tour.closed);
    tour.rest(0.2);
}

/// A new Dev build closes the window in a frame without a page too.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_reloads_the_window_over_the_shortcuts() {
    let Some((mut tour, _host)) = session([960., 820.]) else {
        return;
    };
    types(&mut tour);
    tour.press(BUTTON);
    tour.see("Desktop shortcuts");
    let folder = tempfile::tempdir().unwrap();
    let request = folder.path().join("reload");
    std::fs::write(&request, "").unwrap();
    tour.window.reload_request = Some(request.clone());
    tour.until("the window closes", |tour| tour.closed);
    assert!(request.with_extension("view").is_file());
}
