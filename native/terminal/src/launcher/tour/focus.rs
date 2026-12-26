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
