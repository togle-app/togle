//! What the menu of a session asks before an agent ends.
use super::Tour;

#[test]
#[ignore = "it needs a home of its own"]
fn tour_asks_before_an_agent_ends() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.session("Storefront, Linked task");
    tour.see("Storefront");
    tour.press("Manage session");
    tour.press("Stop agent");
    tour.see("Finish this session?");
    tour.rest(0.5);
    tour.picture("session-finish");
    // Nothing ends before someone chooses how.
    tour.press("Cancel");
    tour.until("no question", |tour| !tour.mentions("Finish this session?"));
    for kind in ["finish_agent", "stop"] {
        assert_eq!(tour.host.asked(kind), Vec::<String>::new(), "{kind}");
    }
}
