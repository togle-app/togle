use super::*;
use crate::ui::{Density, probe::Probe};
use std::cell::Cell;

/// Draws a page in its full height, without the dialog around it, and does
/// what the dialog does with it.
pub(super) fn whole<K: Clone>(ui: &mut egui::Ui, place: &mut Place, page: Page<'_, K>) -> Vec<K> {
    let ctx = ui.ctx().clone();
    let p = crate::theme::palette(&ctx.style().visuals);
    let mut draw = draw::Drawing::new(&ctx, p, false, std::mem::take(&mut place.turned));
    let page = draw.page(page, false);
    let (menus, fields, turned) = (draw.menus, draw.fields, draw.turned);
    place.turned = turned;
    let sent = fields.iter().filter_map(|field| field.sent(&ctx)).collect();
    let seen = crate::view::show_flow(ui, page);
    let acts = outcome(&ctx, place, &seen, sent, menus, fields);
    let pressed = acts.into_iter().filter_map(|act| match act {
        Act::Press(press) => Some(press),
        _ => None,
    });
    pressed.collect()
}

#[test]
fn a_search_needs_every_word_in_the_name_or_the_terms_of_a_page() {
    assert_eq!(Section::find(""), Section::ALL);
    assert_eq!(
        Section::find(" Account "),
        [Section::Account, Section::Profiles, Section::Usage]
    );
    assert_eq!(Section::find("ACCOUNT chatgpt"), [Section::Account]);
    assert_eq!(Section::find("live meeting"), [Section::Account]);
    assert_eq!(Section::find("to-do checks"), [Section::Devices]);
    assert!(Section::find("printer").is_empty());
}

#[test]
fn parts_outside_the_settings_answer_for_themselves() {
    let mut name = String::new();
    let mut pressed = Vec::new();
    let mut part = |ui: &mut egui::Ui| {
        let button = |words: &str, press: u8| Button::new(Look::Outline, words, press);
        let line = |buttons| vec![Part::Line(Line::Buttons(buttons))];
        let field = Field::<u8>::new("SSH name", &mut name).hint("my-vps");
        pressed.extend(show_parts(ui, "name", vec![Part::Line(field.into())]));
        pressed.extend(show_parts(ui, "connect", line(vec![button("Connect", 1)])));
        let last = vec![button("Cancel", 2), button("Later", 3).when(false)];
        pressed.extend(show_parts(ui, "last", line(last)));
    };
    let mut probe = Probe::new(Density::Desktop);
    probe.show(&mut part);
    assert!(probe.offers("Connect") && !probe.offers("Later"));
    probe.write("SSH name", "my-vps", &mut part);
    probe.press("Connect", &mut part);
    probe.press("Cancel", &mut part);
    assert_eq!(pressed, [1, 2]);
    assert_eq!(name, "my-vps");
}

#[test]
fn a_control_keeps_the_focus_when_parts_above_it_come_or_go() {
    let pressed = Cell::new(0);
    let part = |above: bool| {
        let pressed = &pressed;
        move |ui: &mut egui::Ui| {
            if above {
                let note = Part::<u8>::About("An agent works on this server.".to_owned());
                show_parts(ui, "note", vec![note]);
                let again = vec![Part::Button(Button::new(Look::Outline, "Check", 1_u8))];
                show_parts(ui, "check", again);
            }
            let buttons = vec![
                Button::new(Look::Outline, "Connect", 2_u8),
                Button::new(Look::Outline, "Cancel", 3_u8),
            ];
            for press in show_parts(ui, "ways", vec![Part::Line(Line::Buttons(buttons))]) {
                pressed.set(press);
            }
        }
    };
    for (before, after) in [(false, true), (true, false)] {
        let mut probe = Probe::new(Density::Desktop);
        probe.show(part(before));
        probe.focus("Cancel", part(before));
        probe.show(part(after));
        probe.key(Key::Enter, part(after));
        assert_eq!(pressed.take(), 3);
    }
}
