//! Steps through the two buttons in the header of a session, as the script of
//! the design defines them.
//!
//! The focus button hides the navigation, the list of sessions and everything
//! in the header but the name and the button itself. A Geni session shows its
//! terminal meanwhile. The same button, Ctrl+Shift+M, Escape, another page and
//! Ask Geni end it, and what was there comes back. The list button shows the
//! list of all sessions beside the terminal, or hides it. A narrow window has
//! no such button, because its arrow leads back to the list.
use super::{Page, Tour};
use eframe::egui::{Event, Key, Modifiers, Vec2};

const COMMANDS: Modifiers = Modifiers::CTRL
    .plus(Modifiers::COMMAND)
    .plus(Modifiers::SHIFT);
const LIST: &str = "Search projects or sessions";

impl Tour {
    /// Opens the terminal of a session from the list of all sessions.
    #[track_caller]
    pub(super) fn session(&mut self, name: &str) {
        self.rest(1.5);
        self.open(Page::Sessions);
        self.press(name);
        self.see("Focus terminal");
    }

    /// What someone types goes into the terminal on the page.
    #[track_caller]
    fn types(&mut self, when: &str) {
        self.until(when, |tour| {
            crate::launcher::keys::terminal_types(&tour.ctx)
        });
    }

    pub(super) fn named(&self, name: &str) -> bool {
        let mut nodes = self.nodes.iter();
        nodes.any(|(_, node)| node.label() == Some(name))
    }

