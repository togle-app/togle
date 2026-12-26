use super::*;
use crate::theme::palette;
use egui::{
    CentralPanel, Context, Frame, FullOutput, Pos2, RawInput, Rect, Shape, Ui,
    epaint::ClippedShape, vec2,
};
use line::{Form, parts};
use togle_session::{ContextUsage, SessionCost, Usage};

const HOUR: u64 = 3600;
const NOW: u64 = 1_000;

fn window(used_percent: u16, duration_mins: u32, left: u64) -> LimitWindow {
    LimitWindow {
        used_percent,
        duration_mins: Some(duration_mins),
        resets_at: Some(NOW + left),
    }
}

#[test]
fn limits_stand_by_length_and_an_old_one_says_nothing() {
    let five = window(34, 300, 2 * HOUR + 600);
    let week = window(100, 10_080, 125 * HOUR);
    let open = LimitWindow {
        used_percent: 7,
        duration_mins: None,
        resets_at: None,
    };
    // A provider can report the week first.
    let limits = [open.clone(), week.clone(), five.clone()];
    assert_eq!(current(limits.iter(), NOW), [&five, &week, &open]);
    // It has started again since the reading.
    let limits = [window(90, 300, 0), week.clone()];
    assert_eq!(current(limits.iter(), NOW), [&week]);
    assert_eq!(window_label(&five), "5-hour");
    assert_eq!(window_label(&week), "Weekly");
    assert_eq!(window_label(&open), "Account limit");
    assert_eq!(window_label(&window(1, 1_440, 1)), "Daily");
    assert_eq!(window_label(&window(1, 90, 1)), "90-minute");
}

#[test]
fn a_small_cost_is_not_rounded_to_nothing() {
    let shown = |amount| {
        let currency = "USD".into();
        money(&SessionCost { amount, currency })
    };
    assert_eq!(shown(0.0), "0.00 USD");
    assert_eq!(shown(0.00004), "<0.0001 USD");
    assert_eq!(shown(0.0034), "0.0034 USD");
    assert_eq!(shown(1.239), "1.24 USD");
}

/// Words on the screen, their place, and whether they end with an ellipsis.
type Words = (String, Rect, bool);

fn words(output: &FullOutput) -> Vec<Words> {
    fn collect(shape: &Shape, words: &mut Vec<Words>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, words)),
            Shape::Text(text) => {
                let place = Rect::from_min_size(text.pos, text.galley.size());
                words.push((text.galley.text().to_owned(), place, text.galley.elided));
            }
            _ => {}
        }
    }
    let mut words = Vec::new();
    for ClippedShape { shape, .. } in &output.shapes {
        collect(shape, &mut words);
    }
    words
}

/// Draws a part at the top left of a page this wide. Returns its height.
fn draw(width: f32, mut part: impl FnMut(&mut Ui)) -> (Vec<Words>, f32) {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let mut height = 0.;
    let mut shown = Vec::new();
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 3000.))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let top = ui.cursor().top();
                part(ui);
                height = ui.cursor().top() - top;
                let used = ui.min_rect().width();
                assert!(used <= width + 0.5, "{used} in {width}");
            });
        });
        shown = words(&output);
    }
    (shown, height)
}

/// What a long conversation reports. The provider says the week first.
fn session() -> Usage {
    Usage {
        session_tokens: Some(405_123_456),
        context: Some(ContextUsage {
            used: 120_400,
            capacity: 1_000_000,
            cost: None,
        }),
        primary: Some(window(7, 10_080, 91 * HOUR)),
        secondary: Some(window(34, 300, 3 * HOUR + 720)),
        ..Usage::default()
    }
}

#[test]
fn the_line_over_a_terminal_leaves_out_the_least_important_words_first() {
    let line = |usage: &Usage, form| -> Vec<String> {
        let parts = parts(palette(&egui::Visuals::light()), usage, NOW, form);
        parts.into_iter().map(|part| part.words.text).collect()
    };
    assert_eq!(
        line(&Usage::default(), Form::Full),
        ["This session –", "Context –", "Account limits –"]
    );
    let mut usage = session();
    assert_eq!(
        line(&usage, Form::Full),
        [
            "This session 405M tokens",
            "Context 12% used · 120K of 1M tokens",
            "Account limits",
            "5-hour 34% used · resets in 3h 12m",
            "Weekly 7% used · resets in 3d 19h",
        ]
    );
    assert_eq!(
        line(&usage, Form::Brief)[1..],
        [
            "Context 12% used",
            "5-hour 34% used · resets in 3h 12m",
            "Weekly 7% used · resets in 3d 19h",
        ]
    );
    assert_eq!(
        line(&usage, Form::Numbers),
        ["Session 405M", "Context 12%", "5-hour 34%", "Weekly 7%"]
    );
    assert_eq!(line(&usage, Form::OneLimit), ["Context 12%", "5-hour 34%"]);
    assert_eq!(line(&usage, Form::Context), ["Context 12%"]);

    // Nobody says how much this model takes, and one limit started again.
    usage.context = Some(ContextUsage {
        used: 58_000,
        capacity: 0,
        cost: Some(SessionCost {
            amount: 1.239,
            currency: "USD".into(),
        }),
    });
    usage.secondary = Some(window(34, 300, 0));
    assert_eq!(
        line(&usage, Form::NoTimes)[1..],
        [
            "Context 58K tokens",
            "Reported session cost 1.24 USD",
            "Weekly 7% used"
        ]
    );
}

#[test]
fn the_line_over_a_terminal_is_one_line_at_every_width() {
    let known = session();
    let mut full = session();
    full.session_tokens = Some(u64::MAX);
    full.primary = Some(window(100, 10_080, 167 * HOUR));
    full.secondary = Some(window(100, 300, 5 * HOUR - 1));
    let mut height = None;
    for width in [90., 140., 200., 280., 360., 480., 640., 900., 1200., 1600.] {
        for usage in [&Usage::default(), &known, &full] {
            let (shown, high) = draw(width, |ui| {
                usage_line(ui, usage, NOW);
            });
            assert_eq!(high, *height.get_or_insert(high), "{width}");
            let has = |words: &str| shown.iter().any(|(text, ..)| text.starts_with(words));
            assert!(has("Context") && (width < 1200. || has("Account limits")));
            let mut left = 0.;
            for (text, place, elided) in shown {
                assert!(!elided && place.left() >= left, "{text:?} in {width}");
                assert!(place.right() <= width, "{text:?} in {width}");
                assert!(place.height() < 19., "{text:?} in {width}");
                left = place.right();
            }
        }
    }
}
