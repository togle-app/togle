//! A page or a dialog that fails in each frame. Today opens, and what someone
//! wrote stays.
use super::{Page, Tour};
use eframe::{
    App,
    egui::{Event, Key, Modifiers},
};

const WORDS: &str = "Check the export of the storefront";

#[test]
#[ignore = "it needs a home of its own"]
fn tour_leaves_a_page_that_fails_and_keeps_the_words() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.);
    tour.open(Page::Sessions);
    tour.window.quick_task.toggle();
    tour.rest(0.5);
    tour.frame(vec![Event::Text(WORDS.to_owned())]);
    assert!(tour.window.quick_task.has_unfinished_input());

    // Someone holds a key all the time.
    tour.frame(vec![Event::Key {
        key: Key::F20,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    let ctx = tour.ctx.clone();
    for nth in 1..=2 {
        assert!(tour.window.frame_failed(&ctx, nth));
        assert!(tour.window.page == Page::Sessions, "{nth}");
        assert!(ctx.input(|input| input.key_down(Key::F20)), "{nth}");
    }
    assert!(tour.window.frame_failed(&ctx, 3));
    assert!(tour.window.page == Page::Today);
    assert!(!tour.window.quick_task.is_open() && !tour.window.settings.open);
    tour.rest(0.3);
    tour.see("Togle closed a page that failed.");
    tour.picture("failed-page");
    // The words are still in the box.
    assert!(tour.window.quick_task.has_unfinished_input());

    // It fails there too, so the dialogs wait for another page.
    for nth in 4..=6 {
        assert!(tour.window.frame_failed(&ctx, nth));
    }
    tour.window.open_jump(&ctx);
    tour.rest(0.3);
    let words = |tour: &Tour| tour.texts().len();
    let hidden = words(&tour);
    tour.window.mishap = Default::default();
    tour.rest(0.3);
    assert!(words(&tour) > hidden, "{hidden}");
    assert!(!tour.window.frame_failed(&ctx, 7));
}
