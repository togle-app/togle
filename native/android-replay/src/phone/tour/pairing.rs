//! A pairing that ends, and the next one with the same computer.
use super::{
    Tour,
    sample::{HERE, SERVER, Stage},
};
use crate::phone::{
    Operation,
    attachment::Attachment,
    vault::{Record, Vault},
};
use std::io::Cursor;

/// "Storefront" on the first computer.
const TASK: &str = "11";
const WAITS: &str = "Check the totals once more";

impl Tour {
    fn open_storefront(&mut self) {
        self.press("Browse sessions");
        self.rest(1.);
        self.press("Storefront");
        self.see("The fix is ready for review.");
    }

    fn drafted(&self, words: &str) -> bool {
        let mut drafts = self.phone.drafts.values();
        drafts.any(|draft| draft.text == words)
    }

    /// What the app has saved about its drafts.
    fn record(&self, record: Record) -> String {
        let saved = Vault::new(self.store.clone()).read(record).unwrap();
        saved.map(|text| text.to_string()).unwrap_or_default()
    }

    fn becomes(&mut self, stage: Stage) {
        self.work.lock().unwrap().stage = stage;
        while self.phone.pending.is_some() {
            self.rest(0.1);
        }
        self.phone.run(Operation::Status);
    }

    fn pair(&mut self) {
        self.see("Pair this phone");
        self.press("Paste invitation");
        self.write("togle://pair?made-up");
        self.press("Use invitation");
        self.see("Waiting for approval");
        self.see("Needs your attention");
    }
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_pairing_this_phone_again() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.work.lock().unwrap().no_terminals = true;
    tour.see("Needs your attention");
    tour.open_storefront();
    // The computer goes away, so the next message waits on this phone.
    tour.work.lock().unwrap().access.away = true;
    tour.see("Queue a message");
    tour.focus("Queue a message for Codex");
    tour.write(WAITS);
    tour.press("Queue message");
    tour.see("Waiting for Studio PC");
    tour.focus("Queue a message for Codex");
    tour.write("Half a thought");
    let mut photo = Cursor::new(Vec::new());
    let blank = image::RgbaImage::from_pixel(320, 200, image::Rgba([90, 120, 200, 255]));
    blank.write_to(&mut photo, image::ImageFormat::Png).unwrap();
    let photo = Attachment::new(SERVER.into(), "41".into(), "Desk.png", photo.get_ref());
    let photos = tour.phone.picture_drafts.as_mut().unwrap();
    photos.set(&tour.store, photo.unwrap()).unwrap();
    tour.rest(0.5);

    // Its pass runs out. Everything stays on the phone meanwhile.
    tour.becomes(Stage::Ended);
    tour.see("Pair this phone");
    tour.picture("again-ended");
    for words in [WAITS, "Half a thought"] {
        assert!(tour.record(Record::Drafts).contains(words), "{words}");
    }
    assert!(tour.record(Record::PictureDrafts).contains("Desk.png"));

    tour.work.lock().unwrap().access.away = false;
    tour.pair();
    tour.open_storefront();
    tour.see("Not sent before this phone was paired again.");
    tour.see(WAITS);
    assert!(tour.drafted("Half a thought"));
    // Nobody pressed anything, so nothing goes out.
    tour.rest(3.);
    let sent = format!("act {HERE} {TASK} send");
    assert!(tour.asked(&sent).is_empty(), "{:?}", tour.asked("act"));
    tour.picture("again-held");
    tour.press("Try again");
    tour.rest(1.);
    assert_eq!(tour.asked(&sent).len(), 1);
    assert!(tour.drafted("Half a thought"));
    let photos = tour.phone.picture_drafts.as_ref().unwrap();
    assert!(photos.get(SERVER, "41").is_some());

    // Signing out still takes the waiting messages with it.
    tour.work.lock().unwrap().access.away = true;
    tour.see("Queue a message");
    tour.press("Queue message");
    tour.see("Waiting for Studio PC");
    tour.becomes(Stage::SignedOut);
    tour.see("Signed out");
    assert!(!tour.record(Record::Drafts).contains("Half a thought"));
}
