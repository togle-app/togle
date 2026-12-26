//! Signing in and pairing, step by step.
use super::{
    Tour,
    sample::{Stage, Work},
};
use crate::phone::{Operation, Update};
use anyhow::Result;
use std::time::Duration;
use togle_session::account_plan::{Access, Obstacle, PlanState, Standing};

pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    match operation {
        Operation::Code(_) => return Ok(Ok(Update::CodeSent)),
        Operation::SignIn(..) => work.stage = Stage::Unpaired,
        Operation::Pair(_) => {
            // Someone looks at the computer and accepts the phone.
            std::thread::sleep(Duration::from_millis(2500));
            work.pairings += usize::from(work.stage == Stage::Ended);
            work.stage = Stage::Ready;
        }
        operation => return Err(Box::new(operation)),
    }
    Ok(Ok(work.status()))
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_the_first_screens() {
    let Some(mut tour) = Tour::begin_at(Stage::SignedOut) else {
        return;
    };
    tour.see("Signed out");
    tour.picture("first-signed-out");
    tour.focus("Email address");
    tour.write("alex@northstar");
    tour.press("Email me a code");
    tour.see("Enter an email address");
    tour.picture("first-problem");
    tour.focus("Email address");
    tour.write(".example");
    tour.key(eframe::egui::Key::Enter);
    tour.see("Check your");
    tour.write("123456");
    tour.picture("first-code");
    tour.key(eframe::egui::Key::Enter);
    tour.see("Pair this phone");
    tour.see("Sign out");
    tour.picture("first-pair");
    // The account explains itself, and the way to pair stays.
    let email = tour.phone.account.clone().unwrap();
    let told = |blocked| PlanState {
        standing: Standing::Known(Access {
            blocked,
            ..Access::default()
        }),
        ..PlanState::default()
    };
    for (blocked, title, name) in [
        (
            Some(Obstacle::NeedsPro),
            "Remote access is off",
            "first-pair-off",
        ),
        (
            Some(Obstacle::Paused),
            "Remote access paused",
            "first-pair-paused",
        ),
        (None, "Remote access is unavailable", "first-pair-unsaid"),
    ] {
        tour.phone.plan.tell(&email, told(blocked));
        tour.rest(0.4);
        tour.see(title);
        tour.see("Paste invitation");
        tour.picture(name);
    }
    tour.phone.plan.tell(&email, PlanState::default());
    tour.rest(0.4);
    tour.see("Pair this phone");
    // The phone keeps tasks of its own before it has a computer.
    tour.press("Tasks on this phone");
    tour.see("These tasks are only on this phone.");
    tour.picture("first-tasks");
    tour.press("Connect this phone");
    tour.see("Pair this phone");
    tour.press("Paste invitation");
    tour.write("togle://pair?made-up");
    tour.picture("first-invitation");
    tour.press("Use invitation");
    tour.see("Waiting for approval");
    tour.picture("first-waiting");
    tour.see("Needs your attention");
    assert_eq!(tour.asked("pair").len(), 1);
}
