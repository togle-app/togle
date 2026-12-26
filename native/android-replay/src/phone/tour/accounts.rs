//! Ask Geni over the Inbox and the Calendar as a whole, from the summaries
//! that the made-up computers share.
use super::Tour;

#[test]
#[ignore = "it draws pictures"]
fn tour_of_the_area_coordinators() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Inbox");
    tour.see("Can we ship on Friday?");
    tour.press("Manage Inbox");
    tour.see("What needs attention?");
    tour.press("What needs a reply?");
    tour.see("2 messages need a reply.");
    tour.picture("accounts-inbox");
    tour.press("Choose Inbox agent");
    tour.see("Account agents");
    tour.picture("accounts-agents");
    // Only summaries are shared, so no account's agent can be opened.
    let texts = tour.texts();
    assert!(
        !texts.iter().any(|text| text.starts_with("Open Work")),
        "{texts:#?}"
    );
    tour.press("Back");
    tour.press("Close Ask Geni");
    tour.see("Can we ship on Friday?");

    tour.press("Calendar");
    tour.press("Manage Calendar");
    tour.see("How does your day look?");
    tour.press("Plan my day");
    tour.see("Team standup");
    // The work calendar's last check failed, so its events are the earlier ones.
    tour.see("Work · Calendar · Last check failed. Showing the previous results.");
    tour.picture("accounts-calendar");
    tour.press("Check sources");
    tour.see("Calendar sources");
    tour.picture("accounts-sources");
    assert!(tour.asked("schedule").is_empty());
}
