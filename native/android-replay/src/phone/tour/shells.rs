//! An agent of the first computer with two shells beside it. The output of one
//! goes into the draft for the agent, and a server there finds its port taken.
use super::{Tour, sample::HERE};
use crate::phone::{chat_draft::ChatDraft, live_terminal::played::Played};
use std::time::Duration;
use togle_session::shell::{Conflict, Help, Helped, Holder, Offer, Output};

/// "Storefront" on the first computer.
const TASK: &str = "11";
const FAILED: &str = "1 failed: totals.spec.ts";
const COMMAND: &str = "npm run dev -- --port 3001";
/// Someone wrote this before.
const DRAFT: &str = "Look at the export first.";

impl Tour {
    /// The second terminal of that agent. No computer is behind it, so the
    /// test takes the place of its worker.
    fn with_shells() -> Option<(Self, Played)> {
        let mut tour = Self::begin()?;
        tour.work.lock().unwrap().shells = true;
        tour.rest(2.);
        let draft = ChatDraft {
            text: DRAFT.into(),
            ..ChatDraft::default()
        };
        tour.phone.drafts.insert((HERE.into(), TASK.into()), draft);
        tour.press("Browse sessions");
        tour.see("Storefront");
        tour.press("Storefront");
        tour.see("Connecting…");
        let ctx = tour.ctx.clone();
        let mut played = tour.phone.terminal.as_mut().unwrap().play(&ctx);
        played.shows(&["Codex is ready."]);
        tour.see("Codex is ready.");
        assert!(!tour.texts().iter().any(|text| text == "Ask Codex"));
        tour.press("Terminal 2");
        Some((tour, played))
    }

    /// Lets the page and its computer talk for a while.
    fn talk(&mut self, played: &mut Played, seconds: f32) {
        let mut left = seconds;
        while left > 0. {
            played.hear();
            self.rest(0.1);
            left -= 0.1;
        }
    }

    fn draft(&self) -> &str {
        let draft = self.phone.drafts.get(&(HERE.to_owned(), TASK.to_owned()));
        draft.map_or("", |draft| &draft.text)
    }
}

/// The output joins the words of the person, and they send both.
#[test]
#[ignore = "it draws pictures"]
fn tour_hands_the_output_of_a_shell_to_its_agent() {
    let Some((mut tour, mut played)) = Tour::with_shells() else {
        return;
    };
    played.shows(&["$ npm test", FAILED, "$ "]);
    tour.see(FAILED);
    tour.see("Ask Codex");
    tour.picture("shell-ask");
    // One that printed nothing leaves the draft as it was.
    tour.press("Ask Codex");
    let nothing = Output::new(None, [], false);
    assert!(played.answers(Help::Output, Ok(Helped::Output(nothing))));
    tour.see("This terminal has printed nothing yet.");
    assert_eq!(tour.draft(), DRAFT);

    tour.press("Ask Codex");
    let output = Output::new(Some("npm test"), [FAILED.to_owned()], false);
    assert!(played.answers(Help::Output, Ok(Helped::Output(output))));
    tour.see("Output added to your draft.");
    tour.see("The fix is ready for review.");
    let words = format!("{DRAFT}\n\nTerminal 2 > npm test\n{FAILED}");
    assert_eq!(tour.draft(), words);
    tour.picture("shell-ask-draft");
    let sent = format!("act {HERE} {TASK} send");
    assert!(tour.asked(&sent).is_empty(), "only the person sends it");
    tour.press("Send message");
    let got = tour.asks(&sent, 0, Duration::ZERO);
    assert_eq!(got, [format!("{sent} {words}")]);
    assert!(played.typed.is_empty());
}

/// The card stands under the prompt. The computer types the command, and the
/// person starts it.
#[test]
#[ignore = "it draws pictures"]
fn tour_offers_a_free_port_for_a_shell_of_a_computer() {
    let Some((mut tour, mut played)) = Tour::with_shells() else {
        return;
    };
    let taken = "Error: listen EADDRINUSE: address already in use :::3000";
    played.port = Some(Conflict {
        number: 4,
        port: 3000,
        holder: Holder::Pane(Some(format!("pane/{}", "b".repeat(22)))),
        offer: Offer::Command {
            port: 3001,
            command: COMMAND.into(),
        },
    });
    played.shows(&["$ npm run dev", taken, "$ "]);
    tour.talk(&mut played, 1.5);
    tour.see("Port 3000 is already in use on Studio PC.");
    tour.see("Terminal 3 uses it.");
    tour.see("Go to Terminal 3");
    tour.picture("shell-port");
    let free = Help::Free {
        number: 4,
        port: 3001,
    };
    // Someone else typed there meanwhile.
    let typed = "You have typed at this prompt.";
    tour.press("Use port 3001");
    assert!(played.answers(free, Err(typed.into())));
    tour.see(typed);
    tour.talk(&mut played, 0.5);
    tour.press("Use port 3001");
    assert!(played.answers(free, Ok(Helped::Typed)));
    let line = format!("$ {COMMAND}");
    played.shows(&["$ npm run dev", taken, &line]);
    tour.see("Press Enter to start it.");
    tour.see("Stop typing");
    tour.picture("shell-port-typed");
    assert!(played.typed.is_empty(), "the phone typed nothing itself");

    // It runs, so nothing is taken any more.
    played.port = None;
    played.shows(&[&line, "Local:  http://localhost:3001/", ""]);
    tour.talk(&mut played, 1.);
    tour.gone("Press Enter to start it.");
    tour.gone("Port 3000 is already in use on");
}

/// The computer takes the right away after someone asked for the output.
#[test]
#[ignore = "it draws pictures"]
fn tour_changes_no_draft_after_the_right_to_a_shell_ended() {
    let Some((mut tour, mut played)) = Tour::with_shells() else {
        return;
    };
    played.shows(&["$ npm test", FAILED, "$ "]);
    tour.see(FAILED);
    tour.press("Ask Codex");
    played.ends("Terminal access is unavailable.");
    tour.see("Terminal access is unavailable.");
    tour.gone(FAILED);
    tour.gone("Ask Codex");
    tour.picture("shell-ask-ended");
    assert_eq!(tour.draft(), DRAFT);
    assert!(tour.asked(&format!("act {HERE} {TASK} send")).is_empty());
}
