use super::super::{AgentAnswer, ThreadRail, Ticks, YouCard};
use super::*;
use egui::{CentralPanel, Context, Pos2, RawInput, Rect, vec2};

const ROWS: usize = 12;
const QUESTION: &str = "How did the last delivery go? Is there anything in particular I need to follow up on before our next meeting?";
const TEXT: &str = "The delivery is ready for **review**. The new files arrived and one conversation still needs your input before everyone can finish.\n\n- Open the task and check what changed.\n- Mark it done when the work is complete.";

fn render(ctx: &Context, width: f32, updated: bool, offscreen: bool) -> (usize, f32) {
    let mut result = (0, 0.);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 420.))),
        ..RawInput::default()
    };
    let _ = ctx.run(input, |ctx| {
        CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let mut drawn = 0;
            let mut rail = ThreadRail::new(ui, Id::new("turns"), ROWS);
            let page = Some(TaskPage::of(ui.available_width()));
            if offscreen {
                ui.add_space(800.);
            }
            let top = ui.cursor().top();
            for index in 0..ROWS {
                let changed = updated && index == 2;
                let question = YouCard {
                    sender: None,
                    text: if changed { "Changed" } else { QUESTION },
                    at: None,
                    ticks: Ticks::Taken,
                    pictures: false,
                    page,
                };
                rail.question(ui, index, question, |_| drawn += 1);
                let answer = AgentAnswer {
                    text: if changed { "All done." } else { TEXT },
                    at: None,
                    can_quote: true,
                    page,
                    activity: None,
                };
                ui.push_id(index, |ui| rail.answer(ui, answer));
            }
            result = (drawn, ui.cursor().top() - top);
        });
    });
    result
}

fn context() -> Context {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    ctx
}

#[test]
fn skipped_rows_preserve_scroll_height_and_changed_text_is_remeasured() {
    let ctx = context();
    let first = render(&ctx, 580., false, true);
    assert_eq!(first.0, ROWS);
    assert_eq!(render(&ctx, 580., false, true), (0, first.1));
    let updated = render(&ctx, 580., true, true);
    assert_eq!(updated.0, 1);
    assert!(updated.1 < first.1);
    assert_eq!(updated.1, render(&context(), 580., true, true).1);
    assert!(render(&ctx, 580., true, false).0 > 0);
}

#[test]
fn resizing_defers_offscreen_layout_then_converges_to_exact_geometry() {
    let ctx = context();
    let first = render(&ctx, 760., false, true);
    for width in [650., 490., 330.] {
        assert_eq!(render(&ctx, width, false, true), (0, first.1));
    }
    let expected = render(&context(), 330., false, true).1;
    assert!(expected > first.1);
    let mut last = first.1;
    for _ in 0..ROWS * 2 / REFLOW {
        let (drawn, height) = render(&ctx, 330., false, true);
        assert_eq!(drawn, 0);
        assert!(height >= last && height < expected);
        last = height;
    }
    assert_eq!(render(&ctx, 330., false, true), (0, expected));
}

#[test]
fn accessibility_keeps_all_messages_available() {
    let ctx = context();
    render(&ctx, 580., false, true);
    ctx.enable_accesskit();
    assert_eq!(render(&ctx, 580., false, true).0, ROWS);
}

#[test]
fn the_last_answer_stays_at_the_bottom_while_earlier_turns_reflow() {
    let ctx = context();
    let adjustment = |width| {
        let mut shift = 0.;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 450.))),
            ..RawInput::default()
        };
        let frame = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let mut rail = ThreadRail::new(ui, Id::new("bottom"), ROWS);
                let area = rail.scroll(egui::ScrollArea::vertical().stick_to_bottom(true));
                let page = Some(TaskPage::of(ui.available_width()));
                let output = area.show(ui, |ui| {
                    rail.begin(ui);
                    ui.spacing_mut().item_spacing.y = 0.;
                    for index in 0..ROWS {
                        let card = YouCard {
                            sender: None,
                            text: QUESTION,
                            at: None,
                            ticks: Ticks::Taken,
                            pictures: false,
                            page,
                        };
                        rail.question(ui, index, card, |_| {});
                        let answer = AgentAnswer {
                            text: TEXT,
                            at: None,
                            can_quote: true,
                            page,
                            activity: None,
                        };
                        ui.push_id(index, |ui| rail.answer(ui, answer));
                    }
                });
                shift = output.inner_rect.top() - rail.start - output.state.offset.y;
                rail.show(ui, &output, false);
            });
        });
        (shift.abs(), frame.platform_output.num_completed_passes)
    };
    adjustment(740.);
    assert!(adjustment(740.).0 < 1.);
    for width in [350., 680.] {
        for step in 0..ROWS {
            let (shift, passes) = adjustment(width);
            if step > 0 {
                assert_eq!(
                    passes, 1,
                    "offscreen work should not require a second pass at width {width} step {step}"
                );
            }
            assert!(
                shift < 1.,
                "visible displacement of {shift} points at {width}"
            );
        }
    }
}
