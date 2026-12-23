use super::*;
use crate::ui::{Icon, probe::Probe};
use egui::{CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput};

/// Draws two frames, or a press and a release at `at`.
fn draw<R>(width: f32, at: Option<Pos2>, mut add: impl FnMut(&mut Ui) -> R) -> R {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let mut result = None;
    let mut frame = |events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 600.))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            let page = CentralPanel::default().frame(Frame::NONE);
            result = Some(page.show(ctx, |ui| add(ui)).inner);
        });
    };
    frame(Vec::new());
    let press = |pressed| {
        let button = |pos| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        at.into_iter().map(button).collect::<Vec<_>>()
    };
    let mut down: Vec<_> = at.into_iter().map(Event::PointerMoved).collect();
    down.extend(press(true));
    frame(down);
    frame(press(false));
    result.expect("a frame was drawn")
}

#[test]
fn a_main_action_fills_a_column_and_keeps_its_size_in_a_row() {
    for (density, wide) in [
        (Density::Desktop, [true, false]),
        (Density::Touch, [true, true]),
    ] {
        for (style, wide) in [ButtonStyle::Primary, ButtonStyle::Secondary]
            .into_iter()
            .zip(wide)
        {
            let (column, row) = draw(320., None, |ui| {
                let column = button(ui, density, "Save", style, true).rect.width();
                let row = actions(ui, density, |ui| {
                    button(ui, density, "Save", style, true).rect.width()
                });
                (column, row)
            });
            assert_eq!(column == 320., wide, "{density:?} {style:?}");
            assert!(row < 120., "{density:?} {style:?}");
        }
    }
}

#[test]
fn long_words_wrap_inside_a_narrow_page() {
    const LONG: &str =
        "Forget everything that the shared build server in the London office learned";
    for density in [Density::Desktop, Density::Touch] {
        let widest = draw(250., None, |ui| {
            heading(ui, density, LONG, Some(("New skill", true)));
            section(ui, density, LONG, Some(("Teach Geni", true)));
            button(ui, density, LONG, ButtonStyle::Danger, true);
            actions(ui, density, |ui| {
                small_button(ui, density, LONG, SmallStyle::Plain, true);
                small_button(ui, density, "Keep", SmallStyle::Quiet, true);
            });
            Card::Rows.show(ui, density, |ui| {
                let row = Item::new(LONG, LONG).divided(true);
                row.icon(Icon::Slash).show(ui, density, true);
                let agent = row.agent(togle_session::Provider::Codex);
                agent.check(true).show(ui, density, true);
                row.state(egui::Color32::GREEN).show(ui, density, true);
            });
            Tip::Warning.show(ui, density, LONG);
            ui.min_rect().right()
        });
        assert!(widest <= 250.5, "{density:?} {widest}");
    }
}

#[test]
fn a_disabled_part_never_answers() {
    for enabled in [true, false] {
        let at = Some(pos2(60., 12.));
        let pressed = draw(320., at, |ui| {
            button(
                ui,
                Density::Touch,
                "Forget all",
                ButtonStyle::Danger,
                enabled,
            )
            .clicked()
        });
        assert_eq!(pressed, enabled);
        let switched = draw(320., at, |ui| {
            let toggle = Toggle {
                title: "Learn my habits",
                detail: "",
                on: true,
            };
            toggle.show(ui, Density::Desktop, enabled)
        });
        assert_eq!(switched, enabled);
        let opened = draw(320., at, |ui| {
            let row = Item::new("Usage", "");
            row.show(ui, Density::Touch, enabled).clicked()
        });
        assert_eq!(opened, enabled);
    }
}

#[test]
fn one_press_moves_the_choice() {
    let mut value = 1;
    let changed = draw(300., Some(pos2(250., 20.)), |ui| {
        let choices = [(1, "Everywhere"), (2, "Agents"), (3, "Meetings")];
        segments(ui, Density::Touch, &choices, &mut value)
    });
    assert!(changed);
    assert_eq!(value, 3);
}

#[test]
fn a_question_below_the_visible_part_scrolls_into_view() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let mut bottom = f32::INFINITY;
    for frame in 0..60 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(390., 600.))),
            time: Some(f64::from(frame) / 60.),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let page = Page {
                    density: Density::Touch,
                    id: Id::new("page"),
                    back: "Back to Ask Geni",
                    locked: false,
                    busy: false,
                };
                page.show(ui, |ui| {
                    ui.allocate_space(vec2(100., 500.));
                    if frame > 2 {
                        let ask = Confirm {
                            title: "",
                            text: "Remove this conversation?",
                            yes: "Confirm clear",
                            no: "Keep",
                        };
                        ask.show(ui, Density::Touch, true);
                        bottom = ui.min_rect().bottom();
                    }
                });
            });
        });
    }
    assert!(bottom <= 600., "{bottom}");
}

#[test]
fn back_waits_while_a_change_is_saved() {
    for locked in [false, true] {
        let (back, shown) = draw(390., Some(pos2(30., 26.)), |ui| {
            let page = Page {
                density: Density::Touch,
                id: Id::new("page"),
                back: "Back to Ask Geni",
                locked,
                busy: locked,
            };
            page.show(ui, |ui| {
                heading(ui, Density::Touch, "Geni settings", None);
                ui.min_rect().width()
            })
        });
        assert_eq!(back, !locked);
        assert!(shown <= 390.);
    }
}

#[test]
fn a_secret_field_takes_words_and_never_says_them() {
    let mut code = String::new();
    let mut probe = Probe::new(Density::Desktop);
    let mut form = |ui: &mut Ui| {
        let field = Field::line("Code from your email", "", 64).secret();
        field.show(ui, Density::Desktop, &mut code);
    };
    probe.show(&mut form);
    probe.write("Code from your email", "123456", &mut form);
    assert!(!probe.says("123456"));
    assert_eq!(code, "123456");
}

#[test]
fn a_screen_reader_can_switch_a_setting_and_see_that_it_is_on() {
    for density in [Density::Desktop, Density::Touch] {
        let mut on = false;
        let mut probe = Probe::new(density);
        let mut page = |ui: &mut Ui| {
            let title = "Learn from my choices";
            let toggle = Toggle {
                title,
                detail: "",
                on,
            };
            on ^= toggle.show(ui, density, true);
        };
        probe.show(&mut page);
        assert!(!probe.is_on("Learn from my choices"));
        probe.press("Learn from my choices", &mut page);
        assert!(probe.is_on("Learn from my choices"), "{density:?}");
    }
}
