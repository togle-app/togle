//! Decisions and Activity, from the header of Geni.
use super::{super::Page, Tour};
use eframe::egui::{Key, Modifiers, vec2};

#[test]
#[ignore = "walks the window; run it with the tour"]
fn tour_of_decisions() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.size = vec2(1440., 900.);
    tour.open(Page::Today);
    tour.window.geni.open = true;
    tour.press("Decisions");
    tour.see("Geni overview");
    tour.see("Opening an item leaves it here until you resolve it.");
    tour.see("Answer · Review the welcome screen");
    tour.picture("decisions");

    tour.press("Activity");
    tour.see("Studio PC · Running work, schedules and recent results");
    tour.see("Open · Release notes");
    tour.picture("activity");
    tour.press("Decisions");
    // Opening an item does not resolve it.
    tour.press("Answer · Review the welcome screen");
    tour.rest(0.5);
    tour.window.open_overview(&tour.ctx, false);
    tour.see("Answer · Review the welcome screen");
    tour.key(Key::Escape, Modifiers::NONE);
    tour.rest(0.5);
    assert!(tour.window.today.overview.is_none());

    // A source of the Inbox leads to its check.
    tour.window.open_overview(&tour.ctx, true);
    tour.press("Open · Work Email");
    tour.see("Check once");
    tour.picture("activity-check");
}
