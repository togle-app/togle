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
fn a_dropdown_selects_the_matching_device_without_submitting_the_form() {
    let mut query = String::new();
    let mut pressed = Vec::new();
    let mut draw = |ui: &mut egui::Ui| {
        let choices = vec![
            ("Office Mac".into(), "Computer · Online".into(), 1),
            ("Pixel".into(), "Phone · Paired".into(), 2),
        ];
        let field = Field::new("Find a device", &mut query)
            .suggest("Show devices", choices, Some("No devices found"))
            .enter(3);
        pressed.extend(show_parts(ui, "test", vec![Part::Line(field.into())]));
    };
    let mut probe = Probe::new(Density::Desktop);
    probe.show(&mut draw);
    probe.press("Show devices", &mut draw);
    assert!(
        probe.offers("Office Mac") && probe.offers("Pixel"),
        "{:?}",
        probe.texts()
    );
    probe.write("Find a device", "PHone pi", &mut draw);
    assert!(probe.offers("Pixel") && !probe.offers("Office Mac"));
    probe.key(Key::Enter, &mut draw);
    assert!(!probe.offers("Pixel"));
    assert_eq!(pressed, [2]);
}

#[test]
fn arrow_keys_move_among_choices_and_escape_dismisses_them() {
    let mut query = String::new();
    let mut pressed = Vec::new();
    let mut draw = |ui: &mut egui::Ui| {
        let choices = vec![
            ("Laptop".into(), "Computer".into(), 1),
            ("iPhone".into(), "Phone".into(), 2),
        ];
        let field =
            Field::new("Device", &mut query).suggest("Devices", choices, Some("No matches"));
        pressed.extend(show_parts(ui, "test", vec![Part::Line(field.into())]));
    };
    let mut probe = Probe::new(Density::Desktop);
    probe.show(&mut draw);
    probe.focus("Device", &mut draw);
    probe.key(Key::ArrowDown, &mut draw);
    assert!(probe.offers("Laptop"));
    probe.key(Key::Escape, &mut draw);
    assert!(!probe.offers("Laptop"));
    probe.focus("Device", &mut draw);
    probe.key(Key::ArrowDown, &mut draw);
    probe.key(Key::ArrowDown, &mut draw);
    probe.key(Key::Enter, &mut draw);
    assert_eq!(pressed, [2]);
}

#[test]
fn opening_the_device_results_keeps_the_keyboard_in_the_search_field() {
    let mut query = String::new();
    let mut pressed = Vec::new();
    let mut draw = |ui: &mut egui::Ui| {
        let choices = vec![
            ("Lab PC".into(), "Computer".into(), 1),
            ("Lab Mac".into(), "Computer".into(), 2),
        ];
        let field = Field::new("Device name", &mut query).suggest(
            "Show devices",
            choices,
            Some("No matches"),
        );
        pressed.extend(show_parts(ui, "test", vec![Part::Line(field.into())]));
    };
    let mut probe = Probe::new(Density::Desktop);
    probe.show(&mut draw);
    probe.write("Device name", "ma", &mut draw);
    assert!(probe.offers("Lab Mac") && !probe.offers("Lab PC"));
    // Keystrokes after the menu opens must still edit the search query.
    probe.key(Key::Backspace, &mut draw);
    assert!(probe.offers("Lab Mac") && probe.offers("Lab PC"));
    probe.press("Lab PC", &mut draw);
    assert_eq!(pressed, [1]);
}

#[test]
fn a_late_device_opens_the_results_and_an_empty_list_keeps_the_actions_clear() {
    let ready = Cell::new(false);
    let mut query = String::new();
    let mut pressed = Vec::new();
    let mut draw = |ui: &mut egui::Ui| {
        let choices = if ready.get() {
            vec![("Studio PC".into(), "Computer · Signed in".into(), 1)]
        } else {
            vec![]
        };
        let field = Field::new("Device name", &mut query)
            .suggest("Show devices", choices, Some("No matching devices"))
            .enter(2);
        pressed.extend(show_parts(ui, "test", vec![Part::Line(field.into())]));
    };
    let mut probe = Probe::new(Density::Desktop);
    probe.show(&mut draw);
    assert!(probe.says("No matching devices") && !probe.offers("Show devices"));
    probe.write("Device name", "stu", &mut draw);
    ready.set(true);
    probe.show(&mut draw);
    assert!(probe.offers("Studio PC") && !probe.says("No matching devices"));
    probe.key(Key::Enter, &mut draw);
    assert!(!probe.offers("Studio PC"));
    assert_eq!(pressed, [1]);
}

#[test]
fn typing_opens_suggestions_and_a_click_chooses_one() {
    let mut query = String::new();
    let mut pressed = Vec::new();
    let mut draw = |ui: &mut egui::Ui| {
        let choices = vec![("Work laptop".into(), "Nickname".into(), 1)];
        let field = Field::new("Nickname", &mut query).suggest("Suggestions", choices, None);
        pressed.extend(show_parts(ui, "test", vec![Part::Line(field.into())]));
    };
    let mut probe = Probe::new(Density::Touch);
    probe.show(&mut draw);
    probe.write("Nickname", "lap", &mut draw);
    probe.press("Work laptop", &mut draw);
    assert!(!probe.offers("Work laptop"));
    assert_eq!(pressed, [1]);
}

#[test]
fn custom_names_and_complete_names_leave_the_form_buttons_available() {
    for text in ["My custom Mac", "Work laptop"] {
        let mut query = String::new();
        let mut pressed = Vec::new();
        let mut draw = |ui: &mut egui::Ui| {
            let choices = vec![("Work laptop".into(), "Nickname".into(), 1)];
            let field = Field::new("Nickname", &mut query)
                .suggest("Suggestions", choices, None)
                .enter(2);
            pressed.extend(show_parts(ui, "test", vec![Part::Line(field.into())]));
        };
        let mut probe = Probe::new(Density::Desktop);
        probe.show(&mut draw);
        probe.write("Nickname", text, &mut draw);
        assert!(!probe.offers("Work laptop"));
        probe.key(Key::Enter, &mut draw);
        assert_eq!(pressed, [2]);
    }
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
