use super::*;
use crate::ui::probe::Probe;
use egui::{CentralPanel, Context, Event, Frame, Modifiers, PointerButton, Pos2, RawInput};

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
            Words::Heading.show(ui, density, LONG);
            button(ui, density, LONG, ButtonStyle::Danger, true);
            actions(ui, density, |ui| {
                button(ui, density, LONG, ButtonStyle::Secondary, true);
                button(ui, density, "Keep", ButtonStyle::Link, true);
            });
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
    }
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
                        let (id, place) = ui.allocate_space(vec2(100., 150.));
                        reveal(ui, id, place);
                        bottom = place.bottom();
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
                Words::Heading.show(ui, Density::Touch, "Geni settings");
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