    #[track_caller]
    fn focus_is(&mut self, on: bool) {
        self.until("the focus mode", |tour| {
            tour.named("Leave focus mode") == on && tour.named("Focus terminal") != on
        });
        // The strip or the rail with the pages.
        assert_eq!(self.named("Tasks"), !on, "{:#?}", self.texts());
    }
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_clicks_yolo_in_the_terminal_footer() {
    let mut work = super::sample::Work::new();
    work.yolo_available = true;
    let Some(mut tour) = Tour::beside(work) else {
        return;
    };
    tour.size = Vec2::new(955., 666.);
    tour.session("Storefront, Linked task");
    let (voice, host) = crate::voice::Pretend::start(&tour.ctx, super::keys::voice(), Vec::new());
    host.ready();
    tour.window.voice = Some(voice);
    tour.rest(0.5);
    #[cfg(not(windows))]
    tour.see("Start dictation");
    tour.types("terminal has the keyboard");
    tour.until("YOLO control ready below terminal", |tour| {
        tour.nodes.iter().any(|(_, n)| {
            n.label() == Some("YOLO off")
                && !n.is_disabled()
                && n.bounds().is_some_and(|b| b.y0 > 580.)
        })
    });
    tour.picture("session-yolo-button");
    let (_, button) = tour
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("YOLO off"))
        .unwrap();
    let rect = button.bounds().unwrap();
    let center = eframe::egui::pos2(
        (rect.x0 + rect.x1) as f32 * 0.5,
        (rect.y0 + rect.y1) as f32 * 0.5,
    );
    tour.click(center);
    tour.see("Enable YOLO for this session?");
    tour.picture("session-yolo-review");
    tour.press("Cancel");
    assert!(tour.host.asked("set_codex_yolo").is_empty());
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_refocuses_terminal_across_the_screen_with_dictation_visible() {
    use crate::launcher::keys::terminal_types;
    use eframe::egui::pos2;
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.size = Vec2::new(955., 666.);
    tour.session("Storefront, Linked task");
    let (voice, host) = crate::voice::Pretend::start(&tour.ctx, super::keys::voice(), Vec::new());
    host.ready();
    tour.window.voice = Some(voice);
    tour.rest(0.5);
    tour.types("terminal opened");
    let mut misses = Vec::new();
    let id = tour.ctx.memory(|m| m.focused()).unwrap();
    let layer = tour.ctx.read_response(id).unwrap().layer_id;
    // No transparent floating layer can claim clicks anywhere in the pane.
    tour.ctx.memory(|m| {
        for y in 146..627 {
            for x in 338..955 {
                let at = pos2(x as f32 + 0.5, y as f32 + 0.5);
                assert_eq!(m.layer_id_at(at), Some(layer), "{at:?}");
            }
        }
    });
    // This window's grid is below the tab strip, above the footer and
    // between the session list and the scrollbar. Include the empty rows.
    for y in [156., 213., 313., 404., 477., 550., 602., 620.] {
        for x in [350., 411., 476., 535., 606., 666., 786., 922., 953.] {
            tour.ctx.memory_mut(|mem| {
                if let Some(id) = mem.focused() {
                    mem.surrender_focus(id);
                }
            });
            tour.frame(Vec::new());
            assert!(
                !terminal_types(&tour.ctx),
                "focus did not leave the terminal"
            );
            let at = pos2(x, y);
            tour.click(at);
            if !terminal_types(&tour.ctx) {
                misses.push(at);
            }
        }
    }
    assert!(misses.is_empty(), "Clicks that missed: {misses:?}");
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_answers_a_codex_question_without_shrinking_the_editor() {
    let mut work = super::sample::Work::new();
    work.question_terminal = Some((80, 24));
    work.answered = true;
    let Some(mut tour) = Tour::beside(work) else {
        return;
    };
    tour.size = Vec2::new(955., 666.);
    tour.session("Storefront, Linked task");
    tour.types("the terminal takes the keyboard");
    tour.until("the program received its first size", |tour| {
        !tour.host.asked("resize").is_empty()
    });
    tour.rest(0.5);
    let full = tour.host.asked("resize");
    let size = tour.host.work.lock().unwrap().question_terminal.unwrap();
    assert!(size.1 >= 24, "{size:?}");
    tour.host.work.lock().unwrap().answered = false;
    let choice = "Click to focus, then type";
    tour.see(choice);
    tour.rest(0.6);
    tour.picture("terminal-question");
    assert_eq!(tour.host.asked("resize"), full);
    tour.click(eframe::egui::pos2(630., 551.));
    tour.types("the lower middle of the terminal takes the keyboard");
    let (_, button) = tour
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(choice))
        .unwrap();
    let rect = button.bounds().unwrap();
    tour.click(eframe::egui::pos2(
        (rect.x0 + rect.x1) as f32 * 0.5,
        (rect.y0 + rect.y1) as f32 * 0.5,
    ));
    tour.until("the answer was delivered", |tour| {
        !tour.host.asked("codex_answer").is_empty()
    });
    tour.until("the card closed", |tour| !tour.mentions(choice));
    tour.rest(0.5);
    let answers = tour.host.asked("codex_answer");
    assert_eq!(answers.len(), 1);
    let sent: serde_json::Value = serde_json::from_str(&answers[0]).unwrap();
    assert_eq!(sent["request"], 7);
    assert_eq!(sent["answers"][0][1], choice);
    assert_eq!(tour.host.asked("resize"), full);
}

#[test]
#[ignore = "it needs a home of its own"]
fn tour_gives_a_terminal_the_page() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.session("Storefront, Linked task");
    tour.press("Hide session list");
    tour.until("no list", |tour| !tour.mentions(LIST));
    tour.types("the terminal of a session types");
    let around = ["Show session list", "Open task", "Tasks"];
    let before = around.map(|name| tour.named(name));
    assert_eq!(before, [true; 3], "{:#?}", tour.texts());

    tour.press("Focus terminal");
    tour.focus_is(true);
    assert_eq!(around.map(|name| tour.named(name)), [false; 3]);
    tour.types("the terminal types after the focus button");
    tour.picture("focus");
    tour.press("Leave focus mode");
    tour.focus_is(false);
    assert_eq!(around.map(|name| tour.named(name)), before);
    tour.types("the terminal types after the same button");

    // The keys do the same from inside the terminal.
    tour.key(Key::M, COMMANDS);
    tour.focus_is(true);
    tour.key(Key::M, COMMANDS);
    tour.focus_is(false);
    tour.types("the terminal types after the keys");

