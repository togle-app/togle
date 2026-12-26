use crate::{Studio, phone};
use eframe::egui::{Rect, pos2, vec2};
use togle_native_terminal::{pages::welcome::*, ui::Symbol, view};

pub fn draw(studio: &Studio) {
    let sample = Some("Sample phone · No sign-in code required".to_owned());
    let page = |mark, title: &str, words: &str, buttons, note: &Option<String>| Welcome {
        mark,
        title: title.into(),
        words: words.into(),
        problem: None,
        fields: Vec::new(),
        buttons,
        links: Vec::new(),
        note: note.clone(),
    };
    let shot = |name, make: &dyn Fn() -> Welcome<'static, ()>| {
        studio.shot(phone(name), |ctx| {
            view::page(ctx, |ui| {
                let (p, room) = (view::colors(ui), vec2(390., 843.));
                let place = Rect::from_min_size(pos2(0., 1.), room);
                view::show(ui, place, welcome(p, make(), room));
            });
        });
    };
    shot("welcome-signed-out", &|| {
        let words = "Sign in on your computer to use the shared workspace.";
        page(Symbol::Both, "Signed out", words, Vec::new(), &sample)
    });
    shot("welcome-unpaired", &|| {
        let words = "On My computer, open Devices → Add device. Choose Phone to pair this screen.";
        page(Symbol::Both, "Pair this phone", words, Vec::new(), &sample)
    });
    shot("welcome-pending", &|| {
        let words = "Check that “Pixel 9” matches the request on My computer.";
        let title = "Waiting for approval";
        page(Symbol::Both, title, words, Vec::new(), &sample)
    });
    shot("welcome-offline", &|| {
        let words = "Reconnect to see updates or control a session. Your computers keep running.";
        let again = vec![Choice::new("Reconnect phone", ())];
        page(Symbol::Offline, "Phone offline", words, again, &None)
    });
}
