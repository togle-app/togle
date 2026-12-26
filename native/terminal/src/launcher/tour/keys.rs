//! The keyboard button in the foot of a terminal opens the shortcuts over the
//! session. In a short or narrow window some of its rows are out of sight.
use super::Tour;
use crate::voice::Pretend;
use eframe::egui::{Key, Modifiers, vec2};
use togle_native_terminal::ui::keys::{Hotkey, KeyChange, Keys};
use togle_session::voice::{SpeechState, VoiceSettings, VoiceState};

const BUTTON: &str = "Terminal shortcuts";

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

fn voice() -> VoiceState {
    VoiceState {
        settings: VoiceSettings::default(),
        vocabulary: Default::default(),
        speech: SpeechState::Asleep,
        online: None,
        editor: None,
        setup: None,
    }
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

fn shortcuts(size: [f32; 2], name: &str) {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    // The session is in sight in a high window. Then someone makes it smaller.
    tour.size = vec2(size[0], 900.);
    tour.session("Storefront, Linked task");
    let (voice, mut host) = Pretend::start(&tour.ctx, voice(), Vec::new());
    tour.window.voice = Some(voice);
    tour.size = size.into();
    tour.rest(0.5);
    let typed = tour.host.asked("input").len();

    tour.press(BUTTON);
    tour.see("Desktop shortcuts");
    tour.picture(&format!("shortcuts-{name}"));
    let usual = "Change Dictate: Ctrl+Shift+F9";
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
    tour.until("the terminal types", |tour| {
        crate::launcher::keys::terminal_types(&tour.ctx)
    });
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