    // The list opens beside the terminal, goes with the focus mode and comes
    // back with it.
    tour.press("Show session list");
    tour.see(LIST);
    assert!(tour.named("Hide session list") && tour.named("Focus terminal"));
    tour.types("the terminal types beside the list");
    tour.picture("focus-list");
    tour.press("Focus terminal");
    tour.focus_is(true);
    assert!(!tour.mentions(LIST));
    tour.press("Leave focus mode");
    tour.see(LIST);
    tour.press("Hide session list");
    tour.until("no list", |tour| !tour.mentions(LIST));
    tour.types("the terminal types without the list");

    // Another page ends it, and it does not come back with the terminal.
    tour.press("Focus terminal");
    tour.focus_is(true);
    let ctx = tour.ctx.clone();
    tour.window.turn_to(&ctx, Page::Tasks);
    tour.rest(0.4);
    assert!(tour.named("Tasks") && !tour.named("Leave focus mode"));
    tour.open(Page::Agents);
    tour.focus_is(false);
    // Ask Geni needs its button in the header, so it ends the mode as well.
    tour.press("Focus terminal");
    tour.focus_is(true);
    tour.key(Key::G, Modifiers::ALT);
    tour.focus_is(false);
    assert!(tour.window.geni.open);
}

/// A narrow window has its arrow in place of the list button, and keeps it.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_gives_a_terminal_a_narrow_window() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.size = Vec2::new(700., 900.);
    tour.session("Storefront, Linked task");
    assert!(tour.named("Back to list") && !tour.named("Show session list"));
    tour.press("Focus terminal");
    tour.focus_is(true);
    assert!(tour.named("Back to list"));
    tour.types("the terminal types in the focus mode");
    tour.picture("focus-narrow");
    // Escape goes to the program in the terminal, so the focus mode stays.
    tour.key(Key::Escape, Modifiers::NONE);
    tour.focus_is(true);
    tour.press("Leave focus mode");
    tour.focus_is(false);
    tour.press("Focus terminal");
    tour.focus_is(true);
    tour.press("Back to list");
    tour.see(LIST);
    tour.until("no focus mode", |tour| !tour.named("Leave focus mode"));
}

/// A Geni session shows its terminal in the focus mode, and its chat with the
/// linked sessions afterwards.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_gives_the_terminal_of_a_geni_session_the_page() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.host.work.lock().unwrap().team.on();
    tour.session("Storefront team, Geni");
    tour.press("Chat");
    let chat = "Here’s the latest from your linked sessions.";
    tour.see(chat);
    tour.press("1 linked session");
    tour.see("Linked sessions");
    tour.press("Focus terminal");
    tour.focus_is(true);
    assert!(!tour.mentions(chat) && !tour.mentions("Linked sessions"));
    assert!(!tour.named("1 linked session") && !tour.named("Chat"));
    tour.types("the terminal of the Geni session types");
    tour.picture("focus-geni");
    tour.press("Leave focus mode");
    tour.focus_is(false);
    tour.see(chat);
    tour.see("Linked sessions");
    tour.picture("focus-geni-after");
}

/// The search marks words in a terminal. The program behind it gets none of
/// what someone types there.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_finds_words_in_a_terminal() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let nothing = "Nothing found";
    let close = "Close terminal search";
    tour.session("Storefront, Linked task");
    tour.types("the terminal of a session types");
    let typed = tour.host.asked("input").len();
    tour.press("Find in terminal");
    tour.until("the search has the keyboard", |tour| {
        !crate::launcher::keys::terminal_types(&tour.ctx)
    });
    tour.frame(vec![Event::Text("check".into())]);
    tour.rest(1.);
    assert!(!tour.mentions(nothing), "{:#?}", tour.texts());
    tour.picture("find");
    tour.frame(vec![Event::Text(" again".into())]);
    tour.see(nothing);
    tour.picture("find-nothing");
    tour.key(Key::Escape, Modifiers::NONE);
    tour.types("the terminal types after the search");
    assert!(!tour.named(close));

    // The keys of the terminal open it as well, and its button closes it.
    tour.key(Key::F, COMMANDS);
    tour.until("the search", |tour| tour.named(close));
    tour.press(close);
    tour.types("the terminal types after the button");
    assert_eq!(tour.host.asked("input").len(), typed);
}
